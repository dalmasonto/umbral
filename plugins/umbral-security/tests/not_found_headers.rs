//! Regression test for gaps7 #157 / SEC-2: 404 fallback responses produced by
//! `App::builder()` must pass through plugin `wrap_router` layers so
//! `SecurityPlugin`'s hardening headers appear on 404 responses too.

use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use tower::ServiceExt;
use umbral::prelude::*;
use umbral_security::SecurityPlugin;

#[tokio::test]
async fn not_found_fallback_carries_security_headers() {
    let mut settings = umbral::Settings::from_env().expect("settings");
    settings.database_url = "sqlite::memory:".to_string();
    let pool = umbral::sqlx::SqlitePool::connect("sqlite::memory:")
        .await
        .unwrap();

    let app = App::builder()
        .settings(settings)
        .database("default", pool)
        .plugin(SecurityPlugin::new())
        .build()
        .expect("app builds");

    let req = Request::builder()
        .method(Method::GET)
        .uri("/definitely-does-not-exist")
        .body(Body::empty())
        .unwrap();
    let resp = app.into_router().oneshot(req).await.unwrap();

    assert_eq!(resp.status(), StatusCode::NOT_FOUND);
    assert_eq!(
        resp.headers()
            .get("x-content-type-options")
            .and_then(|v| v.to_str().ok()),
        Some("nosniff"),
        "404 fallback must carry SecurityPlugin headers (gaps7 #157)"
    );
    assert_eq!(
        resp.headers()
            .get("x-frame-options")
            .and_then(|v| v.to_str().ok()),
        Some("DENY"),
        "404 fallback must carry X-Frame-Options from SecurityPlugin"
    );
}
