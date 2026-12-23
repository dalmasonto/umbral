//! gaps8 #31(a): `AuthChallenge.secret_hash` and `AuthToken.key_hash` are secret
//! at the source, so they never reach a client even when a developer explicitly
//! opts the table in.
//!
//! `rest_default_exposure.rs` proves the tables are closed by default. This file
//! is the second line of defence: someone calls `.expose(["auth_challenge",
//! "auth_token"])` (to build an admin-style token manager, say) and forgets to
//! `.hide(...)` the digest columns. Without `#[umbral(secret)]` on them the
//! response carries the SHA-256 of a 6-digit email-verification code, which is a
//! space of one million values and falls to an offline attack. With it, the
//! column is stripped from every response and cannot be filtered or ordered on
//! either, which would otherwise leak it a prefix at a time.
//!
//! A separate test binary from `rest_default_exposure.rs` because the REST
//! plugin's configuration lives in a process-wide `OnceLock`.

#![allow(dead_code, private_interfaces)]

use std::time::Duration;

use axum::body::Body;
use http::{Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::Value;
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
use tokio::sync::OnceCell;
use tower::ServiceExt;
use umbral_auth::challenge::PURPOSE_EMAIL_VERIFY;
use umbral_auth::{AuthChallenge, AuthPlugin, AuthToken, AuthUser, create_user, digest_token};
use umbral_rest::{AllowAny, RestPlugin};
use umbral_sessions::SessionsPlugin;

struct Fixture {
    router: axum::Router,
    challenge_id: i64,
    challenge_secret_hash: String,
    token_id: i64,
    token_key_hash: String,
}

static BOOT: OnceCell<Fixture> = OnceCell::const_new();

async fn boot() -> &'static Fixture {
    BOOT.get_or_init(|| async {
        let settings = umbral::Settings::from_env().expect("figment defaults");
        let tmp = tempfile::tempdir().expect("tempdir");
        let path = tmp.path().join("rest_secret_columns.sqlite");
        std::mem::forget(tmp);
        let pool = SqlitePoolOptions::new()
            .max_connections(5)
            .connect_with(
                SqliteConnectOptions::new()
                    .busy_timeout(Duration::from_secs(5))
                    .filename(&path)
                    .create_if_missing(true),
            )
            .await
            .expect("pool");

        // THE BUG SCENARIO: the developer opts both tables in and calls no
        // `.hide(...)`. `AllowAny` so the request needs no credentials: this test
        // is about which COLUMNS leave the server, not about who may ask.
        let rest = RestPlugin::default()
            .default_permission(AllowAny)
            .expose(["auth_challenge", "auth_token"]);

        let app = umbral::App::builder()
            .settings(settings)
            .database("default", pool)
            .plugin(SessionsPlugin::default())
            .plugin(
                AuthPlugin::<AuthUser>::default()
                    .disable_password_validation()
                    .disable_throttle(),
            )
            .plugin(rest)
            .build()
            .expect("App::build");

        umbral::migrate::create_tables_for_tests()
            .await
            .expect("create the test schema");

        let alice = create_user("alice", "alice@example.com", "secret123")
            .await
            .expect("create alice");
        let (token_row, _plaintext) = AuthToken::create_for(&alice, "ci-runner")
            .await
            .expect("mint a bearer token");
        let challenge = AuthChallenge::issue(
            alice.id,
            PURPOSE_EMAIL_VERIFY,
            "048392",
            Duration::from_secs(900),
        )
        .await
        .expect("issue an email-verification challenge");

        Fixture {
            router: app.into_router(),
            challenge_id: challenge.id,
            challenge_secret_hash: digest_token("048392"),
            token_id: token_row.id,
            token_key_hash: token_row.key_hash.clone(),
        }
    })
    .await
}

async fn get(router: &axum::Router, uri: &str) -> (StatusCode, String, Value) {
    let req = Request::builder()
        .method("GET")
        .uri(uri)
        .body(Body::empty())
        .unwrap();
    let resp = router.clone().oneshot(req).await.expect("oneshot");
    let status = resp.status();
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    let text = String::from_utf8_lossy(&bytes).into_owned();
    let json = serde_json::from_str(&text).unwrap_or(Value::Null);
    (status, text, json)
}

#[tokio::test]
async fn exposed_auth_challenge_never_returns_secret_hash() {
    let f = boot().await;
    for uri in [
        "/api/auth_challenge/".to_string(),
        format!("/api/auth_challenge/{}", f.challenge_id),
    ] {
        let (status, text, _) = get(&f.router, &uri).await;
        assert_eq!(status, StatusCode::OK, "GET {uri} must be served: {text}");
        // Non-vacuous: the row IS served, so its other columns are present.
        assert!(
            text.contains(PURPOSE_EMAIL_VERIFY),
            "GET {uri} should still serve the row's non-secret columns: {text}"
        );
        assert!(
            !text.contains(&f.challenge_secret_hash) && !text.contains("secret_hash"),
            "GET {uri} leaked auth_challenge.secret_hash, the SHA-256 of a 6-digit code: {text}"
        );
    }
}

#[tokio::test]
async fn exposed_auth_token_never_returns_key_hash() {
    let f = boot().await;
    for uri in [
        "/api/auth_token/".to_string(),
        format!("/api/auth_token/{}", f.token_id),
    ] {
        let (status, text, _) = get(&f.router, &uri).await;
        assert_eq!(status, StatusCode::OK, "GET {uri} must be served: {text}");
        assert!(
            text.contains("ci-runner"),
            "GET {uri} should still serve the row's non-secret columns: {text}"
        );
        assert!(
            !text.contains(&f.token_key_hash) && !text.contains("key_hash"),
            "GET {uri} leaked auth_token.key_hash: {text}"
        );
    }
}

/// A column that is never returned must not be filterable either: a client
/// could otherwise recover `secret_hash` one prefix at a time by counting rows
/// under `?secret_hash__startswith=...`.
#[tokio::test]
async fn secret_hash_cannot_be_used_as_a_filter_oracle() {
    let f = boot().await;
    let prefix: String = f.challenge_secret_hash.chars().take(3).collect();
    let (status, text, _) = get(
        &f.router,
        &format!("/api/auth_challenge/?secret_hash__startswith={prefix}"),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::BAD_REQUEST,
        "filtering on a secret column must be rejected, not silently applied: {text}"
    );
    assert!(
        text.contains("unknown field"),
        "a secret column must read as an unknown field: {text}"
    );
}
