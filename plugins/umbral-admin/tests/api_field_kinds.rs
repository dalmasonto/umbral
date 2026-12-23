//! The editor kind a field reports (`kind` in the schema's `fields` and in a
//! list's `columns`).
//!
//! An explicit `widget` wins. A `String` with a `max_length` is one line
//! (`text`), or `textarea` past 255 characters. An unbounded `String` is ONE
//! LINE too, because SQL `TEXT` has no cap and "no `max_length`" says nothing
//! about length: a `username`, a `barcode` and a `keywords` column were drawn as
//! resizable boxes on the shop. It is a `textarea` only when the model declares
//! it (`#[umbral(widget = "textarea")]`) or its column is named one of
//! `description`, `body`, `content`, `notes`, `message`, `bio` or `summary`.
//!
//! `decimal` is its own kind (a decimal column holds a string and never a
//! JavaScript number); its rule is pinned where a decimal column can be built, in
//! the unit tests of `view::editor_kind`.

#![allow(dead_code)]

mod api_support;

use api_support::{Browser, signed_in, sqlite_pool};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::sync::OnceCell;

use umbral_admin::{AdminModel, AdminPlugin};
use umbral_auth::{AuthPlugin, AuthUser};
use umbral_sessions::SessionsPlugin;

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "kindrow")]
struct KindRow {
    id: i64,
    /// Capped and short: one line.
    #[umbral(max_length = 40)]
    code: String,
    /// Capped at the longest one-line length: still one line.
    #[umbral(max_length = 255)]
    headline: String,
    /// Capped past it: prose.
    #[umbral(max_length = 400)]
    blurb: String,
    /// No cap, no widget, and not a prose name: one line.
    sku: String,
    /// No cap, no widget, an ordinary field: one line (it was a resizable box).
    username: String,
    /// No cap, no widget, but named like prose: a text area.
    description: String,
    /// Close to a prose name is not a prose name: one line.
    short_description: String,
    /// On the prose-name list: a text area.
    body: String,
    /// No cap, but declared a one-line input.
    #[umbral(widget = "text")]
    name: String,
    /// Capped, but declared a text area.
    #[umbral(max_length = 40, widget = "textarea")]
    note: String,
    count: i64,
    active: bool,
}

struct Fixture {
    router: axum::Router,
    staff: Browser,
}

static BOOT: OnceCell<Fixture> = OnceCell::const_new();

async fn boot() -> &'static Fixture {
    BOOT.get_or_init(|| async {
        let settings = umbral::Settings::from_env().expect("settings");
        let pool = sqlite_pool("api_field_kinds").await;
        let app = umbral::App::builder()
            .settings(settings)
            .database("default", pool)
            .plugin(AuthPlugin::<AuthUser>::default())
            .plugin(SessionsPlugin::default().without_auto_layer())
            .plugin(
                AdminPlugin::default().register(AdminModel::new("kindrow").list_display(&[
                    "code",
                    "headline",
                    "blurb",
                    "sku",
                    "username",
                    "description",
                    "short_description",
                    "body",
                    "name",
                    "note",
                    "count",
                    "active",
                ])),
            )
            .model::<KindRow>()
            .build()
            .expect("App::build");
        umbral::migrate::create_tables_for_tests()
            .await
            .expect("create the test schema");
        let router = app.into_router();
        let staff = signed_in(&router, "kinds_staff", true, true).await;
        Fixture { router, staff }
    })
    .await
}

fn kinds_of(items: &Value) -> Vec<(String, String)> {
    items
        .as_array()
        .expect("an array")
        .iter()
        .map(|item| {
            let name = item["name"]
                .as_str()
                .or_else(|| item["key"].as_str())
                .expect("a name or a key");
            let kind = item["kind"].as_str().expect("a kind");
            (name.to_string(), kind.to_string())
        })
        .collect()
}

fn kind<'a>(kinds: &'a [(String, String)], name: &str) -> &'a str {
    kinds
        .iter()
        .find(|(n, _)| n == name)
        .map(|(_, k)| k.as_str())
        .unwrap_or_else(|| panic!("no `{name}` in {kinds:?}"))
}

fn assert_declared_kinds(kinds: &[(String, String)]) {
    assert_eq!(kind(kinds, "code"), "text", "{kinds:?}");
    assert_eq!(
        kind(kinds, "headline"),
        "text",
        "255 is still one line: {kinds:?}"
    );
    assert_eq!(
        kind(kinds, "blurb"),
        "textarea",
        "past 255 is prose: {kinds:?}"
    );
    assert_eq!(
        kind(kinds, "sku"),
        "text",
        "an unbounded String is one line unless declared or named long: {kinds:?}"
    );
    assert_eq!(
        kind(kinds, "username"),
        "text",
        "a username is an input, not a resizable box: {kinds:?}"
    );
    assert_eq!(
        kind(kinds, "description"),
        "textarea",
        "`description` is on the prose-name list: {kinds:?}"
    );
    assert_eq!(
        kind(kinds, "short_description"),
        "text",
        "the list is exact names, not a substring match: {kinds:?}"
    );
    assert_eq!(
        kind(kinds, "body"),
        "textarea",
        "`body` is on the prose-name list: {kinds:?}"
    );
    assert_eq!(
        kind(kinds, "name"),
        "text",
        "an explicit widget wins: {kinds:?}"
    );
    assert_eq!(
        kind(kinds, "note"),
        "textarea",
        "an explicit widget wins: {kinds:?}"
    );
    assert_eq!(kind(kinds, "count"), "number", "{kinds:?}");
    assert_eq!(kind(kinds, "active"), "bool", "{kinds:?}");
}

#[tokio::test]
async fn the_schema_reports_the_kind_the_declaration_implies() {
    let f = boot().await;

    let r = f
        .staff
        .get(&f.router, "/admin/api/models/kindrow/schema")
        .await;

    assert_eq!(r.status.as_u16(), 200, "body: {}", r.raw);
    assert_declared_kinds(&kinds_of(&r.body["fields"]));
}

#[tokio::test]
async fn a_list_reports_the_same_kinds_for_its_columns() {
    let f = boot().await;

    let r = f.staff.get(&f.router, "/admin/api/models/kindrow").await;

    assert_eq!(r.status.as_u16(), 200, "body: {}", r.raw);
    assert_declared_kinds(&kinds_of(&r.body["columns"]));
}
