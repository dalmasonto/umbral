//! gaps8 #31 guard: every model the admin plugin registers is closed to
//! anonymous REST readers by default.
//!
//! `RestPlugin::default()` serves every registered model unless the model declared
//! `#[umbral(internal)]`. A plugin owns that decision for its own tables. This
//! test walks `AdminPlugin::models()`, so a model added to the plugin later is
//! covered without anyone remembering to edit a list: it either carries the
//! marker, or it is named in `PUBLIC_BY_DESIGN` below together with the reason it
//! is meant to be public. There is no third state.

#![allow(dead_code, private_interfaces)]

use axum::body::{Body, to_bytes};
use axum::http::{Request, StatusCode};
use serde::{Deserialize, Serialize};
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
use tokio::sync::OnceCell;
use tower::ServiceExt;
use umbral::plugin::Plugin;
use umbral_admin::AdminPlugin;
use umbral_auth::{AuthPlugin, AuthUser};
use umbral_rest::RestPlugin;
use umbral_sessions::SessionsPlugin;

/// Tables this plugin deliberately serves over REST by default, each with the
/// reason. Empty: the admin's own preferences and audit trail are its bookkeeping.
const PUBLIC_BY_DESIGN: &[&str] = &[];

/// An ordinary application model: proves REST is mounted and serving, so a 404
/// on a framework table means "closed", not "REST is not running".
#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "guard_control_admin")]
struct GuardControl {
    id: i64,
    label: String,
}

struct Fixture {
    router: axum::Router,
    /// Every table `AdminPlugin::models()` reports.
    tables: Vec<String>,
}

static BOOT: OnceCell<Fixture> = OnceCell::const_new();

async fn boot() -> &'static Fixture {
    BOOT.get_or_init(|| async {
        let settings = umbral::Settings::from_env().expect("figment defaults");
        let tmp = tempfile::tempdir().expect("tempdir");
        let path = tmp.path().join("rest_internal_default.sqlite");
        let pool = SqlitePoolOptions::new()
            .max_connections(5)
            .connect_with(
                SqliteConnectOptions::new()
                    .busy_timeout(std::time::Duration::from_secs(5))
                    .filename(&path)
                    .create_if_missing(true),
            )
            .await
            .expect("pool");

        let plugin = AdminPlugin::default();
        let tables: Vec<String> = plugin.models().into_iter().map(|m| m.table).collect();

        let app = umbral::App::builder()
            .settings(settings)
            .database("default", pool)
            .model::<GuardControl>()
            .plugin(AuthPlugin::<AuthUser>::default())
            .plugin(SessionsPlugin::default().without_auto_layer())
            .plugin(plugin)
            .plugin(RestPlugin::default())
            .build()
            .expect("App::build");
        umbral::migrate::create_tables_for_tests()
            .await
            .expect("create the test schema");
        GuardControl::objects()
            .create(GuardControl {
                id: 0,
                label: "control-row".to_string(),
            })
            .await
            .expect("seed the control row");
        // Keep the temp directory alive for the life of the test binary.
        std::mem::forget(tmp);

        Fixture {
            router: app.into_router(),
            tables,
        }
    })
    .await
}

async fn anonymous_get(router: &axum::Router, uri: &str) -> (StatusCode, String) {
    let req = Request::builder()
        .method("GET")
        .uri(uri)
        .body(Body::empty())
        .unwrap();
    let resp = router.clone().oneshot(req).await.expect("oneshot");
    let status = resp.status();
    let bytes = to_bytes(resp.into_body(), 1 << 20).await.unwrap();
    (status, String::from_utf8_lossy(&bytes).into_owned())
}

#[tokio::test]
async fn control_rest_serves_an_ordinary_model() {
    let f = boot().await;
    let (status, body) = anonymous_get(&f.router, "/api/guard_control_admin/").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(body.contains("control-row"), "{body}");
}

#[tokio::test]
async fn every_admin_model_is_closed_to_anonymous_rest_readers_by_default() {
    let f = boot().await;
    assert!(
        !f.tables.is_empty(),
        "AdminPlugin::models() is empty, so this guard would pass vacuously"
    );
    let registered: Vec<String> = umbral::migrate::registered_models()
        .into_iter()
        .map(|m| m.table)
        .collect();
    for table in &f.tables {
        assert!(
            registered.contains(table),
            "`{table}` is reported by AdminPlugin::models() but is not in the model \
             registry of this test app, so the HTTP check below would prove nothing"
        );
        let (status, body) = anonymous_get(&f.router, &format!("/api/{table}/")).await;
        if PUBLIC_BY_DESIGN.contains(&table.as_str()) {
            assert_eq!(
                status,
                StatusCode::OK,
                "`{table}` is public by design: {body}"
            );
        } else {
            assert_eq!(
                status,
                StatusCode::NOT_FOUND,
                "framework table `{table}` is served over REST by default. Mark its model \
                 `#[umbral(internal)]`, or add it to PUBLIC_BY_DESIGN with the reason it \
                 is meant to be public: {body}"
            );
        }
    }
}

/// gaps8 #31: `admin_audit_log` was on the deleted `DEFAULT_BLOCKED_TABLES`; it is
/// closed now because its model says so. Pinned by name so dropping the marker
/// from this one model cannot pass unnoticed (the rest of the old list is pinned
/// in `umbral-permissions/tests/old_block_list_is_internal.rs`).
#[tokio::test]
async fn the_admin_audit_table_from_the_old_block_list_is_internal() {
    let f = boot().await;
    assert!(
        f.tables.iter().any(|t| t == "admin_audit_log"),
        "AdminPlugin::models() no longer registers admin_audit_log: {:?}",
        f.tables
    );
    assert!(
        umbral::migrate::table_is_internal("admin_audit_log"),
        "`admin_audit_log` was on the old REST block list and is no longer `#[umbral(internal)]`"
    );
}
