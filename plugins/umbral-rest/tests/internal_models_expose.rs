//! gaps8 #31: `RestPlugin::expose(table)` is the explicit opt-back-in for a model
//! that declared `#[umbral(internal)]`, and `exclude` still beats it.
//!
//! Separate binary from `internal_models.rs` because the REST plugin's
//! configuration lives in a process-wide `OnceLock`.

#![allow(dead_code, private_interfaces)]

use axum::body::{Body, to_bytes};
use http::{Method, Request, StatusCode};
use serde::{Deserialize, Serialize};
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
use tokio::sync::OnceCell;
use tower::ServiceExt;
use umbral_rest::{AllowAny, RestPlugin};

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "exposed_ledger", internal)]
struct ExposedLedger {
    id: i64,
    entry: String,
}

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "excluded_ledger", internal)]
struct ExcludedLedger {
    id: i64,
    entry: String,
}

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "untouched_ledger", internal)]
struct UntouchedLedger {
    id: i64,
    entry: String,
}

static BOOT: OnceCell<axum::Router> = OnceCell::const_new();

async fn boot() -> &'static axum::Router {
    BOOT.get_or_init(|| async {
        let settings = umbral::Settings::from_env().expect("figment defaults");
        let tmp = tempfile::tempdir().expect("tempdir");
        let path = tmp.path().join("internal_models_expose.sqlite");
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
            .model::<ExposedLedger>()
            .model::<ExcludedLedger>()
            .model::<UntouchedLedger>()
            .plugin(
                RestPlugin::default()
                    .default_permission(AllowAny)
                    // Opted in explicitly, and one of them also excluded:
                    // an explicit "no" beats an explicit "yes".
                    .expose(["exposed_ledger", "excluded_ledger"])
                    .exclude(["excluded_ledger"]),
            )
            .build()
            .expect("App::build");
        umbral::migrate::create_tables_for_tests()
            .await
            .expect("create the test schema");

        ExposedLedger::objects()
            .create(ExposedLedger {
                id: 0,
                entry: "exposed-entry".to_string(),
            })
            .await
            .unwrap();
        ExcludedLedger::objects()
            .create(ExcludedLedger {
                id: 0,
                entry: "excluded-entry".to_string(),
            })
            .await
            .unwrap();
        UntouchedLedger::objects()
            .create(UntouchedLedger {
                id: 0,
                entry: "untouched-entry".to_string(),
            })
            .await
            .unwrap();
        app.into_router()
    })
    .await
}

async fn get(router: &axum::Router, uri: &str) -> (StatusCode, String) {
    let req = Request::builder()
        .method(Method::GET)
        .uri(uri)
        .body(Body::empty())
        .unwrap();
    let resp = router.clone().oneshot(req).await.expect("oneshot");
    let status = resp.status();
    let bytes = to_bytes(resp.into_body(), 1 << 20).await.unwrap();
    (status, String::from_utf8_lossy(&bytes).into_owned())
}

#[tokio::test]
async fn expose_opts_an_internal_model_back_in() {
    let router = boot().await;
    let (status, body) = get(router, "/api/exposed_ledger/").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(body.contains("exposed-entry"), "{body}");
}

#[tokio::test]
async fn expose_only_opens_the_tables_it_names() {
    let router = boot().await;
    let (status, body) = get(router, "/api/untouched_ledger/").await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    assert!(!body.contains("untouched-entry"), "{body}");
}

#[tokio::test]
async fn exclude_beats_expose() {
    let router = boot().await;
    let (status, body) = get(router, "/api/excluded_ledger/").await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    assert!(!body.contains("excluded-entry"), "{body}");
}
