//! improvments #5: zero-allocation synchronous middleware fast path
//! (`Middleware::before_request_sync` / `after_response_sync`) and single-pass
//! `request_memo::cookie_value` header lookup.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use axum::Router;
use axum::body::Body;
use axum::extract::Request;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use http::{HeaderMap, StatusCode, header};
use tower::ServiceExt;
use umbral::auth::request_memo;
use umbral::middleware::{Middleware, MiddlewareStack, SyncAfter, SyncBefore};

struct SyncHeaderMiddleware {
    name: &'static str,
    header_val: &'static str,
    async_calls: Arc<AtomicUsize>,
    block_path: Option<&'static str>,
}

#[umbral::async_trait]
impl Middleware for SyncHeaderMiddleware {
    fn name(&self) -> &'static str {
        self.name
    }

    fn before_request_sync(&self, req: Request) -> SyncBefore {
        if self.block_path == Some(req.uri().path()) {
            return SyncBefore::ShortCircuit(
                (StatusCode::FORBIDDEN, "blocked-sync").into_response(),
            );
        }
        SyncBefore::Continue(req)
    }

    fn after_response_sync(&self, mut res: Response) -> SyncAfter {
        res.headers_mut()
            .append("x-mw-trace", self.header_val.parse().unwrap());
        SyncAfter::Handled(res)
    }

    async fn before_request(&self, req: Request) -> Result<Request, Response> {
        self.async_calls.fetch_add(1, Ordering::SeqCst);
        Ok(req)
    }

    async fn after_response(&self, res: Response) -> Response {
        self.async_calls.fetch_add(1, Ordering::SeqCst);
        res
    }
}

#[tokio::test]
async fn sync_middleware_fast_path_runs_onion_order_without_touching_async_hooks() {
    let async_calls = Arc::new(AtomicUsize::new(0));
    let mut stack = MiddlewareStack::new();
    stack.push(Arc::new(SyncHeaderMiddleware {
        name: "outer",
        header_val: "outer",
        async_calls: async_calls.clone(),
        block_path: None,
    }));
    stack.push(Arc::new(SyncHeaderMiddleware {
        name: "inner",
        header_val: "inner",
        async_calls: async_calls.clone(),
        block_path: Some("/blocked"),
    }));

    let router = stack.apply(
        Router::new()
            .route("/ok", get(|| async { "ok" }))
            .route("/blocked", get(|| async { "unreachable" })),
    );

    // Normal request: inner then outer on after_response, 0 async hook invocations.
    let resp = router
        .clone()
        .oneshot(Request::builder().uri("/ok").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let trace: Vec<&str> = resp
        .headers()
        .get_all("x-mw-trace")
        .iter()
        .map(|v| v.to_str().unwrap())
        .collect();
    assert_eq!(trace, vec!["inner", "outer"]);
    assert_eq!(async_calls.load(Ordering::SeqCst), 0);

    // Short-circuit in inner: outer's after_response still runs, inner's does not.
    let blocked = router
        .oneshot(
            Request::builder()
                .uri("/blocked")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(blocked.status(), StatusCode::FORBIDDEN);
    let trace2: Vec<&str> = blocked
        .headers()
        .get_all("x-mw-trace")
        .iter()
        .map(|v| v.to_str().unwrap())
        .collect();
    assert_eq!(trace2, vec!["outer"]);
    assert_eq!(async_calls.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn request_memo_cookie_value_parses_multiple_cookies_and_respects_header_changes() {
    request_memo::scope(async {
        let mut h1 = HeaderMap::new();
        h1.insert(
            header::COOKIE,
            "umbral_csrf_token=tok123; umbral_session=sess999; theme=dark"
                .parse()
                .unwrap(),
        );
        assert_eq!(
            request_memo::cookie_value(&h1, "umbral_csrf_token").as_deref(),
            Some("tok123")
        );
        assert_eq!(
            request_memo::cookie_value(&h1, "umbral_session").as_deref(),
            Some("sess999")
        );
        assert_eq!(
            request_memo::cookie_value(&h1, "theme").as_deref(),
            Some("dark")
        );
        assert!(request_memo::cookie_value(&h1, "missing").is_none());

        // Different Cookie header in same scope must re-parse and never return stale cookie.
        let mut h2 = HeaderMap::new();
        h2.insert(header::COOKIE, "umbral_session=other".parse().unwrap());
        assert_eq!(
            request_memo::cookie_value(&h2, "umbral_session").as_deref(),
            Some("other")
        );
        assert!(request_memo::cookie_value(&h2, "umbral_csrf_token").is_none());
    })
    .await;
}
