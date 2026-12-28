//! End-to-end tests for opt-in magic-link / passwordless login (gaps5 #14).

use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use axum::body::{Body, to_bytes};
use http::{Request, StatusCode, header};
use serde_json::{Value, json};
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
use tower::ServiceExt;
use umbral::plugin::Plugin;
use umbral_auth::{AuthMailError, AuthMailer, AuthPlugin, MailKind, OutgoingMail};
use umbral_sessions::SessionsPlugin;

#[derive(Clone, Default)]
struct CaptureMailer {
    sent: Arc<Mutex<Vec<OutgoingMail>>>,
}

impl CaptureMailer {
    fn take_last_magic_token(&self) -> Option<String> {
        let guard = self.sent.lock().unwrap();
        for mail in guard.iter().rev() {
            if let MailKind::MagicLink { login_url } = &mail.kind {
                return login_url.split("token=").nth(1).map(str::to_string);
            }
        }
        None
    }

    async fn wait_for_magic_token(&self) -> String {
        for _ in 0..50 {
            if let Some(tok) = self.take_last_magic_token() {
                return tok;
            }
            tokio::time::sleep(std::time::Duration::from_millis(2)).await;
        }
        panic!("timed out waiting for magic link email");
    }
}

#[async_trait]
impl AuthMailer for CaptureMailer {
    async fn send(&self, mail: OutgoingMail) -> Result<(), AuthMailError> {
        self.sent.lock().unwrap().push(mail);
        Ok(())
    }
}

async fn boot(mailer: CaptureMailer) -> axum::Router {
    let settings = umbral::Settings::from_env().expect("settings");
    let tmp = tempfile::tempdir().expect("tempdir");
    let path = tmp.path().join("magic_link.sqlite");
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
        .expect("sqlite pool");

    let auth = AuthPlugin::new()
        .with_default_routes_at("/api/auth")
        .with_magic_link()
        .with_totp_issuer("UmbralMagicTest")
        .disable_throttle()
        .mailer(mailer);

    let router = SessionsPlugin::default().wrap_router(auth.routes());
    let _app = umbral::App::builder()
        .settings(settings)
        .database("default", pool)
        .plugin(SessionsPlugin::default())
        .plugin(auth)
        .build()
        .expect("app build");

    umbral::migrate::create_tables_for_tests()
        .await
        .expect("schema");

    router
}

async fn post_json(router: &axum::Router, uri: &str, body: Value) -> (StatusCode, Value) {
    let req = Request::builder()
        .method("POST")
        .uri(uri)
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(body.to_string()))
        .unwrap();
    let resp = router.clone().oneshot(req).await.unwrap();
    let status = resp.status();
    let bytes = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
    let json = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, json)
}

#[tokio::test]
async fn magic_link_request_verify_replay_and_unknown_email() {
    let mailer = CaptureMailer::default();
    let router = boot(mailer.clone()).await;

    let (status, _) = post_json(
        &router,
        "/api/auth/register",
        json!({
            "username": "alice",
            "email": "alice@example.com",
            "password": "CorrectHorse!Battery99"
        }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);

    // Unknown email still returns 202 (no account-existence oracle)
    let (status, _) = post_json(
        &router,
        "/api/auth/magic-link/request",
        json!({ "email": "nobody@example.com" }),
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED);

    // Known email returns 202 and dispatches magic link email
    let (status, _) = post_json(
        &router,
        "/api/auth/magic-link/request",
        json!({ "email": "Alice@Example.com" }),
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED);
    let token = mailer.wait_for_magic_token().await;

    // Invalid token rejected
    let (status, _) = post_json(
        &router,
        "/api/auth/magic-link/verify",
        json!({ "token": "not-a-valid-token" }),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // Valid token logs in and returns bearer token
    let (status, body) = post_json(
        &router,
        "/api/auth/magic-link/verify",
        json!({ "token": token }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "verify body: {body}");
    assert!(body["token"].as_str().is_some());

    // Replay rejected (single-use)
    let (status, _) = post_json(
        &router,
        "/api/auth/magic-link/verify",
        json!({ "token": token }),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}
