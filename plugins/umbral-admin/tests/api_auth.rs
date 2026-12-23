//! JSON sign-in for the single-page admin: `POST <admin base>/api/login`,
//! `POST <admin base>/api/logout`, and the CSRF grant the 401 envelope carries
//! so the very first screen (the login form) can already send a valid token.
//!
//! This binary mounts NO `SecurityPlugin`, so the API's own header-vs-cookie
//! CSRF check is what is exercised. The SecurityPlugin-mounted half is in
//! `api_auth_security.rs`.
//!
//! Login reuses the classic form's code path: the same per-(ip, username)
//! throttle (answered 429 + `Retry-After`), the same argon2 verification, and
//! the same session-fixation defense (any anonymous session the request
//! carried is destroyed, a fresh authenticated one is issued). Unlike the
//! classic form, a valid account that is not staff gets the SAME generic 401
//! as a wrong password, so the response never reveals which accounts exist.

mod api_support;

use api_support::{PASSWORD, Reply, call, get, make_user, session_for, sqlite_pool};
use axum::http::Method;
use tokio::sync::OnceCell;

use umbral_admin::AdminPlugin;
use umbral_auth::{AuthPlugin, AuthUser};
use umbral_sessions::SessionsPlugin;

static BOOT: OnceCell<axum::Router> = OnceCell::const_new();

async fn boot() -> &'static axum::Router {
    BOOT.get_or_init(|| async {
        let settings = umbral::Settings::from_env().expect("settings");
        let pool = sqlite_pool("api_auth").await;
        let app = umbral::App::builder()
            .settings(settings)
            .database("default", pool)
            // 3 attempts per 5 minutes per (ip, username): small enough to
            // trip in a test, and the budget is per username so the other
            // tests in this binary are unaffected by the throttle test.
            .plugin(
                AuthPlugin::<AuthUser>::default()
                    .login_throttle(3, std::time::Duration::from_secs(300)),
            )
            .plugin(SessionsPlugin::default().without_auto_layer())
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

/// A fresh browser: `(csrf token, "umbral_csrf_token=<token>")`, obtained the
/// way the SPA does, from the 401 of an unauthenticated bootstrap.
async fn fresh_csrf(router: &axum::Router) -> (String, String) {
    let r = get(router, "/admin/api/bootstrap", None).await;
    assert_eq!(r.status.as_u16(), 401, "body: {}", r.raw);
    let token = r.body["error"]["csrf"]["token"]
        .as_str()
        .unwrap_or_else(|| panic!("the 401 carries no csrf token: {}", r.raw))
        .to_string();
    (token.clone(), format!("umbral_csrf_token={token}"))
}

async fn post_login(
    router: &axum::Router,
    cookie: &str,
    token: Option<&str>,
    body: serde_json::Value,
) -> Reply {
    let headers: Vec<(&str, &str)> = token.map(|t| ("X-CSRF-Token", t)).into_iter().collect();
    call(
        router,
        Method::POST,
        "/admin/api/login",
        Some(cookie),
        &headers,
        Some(body),
    )
    .await
}

fn creds(username: &str, password: &str) -> serde_json::Value {
    serde_json::json!({ "username": username, "password": password })
}

fn assert_envelope(r: &Reply, status: u16, code: &str) {
    assert_eq!(r.status.as_u16(), status, "status; body: {}", r.raw);
    assert!(r.is_json(), "must be JSON; body: {}", r.raw);
    assert_eq!(r.body["error"]["code"], code, "code; body: {}", r.raw);
}

#[tokio::test]
async fn the_401_envelope_carries_a_csrf_grant_and_sets_the_cookie() {
    let router = boot().await;

    let first = get(router, "/admin/api/bootstrap", None).await;

    assert_envelope(&first, 401, "unauthenticated");
    assert_eq!(first.body["error"]["csrf"]["header"], "X-CSRF-Token");
    let token = first.body["error"]["csrf"]["token"]
        .as_str()
        .expect("csrf token")
        .to_string();
    assert!(!token.is_empty());
    assert_eq!(
        first.set_cookie_value("umbral_csrf_token").as_deref(),
        Some(token.as_str()),
        "the cookie must carry exactly the token in the body"
    );

    // A browser that already holds the cookie gets the same token, and no
    // second Set-Cookie (a rotating token would invalidate the form it holds).
    let again = get(
        router,
        "/admin/api/bootstrap",
        Some(&format!("umbral_csrf_token={token}")),
    )
    .await;
    assert_eq!(again.body["error"]["csrf"]["token"], token.as_str());
    assert!(again.set_cookie_value("umbral_csrf_token").is_none());
}

#[tokio::test]
async fn login_signs_a_staff_user_in_and_returns_the_bootstrap_body() {
    let router = boot().await;
    make_user("ath_staff", true, false).await;
    let (token, cookie) = fresh_csrf(router).await;

    let r = post_login(router, &cookie, Some(&token), creds("ath_staff", PASSWORD)).await;

    assert_eq!(r.status.as_u16(), 200, "body: {}", r.raw);
    assert!(r.is_json());
    assert_eq!(r.body["user"]["username"], "ath_staff");
    assert_eq!(r.body["admin_base"], "/admin");
    assert_eq!(r.body["csrf"]["header"], "X-CSRF-Token");
    let session = r
        .set_cookie_value("umbral_session")
        .unwrap_or_else(|| panic!("no session cookie: {:?}", r.set_cookies()));

    // The cookie is a real session: the next request is authenticated by it.
    let me = get(
        router,
        "/admin/api/bootstrap",
        Some(&format!("umbral_session={session}")),
    )
    .await;
    assert_eq!(me.status.as_u16(), 200, "body: {}", me.raw);
    assert_eq!(me.body["user"]["username"], "ath_staff");
}

#[tokio::test]
async fn login_rotates_the_session_id_and_destroys_the_anonymous_one() {
    let router = boot().await;
    make_user("ath_rotate", true, false).await;
    let (token, csrf_cookie) = fresh_csrf(router).await;
    // An anonymous session the attacker could have planted (session fixation).
    let planted = umbral_sessions::create_session(None, None)
        .await
        .expect("anonymous session");
    let cookie = format!("{csrf_cookie}; umbral_session={planted}");

    let r = post_login(router, &cookie, Some(&token), creds("ath_rotate", PASSWORD)).await;

    assert_eq!(r.status.as_u16(), 200, "body: {}", r.raw);
    let issued = r
        .set_cookie_value("umbral_session")
        .expect("session cookie");
    assert_ne!(issued, planted, "login must issue a NEW session id");
    assert!(
        umbral_sessions::read_session(&planted)
            .await
            .expect("read planted session")
            .is_none(),
        "the planted anonymous session must be destroyed, or fixation works"
    );
    assert!(
        umbral_sessions::read_session(&issued)
            .await
            .expect("read issued session")
            .is_some(),
        "the issued session must exist"
    );
}

#[tokio::test]
async fn wrong_password_unknown_user_and_non_staff_all_get_the_same_generic_401() {
    let router = boot().await;
    make_user("ath_known_staff", true, false).await;
    make_user("ath_known_plain", false, false).await;
    let (token, cookie) = fresh_csrf(router).await;

    let wrong_password = post_login(
        router,
        &cookie,
        Some(&token),
        creds("ath_known_staff", "nope"),
    )
    .await;
    let unknown_user = post_login(router, &cookie, Some(&token), creds("ath_nobody", "nope")).await;
    // A VALID account that is not staff: the right password must not open the
    // admin, and must not be distinguishable from the two cases above.
    let non_staff = post_login(
        router,
        &cookie,
        Some(&token),
        creds("ath_known_plain", PASSWORD),
    )
    .await;

    for r in [&wrong_password, &unknown_user, &non_staff] {
        assert_envelope(r, 401, "invalid_credentials");
        assert!(
            r.set_cookie_value("umbral_session").is_none(),
            "a failed login must not issue a session: {:?}",
            r.set_cookies()
        );
    }
    assert_eq!(
        wrong_password.body, unknown_user.body,
        "no account enumeration"
    );
    assert_eq!(wrong_password.body, non_staff.body, "no staff enumeration");
}

#[tokio::test]
async fn login_with_missing_fields_is_422_with_per_field_errors() {
    let router = boot().await;
    let (token, cookie) = fresh_csrf(router).await;

    let neither = post_login(router, &cookie, Some(&token), serde_json::json!({})).await;
    assert_envelope(&neither, 422, "validation_failed");
    assert!(
        neither.body["error"]["fields"]["username"][0].is_string(),
        "{}",
        neither.raw
    );
    assert!(
        neither.body["error"]["fields"]["password"][0].is_string(),
        "{}",
        neither.raw
    );

    let blank_user = post_login(router, &cookie, Some(&token), creds("   ", PASSWORD)).await;
    assert_envelope(&blank_user, 422, "validation_failed");
    assert!(blank_user.body["error"]["fields"]["username"][0].is_string());
    assert!(
        blank_user.body["error"]["fields"].get("password").is_none(),
        "only the offending field is reported: {}",
        blank_user.raw
    );
}

#[tokio::test]
async fn login_with_a_body_that_is_not_json_is_400() {
    let router = boot().await;
    let (token, cookie) = fresh_csrf(router).await;

    let r = call(
        router,
        Method::POST,
        "/admin/api/login",
        Some(&cookie),
        &[
            ("X-CSRF-Token", token.as_str()),
            ("Content-Type", "application/json"),
        ],
        None,
    )
    .await;

    assert_envelope(&r, 400, "bad_request");
}

#[tokio::test]
async fn login_without_a_valid_csrf_token_is_403_csrf_failed() {
    let router = boot().await;
    make_user("ath_csrf", true, false).await;
    let (token, cookie) = fresh_csrf(router).await;

    let missing = post_login(router, &cookie, None, creds("ath_csrf", PASSWORD)).await;
    assert_envelope(&missing, 403, "csrf_failed");

    let wrong = post_login(
        router,
        &cookie,
        Some("not-the-token"),
        creds("ath_csrf", PASSWORD),
    )
    .await;
    assert_envelope(&wrong, 403, "csrf_failed");

    // A token with no cookie to match it is just as invalid.
    let no_cookie = post_login(router, "", Some(&token), creds("ath_csrf", PASSWORD)).await;
    assert_envelope(&no_cookie, 403, "csrf_failed");

    for r in [&missing, &wrong, &no_cookie] {
        assert!(
            r.set_cookie_value("umbral_session").is_none(),
            "no session may be issued on a CSRF failure"
        );
    }
}

#[tokio::test]
async fn login_is_rate_limited_before_the_password_is_checked() {
    let router = boot().await;
    make_user("ath_victim", true, false).await;
    let (token, cookie) = fresh_csrf(router).await;

    // Wrong guesses until the throttle (3 per window) trips.
    let mut statuses = Vec::new();
    let mut limited: Option<Reply> = None;
    for _ in 0..8 {
        let r = post_login(router, &cookie, Some(&token), creds("ath_victim", "wrong")).await;
        statuses.push(r.status.as_u16());
        if r.status.as_u16() == 429 {
            limited = Some(r);
            break;
        }
    }
    let limited = limited.unwrap_or_else(|| panic!("never throttled: {statuses:?}"));
    assert_eq!(
        statuses[0], 401,
        "the first guess is a normal failure: {statuses:?}"
    );
    assert_envelope(&limited, 429, "rate_limited");
    let retry_after: u64 = limited
        .headers
        .get("retry-after")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse().ok())
        .unwrap_or_else(|| panic!("no numeric Retry-After header: {:?}", limited.headers));
    assert!(retry_after >= 1);

    // The throttle sits in front of verification: now even the CORRECT
    // password is refused, so a guesser learns nothing once limited.
    let correct = post_login(router, &cookie, Some(&token), creds("ath_victim", PASSWORD)).await;
    assert_envelope(&correct, 429, "rate_limited");
    assert!(correct.set_cookie_value("umbral_session").is_none());
}

#[tokio::test]
async fn logout_destroys_the_session_and_is_idempotent() {
    let router = boot().await;
    make_user("ath_logout", true, false).await;
    let (token, csrf_cookie) = fresh_csrf(router).await;
    let signed_in = post_login(
        router,
        &csrf_cookie,
        Some(&token),
        creds("ath_logout", PASSWORD),
    )
    .await;
    let session = signed_in
        .set_cookie_value("umbral_session")
        .expect("session cookie");
    let cookie = format!("{csrf_cookie}; umbral_session={session}");

    let out = call(
        router,
        Method::POST,
        "/admin/api/logout",
        Some(&cookie),
        &[("X-CSRF-Token", token.as_str())],
        None,
    )
    .await;

    assert_eq!(out.status.as_u16(), 204, "body: {}", out.raw);
    assert!(
        umbral_sessions::read_session(&session)
            .await
            .expect("read session")
            .is_none(),
        "logout must destroy the session server-side, not just clear the cookie"
    );
    let after = get(
        router,
        "/admin/api/bootstrap",
        Some(&format!("umbral_session={session}")),
    )
    .await;
    assert_envelope(&after, 401, "unauthenticated");

    // Signing out when already signed out is not an error.
    let again = call(
        router,
        Method::POST,
        "/admin/api/logout",
        Some(&csrf_cookie),
        &[("X-CSRF-Token", token.as_str())],
        None,
    )
    .await;
    assert_eq!(again.status.as_u16(), 204, "body: {}", again.raw);
}

#[tokio::test]
async fn logout_requires_a_csrf_token() {
    let router = boot().await;
    let (_token, session) = {
        let (id, cookie) = session_for("ath_logout_csrf", true, false).await;
        let _ = id;
        (String::new(), cookie)
    };
    let (_, csrf_cookie) = fresh_csrf(router).await;
    let cookie = format!("{session}; {csrf_cookie}");

    let r = call(
        router,
        Method::POST,
        "/admin/api/logout",
        Some(&cookie),
        &[],
        None,
    )
    .await;

    assert_envelope(&r, 403, "csrf_failed");
    // And the refused logout did not log the user out.
    let still_in = get(router, "/admin/api/bootstrap", Some(&cookie)).await;
    assert_eq!(still_in.status.as_u16(), 200, "body: {}", still_in.raw);
}
