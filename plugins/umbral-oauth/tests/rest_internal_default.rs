//! gaps8 #31 guard: every model the oauth plugin registers is closed to
//! anonymous REST readers by default.
//!
//! `RestPlugin::default()` serves every registered model unless the model declared
//! `#[umbral(internal)]`. A plugin owns that decision for its own tables. This
//! test walks `OAuthPlugin::models()`, so a model added to the plugin later is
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
use umbral_auth::{AuthPlugin, AuthUser};
use umbral_oauth::OAuthPlugin;
use umbral_oauth::providers::GoogleProvider;
use umbral_rest::RestPlugin;
use umbral_sessions::SessionsPlugin;

/// Tables this plugin deliberately serves over REST by default, each with the
/// reason. Empty: linked provider identities and their (encrypted) tokens are authentication state.
const PUBLIC_BY_DESIGN: &[&str] = &[];

/// An ordinary application model: proves REST is mounted and serving, so a 404
/// on a framework table means "closed", not "REST is not running".
#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "guard_control_oauth")]
struct GuardControl {
    id: i64,
    label: String,
}

struct Fixture {
    router: axum::Router,
    /// Every table `OAuthPlugin::models()` reports.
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

        let plugin = OAuthPlugin::new("https://app.example.com")
            .provider(GoogleProvider::new("client123", "secret"));
        let tables: Vec<String> = plugin.models().into_iter().map(|m| m.table).collect();

        let app = umbral::App::builder()
            .settings(settings)
            .database("default", pool)
            .model::<GuardControl>()
            .plugin(SessionsPlugin::default())
            .plugin(
                AuthPlugin::<AuthUser>::default()
                    .disable_password_validation()
                    .disable_throttle(),
            )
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
    let (status, body) = anonymous_get(&f.router, "/api/guard_control_oauth/").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(body.contains("control-row"), "{body}");
}

#[tokio::test]
async fn every_oauth_model_is_closed_to_anonymous_rest_readers_by_default() {
    let f = boot().await;
    assert!(
        !f.tables.is_empty(),
        "OAuthPlugin::models() is empty, so this guard would pass vacuously"
    );
    let registered: Vec<String> = umbral::migrate::registered_models()
        .into_iter()
        .map(|m| m.table)
        .collect();
    for table in &f.tables {
        assert!(
            registered.contains(table),
            "`{table}` is reported by OAuthPlugin::models() but is not in the model \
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
