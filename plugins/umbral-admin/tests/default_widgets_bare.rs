//! The default dashboard widgets in an app that lacks some of their sources: no audited model
//! (so no audit trail) and no `umbral-storage` (so no `media_file`).
//!
//! A widget is only on the dashboard when what it reads exists, and the widgets left on a row
//! share the row between them, so there is no hole where one would have been. The same app with
//! every source present is `default_widgets.rs`; the registry is process-global, so each shape of
//! app is its own test binary.

#![allow(dead_code)]

mod api_support;

use api_support::{Browser, signed_in, sqlite_pool};
use serde_json::Value;
use tokio::sync::OnceCell;

use umbral::plugin::Plugin;
use umbral_admin::{AdminPlugin, defaults};
use umbral_auth::{AuthPlugin, AuthUser};
use umbral_sessions::SessionsPlugin;

struct Fixture {
    router: axum::Router,
    root: Browser,
    staff: Browser,
}

static BOOT: OnceCell<Fixture> = OnceCell::const_new();

async fn boot() -> &'static Fixture {
    BOOT.get_or_init(|| async {
        let settings = umbral::Settings::from_env().expect("settings");
        let pool = sqlite_pool("default_widgets_bare").await;
        let app = umbral::App::builder()
            .settings(settings)
            .database("default", pool)
            .plugin(AuthPlugin::<AuthUser>::default())
            .plugin(SessionsPlugin::default().without_auto_layer())
            .plugin(AdminPlugin::default())
            .build()
            .expect("App::build");
        umbral::migrate::create_tables_for_tests()
            .await
            .expect("create the test schema");
        let router = app.into_router();
        let root = signed_in(&router, "bare_root", true, true).await;
        let staff = signed_in(&router, "bare_staff", true, false).await;
        Fixture {
            router,
            root,
            staff,
        }
    })
    .await
}

/// `(key, columns wide)` of every default widget in the catalog, in order.
async fn defaults_in(router: &axum::Router, who: &Browser) -> Vec<(String, u64)> {
    let r = who.get(router, "/admin/api/dashboard/catalog").await;
    assert_eq!(r.status.as_u16(), 200, "{}", r.raw);
    r.body
        .as_array()
        .expect("a catalog is an array")
        .iter()
        .filter(|e| e["key"].as_str().is_some_and(|k| k.starts_with("default_")))
        .map(|e: &Value| {
            (
                e["key"].as_str().unwrap().to_string(),
                e["default_span"]["cols"].as_u64().unwrap(),
            )
        })
        .collect()
}

#[tokio::test]
async fn a_widget_whose_source_is_missing_is_not_on_the_dashboard() {
    let fx = boot().await;
    let shown = defaults_in(&fx.router, &fx.root).await;
    let keys: Vec<&str> = shown.iter().map(|(k, _)| k.as_str()).collect();
    assert_eq!(
        keys,
        [
            "default_models",
            "default_users",
            "default_sessions",
            "default_signups",
            "default_models_by_plugin",
            "default_migrations",
            "default_recent_signups",
            "default_active_staff",
            "default_database",
        ],
        "no audit trail and no stored files, so neither the audit widgets nor the files card"
    );
}

#[tokio::test]
async fn the_widgets_left_on_a_row_share_it_with_no_hole() {
    let fx = boot().await;
    let cols: Vec<u64> = defaults_in(&fx.router, &fx.root)
        .await
        .into_iter()
        .map(|(_, c)| c)
        .collect();
    // Figures: three cards, 4 each. Charts: 6, 3, 3. Lists: one, so all 12. Facts: two, 6 each.
    assert_eq!(cols, [4, 4, 4, 6, 3, 3, 12, 6, 6]);
}

#[tokio::test]
async fn staff_who_are_not_superusers_lose_the_two_superuser_widgets() {
    let fx = boot().await;
    // No permissions plugin here, so every staff user may read users and sessions; the migrations
    // gauge and the database card are a superuser's.
    let keys: Vec<String> = defaults_in(&fx.router, &fx.staff)
        .await
        .into_iter()
        .map(|(k, _)| k)
        .collect();
    assert!(
        !keys.contains(&"default_migrations".to_string()),
        "{keys:?}"
    );
    assert!(!keys.contains(&"default_database".to_string()), "{keys:?}");
    assert!(keys.contains(&"default_users".to_string()), "{keys:?}");
}

#[tokio::test]
async fn naming_a_widget_with_no_source_leaves_it_out_and_keeps_the_rest() {
    let fx = boot().await;
    // The developer asked for the audit card in an app that has no audit trail: it is left out (and
    // a warning is logged at boot), not an error and not a card of zeros.
    let router = AdminPlugin::default()
        .default_widgets([defaults::audit_today(), defaults::models()])
        .routes();
    let shown = defaults_in(&router, &fx.root).await;
    assert_eq!(shown, [("default_models".to_string(), 12)]);
}
