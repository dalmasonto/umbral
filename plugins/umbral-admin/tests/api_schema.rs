//! `GET <admin base>/api/models/{table}/schema` — everything the SPA needs to
//! render a model's changelist and its create/edit form WITHOUT inventing
//! anything: each field's type, editor kind and widget, flags, choices and
//! relation, plus the list configuration, inlines and actions the developer
//! declared.
//!
//! The schema is derived from the same `ModelMeta` / `AdminModel` the
//! template admin's forms are built from, and it advertises exactly the
//! columns a row can contain: a `#[umbral(secret)]` column is never listed.

mod api_support;

use api_support::{get, session_cookie, sqlite_pool};
use serde::{Deserialize, Serialize};
use tokio::sync::OnceCell;

use umbral::orm::ForeignKey;
use umbral_admin::{Action, AdminModel, AdminPlugin, InlineModel};
use umbral_auth::{AuthPlugin, AuthUser};
use umbral_sessions::SessionsPlugin;

#[derive(Debug, Clone, Copy, PartialEq, Eq, umbral::orm::Choices)]
enum SchStatus {
    #[umbral(label = "Draft", tone = "muted", icon = "pencil")]
    Draft,
    #[umbral(label = "Live", tone = "success", icon = "check-circle")]
    Live,
}

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "schauthor")]
struct SchAuthor {
    id: i64,
    name: String,
}

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "schpost", display = "Schema posts", icon = "file-text")]
struct SchPost {
    id: i64,
    #[umbral(max_length = 120, help = "Shown in lists")]
    title: String,
    #[umbral(widget = "markdown")]
    body: String,
    subtitle: Option<String>,
    published: bool,
    views: i64,
    #[umbral(choices)]
    status: SchStatus,
    author: Option<ForeignKey<SchAuthor>>,
    #[umbral(secret)]
    api_token: String,
    #[umbral(noedit)]
    slug: String,
}

#[derive(Debug, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "schcomment")]
struct SchComment {
    id: i64,
    post: ForeignKey<SchPost>,
    text: String,
}

struct Cookies {
    staff: String,
    plain: String,
}

static BOOT: OnceCell<(axum::Router, Cookies)> = OnceCell::const_new();

async fn boot() -> &'static (axum::Router, Cookies) {
    BOOT.get_or_init(|| async {
        let settings = umbral::Settings::from_env().expect("settings");
        let pool = sqlite_pool("api_schema").await;
        let post_admin = AdminModel::new("schpost")
            .label("Posts")
            .list_display(&["title", "status", "published", "views"])
            .list_filter(&["status", "published"])
            .search_fields(&["title", "body"])
            .ordering(&["-views"])
            .list_per_page(10)
            .readonly_fields(&["views"])
            .actions(vec![Action::delete_selected()])
            .inlines(vec![InlineModel::new("schcomment", "post", &["text"])]);
        let app = umbral::App::builder()
            .settings(settings)
            .database("default", pool)
            .plugin(AuthPlugin::<AuthUser>::default())
            .plugin(SessionsPlugin::default().without_auto_layer())
            .plugin(AdminPlugin::default().register_for("app", post_admin))
            .model::<SchAuthor>()
            .model::<SchPost>()
            .model::<SchComment>()
            .build()
            .expect("App::build");
        umbral::migrate::create_tables_for_tests()
            .await
            .expect("create the test schema");
        let staff = session_cookie("sch_staff", true, false).await;
        let plain = session_cookie("sch_plain", false, false).await;
        (app.into_router(), Cookies { staff, plain })
    })
    .await
}

const SCHEMA: &str = "/admin/api/models/schpost/schema";

/// The schema body of a 200 JSON reply (asserted before any indexing).
async fn schema() -> serde_json::Value {
    let (router, cookies) = boot().await;
    let r = get(router, SCHEMA, Some(&cookies.staff)).await;
    assert_eq!(r.status.as_u16(), 200, "schema status; body: {}", r.raw);
    assert!(r.is_json(), "schema must be JSON; body: {}", r.raw);
    r.body
}

fn field<'a>(schema: &'a serde_json::Value, name: &str) -> &'a serde_json::Value {
    schema["fields"]
        .as_array()
        .unwrap_or_else(|| panic!("schema has no `fields` array: {schema}"))
        .iter()
        .find(|f| f["name"] == name)
        .unwrap_or_else(|| panic!("no field `{name}` in schema: {schema}"))
}

#[tokio::test]
async fn schema_without_a_session_is_a_json_401() {
    let (router, _) = boot().await;

    let r = get(router, SCHEMA, None).await;

    assert_eq!(r.status.as_u16(), 401, "body: {}", r.raw);
    assert!(r.is_json());
    assert_eq!(r.body["error"]["code"], "unauthenticated");
}

#[tokio::test]
async fn schema_for_a_non_staff_user_is_a_json_403() {
    let (router, cookies) = boot().await;

    let r = get(router, SCHEMA, Some(&cookies.plain)).await;

    assert_eq!(r.status.as_u16(), 403, "body: {}", r.raw);
    assert!(r.is_json());
    assert_eq!(r.body["error"]["code"], "forbidden");
}

#[tokio::test]
async fn schema_for_an_unknown_model_is_a_json_404() {
    let (router, cookies) = boot().await;

    let r = get(
        router,
        "/admin/api/models/no_such_model/schema",
        Some(&cookies.staff),
    )
    .await;

    assert_eq!(r.status.as_u16(), 404, "body: {}", r.raw);
    assert!(r.is_json());
    assert_eq!(r.body["error"]["code"], "not_found");
}

#[tokio::test]
async fn schema_identifies_the_model_and_what_the_viewer_may_do() {
    let s = schema().await;

    assert_eq!(s["table"], "schpost");
    assert_eq!(s["plugin"], "app");
    assert_eq!(s["label"], "Posts", "the registered AdminModel label wins");
    assert_eq!(
        s["label_singular"], "Post",
        "the registration declared the plural \"Posts\", so one record is its singular and the \
         two cannot disagree (the model's display name, \"Schema posts\", is not consulted)"
    );
    assert_eq!(s["pk"], "id");
    assert_eq!(s["soft_delete"], false);
    assert_eq!(
        s["audited"], false,
        "not `#[umbral(audited)]`, so the audit log holds nothing for it"
    );
    // No PermissionsPlugin is mounted, so staff may do everything.
    assert_eq!(s["perms"]["view"], true);
    assert_eq!(s["perms"]["add"], true);
    assert_eq!(s["perms"]["change"], true);
    assert_eq!(s["perms"]["delete"], true);
}

#[tokio::test]
async fn schema_fields_carry_type_editor_kind_widget_and_flags() {
    let s = schema().await;

    let id = field(&s, "id");
    assert_eq!(id["type"], "bigint");
    assert_eq!(id["readonly"], true, "the primary key is never editable");
    assert_eq!(
        id["readonly_on_create"], true,
        "the primary key is server-assigned on a create too"
    );
    assert_eq!(id["in_form"], false, "the primary key is not on the form");

    let title = field(&s, "title");
    assert_eq!(title["label"], "Title");
    assert_eq!(title["type"], "text");
    assert_eq!(
        title["kind"], "text",
        "a bounded text column is a single-line input"
    );
    assert_eq!(title["nullable"], false);
    assert_eq!(title["required"], true);
    assert_eq!(
        title["readonly_on_create"], false,
        "an ordinary column is writable on a create"
    );
    assert_eq!(title["max_length"], 120);
    assert_eq!(title["help"], "Shown in lists");
    assert_eq!(title["in_form"], true);
    assert_eq!(title["sortable"], true);
    assert_eq!(title["searchable"], true);

    let body = field(&s, "body");
    assert_eq!(body["kind"], "markdown");
    assert_eq!(
        body["widget"], "markdown",
        "the widget name reaches the client"
    );

    let subtitle = field(&s, "subtitle");
    assert_eq!(subtitle["nullable"], true);
    assert_eq!(subtitle["required"], false);

    let published = field(&s, "published");
    assert_eq!(published["type"], "boolean");
    assert_eq!(published["kind"], "bool");
    assert_eq!(
        published["required"], false,
        "an unchecked box is a value (false), so a boolean is never 'required'"
    );

    let views = field(&s, "views");
    assert_eq!(views["type"], "bigint");
    assert_eq!(
        views["readonly"], true,
        "AdminModel::readonly_fields applies"
    );
    assert_eq!(
        views["readonly_on_create"], true,
        "a configured readonly field is read-only on a create too"
    );
    assert_eq!(
        views["in_form"], true,
        "a readonly field is shown, disabled"
    );

    let slug = field(&s, "slug");
    assert_eq!(
        slug["readonly"], true,
        "#[umbral(noedit)] is readonly in the admin once the record exists"
    );
    assert_eq!(
        slug["readonly_on_create"], false,
        "#[umbral(noedit)] is a value supplied when the record is created (gaps8 #87)"
    );
    assert_eq!(
        slug["required"], true,
        "a NOT NULL noedit column is required on the create form"
    );
}

#[tokio::test]
async fn schema_describes_choices_and_relations() {
    let s = schema().await;

    let status = field(&s, "status");
    assert_eq!(status["kind"], "select");
    let labels: Vec<&str> = status["choices"]
        .as_array()
        .expect("choices array")
        .iter()
        .map(|c| c["label"].as_str().expect("choice label"))
        .collect();
    assert_eq!(labels, vec!["Draft", "Live"]);
    for c in status["choices"].as_array().unwrap() {
        assert!(
            c["value"].as_str().is_some_and(|v| !v.is_empty()),
            "every choice has a value to submit: {status}"
        );
    }

    let author = field(&s, "author");
    assert_eq!(author["type"], "fk");
    assert_eq!(author["nullable"], true);
    assert_eq!(author["relation"]["kind"], "fk");
    assert_eq!(
        author["relation"]["table"], "schauthor",
        "the client needs the related table to fetch options for the picker"
    );

    assert!(
        field(&s, "title")["relation"].is_null(),
        "a plain column has no relation"
    );
}

#[tokio::test]
async fn schema_never_lists_a_secret_column() {
    let s = schema().await;

    let names: Vec<&str> = s["fields"]
        .as_array()
        .expect("fields array")
        .iter()
        .map(|f| f["name"].as_str().expect("field name"))
        .collect();
    assert!(
        !names.contains(&"api_token"),
        "a secret column is never serialized to a client, so it must not be advertised either: {names:?}"
    );
    assert!(names.contains(&"title"), "{names:?}");
}

#[tokio::test]
async fn schema_list_config_reflects_the_admin_model() {
    let s = schema().await;

    let list = &s["list"];
    assert_eq!(
        list["display"],
        serde_json::json!(["title", "status", "published", "views"])
    );
    assert_eq!(list["filters"], serde_json::json!(["status", "published"]));
    assert_eq!(list["search_fields"], serde_json::json!(["title", "body"]));
    assert_eq!(list["ordering"], serde_json::json!(["-views"]));
    assert_eq!(list["per_page"], 10);
}

#[tokio::test]
async fn schema_lists_inlines_and_actions() {
    let s = schema().await;

    let inlines = s["inlines"].as_array().expect("inlines array");
    assert_eq!(inlines.len(), 1, "{s}");
    assert_eq!(inlines[0]["model"], "schcomment");
    assert_eq!(inlines[0]["fk_field"], "post");
    // Full field entries (the shape of the schema's own `fields`), so a client
    // renders a child row without fetching the child's schema.
    let child_fields = inlines[0]["fields"].as_array().expect("inline fields");
    assert_eq!(child_fields.len(), 1, "{s}");
    assert_eq!(child_fields[0]["name"], "text");
    assert!(child_fields[0]["kind"].is_string(), "{s}");
    assert_eq!(child_fields[0]["required"], true);
    // The heading is the plural the sidebar and the reverse relation use for
    // this model; the singular rides alongside for "Add another ..." copy.
    assert_eq!(inlines[0]["label"], "Sch comments", "{s}");
    assert_eq!(inlines[0]["label_singular"], "Sch comment");
    assert_eq!(
        inlines[0]["perms"],
        serde_json::json!({ "add": true, "change": true, "delete": true })
    );
    assert_eq!(inlines[0]["kind"], "tabular");
    assert_eq!(inlines[0]["extra"], 1);
    assert_eq!(inlines[0]["can_delete"], true);

    let actions = s["actions"].as_array().expect("actions array");
    let delete = actions
        .iter()
        .find(|a| a["key"] == "delete_selected")
        .unwrap_or_else(|| panic!("no delete_selected action: {s}"));
    assert_eq!(delete["scope"], "bulk");
    assert_eq!(delete["variant"], "danger");
    assert!(
        delete["confirm"].as_str().is_some_and(|c| !c.is_empty()),
        "a destructive action carries its confirmation text: {delete}"
    );
    assert_eq!(delete["builtin"], false);
    assert!(
        delete.get("permission").is_some_and(|p| p.is_null()),
        "a descriptor always carries `permission` (null when the developer set none): {delete}"
    );

    // The built-in row actions render beside the custom ones, uniformly.
    let builtin: Vec<&str> = actions
        .iter()
        .filter(|a| a["builtin"] == true)
        .map(|a| a["key"].as_str().expect("action key"))
        .collect();
    assert_eq!(builtin, vec!["view", "edit", "delete"], "{s}");
    let row_delete = actions
        .iter()
        .find(|a| a["key"] == "delete")
        .expect("built-in delete");
    assert_eq!(row_delete["scope"], "row");
    assert_eq!(row_delete["variant"], "danger");
    assert!(
        row_delete["confirm"]
            .as_str()
            .is_some_and(|c| !c.is_empty()),
        "{row_delete}"
    );
}
