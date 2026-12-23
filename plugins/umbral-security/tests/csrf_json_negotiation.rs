//! A rejected CSRF check answers in the client's own format.
//!
//! A JSON client (one that sends `Content-Type: application/json` or accepts
//! `application/json`) gets a JSON error body it can branch on:
//!
//! ```json
//! { "error": { "code": "csrf_failed", "message": "CSRF verification failed" } }
//! ```
//!
//! An HTML form post keeps today's plain-text body, unchanged. The shape
//! matches `umbral-rest` and the admin JSON API, which both report errors as
//! `{ "error": { "code", "message" } }`.

use axum::Router;
use axum::body::Body;
use axum::routing::post;
use http::header::{ACCEPT, CONTENT_TYPE, COOKIE};
use http::{Method, Request, StatusCode};
use http_body_util::BodyExt;
use tower::ServiceExt;
use umbral::prelude::Plugin;
use umbral_security::SecurityPlugin;

fn app() -> Router {
    let inner = Router::new().route("/save", post(|| async { "ok-save" }));
    SecurityPlugin::new().wrap_router(inner)
}

struct Rejected {
    status: StatusCode,
    content_type: Option<String>,
    body: String,
}

async fn send(req: Request<Body>) -> Rejected {
    let resp = app().oneshot(req).await.expect("oneshot");
    let status = resp.status();
    let content_type = resp
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);
    let bytes = resp.into_body().collect().await.expect("body").to_bytes();
    Rejected {
        status,
        content_type,
        body: String::from_utf8_lossy(&bytes).into_owned(),
    }
}

fn assert_json_envelope(r: &Rejected) {
    assert_eq!(r.status, StatusCode::FORBIDDEN, "body: {}", r.body);
    assert!(
        r.content_type
            .as_deref()
            .is_some_and(|ct| ct.starts_with("application/json")),
        "a JSON client must get a JSON content type, got {:?}",
        r.content_type
    );
    let v: serde_json::Value = serde_json::from_str(&r.body)
        .unwrap_or_else(|e| panic!("body is not JSON ({e}): {}", r.body));
    assert_eq!(
        v,
        serde_json::json!({
            "error": { "code": "csrf_failed", "message": "CSRF verification failed" }
        })
    );
}

fn assert_plain_text(r: &Rejected) {
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    assert_eq!(r.body, "CSRF verification failed", "plain text, unchanged");
    assert!(
        !r.content_type
            .as_deref()
            .is_some_and(|ct| ct.contains("json")),
        "an HTML form must not get a JSON content type, got {:?}",
        r.content_type
    );
}

#[tokio::test]
async fn a_json_content_type_gets_the_json_envelope() {
    let r = send(
        Request::builder()
            .method(Method::POST)
            .uri("/save")
            .header(CONTENT_TYPE, "application/json")
            .body(Body::from("{}"))
            .unwrap(),
    )
    .await;

    assert_json_envelope(&r);
}

#[tokio::test]
async fn an_accept_json_header_gets_the_json_envelope() {
    let r = send(
        Request::builder()
            .method(Method::POST)
            .uri("/save")
            .header(ACCEPT, "application/json, text/plain, */*")
            .body(Body::empty())
            .unwrap(),
    )
    .await;

    assert_json_envelope(&r);
}

#[tokio::test]
async fn a_vendor_json_media_type_gets_the_json_envelope() {
    let r = send(
        Request::builder()
            .method(Method::POST)
            .uri("/save")
            .header(CONTENT_TYPE, "application/vnd.api+json; charset=utf-8")
            .body(Body::from("{}"))
            .unwrap(),
    )
    .await;

    assert_json_envelope(&r);
}

#[tokio::test]
async fn a_json_request_with_a_wrong_token_header_gets_the_json_envelope() {
    let r = send(
        Request::builder()
            .method(Method::POST)
            .uri("/save")
            .header(CONTENT_TYPE, "application/json")
            .header(COOKIE, "umbral_csrf_token=abcdef")
            .header("x-csrf-token", "not-the-token")
            .body(Body::from("{}"))
            .unwrap(),
    )
    .await;

    assert_json_envelope(&r);
}

#[tokio::test]
async fn an_html_form_post_without_a_token_stays_plain_text() {
    let r = send(
        Request::builder()
            .method(Method::POST)
            .uri("/save")
            .header(CONTENT_TYPE, "application/x-www-form-urlencoded")
            .header(ACCEPT, "text/html,application/xhtml+xml,*/*;q=0.8")
            .body(Body::from("name=x"))
            .unwrap(),
    )
    .await;

    assert_plain_text(&r);
}

#[tokio::test]
async fn an_html_form_with_a_bad_token_in_the_body_stays_plain_text() {
    // This path has already consumed the request body to read the form field,
    // so it rejects from a different place than the no-token case above.
    let r = send(
        Request::builder()
            .method(Method::POST)
            .uri("/save")
            .header(CONTENT_TYPE, "application/x-www-form-urlencoded")
            .header(COOKIE, "umbral_csrf_token=abcdef")
            .body(Body::from("csrf_token=wrong&name=x"))
            .unwrap(),
    )
    .await;

    assert_plain_text(&r);
}

#[tokio::test]
async fn a_bare_request_with_no_content_negotiation_stays_plain_text() {
    // curl's default: no Content-Type, `Accept: */*`.
    let r = send(
        Request::builder()
            .method(Method::POST)
            .uri("/save")
            .header(ACCEPT, "*/*")
            .body(Body::empty())
            .unwrap(),
    )
    .await;

    assert_plain_text(&r);
}
