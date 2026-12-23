//! Every URL the Admin Data API emits derives from the configured admin base
//! path, never from a literal `/admin`. This binary mounts the admin at
//! `/staff` (the base is a process-wide setting, hence its own test binary)
//! and checks both the routes and the URLs inside the responses.

mod api_support;

use api_support::{get, session_cookie, sqlite_pool};
use tokio::sync::OnceCell;

use umbral_admin::AdminPlugin;
use umbral_auth::{AuthPlugin, AuthUser};
use umbral_sessions::SessionsPlugin;

static BOOT: OnceCell<axum::Router> = OnceCell::const_new();

async fn boot() -> &'static axum::Router {
    BOOT.get_or_init(|| async {
        let settings = umbral::Settings::from_env().expect("settings");
        let pool = sqlite_pool("api_custom_base").await;
        let app = umbral::App::builder()
            .settings(settings)
            .database("default", pool)
            .plugin(AuthPlugin::<AuthUser>::default())
            .plugin(SessionsPlugin::default().without_auto_layer())
            .plugin(AdminPlugin::default().at("/staff"))
            .build()
            .expect("App::build");
        umbral::migrate::create_tables_for_tests()
            .await
            .expect("create the test schema");
        app.into_router()
    })
    .await
}

#[tokio::test]
async fn the_api_is_served_under_the_configured_base_and_nowhere_else() {
    let router = boot().await;
    let cookie = session_cookie("cb_staff", true, false).await;

    let at_base = get(router, "/staff/api/bootstrap", Some(&cookie)).await;
    assert_eq!(at_base.status.as_u16(), 200, "body: {}", at_base.raw);

    let at_default = get(router, "/admin/api/bootstrap", Some(&cookie)).await;
    assert_eq!(
        at_default.status.as_u16(),
        404,
        "the default /admin prefix must not serve the API when the admin is mounted at /staff"
    );
}

#[tokio::test]
async fn bootstrap_reports_urls_derived_from_the_configured_base() {
    let router = boot().await;
    let cookie = session_cookie("cb_urls", true, false).await;

    let r = get(router, "/staff/api/bootstrap", Some(&cookie)).await;

    assert_eq!(r.status.as_u16(), 200, "body: {}", r.raw);
    assert_eq!(r.body["admin_base"], "/staff");
    assert_eq!(r.body["api_base"], "/staff/api");
}

#[tokio::test]
async fn the_unauthenticated_login_url_follows_the_configured_base() {
    let router = boot().await;

    let r = get(router, "/staff/api/bootstrap", None).await;

    assert_eq!(r.status.as_u16(), 401, "body: {}", r.raw);
    assert_eq!(r.body["error"]["code"], "unauthenticated");
    assert_eq!(
        r.body["error"]["login_url"], "/staff/login",
        "a hard-coded /admin/login here would send a /staff admin's users to a 404"
    );
}
