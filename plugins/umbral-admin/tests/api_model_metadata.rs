//! A model's own presentation metadata drives its admin, with no `AdminModel`.
//!
//! `#[umbral(list_display)]`, `#[umbral(search)]` and `#[umbral(list_filter)]` on a
//! model's fields are read by the admin when nothing registers an `AdminModel` for
//! it, so a model gets a sensible list, search and filters with zero per-model
//! wiring in `main.rs` (gaps4 #95). This used to be pinned through the template
//! changelist; here it is pinned through the schema and the list the single-page
//! admin reads:
//!
//! - the schema's list configuration is the model's declared one;
//! - the list answers with the displayed columns and no others;
//! - a search reaches only the searchable columns, never the others.

#![allow(dead_code, private_interfaces)]

mod api_support;

use api_support::{Browser, Reply, signed_in, sqlite_pool};
use serde::{Deserialize, Serialize};
use tokio::sync::OnceCell;

use umbral_admin::AdminPlugin;
use umbral_auth::{AuthPlugin, AuthUser};
use umbral_sessions::SessionsPlugin;

// Declares its presentation metadata on the model. NO `AdminModel` is registered
// for it, so the admin must read this to build the list.
#[derive(Debug, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "amd_gadget")]
struct Gadget {
    id: i64,
    #[umbral(list_display, search)]
    name: String,
    #[umbral(list_display, list_filter)]
    kind: String,
    // Neither displayed nor searched.
    secret_notes: String,
}

struct Fixture {
    router: axum::Router,
    staff: Browser,
}

static BOOT: OnceCell<Fixture> = OnceCell::const_new();

async fn boot() -> &'static Fixture {
    BOOT.get_or_init(|| async {
        let settings = umbral::Settings::from_env().expect("settings");
        let pool = sqlite_pool("api_model_metadata").await;
        let app = umbral::App::builder()
            .settings(settings)
            .database("default", pool)
            .plugin(AuthPlugin::<AuthUser>::default())
            .plugin(SessionsPlugin::default().without_auto_layer())
            // No `AdminModel::register` for `Gadget`.
            .plugin(AdminPlugin::default())
            .model::<Gadget>()
            .build()
            .expect("App::build");
        umbral::migrate::create_tables_for_tests()
            .await
            .expect("create the test schema");
        sqlx::query(
            "INSERT INTO amd_gadget (name, kind, secret_notes) VALUES \
             ('Alpha', 'tool', 'hidden'), ('Beta', 'toy', 'hidden')",
        )
        .execute(&umbral::db::pool())
        .await
        .expect("seed gadgets");
        let router = app.into_router();
        let staff = signed_in(&router, "amd_staff", true, true).await;
        Fixture { router, staff }
    })
    .await
}

async fn get(uri: &str) -> Reply {
    let f = boot().await;
    let r = f.staff.get(&f.router, uri).await;
    assert_eq!(r.status.as_u16(), 200, "GET {uri}: {}", r.raw);
    r
}

fn names(r: &Reply) -> Vec<String> {
    r.body["rows"]
        .as_array()
        .unwrap_or_else(|| panic!("no `rows` array: {}", r.raw))
        .iter()
        .filter_map(|row| row["name"].as_str().map(str::to_string))
        .collect()
}

fn strings(v: &serde_json::Value) -> Vec<String> {
    v.as_array()
        .unwrap_or_else(|| panic!("expected an array, got {v}"))
        .iter()
        .filter_map(|s| s.as_str().map(str::to_string))
        .collect()
}

#[tokio::test]
async fn the_schemas_list_configuration_is_the_models_declared_one() {
    let r = get("/admin/api/models/amd_gadget/schema").await;
    let list = &r.body["list"];

    assert_eq!(strings(&list["display"]), ["name", "kind"], "{}", r.raw);
    assert_eq!(strings(&list["search_fields"]), ["name"], "{}", r.raw);
    assert!(
        strings(&list["filters"]).contains(&"kind".to_string()),
        "kind was declared `list_filter`: {}",
        r.raw
    );
}

#[tokio::test]
async fn the_list_shows_only_the_declared_columns() {
    let r = get("/admin/api/models/amd_gadget").await;

    assert_eq!(names(&r).len(), 2, "{}", r.raw);
    for row in r.body["rows"].as_array().expect("rows") {
        assert!(
            row.get("name").is_some() && row.get("kind").is_some(),
            "{row}"
        );
        assert!(
            row.get("secret_notes").is_none(),
            "a column nobody asked to display must not be in the list: {row}"
        );
    }

    let facets: Vec<String> = r.body["facets"]
        .as_array()
        .unwrap_or_else(|| panic!("no `facets` array: {}", r.raw))
        .iter()
        .filter_map(|f| f["field"].as_str().map(str::to_string))
        .collect();
    assert_eq!(
        facets,
        ["kind"],
        "only the declared filter is offered: {}",
        r.raw
    );
}

#[tokio::test]
async fn a_search_reaches_only_the_searchable_columns() {
    assert_eq!(
        names(&get("/admin/api/models/amd_gadget?search=Alph").await),
        ["Alpha"]
    );

    // `secret_notes` holds "hidden" in every row, and was not declared searchable.
    let r = get("/admin/api/models/amd_gadget?search=hidden").await;
    assert!(
        names(&r).is_empty(),
        "a column that was not declared searchable must not match: {}",
        r.raw
    );
}
