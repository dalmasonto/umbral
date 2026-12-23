//! gaps8 #31: the audit trail is closed to REST by default.
//!
//! `umbral_audit` is registered by `App::build` itself whenever a model is
//! `#[umbral(audited)]`, so no plugin owns it and no plugin's guard test covers
//! it. It stores field-level before/after values for every audited model, which
//! makes it the most sensitive table the framework creates. `audit_meta()` marks it
//! `internal`; this proves the mark holds over the real HTTP path, under an
//! `AllowAny` default permission so permissions cannot be what closes it.

#![allow(dead_code, private_interfaces)]

use axum::body::{Body, to_bytes};
use axum::http::{Request, StatusCode};
use serde::{Deserialize, Serialize};
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
use tokio::sync::OnceCell;
use tower::ServiceExt;
use umbral_rest::{AllowAny, RestPlugin};

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "audit_guard_item", audited)]
struct AuditedItem {
    id: i64,
    name: String,
}

static BOOT: OnceCell<axum::Router> = OnceCell::const_new();

async fn boot() -> &'static axum::Router {
    BOOT.get_or_init(|| async {
        let settings = umbral::Settings::from_env().expect("figment defaults");
        let tmp = tempfile::tempdir().expect("tempdir");
        let path = tmp.path().join("audit_table_internal.sqlite");
        std::mem::forget(tmp);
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

        let app = umbral::App::builder()
            .settings(settings)
            .database("default", pool)
            .model::<AuditedItem>()
            .plugin(RestPlugin::default().default_permission(AllowAny))
            .build()
            .expect("App::build");
        umbral::migrate::create_tables_for_tests()
            .await
            .expect("create the test schema");

        AuditedItem::objects()
            .create(AuditedItem {
                id: 0,
                name: "first-name".to_string(),
            })
            .await
            .expect("write an audited row");
        app.into_router()
    })
    .await
}

async fn get(router: &axum::Router, uri: &str) -> (StatusCode, String) {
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
async fn control_the_audited_model_is_served_and_the_audit_row_exists() {
    let router = boot().await;
    let (status, body) = get(router, "/api/audit_guard_item/").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(body.contains("first-name"), "{body}");

    let rows: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM umbral_audit")
        .fetch_one(&umbral::db::pool())
        .await
        .expect("count audit rows");
    assert!(
        rows >= 1,
        "the audited write should have produced an audit row, otherwise the closed-table \
         assertion below proves nothing"
    );
}

#[tokio::test]
async fn the_audit_trail_is_not_served_even_under_allow_any() {
    let router = boot().await;
    for uri in ["/api/umbral_audit/", "/api/umbral_audit/1"] {
        let (status, body) = get(router, uri).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "GET {uri}: {body}");
        assert!(
            !body.contains("\"changes\""),
            "GET {uri} returned audit data: {body}"
        );
    }
}
