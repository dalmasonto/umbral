//! `GET <admin_base>/api/bootstrap` — the one call the React admin makes
//! before it can render anything: who is signed in, where the admin lives,
//! what they may do, which CSRF token to send, their saved preferences, and
//! how the developer branded the admin.
//!
//! This binary mounts NO `SecurityPlugin`, so it also pins that `bootstrap`
//! issues the CSRF cookie itself (the API's mutation gate compares the
//! `X-CSRF-Token` header against that cookie when nothing else owns CSRF).
//! The SecurityPlugin-mounted half lives in `api_bootstrap_security.rs`.

mod api_support;

use api_support::{Reply, get, session_cookie, signed_in, sqlite_pool};
use axum::http::Method;
use tokio::sync::OnceCell;

use umbral_admin::AdminPlugin;
use umbral_auth::{AuthPlugin, AuthUser};
use umbral_sessions::SessionsPlugin;

static BOOT: OnceCell<axum::Router> = OnceCell::const_new();

async fn boot() -> &'static axum::Router {
    BOOT.get_or_init(|| async {
        let settings = umbral::Settings::from_env().expect("settings");
        let pool = sqlite_pool("api_bootstrap").await;
        let app = umbral::App::builder()
            .settings(settings)
            .database("default", pool)
            .plugin(AuthPlugin::<AuthUser>::default())
            .plugin(SessionsPlugin::default().without_auto_layer())
            .plugin(
                AdminPlugin::default()
                    .site_title("Acme Backoffice")
                    .site_description("Operations console")
                    .brand_color("#336699"),
            )
            .build()
            .expect("App::build");
        umbral::migrate::create_tables_for_tests()
            .await
            .expect("create the test schema");
        app.into_router()
    })
    .await
}

fn assert_envelope(r: &Reply, status: u16, code: &str) {
    assert_eq!(r.status.as_u16(), status, "status; body: {}", r.raw);
    assert!(
        r.is_json(),
        "an API error must be JSON, got content-type {:?} with body {:?}",
        r.headers.get("content-type"),
        r.raw
    );
    assert_eq!(r.body["error"]["code"], code, "error code; body: {}", r.raw);
    assert!(
        r.body["error"]["message"]
            .as_str()
            .is_some_and(|m| !m.is_empty()),
        "every error carries a human message; body: {}",
        r.raw
    );
}

#[tokio::test]
async fn bootstrap_without_a_session_is_a_json_401_that_names_the_login_url() {
    let router = boot().await;

    let r = get(router, "/admin/api/bootstrap", None).await;

    assert_envelope(&r, 401, "unauthenticated");
    assert_eq!(
        r.body["error"]["login_url"], "/admin/login",
        "even the first, unauthenticated call must tell the SPA where to send the user"
    );
}

#[tokio::test]
async fn bootstrap_for_a_signed_in_non_staff_user_is_a_json_403() {
    let router = boot().await;
    let cookie = session_cookie("bs_plain_user", false, false).await;

    let r = get(router, "/admin/api/bootstrap", Some(&cookie)).await;

    assert_envelope(&r, 403, "forbidden");
}

#[tokio::test]
async fn bootstrap_describes_the_signed_in_staff_user_and_the_admin() {
    let router = boot().await;
    let cookie = session_cookie("bs_staff_user", true, false).await;

    let r = get(router, "/admin/api/bootstrap", Some(&cookie)).await;

    assert_eq!(r.status.as_u16(), 200, "body: {}", r.raw);
    assert!(
        r.is_json(),
        "content-type: {:?}",
        r.headers.get("content-type")
    );
    let b = &r.body;

    // Where the admin lives, derived from the configured base path.
    assert_eq!(b["admin_base"], "/admin");
    assert_eq!(b["api_base"], "/admin/api");

    // Who is signed in.
    assert!(b["user"]["id"].as_i64().is_some(), "numeric id: {}", r.raw);
    assert_eq!(b["user"]["username"], "bs_staff_user");
    assert_eq!(b["user"]["email"], "bs_staff_user@example.com");
    assert_eq!(b["user"]["is_staff"], true);
    assert_eq!(b["user"]["is_superuser"], false);
    assert_eq!(b["user"]["avatar"]["monogram"], "BS");
    assert!(
        b["user"]["avatar"]["url"].is_null(),
        "no avatar field is configured, so no url: {}",
        r.raw
    );

    // No PermissionsPlugin is mounted, so staff may do everything and there
    // is no codename list to enumerate.
    assert_eq!(b["perms"]["enforced"], false);
    assert_eq!(b["perms"]["all"], true);
    assert_eq!(b["perms"]["codenames"], serde_json::json!([]));

    // Defaults for a user who has never saved a preference.
    assert_eq!(b["prefs"]["theme"], "dark");
    assert_eq!(b["prefs"]["density"], "comfortable");
    assert_eq!(b["prefs"]["sidebar_collapsed"], false);

    // The developer's branding, as configured on AdminPlugin.
    assert_eq!(b["branding"]["site_title"], "Acme Backoffice");
    assert_eq!(b["branding"]["site_description"], "Operations console");
    assert_eq!(b["branding"]["brand_color"], "#336699");
    assert!(
        b["branding"]["version_label"]
            .as_str()
            .is_some_and(|v| v.starts_with("umbral v")),
        "default version label advertises umbral: {}",
        r.raw
    );

    // The CSRF contract the SPA sends back on every mutation.
    assert_eq!(b["csrf"]["header"], "X-CSRF-Token");
    assert!(
        b["csrf"]["token"].as_str().is_some_and(|t| !t.is_empty()),
        "a csrf token is always provided: {}",
        r.raw
    );
}

#[tokio::test]
async fn bootstrap_issues_the_csrf_cookie_when_nothing_else_has() {
    let router = boot().await;
    let cookie = session_cookie("bs_csrf_user", true, false).await;

    // First call: no CSRF cookie yet and no SecurityPlugin to mint one, so
    // bootstrap itself must set it, with the very token it reports.
    let first = get(router, "/admin/api/bootstrap", Some(&cookie)).await;
    assert_eq!(first.status.as_u16(), 200, "body: {}", first.raw);
    let token = first.body["csrf"]["token"]
        .as_str()
        .expect("csrf token")
        .to_string();
    assert_eq!(
        first.set_cookie_value("umbral_csrf_token").as_deref(),
        Some(token.as_str()),
        "the Set-Cookie must carry exactly the token in the body; got {:?}",
        first.set_cookies()
    );

    // Second call sends that cookie back: the token is stable and nothing is
    // re-issued (a rotating token would invalidate the one the SPA holds).
    let both = format!("{cookie}; umbral_csrf_token={token}");
    let second = get(router, "/admin/api/bootstrap", Some(&both)).await;
    assert_eq!(second.status.as_u16(), 200, "body: {}", second.raw);
    assert_eq!(second.body["csrf"]["token"], token.as_str());
    assert!(
        second.set_cookie_value("umbral_csrf_token").is_none(),
        "an existing cookie must not be re-set: {:?}",
        second.set_cookies()
    );
}

#[tokio::test]
async fn bootstrap_reflects_preferences_saved_through_the_prefs_endpoint() {
    let router = boot().await;
    // A write needs the CSRF header the SPA sends; `signed_in` hands one back with the session.
    let who = signed_in(router, "bs_prefs_user", true, false).await;

    let saved = who
        .send(
            router,
            Method::PATCH,
            "/admin/api/prefs",
            Some(serde_json::json!({ "theme": "light", "density": "compact", "sidebar_collapsed": true })),
        )
        .await;
    assert_eq!(
        saved.status.as_u16(),
        200,
        "prefs save; body: {}",
        saved.raw
    );

    let r = who.get(router, "/admin/api/bootstrap").await;

    assert_eq!(r.status.as_u16(), 200, "body: {}", r.raw);
    assert_eq!(r.body["prefs"]["theme"], "light");
    assert_eq!(r.body["prefs"]["density"], "compact");
    assert_eq!(r.body["prefs"]["sidebar_collapsed"], true);
}
