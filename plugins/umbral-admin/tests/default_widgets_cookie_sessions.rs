//! "Signed in now" when the session store keeps nothing to count.
//!
//! A cookie store seals the whole session into the cookie, so the server has no list of live
//! sessions. Reading the `session` table would say 0 while people are signed in; the card says
//! it cannot count instead.

#![allow(dead_code)]

mod api_support;

use api_support::{signed_in, sqlite_pool};
use tokio::sync::OnceCell;

use umbral_admin::AdminPlugin;
use umbral_auth::{AuthPlugin, AuthUser};
use umbral_sessions::{CookieStore, SessionsPlugin};

static BOOT: OnceCell<axum::Router> = OnceCell::const_new();

async fn boot() -> &'static axum::Router {
    BOOT.get_or_init(|| async {
        let settings = umbral::Settings::from_env().expect("settings");
        let pool = sqlite_pool("default_widgets_cookie_sessions").await;
        let app = umbral::App::builder()
            .settings(settings)
            .database("default", pool)
            .plugin(AuthPlugin::<AuthUser>::default())
            .plugin(
                SessionsPlugin::default()
                    .store(CookieStore::with_secret(
                        "a-secret-long-enough-for-the-cookie-store-0123456789",
                    ))
                    .without_auto_layer(),
            )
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
async fn a_store_that_cannot_count_says_so_and_does_not_show_zero() {
    let router = boot().await;
    let root = signed_in(router, "cookie_root", true, true).await;

    let r = root
        .get(router, "/admin/api/dashboard/widgets/default_sessions/data")
        .await;
    assert_eq!(r.status.as_u16(), 200, "{}", r.raw);
    let p = &r.body["payload"];
    assert_eq!(p["kind"], "card");
    assert_eq!(p["state"], "uncountable", "{p}");
    assert_eq!(
        p["value"], "—",
        "the value is a placeholder the client ignores"
    );
    assert!(
        p["subtitle"].is_null(),
        "the client words the state, not the server: {p}"
    );
}
