//! gaps8 #31: a model that declares `#[umbral(internal)]` is closed to REST by
//! default, whatever the permission class says.
//!
//! This is the mechanism test. It uses no framework plugin: `Ledger` stands in
//! for any plugin-owned table (a token table, a job queue, a request log). The
//! framework tables that carry the marker are proved closed, over the same HTTP
//! path, by each plugin's own `rest_internal_default` test.
//!
//! The default permission is `AllowAny` on purpose. If the table were closed only
//! because anonymous callers lack permission, an `AllowAny` app would serve it.
//! `internal` is a statement about WHICH TABLES a generic data API offers, not
//! about who may call it, so it must hold even then.

#![allow(dead_code, private_interfaces)]

use axum::body::{Body, to_bytes};
use http::{Method, Request, StatusCode};
use serde::{Deserialize, Serialize};
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
use tokio::sync::OnceCell;
use tower::ServiceExt;
use umbral_rest::{AllowAny, RestPlugin};

/// A plugin-owned table that declared itself internal.
#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "internal_ledger", internal)]
struct Ledger {
    id: i64,
    entry: String,
}

/// An ordinary application table: the control.
#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "public_note")]
struct PublicNote {
    id: i64,
    title: String,
}

struct Fixture {
    router: axum::Router,
    ledger_id: i64,
}

static BOOT: OnceCell<Fixture> = OnceCell::const_new();

async fn boot() -> &'static Fixture {
    BOOT.get_or_init(|| async {
        let settings = umbral::Settings::from_env().expect("figment defaults");
        let tmp = tempfile::tempdir().expect("tempdir");
        let path = tmp.path().join("internal_models.sqlite");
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
            .model::<Ledger>()
            .model::<PublicNote>()
            .plugin(RestPlugin::default().default_permission(AllowAny))
            .build()
            .expect("App::build");
        umbral::migrate::create_tables_for_tests()
            .await
            .expect("create the test schema");

        let ledger = Ledger::objects()
            .create(Ledger {
                id: 0,
                entry: "ledger-secret-entry".to_string(),
            })
            .await
            .expect("seed the internal row");
        PublicNote::objects()
            .create(PublicNote {
                id: 0,
                title: "visible-note".to_string(),
            })
            .await
            .expect("seed the control row");

        Fixture {
            router: app.into_router(),
            ledger_id: ledger.id,
        }
    })
    .await
}

async fn call(
    router: &axum::Router,
    method: Method,
    uri: &str,
    body: &str,
) -> (StatusCode, String) {
    let req = Request::builder()
        .method(method)
        .uri(uri)
        .header("content-type", "application/json")
        .body(Body::from(body.to_string()))
        .unwrap();
    let resp = router.clone().oneshot(req).await.expect("oneshot");
    let status = resp.status();
    let bytes = to_bytes(resp.into_body(), 1 << 20).await.unwrap();
    (status, String::from_utf8_lossy(&bytes).into_owned())
}

#[tokio::test]
async fn control_an_ordinary_model_is_served() {
    let f = boot().await;
    let (status, body) = call(&f.router, Method::GET, "/api/public_note/", "").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(body.contains("visible-note"), "{body}");
}

#[tokio::test]
async fn an_internal_model_is_not_readable_even_under_allow_any() {
    let f = boot().await;
    for uri in [
        "/api/internal_ledger/".to_string(),
        format!("/api/internal_ledger/{}", f.ledger_id),
    ] {
        let (status, body) = call(&f.router, Method::GET, &uri, "").await;
        assert!(
            !body.contains("ledger-secret-entry"),
            "GET {uri} served an internal model's row: {body}"
        );
        assert_eq!(status, StatusCode::NOT_FOUND, "GET {uri}: {body}");
    }
}

#[tokio::test]
async fn an_internal_model_is_not_writable_even_under_allow_any() {
    let f = boot().await;
    let (status, body) = call(
        &f.router,
        Method::POST,
        "/api/internal_ledger/",
        r#"{"entry":"written-by-a-stranger"}"#,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    let (status, body) = call(
        &f.router,
        Method::DELETE,
        &format!("/api/internal_ledger/{}", f.ledger_id),
        "",
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    assert_eq!(
        Ledger::objects().count().await.unwrap(),
        1,
        "the internal table was written through the REST API"
    );
}

#[tokio::test]
async fn the_api_root_does_not_advertise_an_internal_model() {
    let f = boot().await;
    let (status, body) = call(&f.router, Method::GET, "/api/", "").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(
        body.contains("/api/public_note/"),
        "the root should list the ordinary model: {body}"
    );
    assert!(
        !body.contains("internal_ledger"),
        "the root advertised an internal model: {body}"
    );
}
