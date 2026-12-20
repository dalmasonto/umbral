//! End-to-end tests for gaps6 Batch 2 auth hardening:
//! - #25: `POST /register` validates username + email (`invalid_username` /
//!   `invalid_email` with `field`) and distinguishes `username_taken` vs
//!   `email_taken` (including case-insensitive duplicates).
//! - #26: Bearer token idle + absolute expiry + `prune_expired`, AND
//!   `POST /change-password` revokes all OTHER bearer tokens and sessions
//!   while keeping the calling credential alive.
//! - #30: `POST /change-password` enforces the shared per-user failure budget
//!   (`umbral_auth::password_attempts`, 5 failures → 6th even if right is 429;
//!   valid attempts spend nothing; other users unaffected; works for both
//!   bearer and cookie-session callers).

use std::time::Duration;

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use chrono::Utc;
use http_body_util::BodyExt;
use serde_json::Value;
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
use tokio::sync::OnceCell;
use tower::ServiceExt;
use umbral_auth::{
    AuthPlugin, AuthToken, AuthUser, create_user, password_attempts, set_token_idle_timeout,
    validate_email, validate_username,
};
use umbral_sessions::SessionsPlugin;

static BOOT: OnceCell<axum::Router> = OnceCell::const_new();

async fn boot() -> axum::Router {
    BOOT.get_or_init(|| async {
        let tmp = tempfile::tempdir().expect("tempdir");
        let path = tmp.path().join("g6_auth.sqlite");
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
            .expect("sqlite pool");

        let app = umbral::App::builder()
            .settings(umbral::Settings::from_env().expect("settings"))
            .database("default", pool)
            .plugin(SessionsPlugin::default().without_auto_layer())
            .plugin(
                AuthPlugin::<AuthUser>::default()
                    .with_default_routes()
                    .register_throttle(100, Duration::from_secs(3600))
                    .password_attempt_throttle(5, Duration::from_secs(15 * 60)),
            )
            .build()
            .expect("App::build");

        umbral::migrate::create_tables_for_tests()
            .await
            .expect("create tables");

        app.into_router()
    })
    .await
    .clone()
}

async fn post_json(
    router: &axum::Router,
    uri: &str,
    body: Value,
    bearer: Option<&str>,
    cookie: Option<&str>,
) -> (StatusCode, Value) {
    let mut b = Request::builder()
        .method("POST")
        .uri(uri)
        .header(header::CONTENT_TYPE, "application/json");
    if let Some(tok) = bearer {
        b = b.header(header::AUTHORIZATION, format!("Bearer {tok}"));
    }
    if let Some(c) = cookie {
        b = b.header(header::COOKIE, c);
    }
    let res = router
        .clone()
        .oneshot(b.body(Body::from(body.to_string())).unwrap())
        .await
        .unwrap();
    let status = res.status();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    let json = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, json)
}

// ── #25: Register validation & specific 409 codes ───────────────────────────

#[test]
fn public_username_and_email_validators_work_standalone() {
    assert!(validate_username("alice_01").is_ok());
    assert!(validate_username("bob.smith-2").is_ok());
    assert!(validate_username("v3 probe").is_err());
    assert!(validate_username("a").is_err());
    assert!(validate_username("bad/name").is_err());

    assert!(validate_email("alice@example.com").is_ok());
    assert!(validate_email("bad").is_err());
}

#[tokio::test]
async fn register_validates_username_email_and_returns_specific_409_codes() {
    let router = boot().await;

    // Spaced username -> 400 invalid_username naming `username`.
    let (s, body) = post_json(
        &router,
        "/api/auth/register",
        serde_json::json!({
            "username": "v3 probe",
            "email": "probe@example.com",
            "password": "Str0ng$Password!"
        }),
        None,
        None,
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "body={body}");
    assert_eq!(body["error"], "invalid_username");
    assert_eq!(body["field"], "username");

    // Malformed email -> 400 invalid_email naming `email`.
    let (s, body) = post_json(
        &router,
        "/api/auth/register",
        serde_json::json!({
            "username": "good_user",
            "email": "bad",
            "password": "Str0ng$Password!"
        }),
        None,
        None,
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "body={body}");
    assert_eq!(body["error"], "invalid_email");
    assert_eq!(body["field"], "email");

    // Happy path -> 201.
    let (s, _) = post_json(
        &router,
        "/api/auth/register",
        serde_json::json!({
            "username": "alice_reg",
            "email": "alice_reg@example.com",
            "password": "Str0ng$Password!"
        }),
        None,
        None,
    )
    .await;
    assert_eq!(s, StatusCode::CREATED);

    // Duplicate username (case-variant) -> 409 username_taken.
    let (s, body) = post_json(
        &router,
        "/api/auth/register",
        serde_json::json!({
            "username": "ALICE_REG",
            "email": "other@example.com",
            "password": "Str0ng$Password!"
        }),
        None,
        None,
    )
    .await;
    assert_eq!(s, StatusCode::CONFLICT, "body={body}");
    assert_eq!(body["error"], "username_taken");
    assert_eq!(body["field"], "username");

    // Duplicate email (case-variant) -> 409 email_taken.
    let (s, body) = post_json(
        &router,
        "/api/auth/register",
        serde_json::json!({
            "username": "alice_other",
            "email": "ALICE_REG@EXAMPLE.COM",
            "password": "Str0ng$Password!"
        }),
        None,
        None,
    )
    .await;
    assert_eq!(s, StatusCode::CONFLICT, "body={body}");
    assert_eq!(body["error"], "email_taken");
    assert_eq!(body["field"], "email");
}

// ── #26: Bearer token idle/max-age expiry & change-password revocation ──────

#[tokio::test]
async fn bearer_token_idle_and_absolute_expiry_and_change_password_revokes_others() {
    let router = boot().await;

    let user = create_user("tok_user", "tok_user@example.com", "Old$Passw0rd!")
        .await
        .expect("create user");

    // 1. Absolute expiry boundary: token with negative TTL fails lookup immediately.
    let (_expired_row, expired_pt) =
        AuthToken::create_for_with_ttl(&user, "expired", Some(chrono::Duration::seconds(-5)))
            .await
            .expect("mint expired");
    assert!(
        AuthToken::lookup(&expired_pt.0).await.unwrap().is_none(),
        "expired token must fail lookup"
    );

    // 2. Idle expiry boundary: token untouched past idle threshold fails lookup & gets pruned.
    let (idle_row, idle_pt) =
        AuthToken::create_for_with_ttl(&user, "idle_tok", Some(chrono::Duration::days(30)))
            .await
            .expect("mint idle");
    // Backdate created_at by 2 hours so a 1-hour idle timeout triggers.
    let mut delta = serde_json::Map::new();
    delta.insert(
        "created_at".to_string(),
        serde_json::json!(Utc::now() - chrono::Duration::hours(2)),
    );
    AuthToken::objects()
        .filter(umbral_auth::token::auth_token::ID.eq(idle_row.id))
        .update_values(delta)
        .await
        .expect("backdate created_at");

    set_token_idle_timeout(Some(chrono::Duration::hours(1)));
    assert!(
        AuthToken::lookup(&idle_pt.0).await.unwrap().is_none(),
        "idle token must be rejected at lookup time"
    );
    // Reset idle timeout for remaining tests.
    set_token_idle_timeout(None);

    // 3. change-password keeps caller's token & session alive, revokes all OTHER tokens & sessions.
    let (_t1, tok_keep) = AuthToken::create_for(&user, "keep").await.unwrap();
    let (_t2, tok_stolen) = AuthToken::create_for(&user, "stolen").await.unwrap();
    let sess_keep = umbral_sessions::create_session(Some(user.id.to_string()), None)
        .await
        .unwrap();
    let sess_stolen = umbral_sessions::create_session(Some(user.id.to_string()), None)
        .await
        .unwrap();

    let cookie_header = format!("umbral_session={sess_keep}");
    let (s, body) = post_json(
        &router,
        "/api/auth/change-password",
        serde_json::json!({
            "current_password": "Old$Passw0rd!",
            "new_password": "N3w$Passw0rd!!"
        }),
        Some(&tok_keep.0),
        Some(&cookie_header),
    )
    .await;
    assert_eq!(s, StatusCode::NO_CONTENT, "change-password failed: {body}");

    assert!(
        AuthToken::lookup(&tok_keep.0).await.unwrap().is_some(),
        "calling bearer token must stay alive"
    );
    assert!(
        AuthToken::lookup(&tok_stolen.0).await.unwrap().is_none(),
        "other bearer token must be revoked on password change"
    );
    assert!(
        umbral_sessions::read_session(&sess_keep)
            .await
            .unwrap()
            .is_some(),
        "calling session must stay alive"
    );
    assert!(
        umbral_sessions::read_session(&sess_stolen)
            .await
            .unwrap()
            .is_none(),
        "other session must be revoked on password change"
    );
}

// ── #30: change-password per-user failure throttle ──────────────────────────

#[tokio::test]
async fn change_password_throttles_after_five_failures_per_user_and_ignores_successes() {
    let router = boot().await;

    let alice = create_user("thr_alice", "thr_alice@example.com", "Alice$Pass1!")
        .await
        .expect("alice");
    let bob = create_user("thr_bob", "thr_bob@example.com", "Bob$Pass1!")
        .await
        .expect("bob");

    password_attempts::clear(&alice.id.to_string());
    password_attempts::clear(&bob.id.to_string());

    let (_, alice_tok) = AuthToken::create_for(&alice, "a").await.unwrap();
    let bob_sess = umbral_sessions::create_session(Some(bob.id.to_string()), None)
        .await
        .unwrap();
    let bob_cookie = format!("umbral_session={bob_sess}");

    // 5 wrong guesses for Alice -> 400 invalid_credentials.
    for i in 0..5 {
        let (s, body) = post_json(
            &router,
            "/api/auth/change-password",
            serde_json::json!({
                "current_password": "WRONG-password",
                "new_password": "N3w$Passw0rd!!"
            }),
            Some(&alice_tok.0),
            None,
        )
        .await;
        assert_eq!(
            s,
            StatusCode::BAD_REQUEST,
            "attempt {i} should be 400, got {s} ({body})"
        );
        assert_eq!(body["error"], "invalid_credentials");
    }

    // 6th attempt for Alice EVEN WITH THE RIGHT current_password -> 429 too_many_attempts!
    let (s, body) = post_json(
        &router,
        "/api/auth/change-password",
        serde_json::json!({
            "current_password": "Alice$Pass1!",
            "new_password": "N3w$Passw0rd!!"
        }),
        Some(&alice_tok.0),
        None,
    )
    .await;
    assert_eq!(s, StatusCode::TOO_MANY_REQUESTS, "body={body}");
    assert_eq!(body["error"], "too_many_attempts");

    // Bob (using a cookie session) is unaffected AND a right guess spends nothing.
    let (s, body) = post_json(
        &router,
        "/api/auth/change-password",
        serde_json::json!({
            "current_password": "Bob$Pass1!",
            "new_password": "Bob$Pass2!!"
        }),
        None,
        Some(&bob_cookie),
    )
    .await;
    assert_eq!(s, StatusCode::NO_CONTENT, "bob failed: {body}");
    assert!(
        password_attempts::allowed(&bob.id.to_string()),
        "successful password change must not spend failure budget"
    );

    // Cookie-session caller (Bob) is also throttled after 5 failures.
    for _ in 0..5 {
        let (s, _) = post_json(
            &router,
            "/api/auth/change-password",
            serde_json::json!({
                "current_password": "NOPE",
                "new_password": "Bob$Pass3!!"
            }),
            None,
            Some(&bob_cookie),
        )
        .await;
        assert_eq!(s, StatusCode::BAD_REQUEST);
    }
    let (s, body) = post_json(
        &router,
        "/api/auth/change-password",
        serde_json::json!({
            "current_password": "Bob$Pass2!!",
            "new_password": "Bob$Pass3!!"
        }),
        None,
        Some(&bob_cookie),
    )
    .await;
    assert_eq!(
        s,
        StatusCode::TOO_MANY_REQUESTS,
        "cookie caller must be 429: {body}"
    );
    assert_eq!(body["error"], "too_many_attempts");
}
