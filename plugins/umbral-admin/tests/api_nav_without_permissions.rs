//! The baseline when `PermissionsPlugin` is not installed.
//!
//! With no permissions plugin there is nothing to grant a codename, so the admin's
//! posture is the documented staff-only one: any staff user, superuser or not, sees
//! every model and may read it. The permission-gated cases are in `api_nav.rs` and
//! `api_records_permissions.rs`, which boot a real `PermissionsPlugin`; this pins
//! the other side, so a change that made an absent plugin mean "nothing allowed"
//! (or, worse, left a gate half-applied) is caught.

#![allow(dead_code, private_interfaces)]

mod api_support;

use api_support::{Browser, signed_in, sqlite_pool};
use serde::{Deserialize, Serialize};
use tokio::sync::OnceCell;

use umbral_admin::AdminPlugin;
use umbral_auth::{AuthPlugin, AuthUser};
use umbral_sessions::SessionsPlugin;

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "nopgsecret")]
struct NopgSecret {
    id: i64,
    #[umbral(string)]
    name: String,
}

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "nopgpublic")]
struct NopgPublic {
    id: i64,
    #[umbral(string)]
    name: String,
}

struct Fixture {
    router: axum::Router,
    /// Staff, but not a superuser.
    staff: Browser,
}

static BOOT: OnceCell<Fixture> = OnceCell::const_new();

async fn boot() -> &'static Fixture {
    BOOT.get_or_init(|| async {
        let settings = umbral::Settings::from_env().expect("settings");
        let pool = sqlite_pool("api_nav_without_permissions").await;
        let app = umbral::App::builder()
            .settings(settings)
            .database("default", pool)
            .plugin(AuthPlugin::<AuthUser>::default())
            .plugin(SessionsPlugin::default().without_auto_layer())
            // No `PermissionsPlugin`.
            .plugin(AdminPlugin::default())
            .model::<NopgSecret>()
            .model::<NopgPublic>()
            .build()
            .expect("App::build");
        umbral::migrate::create_tables_for_tests()
            .await
            .expect("create the test schema");
        sqlx::query("INSERT INTO nopgsecret (name) VALUES ('s1')")
            .execute(&umbral::db::pool())
            .await
            .expect("seed");
        let router = app.into_router();
        let staff = signed_in(&router, "nopg_staff", true, false).await;
        Fixture { router, staff }
    })
    .await
}

#[tokio::test]
async fn every_model_is_in_the_nav_for_any_staff_user() {
    let f = boot().await;
    let r = f.staff.get(&f.router, "/admin/api/nav").await;
    assert_eq!(r.status.as_u16(), 200, "{}", r.raw);

    let tables: Vec<String> = r.body["apps"]
        .as_array()
        .unwrap_or_else(|| panic!("no `apps` array: {}", r.raw))
        .iter()
        .flat_map(|app| app["models"].as_array().expect("models array").iter())
        .filter_map(|m| m["table"].as_str().map(str::to_string))
        .collect();
    for table in ["nopgsecret", "nopgpublic"] {
        assert!(
            tables.contains(&table.to_string()),
            "without PermissionsPlugin `{table}` must be listed: {tables:?}"
        );
    }
}

#[tokio::test]
async fn any_staff_user_may_read_a_model() {
    let f = boot().await;
    let r = f.staff.get(&f.router, "/admin/api/models/nopgsecret").await;
    assert_eq!(r.status.as_u16(), 200, "{}", r.raw);
    assert_eq!(
        r.body["rows"].as_array().map(Vec::len),
        Some(1),
        "{}",
        r.raw
    );
}
