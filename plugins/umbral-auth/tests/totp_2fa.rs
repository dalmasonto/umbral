//! End-to-end behavioral tests for opt-in TOTP 2FA (gaps8 #136).
//!
//! Exercises the real HTTP surface built by `AuthPlugin::new().with_default_routes().with_totp_issuer(...)`:
//!   - signup + skip
//!   - signup + enroll + confirm (returns otpauth:// URI, Base32 secret, and recovery codes once)
//!   - login challenge (returns challenge_token instead of session/bearer token)
//!   - invalid TOTP rejection
//!   - replay rejection (same time step cannot be accepted twice)
//!   - valid TOTP login (issues bearer token + Set-Cookie)
//!   - single-use recovery code login (and reuse rejection)
//!   - regenerate recovery codes (invalidates old codes, returns new ones)
//!   - disable 2FA (requires password or valid code)
//!   - forgot / recovery reset (email token disables 2FA and revokes existing tokens/sessions)

use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use axum::body::{Body, to_bytes};
use http::{Request, StatusCode, header};
use serde_json::{Value, json};
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
use tower::ServiceExt;
use umbral::plugin::Plugin;
use umbral_auth::totp::{TOTP_PERIOD_SECS, base32_decode, totp_code};
use umbral_auth::{AuthMailError, AuthMailer, AuthPlugin, MailKind, OutgoingMail};
use umbral_sessions::SessionsPlugin;

#[derive(Clone, Default)]
struct CaptureMailer {
    sent: Arc<Mutex<Vec<OutgoingMail>>>,
}

impl CaptureMailer {
    fn take_last_reset_token(&self) -> Option<String> {
        let guard = self.sent.lock().unwrap();
        for mail in guard.iter().rev() {
            if let MailKind::TotpReset { reset_url } = &mail.kind {
                return reset_url.split("token=").nth(1).map(str::to_string);
            }
        }
        None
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
    let path = tmp.path().join("totp_2fa.sqlite");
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
        .with_totp_issuer("UmbralTest")
        .disable_throttle()
        .mailer(mailer);

    let router = SessionsPlugin::default().wrap_router(auth.routes());
    let app = umbral::App::builder()
        .settings(settings)
        .database("default", pool)
        .plugin(SessionsPlugin::default())
        .plugin(auth)
        .build()
        .expect("app build");
    let _ = app;

    umbral::migrate::create_tables_for_tests()
        .await
        .expect("schema");

    router
}

async fn post_json(
    router: &axum::Router,
    uri: &str,
    bearer: Option<&str>,
    body: Value,
) -> (StatusCode, http::HeaderMap, Value) {
    let mut builder = Request::builder()
        .method("POST")
        .uri(uri)
        .header(header::CONTENT_TYPE, "application/json");
    if let Some(tok) = bearer {
        builder = builder.header(header::AUTHORIZATION, format!("Bearer {tok}"));
    }
    let resp = router
        .clone()
        .oneshot(builder.body(Body::from(body.to_string())).unwrap())
        .await
        .expect("oneshot");
    let status = resp.status();
    let headers = resp.headers().clone();
    let bytes = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
    let json = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap_or(Value::Null)
    };
    (status, headers, json)
}

async fn get_json(router: &axum::Router, uri: &str, bearer: Option<&str>) -> (StatusCode, Value) {
    let mut builder = Request::builder().method("GET").uri(uri);
    if let Some(tok) = bearer {
        builder = builder.header(header::AUTHORIZATION, format!("Bearer {tok}"));
    }
    let resp = router
        .clone()
        .oneshot(builder.body(Body::empty()).unwrap())
        .await
        .expect("oneshot");
    let status = resp.status();
    let bytes = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
    let json = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap_or(Value::Null)
    };
    (status, json)
}

fn current_step() -> u64 {
    chrono::Utc::now().timestamp().max(0) as u64 / TOTP_PERIOD_SECS
}

#[tokio::test]
async fn full_totp_2fa_lifecycle() {
    let mailer = CaptureMailer::default();
    let router = boot(mailer.clone()).await;

    // 1. Signup + skip choice.
    let (status, _, _) = post_json(
        &router,
        "/api/auth/register",
        None,
        json!({
            "username": "skipper",
            "email": "skipper@example.com",
            "password": "CorrectHorse!Battery99"
        }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);

    let (status, _, login_body) = post_json(
        &router,
        "/api/auth/login",
        None,
        json!({
            "username": "skipper",
            "password": "CorrectHorse!Battery99"
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let skip_token = login_body["token"].as_str().unwrap().to_string();

    let (status, _, _) =
        post_json(&router, "/api/auth/2fa/skip", Some(&skip_token), json!({})).await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    let (status, st) = get_json(&router, "/api/auth/2fa/status", Some(&skip_token)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(st["enabled"], false);
    assert_eq!(st["skipped"], true);
    assert_eq!(st["recovery_codes_remaining"], 0);

    // 2. Signup + enroll + confirm.
    let (status, _, _) = post_json(
        &router,
        "/api/auth/register",
        None,
        json!({
            "username": "alice",
            "email": "alice@example.com",
            "password": "CorrectHorse!Battery99"
        }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);

    let (status, _, login_body) = post_json(
        &router,
        "/api/auth/login",
        None,
        json!({
            "username": "alice",
            "password": "CorrectHorse!Battery99"
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let token1 = login_body["token"].as_str().unwrap().to_string();

    let (status, _, setup) =
        post_json(&router, "/api/auth/2fa/setup", Some(&token1), json!({})).await;
    assert_eq!(status, StatusCode::OK);
    let secret_b32 = setup["secret_base32"].as_str().unwrap().to_string();
    let otpauth_uri = setup["otpauth_uri"].as_str().unwrap().to_string();
    assert!(otpauth_uri.starts_with("otpauth://totp/UmbralTest%3Aalice%40example.com?"));
    let secret_bytes = base32_decode(&secret_b32).unwrap();

    // Confirm with current-step TOTP code.
    let step_confirm = current_step();
    let confirm_code = totp_code(&secret_bytes, step_confirm);
    let (status, _, confirm_body) = post_json(
        &router,
        "/api/auth/2fa/confirm",
        Some(&token1),
        json!({ "code": confirm_code }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(confirm_body["enabled"], true);
    let recovery_codes: Vec<String> = confirm_body["recovery_codes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().to_string())
        .collect();
    assert_eq!(recovery_codes.len(), 8);

    // 3. Login challenge: password succeeds, but NO session/bearer token is issued.
    let (status, headers, challenge_body) = post_json(
        &router,
        "/api/auth/login",
        None,
        json!({
            "username": "alice",
            "password": "CorrectHorse!Battery99"
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(challenge_body["two_factor_required"], true);
    assert!(challenge_body.get("token").is_none());
    assert!(headers.get(header::SET_COOKIE).is_none());
    let challenge_token = challenge_body["challenge_token"]
        .as_str()
        .unwrap()
        .to_string();

    // 4. Invalid TOTP rejected.
    let (status, _, _) = post_json(
        &router,
        "/api/auth/2fa/verify",
        None,
        json!({ "challenge_token": challenge_token, "code": "000000" }),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // 5. Replay rejected: same step code used during confirm must fail!
    let (status, _, _) = post_json(
        &router,
        "/api/auth/2fa/verify",
        None,
        json!({ "challenge_token": challenge_token, "code": confirm_code }),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // 6. Valid TOTP at next step (+1 is inside ±1 window and > last_used_step).
    let next_code = totp_code(&secret_bytes, step_confirm + 1);
    let (status, verify_headers, verify_body) = post_json(
        &router,
        "/api/auth/2fa/verify",
        None,
        json!({ "challenge_token": challenge_token, "code": next_code }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(verify_body["used_recovery_code"], false);
    assert!(verify_body["token"].as_str().is_some());
    assert!(verify_headers.get(header::SET_COOKIE).is_some());

    // 7. Single-use recovery code login + reuse rejection.
    let (_, _, c2) = post_json(
        &router,
        "/api/auth/login",
        None,
        json!({ "username": "alice", "password": "CorrectHorse!Battery99" }),
    )
    .await;
    let challenge2 = c2["challenge_token"].as_str().unwrap().to_string();
    let (status, _, rc_body) = post_json(
        &router,
        "/api/auth/2fa/verify",
        None,
        json!({ "challenge_token": challenge2, "code": recovery_codes[0] }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(rc_body["used_recovery_code"], true);

    let (_, _, c3) = post_json(
        &router,
        "/api/auth/login",
        None,
        json!({ "username": "alice", "password": "CorrectHorse!Battery99" }),
    )
    .await;
    let challenge3 = c3["challenge_token"].as_str().unwrap().to_string();
    let (status, _, _) = post_json(
        &router,
        "/api/auth/2fa/verify",
        None,
        json!({ "challenge_token": challenge3, "code": recovery_codes[0] }),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // 8. Regenerate recovery codes (invalidates old codes).
    let (status, _, regen) = post_json(
        &router,
        "/api/auth/2fa/recovery-codes/regenerate",
        Some(&token1),
        json!({ "password": "CorrectHorse!Battery99" }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let new_codes: Vec<String> = regen["recovery_codes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().to_string())
        .collect();
    assert_eq!(new_codes.len(), 8);
    assert_ne!(new_codes[1], recovery_codes[1]);

    // Old unused code must no longer work.
    let (status, _, _) = post_json(
        &router,
        "/api/auth/2fa/verify",
        None,
        json!({ "challenge_token": challenge3, "code": recovery_codes[1] }),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // 9. Forgot / recovery reset disables 2FA and revokes existing bearer token.
    let (status, _, _) = post_json(
        &router,
        "/api/auth/2fa/forgot",
        None,
        json!({ "email": "alice@example.com" }),
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED);
    // Mail dispatch is offloaded via `tokio::spawn` to avoid a timing oracle;
    // yield/poll briefly for the background task to deliver to the recorder.
    let reset_token = {
        let mut found = None;
        for _ in 0..50 {
            if let Some(tok) = mailer.take_last_reset_token() {
                found = Some(tok);
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(2)).await;
        }
        found.expect("reset email sent")
    };

    let (status, _, _) = post_json(
        &router,
        "/api/auth/2fa/reset",
        None,
        json!({ "token": reset_token }),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    // Existing bearer token was revoked on 2FA reset.
    let (me_status, _) = get_json(&router, "/api/auth/me", Some(&token1)).await;
    assert_eq!(me_status, StatusCode::UNAUTHORIZED);

    // Password login now succeeds directly without 2FA challenge.
    let (status, _, direct_login) = post_json(
        &router,
        "/api/auth/login",
        None,
        json!({ "username": "alice", "password": "CorrectHorse!Battery99" }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let token2 = direct_login["token"].as_str().unwrap().to_string();

    // Re-enroll and test explicit disable.
    let (_, _, setup2) = post_json(&router, "/api/auth/2fa/setup", Some(&token2), json!({})).await;
    let secret2 = base32_decode(setup2["secret_base32"].as_str().unwrap()).unwrap();
    let code2 = totp_code(&secret2, current_step());
    let (status, _, _) = post_json(
        &router,
        "/api/auth/2fa/confirm",
        Some(&token2),
        json!({ "code": code2 }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let (status, _, _) = post_json(
        &router,
        "/api/auth/2fa/disable",
        Some(&token2),
        json!({ "password": "CorrectHorse!Battery99" }),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    let (status, st) = get_json(&router, "/api/auth/2fa/status", Some(&token2)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(st["enabled"], false);
    assert_eq!(st["recovery_codes_remaining"], 0);
}
