//! `bootstrap` when `SecurityPlugin` IS mounted: its middleware is the single
//! owner of the CSRF cookie and of verification, so `bootstrap` must report
//! that middleware's token and must NOT mint or set a second, competing
//! cookie. (The no-SecurityPlugin half is in `api_bootstrap.rs`.)

mod api_support;

use api_support::{get, session_cookie, sqlite_pool};
use tokio::sync::OnceCell;

use umbral_admin::AdminPlugin;
use umbral_auth::{AuthPlugin, AuthUser};
use umbral_security::SecurityPlugin;
use umbral_sessions::SessionsPlugin;

static BOOT: OnceCell<axum::Router> = OnceCell::const_new();

async fn boot() -> &'static axum::Router {
    BOOT.get_or_init(|| async {
        let settings = umbral::Settings::from_env().expect("settings");
        let pool = sqlite_pool("api_bootstrap_security").await;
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

#[tokio::test]
async fn bootstrap_reports_the_security_plugins_token_and_sets_exactly_one_cookie() {
    let router = boot().await;
    let cookie = session_cookie("bsec_user", true, false).await;

    let r = get(router, "/admin/api/bootstrap", Some(&cookie)).await;

    assert_eq!(r.status.as_u16(), 200, "body: {}", r.raw);
    let token = r.body["csrf"]["token"]
        .as_str()
        .expect("csrf token")
        .to_string();
    assert!(!token.is_empty());

    let csrf_cookies: Vec<String> = r
        .set_cookies()
        .into_iter()
        .filter(|c| c.starts_with("umbral_csrf_token="))
        .collect();
    assert_eq!(
        csrf_cookies.len(),
        1,
        "SecurityPlugin owns the cookie; bootstrap must not add a second one: {:?}",
        r.set_cookies()
    );
    assert_eq!(
        r.set_cookie_value("umbral_csrf_token").as_deref(),
        Some(token.as_str()),
        "the token in the body must be the one the middleware put in the cookie"
    );
}
