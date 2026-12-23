//! The JSON sign-in with `SecurityPlugin` mounted: its middleware is then the
//! single owner of the CSRF cookie and of verification.
//!
//! These tests pin the contract the SPA relies on:
//!
//! - the 401 envelope reports the middleware's own token and the API adds no
//!   second, competing cookie;
//! - the FIRST mutation after a fresh grant works (nothing needs a prior page
//!   load, a form render or a second round trip);
//! - a stale token is answered with the `csrf_failed` JSON envelope (not the
//!   plain text the middleware used to send), and refetching then retrying
//!   succeeds.
//!
//! (The no-SecurityPlugin half, where the API checks the header itself, is in
//! `api_auth.rs`.)

mod api_support;

use api_support::{PASSWORD, Reply, call, get, make_user, sqlite_pool};
use axum::http::Method;
use tokio::sync::OnceCell;

use umbral_admin::AdminPlugin;
use umbral_auth::{AuthPlugin, AuthUser};
use umbral_security::SecurityPlugin;
use umbral_sessions::SessionsPlugin;

static BOOT: OnceCell<axum::Router> = OnceCell::const_new();

async fn boot() -> &'static axum::Router {
    BOOT.get_or_init(|| async {
        let settings = umbral::Settings::from_env().expect("settings");
        let pool = sqlite_pool("api_auth_security").await;
        let app = umbral::App::builder()
            .settings(settings)
            .database("default", pool)
            .plugin(AuthPlugin::<AuthUser>::default())
            .plugin(SessionsPlugin::default().without_auto_layer())
            .plugin(SecurityPlugin::new())
            .plugin(AdminPlugin::default())
            .build()
            .expect("App::build");
        umbral::migrate::create_tables_for_tests()
            .await
            .expect("create the test schema");
        app.into_router()
    })
    .await
}

fn login_body(username: &str) -> serde_json::Value {
    serde_json::json!({ "username": username, "password": PASSWORD })
}

async fn post_login(router: &axum::Router, csrf_cookie: &str, token: &str, user: &str) -> Reply {
    call(
        router,
        Method::POST,
        "/admin/api/login",
        Some(csrf_cookie),
        &[("X-CSRF-Token", token)],
        Some(login_body(user)),
    )
    .await
}

#[tokio::test]
async fn the_401_reports_the_security_plugins_token_and_sets_exactly_one_cookie() {
    let router = boot().await;

    let r = get(router, "/admin/api/bootstrap", None).await;

    assert_eq!(r.status.as_u16(), 401, "body: {}", r.raw);
    let token = r.body["error"]["csrf"]["token"]
        .as_str()
        .expect("csrf token in the 401")
        .to_string();
    let csrf_cookies: Vec<String> = r
        .set_cookies()
        .into_iter()
        .filter(|c| c.starts_with("umbral_csrf_token="))
        .collect();
    assert_eq!(
        csrf_cookies.len(),
        1,
        "SecurityPlugin owns the cookie; the API must not add a second: {:?}",
        r.set_cookies()
    );
    assert_eq!(
        r.set_cookie_value("umbral_csrf_token").as_deref(),
        Some(token.as_str()),
        "the token in the body is the one in the cookie"
    );
}

#[tokio::test]
async fn the_first_mutation_after_a_fresh_grant_succeeds() {
    let router = boot().await;
    make_user("ats_first", true, false).await;
    // Fresh browser: nothing but the 401 it got from its first call.
    let grant = get(router, "/admin/api/bootstrap", None).await;
    let token = grant.body["error"]["csrf"]["token"]
        .as_str()
        .expect("token")
        .to_string();

    let r = post_login(
        router,
        &format!("umbral_csrf_token={token}"),
        &token,
        "ats_first",
    )
    .await;

    assert_eq!(r.status.as_u16(), 200, "body: {}", r.raw);
    assert_eq!(r.body["user"]["username"], "ats_first");
    assert!(r.set_cookie_value("umbral_session").is_some());
}

#[tokio::test]
async fn a_stale_token_gets_the_csrf_failed_envelope_and_refetch_then_retry_succeeds() {
    let router = boot().await;
    make_user("ats_stale", true, false).await;
    // A cookie minted before signed CSRF was on: the middleware cannot accept
    // it, so a mutation using it is "stale".
    let stale = "umbral_csrf_token=0123456789abcdef";

    let rejected = post_login(router, stale, "0123456789abcdef", "ats_stale").await;
    assert_eq!(rejected.status.as_u16(), 403, "body: {}", rejected.raw);
    assert!(
        rejected.is_json(),
        "a JSON client must get JSON back, got {:?}: {}",
        rejected.headers.get("content-type"),
        rejected.raw
    );
    assert_eq!(rejected.body["error"]["code"], "csrf_failed");
    assert!(rejected.set_cookie_value("umbral_session").is_none());

    // Refetch: the middleware rotates the unacceptable cookie on a safe
    // request, and the 401 hands the SPA the new token.
    let refetch = get(router, "/admin/api/bootstrap", Some(stale)).await;
    assert_eq!(refetch.status.as_u16(), 401, "body: {}", refetch.raw);
    let fresh = refetch.body["error"]["csrf"]["token"]
        .as_str()
        .expect("fresh token")
        .to_string();
    assert_ne!(fresh, "0123456789abcdef", "the stale token was replaced");
    assert_eq!(
        refetch.set_cookie_value("umbral_csrf_token").as_deref(),
        Some(fresh.as_str()),
        "the rotated cookie carries the fresh token"
    );

    // Retry with the fresh token succeeds.
    let retry = post_login(
        router,
        &format!("umbral_csrf_token={fresh}"),
        &fresh,
        "ats_stale",
    )
    .await;
    assert_eq!(retry.status.as_u16(), 200, "body: {}", retry.raw);
}

#[tokio::test]
async fn a_json_login_with_no_token_at_all_is_the_csrf_failed_envelope() {
    let router = boot().await;

    let r = call(
        router,
        Method::POST,
        "/admin/api/login",
        None,
        &[],
        Some(login_body("nobody")),
    )
    .await;

    assert_eq!(r.status.as_u16(), 403, "body: {}", r.raw);
    assert!(r.is_json(), "body: {}", r.raw);
    assert_eq!(r.body["error"]["code"], "csrf_failed");
}
