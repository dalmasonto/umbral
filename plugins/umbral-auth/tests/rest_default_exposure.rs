//! gaps8 #31: framework-owned auth tables must not be served by a default
//! `RestPlugin`.
//!
//! `RestPlugin::default()` serves every registered model that is not on its
//! block list, and the default `ReadOnly` permission lets an anonymous caller
//! `GET` it. `auth_challenge` and `auth_token` ship as ordinary models from
//! this crate, so unless something marks them closed they are readable by
//! anyone who can reach `/api/`. `AuthChallenge.secret_hash` is the SHA-256 of a
//! 6-digit email-verification code: a space of one million values, cracked
//! offline in milliseconds, which is an account takeover.
//!
//! This drives the real HTTP path (a seeded user, token and challenge, a
//! default `RestPlugin`, no credentials on the request) and asserts the secrets
//! never reach the response body. The two controls prove the 404s mean "closed"
//! rather than "wrong URL": an ordinary app model IS served, and `auth_user`
//! stays closed exactly as it did before.

#![allow(dead_code, private_interfaces)]

use std::time::Duration;

use axum::body::Body;
use http::{Request, StatusCode};
use http_body_util::BodyExt;
use serde::{Deserialize, Serialize};
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
use tokio::sync::OnceCell;
use tower::ServiceExt;
use umbral::plugin::Plugin;
use umbral_auth::challenge::PURPOSE_EMAIL_VERIFY;
use umbral_auth::{AuthChallenge, AuthPlugin, AuthToken, AuthUser, create_user, digest_token};
use umbral_rest::RestPlugin;
use umbral_sessions::SessionsPlugin;

/// Tables the auth plugin deliberately serves over REST by default, each with the
/// reason. Empty: users, bearer tokens and verification challenges are
/// authentication state. `AuthPlugin::models()` is walked below, so a model added to
/// the plugin later must either carry `#[umbral(internal)]` or be named here.
const PUBLIC_BY_DESIGN: &[&str] = &[];

/// An ordinary application model: the control that proves anonymous reads of a
/// non-framework table still work, so a 404 elsewhere is meaningful.
#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "rest_exposure_note")]
struct Note {
    id: i64,
    title: String,
}

struct Fixture {
    router: axum::Router,
    /// Every table `AuthPlugin::models()` reports.
    tables: Vec<String>,
    challenge_id: i64,
    /// `base64(sha256(code))` as stored in `auth_challenge.secret_hash`.
    challenge_secret_hash: String,
    token_id: i64,
    /// `base64(sha256(token))` as stored in `auth_token.key_hash`.
    token_key_hash: String,
    token_name: String,
}

static BOOT: OnceCell<Fixture> = OnceCell::const_new();

async fn boot() -> &'static Fixture {
    BOOT.get_or_init(|| async {
        let settings = umbral::Settings::from_env().expect("figment defaults");
        let tmp = tempfile::tempdir().expect("tempdir");
        let path = tmp.path().join("rest_default_exposure.sqlite");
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

        let tables: Vec<String> = AuthPlugin::<AuthUser>::default()
            .models()
            .into_iter()
            .map(|m| m.table)
            .collect();

        // The point of the test is the DEFAULT surface: no `.expose`, no
        // `.exclude`, no `.default_permission`.
        let app = umbral::App::builder()
            .settings(settings)
            .database("default", pool)
            .model::<Note>()
            .plugin(SessionsPlugin::default())
            .plugin(
                AuthPlugin::<AuthUser>::default()
                    .disable_password_validation()
                    .disable_throttle(),
            )
            .plugin(RestPlugin::default())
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
        Note::objects()
            .create(Note {
                id: 0,
                title: "visible-note".to_string(),
            })
            .await
            .expect("seed the control row");

        Fixture {
            router: app.into_router(),
            tables,
            challenge_id: challenge.id,
            challenge_secret_hash: digest_token("048392"),
            token_id: token_row.id,
            token_key_hash: token_row.key_hash.clone(),
            token_name: "ci-runner".to_string(),
        }
    })
    .await
}

/// A request with no cookie, no `Authorization` header: the anonymous caller.
async fn anonymous_get(router: &axum::Router, uri: &str) -> (StatusCode, String) {
    let req = Request::builder()
        .method("GET")
        .uri(uri)
        .body(Body::empty())
        .unwrap();
    let resp = router.clone().oneshot(req).await.expect("oneshot");
    let status = resp.status();
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    (status, String::from_utf8_lossy(&bytes).into_owned())
}

#[tokio::test]
async fn control_ordinary_app_models_are_served_to_anonymous_readers() {
    let f = boot().await;
    let (status, body) = anonymous_get(&f.router, "/api/rest_exposure_note/").await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    assert!(
        body.contains("visible-note"),
        "the default REST surface must still serve an ordinary table: {body}"
    );
}

#[tokio::test]
async fn control_auth_user_stays_closed_by_default() {
    let f = boot().await;
    let (status, body) = anonymous_get(&f.router, "/api/auth_user/").await;
    assert_eq!(status, StatusCode::NOT_FOUND, "body: {body}");
    assert!(
        !body.contains("alice@example.com"),
        "the user table must not be readable anonymously: {body}"
    );
}

#[tokio::test]
async fn auth_challenge_is_closed_to_anonymous_callers() {
    let f = boot().await;
    for uri in [
        "/api/auth_challenge/".to_string(),
        format!("/api/auth_challenge/{}", f.challenge_id),
    ] {
        let (status, body) = anonymous_get(&f.router, &uri).await;
        assert!(
            !body.contains(&f.challenge_secret_hash),
            "GET {uri} leaked the SHA-256 of a 6-digit verification code, which is \
             brute-forceable offline: {body}"
        );
        assert_eq!(
            status,
            StatusCode::NOT_FOUND,
            "GET {uri} must not be served to an anonymous caller: {body}"
        );
    }
}

#[tokio::test]
async fn auth_token_is_closed_to_anonymous_callers() {
    let f = boot().await;
    for uri in [
        "/api/auth_token/".to_string(),
        format!("/api/auth_token/{}", f.token_id),
    ] {
        let (status, body) = anonymous_get(&f.router, &uri).await;
        assert!(
            !body.contains(&f.token_key_hash) && !body.contains(&f.token_name),
            "GET {uri} leaked bearer-token rows (hash / label / owner) to an anonymous caller: {body}"
        );
        assert_eq!(
            status,
            StatusCode::NOT_FOUND,
            "GET {uri} must not be served to an anonymous caller: {body}"
        );
    }
}

/// The guard: every model `AuthPlugin` registers is closed by default, or is named
/// in `PUBLIC_BY_DESIGN`. Walking `models()` means a table added to the plugin
/// tomorrow is covered without anyone remembering to extend a list, which is how
/// `auth_token` and `auth_challenge` were missed in the first place.
#[tokio::test]
async fn every_auth_model_is_closed_to_anonymous_rest_readers_by_default() {
    let f = boot().await;
    assert!(
        !f.tables.is_empty(),
        "AuthPlugin::models() is empty, so this guard would pass vacuously"
    );
    let registered: Vec<String> = umbral::migrate::registered_models()
        .into_iter()
        .map(|m| m.table)
        .collect();
    for table in &f.tables {
        assert!(
            registered.contains(table),
            "`{table}` is reported by AuthPlugin::models() but is not in the model registry \
             of this test app, so the HTTP check below would prove nothing"
        );
        let (status, body) = anonymous_get(&f.router, &format!("/api/{table}/")).await;
        if PUBLIC_BY_DESIGN.contains(&table.as_str()) {
            assert_eq!(
                status,
                StatusCode::OK,
                "`{table}` is public by design: {body}"
            );
        } else {
            assert_eq!(
                status,
                StatusCode::NOT_FOUND,
                "framework table `{table}` is served over REST by default. Mark its model \
                 `#[umbral(internal)]`, or add it to PUBLIC_BY_DESIGN with the reason it \
                 is meant to be public: {body}"
            );
        }
    }
}
