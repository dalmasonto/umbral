//! What the sidebar calls things: a plugin's group, and a model nobody labelled.
//!
//! A plugin states its own title (`Plugin::title`), the key in title case unless it
//! says otherwise; a model is its display name as a plural in sentence case. Each comes
//! from ONE function (`umbral::migrate::plugin_title`, `labels::model_label`), so the
//! sidebar, the record page's reverse relations and the System plugins page cannot name
//! the same thing differently. Registering a model to configure it does not rename
//! it, and an explicit `label` always wins.

#![allow(dead_code)]

mod api_support;

use api_support::{Browser, signed_in, sqlite_pool};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::sync::OnceCell;

use umbral::migrate::ModelMeta;
use umbral::plugin::Plugin;
use umbral_admin::{AdminModel, AdminPlugin};
use umbral_auth::{AuthPlugin, AuthUser};
use umbral_sessions::SessionsPlugin;

/// Discovered, never registered with the admin.
#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "nlcouponcategory")]
struct NlCouponCategory {
    id: i64,
    #[umbral(string)]
    name: String,
}

/// Registered to configure its list, with no `label(..)`.
#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "nlorderline")]
struct NlOrderLine {
    id: i64,
    #[umbral(string)]
    note: String,
}

/// A display name the developer set: the singular, which the sidebar pluralizes.
#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "nlperson", display = "Customer")]
struct NlPerson {
    id: i64,
    #[umbral(string)]
    name: String,
}

/// A word with no plural.
#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "nlstaff", display = "Staff")]
struct NlStaff {
    id: i64,
    #[umbral(string)]
    name: String,
}

/// An explicit label wins over every default.
#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "nlthing")]
struct NlThing {
    id: i64,
    #[umbral(string)]
    name: String,
}

/// An explicit icon is kept; the default is `table`.
#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "nlpinned", icon = "pin")]
struct NlPinned {
    id: i64,
    #[umbral(string)]
    name: String,
}

/// Owned by [`NlTitled`], which is not an admin registration: the sidebar finds it by
/// discovery and groups it under its plugin.
#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "nlowned")]
struct NlOwned {
    id: i64,
    #[umbral(string)]
    name: String,
}

/// A plugin whose key reads wrong in title case (`nltitled` would be "Nltitled"), so it
/// states how it is written.
struct NlTitled;

impl Plugin for NlTitled {
    fn name(&self) -> &'static str {
        "nltitled"
    }

    fn title(&self) -> String {
        "NL titled".to_string()
    }

    fn models(&self) -> Vec<ModelMeta> {
        vec![ModelMeta::for_::<NlOwned>()]
    }
}

struct Fixture {
    router: axum::Router,
    staff: Browser,
}

static BOOT: OnceCell<Fixture> = OnceCell::const_new();

async fn boot() -> &'static Fixture {
    BOOT.get_or_init(|| async {
        let settings = umbral::Settings::from_env().expect("settings");
        let pool = sqlite_pool("api_nav_labels").await;
        let app = umbral::App::builder()
            .settings(settings)
            .database("default", pool)
            .plugin(AuthPlugin::<AuthUser>::default())
            .plugin(SessionsPlugin::default().without_auto_layer())
            .plugin(NlTitled)
            .plugin(
                AdminPlugin::default()
                    .register(AdminModel::new("nlorderline").list_display(&["note"]))
                    .register(AdminModel::new("nlthing").label("Things I track")),
            )
            .model::<NlCouponCategory>()
            .model::<NlOrderLine>()
            .model::<NlPerson>()
            .model::<NlStaff>()
            .model::<NlThing>()
            .model::<NlPinned>()
            .build()
            .expect("App::build");
        umbral::migrate::create_tables_for_tests()
            .await
            .expect("create the test schema");
        let router = app.into_router();
        let staff = signed_in(&router, "nl_staff", true, true).await;
        Fixture { router, staff }
    })
    .await
}

async fn nav() -> Value {
    let f = boot().await;
    let r = f.staff.get(&f.router, "/admin/api/nav").await;
    assert_eq!(r.status.as_u16(), 200, "body: {}", r.raw);
    r.body
}

fn model<'a>(nav: &'a Value, table: &str) -> &'a Value {
    nav["apps"]
        .as_array()
        .expect("apps")
        .iter()
        .flat_map(|app| app["models"].as_array().expect("models"))
        .find(|m| m["table"] == table)
        .unwrap_or_else(|| panic!("no `{table}` in {nav}"))
}

fn group<'a>(nav: &'a Value, plugin: &str) -> &'a Value {
    nav["apps"]
        .as_array()
        .expect("apps")
        .iter()
        .find(|app| app["plugin"] == plugin)
        .unwrap_or_else(|| panic!("no `{plugin}` group in {nav}"))
}

#[tokio::test]
async fn a_model_nobody_labelled_is_its_name_as_a_plural_in_sentence_case() {
    let nav = nav().await;

    assert_eq!(
        model(&nav, "nlcouponcategory")["label"],
        "Nl coupon categories"
    );
    // `Customer` and `Staff` are display names the developer chose.
    assert_eq!(model(&nav, "nlperson")["label"], "Customers");
    assert_eq!(model(&nav, "nlstaff")["label"], "Staff");
}

#[tokio::test]
async fn registering_a_model_to_configure_it_does_not_rename_it() {
    let nav = nav().await;

    // `NlOrderLine` was registered with a list configuration and no `label(..)`:
    // it is called what a model nobody registered is called.
    assert_eq!(model(&nav, "nlorderline")["label"], "Nl order lines");
}

#[tokio::test]
async fn an_explicit_label_and_an_explicit_icon_are_kept() {
    let nav = nav().await;

    assert_eq!(model(&nav, "nlthing")["label"], "Things I track");
    assert_eq!(model(&nav, "nlpinned")["icon"], "pin");
}

#[tokio::test]
async fn the_default_icon_is_a_table() {
    let nav = nav().await;

    assert_eq!(model(&nav, "nlcouponcategory")["icon"], "table");
    assert_eq!(model(&nav, "nlorderline")["icon"], "table");
}

#[tokio::test]
async fn a_plugins_group_is_titled_from_its_key() {
    let nav = nav().await;

    assert_eq!(group(&nav, "app")["label"], "App");
    assert_eq!(group(&nav, "auth")["label"], "Auth");
    // The key stays the key: it is what a client matches on.
    assert_eq!(group(&nav, "app")["plugin"], "app");
}

/// A plugin that states a title is grouped under it, and the System plugins page writes the
/// same plugin the same way: one function answers for both, so they cannot drift.
#[tokio::test]
async fn a_plugin_that_states_its_title_is_grouped_and_listed_under_it() {
    let f = boot().await;
    let nav = nav().await;

    assert_eq!(group(&nav, "nltitled")["label"], "NL titled");
    // The key stays the key: it is what a client matches on.
    assert_eq!(group(&nav, "nltitled")["plugin"], "nltitled");

    let plugins = f.staff.get(&f.router, "/admin/api/system/plugins").await;
    assert_eq!(plugins.status.as_u16(), 200, "body: {}", plugins.raw);
    let row = plugins.body["plugins"]
        .as_array()
        .expect("plugins")
        .iter()
        .find(|p| p["name"] == "nltitled")
        .unwrap_or_else(|| panic!("no `nltitled` row in {}", plugins.raw));
    assert_eq!(row["title"], "NL titled");
}
