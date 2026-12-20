//! gaps7 #107: drive `SlashRedirect::Append` through `App::builder()` with a
//! counting `Middleware` to verify the full router assembly + snapshot probe
//! never recurses and emits the expected 308 redirect.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use async_trait::async_trait;
use axum::body::Body;
use axum::extract::Request;
use axum::http::{StatusCode, header};
use axum::response::Response;
use axum::routing::get;
use tower::ServiceExt;

use umbral_core::app::App;
use umbral_core::middleware::Middleware;
use umbral_core::settings::Settings;
use umbral_core::slash::SlashRedirect;

struct CountingMiddleware(Arc<AtomicUsize>);

#[async_trait]
impl Middleware for CountingMiddleware {
    async fn before_request(&self, req: Request) -> Result<Request, Response> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Ok(req)
    }
}

#[tokio::test]
async fn slash_redirect_through_app_builder_redirects_without_recursing() {
    let settings = Settings::from_env().expect("figment defaults");
    let pool = umbral_core::db::connect_sqlite("sqlite::memory:")
        .await
        .expect("sqlite pool");

    let hits = Arc::new(AtomicUsize::new(0));
    let app = App::builder()
        .settings(settings)
        .database("default", pool)
        .middleware(CountingMiddleware(hits.clone()))
        .slash_redirect(SlashRedirect::Append)
        .routes(umbral_core::routes::Routes::new().route(
            &["GET"],
            "/items/",
            get(|| async { "items-list" }),
        ))
        .build()
        .expect("App::build");

    let router = app.router();

    // Missing trailing slash -> 308 permanent redirect to `/items/` without
    // recursing through the slash layer.
    let resp = router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/items")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::PERMANENT_REDIRECT);
    assert_eq!(
        resp.headers()
            .get(header::LOCATION)
            .and_then(|v| v.to_str().ok()),
        Some("/items/")
    );
    // The initial miss + one alternate-form probe through the snapshot middleware
    // = 2 hits (strictly bounded; never recursive).
    assert!(
        hits.load(Ordering::SeqCst) <= 2,
        "slash redirect probe must not recurse; hits={}",
        hits.load(Ordering::SeqCst)
    );

    // Direct match on `/items/` returns 200.
    let ok_resp = router
        .oneshot(
            Request::builder()
                .uri("/items/")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(ok_resp.status(), StatusCode::OK);
}
