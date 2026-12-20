//! Per-route request timeout override (gaps6 #24).
//!
//! `AppBuilder::request_timeout(Some(d))` enforces a global per-request timeout
//! (default 30s) returning `408 Request Timeout`. Individual slow routes or
//! sub-routers can declare their own timeout — longer, shorter, or `None`
//! (unlimited, e.g. for SSE/streaming) — without weakening the global slowloris
//! guard on every other route:
//!
//! ```ignore
//! use std::time::Duration;
//! use umbral::web::{Router, get, MethodRouterTimeoutExt, RouterTimeoutExt, route_timeout};
//!
//! // Per-method-router override:
//! let r = Router::new()
//!     .route("/render", get(slow_render).with_timeout(Some(Duration::from_secs(150))))
//!     .route("/stream", get(sse_handler).with_timeout(None));
//!
//! // Or on a whole sub-router:
//! let slow_group = Router::new()
//!     .route("/export", get(export))
//!     .with_timeout(Some(Duration::from_secs(120)));
//! ```

use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll};
use std::time::Duration;

use axum::extract::Request;
use axum::http::StatusCode;
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use tokio::sync::watch;
use tokio::time::Instant;
use tower::{Layer, Service};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TimeoutDirective {
    Default,
    Override(Option<Duration>),
}

/// Request extension inserted by the outer global timeout middleware so an
/// inner [`RouteTimeoutLayer`] can extend, shorten, or disable the active
/// deadline for the matched route before the handler awaits.
#[derive(Clone)]
struct RouteTimeoutSlot(watch::Sender<TimeoutDirective>);

/// Outer global timeout middleware installed by `App::build()` when
/// `AppBuilder::request_timeout` is `Some(default_timeout)`.
pub(crate) async fn global_timeout_middleware(
    axum::extract::State(default_timeout): axum::extract::State<Duration>,
    mut req: Request,
    next: Next,
) -> Response {
    let start = Instant::now();
    let (tx, mut rx) = watch::channel(TimeoutDirective::Default);
    req.extensions_mut().insert(RouteTimeoutSlot(tx));

    let fut = next.run(req);
    tokio::pin!(fut);

    let mut active_timeout: Option<Duration> = Some(default_timeout);

    loop {
        match active_timeout {
            Some(dur) => {
                let deadline = start + dur;
                let sleep = tokio::time::sleep_until(deadline);
                tokio::pin!(sleep);
                tokio::select! {
                    biased;
                    resp = &mut fut => return resp,
                    changed = rx.changed() => {
                        if changed.is_ok() {
                            if let TimeoutDirective::Override(new_timeout) = *rx.borrow_and_update() {
                                active_timeout = new_timeout;
                            }
                        } else {
                            // Sender dropped (no route override registered); keep waiting on current deadline.
                            tokio::select! {
                                biased;
                                resp = &mut fut => return resp,
                                () = &mut sleep => return StatusCode::REQUEST_TIMEOUT.into_response(),
                            }
                        }
                    }
                    () = &mut sleep => return StatusCode::REQUEST_TIMEOUT.into_response(),
                }
            }
            None => {
                // Route explicitly disabled the timeout (`None`). Still watch in
                // case a deeper layer re-enables a finite timeout.
                tokio::select! {
                    biased;
                    resp = &mut fut => return resp,
                    changed = rx.changed() => {
                        if changed.is_ok() {
                            if let TimeoutDirective::Override(new_timeout) = *rx.borrow_and_update() {
                                active_timeout = new_timeout;
                            }
                        } else {
                            return fut.await;
                        }
                    }
                }
            }
        }
    }
}

/// Tower layer overriding the request timeout for the wrapped route or
/// sub-router (gaps6 #24). Construct with [`route_timeout`] or via
/// [`RouterTimeoutExt::with_timeout`] / [`MethodRouterTimeoutExt::with_timeout`].
#[derive(Debug, Clone, Copy)]
pub struct RouteTimeoutLayer {
    timeout: Option<Duration>,
}

/// Create a [`RouteTimeoutLayer`] that sets (or disables, with `None`) the
/// request timeout for a route or sub-router.
pub fn route_timeout(timeout: Option<Duration>) -> RouteTimeoutLayer {
    RouteTimeoutLayer { timeout }
}

impl<S> Layer<S> for RouteTimeoutLayer {
    type Service = RouteTimeoutService<S>;

    fn layer(&self, inner: S) -> Self::Service {
        RouteTimeoutService {
            inner,
            timeout: self.timeout,
        }
    }
}

/// Tower service produced by [`RouteTimeoutLayer`].
#[derive(Debug, Clone)]
pub struct RouteTimeoutService<S> {
    inner: S,
    timeout: Option<Duration>,
}

impl<S> Service<Request> for RouteTimeoutService<S>
where
    S: Service<Request, Response = Response> + Send + 'static,
    S::Future: Send + 'static,
    S::Error: Send + 'static,
{
    type Response = Response;
    type Error = S::Error;
    type Future = Pin<Box<dyn Future<Output = Result<Self::Response, Self::Error>> + Send>>;

    fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        self.inner.poll_ready(cx)
    }

    fn call(&mut self, req: Request) -> Self::Future {
        if let Some(slot) = req.extensions().get::<RouteTimeoutSlot>() {
            slot.0
                .send_replace(TimeoutDirective::Override(self.timeout));
            let fut = self.inner.call(req);
            Box::pin(fut)
        } else if let Some(dur) = self.timeout {
            // Global timeout was disabled (`request_timeout(None)`), so enforce
            // this route's explicit timeout locally.
            let fut = self.inner.call(req);
            Box::pin(async move {
                match tokio::time::timeout(dur, fut).await {
                    Ok(res) => res,
                    Err(_) => Ok(StatusCode::REQUEST_TIMEOUT.into_response()),
                }
            })
        } else {
            let fut = self.inner.call(req);
            Box::pin(fut)
        }
    }
}

/// Extension adding `.with_timeout(...)` directly onto an `axum::Router`
/// (gaps6 #24).
pub trait RouterTimeoutExt {
    fn with_timeout(self, timeout: Option<Duration>) -> Self;
}

impl<S> RouterTimeoutExt for axum::Router<S>
where
    S: Clone + Send + Sync + 'static,
{
    fn with_timeout(self, timeout: Option<Duration>) -> Self {
        self.layer(route_timeout(timeout))
    }
}

/// Extension adding `.with_timeout(...)` directly onto an
/// `axum::routing::MethodRouter` (e.g. `get(handler).with_timeout(...)`,
/// gaps6 #24).
pub trait MethodRouterTimeoutExt {
    fn with_timeout(self, timeout: Option<Duration>) -> Self;
}

impl<S> MethodRouterTimeoutExt for axum::routing::MethodRouter<S>
where
    S: Clone + Send + Sync + 'static,
{
    fn with_timeout(self, timeout: Option<Duration>) -> Self {
        self.layer(route_timeout(timeout))
    }
}
