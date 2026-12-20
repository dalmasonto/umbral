//! End-to-end tests for per-route `request_timeout` overrides (gaps6 #24).

use std::time::Duration;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use tower::ServiceExt;
use umbral::web::{MethodRouterTimeoutExt, Router, RouterTimeoutExt, get};

async fn sleep_ms(ms: u64) -> &'static str {
    tokio::time::sleep(Duration::from_millis(ms)).await;
    "ok"
}

#[tokio::test]
async fn per_route_and_subrouter_timeouts_override_global_request_timeout() {
    let slow_sub = Router::new()
        .route("/sub-slow", get(|| sleep_ms(220)))
        .with_timeout(Some(Duration::from_millis(800)));

    let user_router = Router::new()
        .route("/default-slow", get(|| sleep_ms(220)))
        .route(
            "/override-longer",
            get(|| sleep_ms(220)).with_timeout(Some(Duration::from_millis(800))),
        )
        .route(
            "/override-unlimited",
            get(|| sleep_ms(220)).with_timeout(None),
        )
        .route(
            "/override-shorter",
            get(|| sleep_ms(90)).with_timeout(Some(Duration::from_millis(25))),
        )
        .merge(slow_sub);

    let pool = sqlx::sqlite::SqlitePoolOptions::new()
        .connect("sqlite::memory:")
        .await
        .expect("memory sqlite");

    let app = umbral::App::builder()
        .settings(umbral::Settings::from_env().expect("settings"))
        .database("default", pool)
        .request_timeout(Some(Duration::from_millis(100)))
        .routes(umbral::routes::Routes::new().with_router(user_router))
        .build()
        .expect("App::build");

    let router = app.into_router();

    let hit = |uri: &'static str| {
        let r = router.clone();
        async move {
            r.oneshot(
                Request::builder()
                    .method("GET")
                    .uri(uri)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap()
            .status()
        }
    };

    // Route without override times out at global 100ms -> 408.
    assert_eq!(hit("/default-slow").await, StatusCode::REQUEST_TIMEOUT);

    // Route with longer override (800ms) survives global 100ms -> 200.
    assert_eq!(hit("/override-longer").await, StatusCode::OK);

    // Route with `None` (unlimited) survives global 100ms -> 200.
    assert_eq!(hit("/override-unlimited").await, StatusCode::OK);

    // Route with shorter override (25ms) times out before global 100ms -> 408.
    assert_eq!(hit("/override-shorter").await, StatusCode::REQUEST_TIMEOUT);

    // Sub-router `.with_timeout(...)` also overrides global timeout -> 200.
    assert_eq!(hit("/sub-slow").await, StatusCode::OK);
}
