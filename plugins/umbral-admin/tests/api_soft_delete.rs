//! Soft delete on the Data API: the trash view, restore, and permanent delete.
//!
//! These behaviours were once pinned through the template admin's pages. The
//! single-page admin reaches them through `?trash=1` on the list, the action
//! runner, and `DELETE /api/models/{table}/{id}`, so that is what is pinned here,
//! on real rows:
//!
//! - a soft-deleted row leaves the default list and shows in the trash view;
//! - deleting on a soft-delete model moves the row to the trash (the row stays in
//!   the table, stamped `deleted_at`), whichever way the delete is made;
//! - the trash view offers restore and delete-permanently, and not edit or delete;
//! - restoring clears `deleted_at` and the row returns to the default list;
//! - deleting permanently removes the row from the table for good;
//! - a model that is not soft-delete has no trash: `?trash=1` is ignored and the
//!   trash actions do not exist.

#![allow(dead_code)]

mod api_support;

use api_support::{Browser, Reply, signed_in, sqlite_pool};
use axum::http::Method;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::OnceCell;

use umbral_admin::{Action, AdminModel, AdminPlugin};
use umbral_auth::{AuthPlugin, AuthUser};
use umbral_sessions::SessionsPlugin;

#[derive(Debug, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(soft_delete, table = "sdapi_note")]
struct SdNote {
    id: i64,
    #[umbral(string)]
    title: String,
    deleted_at: Option<DateTime<Utc>>,
}

#[derive(Debug, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "sdapi_tag")]
struct SdTag {
    id: i64,
    #[umbral(string)]
    name: String,
}

struct Fixture {
    router: axum::Router,
    staff: Browser,
}

static BOOT: OnceCell<Fixture> = OnceCell::const_new();

async fn boot() -> &'static Fixture {
    BOOT.get_or_init(|| async {
        let settings = umbral::Settings::from_env().expect("settings");
        let pool = sqlite_pool("api_soft_delete").await;
        let app = umbral::App::builder()
            .settings(settings)
            .database("default", pool)
            .plugin(AuthPlugin::<AuthUser>::default())
            .plugin(SessionsPlugin::default().without_auto_layer())
            .plugin(
                AdminPlugin::default()
                    .register(
                        AdminModel::new("sdapi_note")
                            .list_display(&["title"])
                            .actions(vec![Action::delete_selected()]),
                    )
                    .register(AdminModel::new("sdapi_tag").list_display(&["name"])),
            )
            .model::<SdNote>()
            .model::<SdTag>()
            .build()
            .expect("App::build");
        umbral::migrate::create_tables_for_tests()
            .await
            .expect("create the test schema");
        let router = app.into_router();
        let staff = signed_in(&router, "sdapi_staff", true, true).await;
        Fixture { router, staff }
    })
    .await
}

/// Insert one note and return its id. Every test uses its own titles, so tests that
/// share the table never see each other's rows.
async fn insert_note(title: &str) -> i64 {
    boot().await;
    sqlx::query("INSERT INTO sdapi_note (title) VALUES (?)")
        .bind(title)
        .execute(&umbral::db::pool())
        .await
        .expect("insert note")
        .last_insert_rowid()
}

/// `deleted_at` of a note: `None` when there is no such row, `Some(None)` when it is
/// live, `Some(Some(_))` when it is in the trash.
async fn deleted_at(id: i64) -> Option<Option<String>> {
    boot().await;
    sqlx::query_scalar::<_, Option<String>>("SELECT deleted_at FROM sdapi_note WHERE id = ?")
        .bind(id)
        .fetch_optional(&umbral::db::pool())
        .await
        .expect("read deleted_at")
}

async fn list(table: &str, query: &str) -> Reply {
    let f = boot().await;
    let r = f
        .staff
        .get(&f.router, &format!("/admin/api/models/{table}{query}"))
        .await;
    assert_eq!(r.status.as_u16(), 200, "list {table}{query}: {}", r.raw);
    r
}

async fn schema(table: &str) -> Reply {
    let f = boot().await;
    let r = f
        .staff
        .get(&f.router, &format!("/admin/api/models/{table}/schema"))
        .await;
    assert_eq!(r.status.as_u16(), 200, "schema {table}: {}", r.raw);
    r
}

async fn run(table: &str, key: &str, body: Value) -> Reply {
    let f = boot().await;
    f.staff
        .send(
            &f.router,
            Method::POST,
            &format!("/admin/api/models/{table}/actions/{key}"),
            Some(body),
        )
        .await
}

/// The value of `column` for every row a list answered with.
fn column(r: &Reply, column: &str) -> Vec<String> {
    r.body["rows"]
        .as_array()
        .unwrap_or_else(|| panic!("no `rows` array: {}", r.raw))
        .iter()
        .filter_map(|row| row[column].as_str().map(str::to_string))
        .collect()
}

/// The actions a list offers on one row.
fn row_actions(r: &Reply, id: i64) -> Vec<String> {
    r.body["row_actions"][id.to_string()]
        .as_array()
        .unwrap_or_else(|| panic!("no row actions for {id}: {}", r.raw))
        .iter()
        .filter_map(|k| k.as_str().map(str::to_string))
        .collect()
}

/// The keys of the actions a model's schema describes.
fn schema_action_keys(r: &Reply) -> Vec<String> {
    r.body["actions"]
        .as_array()
        .unwrap_or_else(|| panic!("no `actions` array: {}", r.raw))
        .iter()
        .filter_map(|a| a["key"].as_str().map(str::to_string))
        .collect()
}

#[tokio::test]
async fn a_soft_deleted_row_leaves_the_list_and_shows_in_the_trash() {
    let id = insert_note("Alpha note").await;

    let r = run("sdapi_note", "delete_selected", json!({ "ids": [id] })).await;
    assert_eq!(r.status.as_u16(), 200, "{}", r.raw);

    let live = list("sdapi_note", "").await;
    assert!(
        !column(&live, "title").contains(&"Alpha note".to_string()),
        "a trashed row must not be in the default list: {}",
        live.raw
    );
    assert_eq!(live.body["trash"], false);
    assert_eq!(live.body["soft_delete"], true);

    let trash = list("sdapi_note", "?trash=1").await;
    assert!(
        column(&trash, "title").contains(&"Alpha note".to_string()),
        "the trash view lists the row: {}",
        trash.raw
    );
    assert_eq!(trash.body["trash"], true);

    // In the trash a row can be looked at or removed for good, not edited or
    // deleted again, and the developer's own `delete_selected` is not offered.
    let actions = row_actions(&trash, id);
    assert!(actions.contains(&"view".to_string()), "{actions:?}");
    assert!(
        actions.contains(&"delete_permanently".to_string()),
        "{actions:?}"
    );
    for gone in ["edit", "delete", "delete_selected"] {
        assert!(
            !actions.contains(&gone.to_string()),
            "{gone} must not be offered in the trash: {actions:?}"
        );
    }
}

#[tokio::test]
async fn the_schema_offers_the_trash_actions_only_to_a_soft_delete_model() {
    let note = schema("sdapi_note").await;
    assert_eq!(note.body["soft_delete"], true);
    let keys = schema_action_keys(&note);
    for key in ["restore_selected", "delete_permanently"] {
        assert!(keys.contains(&key.to_string()), "{key} missing: {keys:?}");
    }

    let tag = schema("sdapi_tag").await;
    assert_eq!(tag.body["soft_delete"], false);
    let keys = schema_action_keys(&tag);
    for key in ["restore_selected", "delete_permanently"] {
        assert!(
            !keys.contains(&key.to_string()),
            "{key} must not exist on a model that is not soft-delete: {keys:?}"
        );
    }
}

#[tokio::test]
async fn deleting_with_the_configured_action_moves_the_row_to_the_trash() {
    let id = insert_note("Beta note").await;
    assert_eq!(deleted_at(id).await, Some(None), "starts live");

    let r = run("sdapi_note", "delete_selected", json!({ "ids": [id] })).await;
    assert_eq!(r.status.as_u16(), 200, "{}", r.raw);

    // Still in the table, now stamped: moved to the trash, not removed.
    match deleted_at(id).await {
        Some(Some(_)) => {}
        other => panic!("expected the row present with deleted_at set, got {other:?}"),
    }
}

#[tokio::test]
async fn the_built_in_delete_and_the_record_route_move_the_row_to_the_trash() {
    let via_action = insert_note("Built-in note").await;
    let r = run("sdapi_note", "delete", json!({ "ids": [via_action] })).await;
    assert_eq!(r.status.as_u16(), 200, "{}", r.raw);
    assert!(
        matches!(deleted_at(via_action).await, Some(Some(_))),
        "the built-in delete must trash the row, not remove it"
    );

    let via_route = insert_note("Route note").await;
    let f = boot().await;
    let r = f
        .staff
        .send(
            &f.router,
            Method::DELETE,
            &format!("/admin/api/models/sdapi_note/{via_route}"),
            None,
        )
        .await;
    assert_eq!(r.status.as_u16(), 204, "{}", r.raw);
    assert!(
        matches!(deleted_at(via_route).await, Some(Some(_))),
        "DELETE on the record must trash it, not remove it"
    );
}

#[tokio::test]
async fn restoring_clears_deleted_at_and_the_row_returns_to_the_list() {
    let id = insert_note("Gamma note").await;
    run("sdapi_note", "delete_selected", json!({ "ids": [id] })).await;
    assert!(matches!(deleted_at(id).await, Some(Some(_))), "trashed");

    let r = run("sdapi_note", "restore_selected", json!({ "ids": [id] })).await;
    assert_eq!(r.status.as_u16(), 200, "{}", r.raw);
    assert_eq!(deleted_at(id).await, Some(None), "deleted_at cleared");

    let live = list("sdapi_note", "").await;
    assert!(
        column(&live, "title").contains(&"Gamma note".to_string()),
        "the restored row is in the default list again: {}",
        live.raw
    );
    let trash = list("sdapi_note", "?trash=1").await;
    assert!(
        !column(&trash, "title").contains(&"Gamma note".to_string()),
        "and no longer in the trash: {}",
        trash.raw
    );
}

#[tokio::test]
async fn deleting_permanently_removes_the_row_for_good() {
    let id = insert_note("Delta note").await;
    run("sdapi_note", "delete_selected", json!({ "ids": [id] })).await;
    assert!(
        matches!(deleted_at(id).await, Some(Some(_))),
        "in the trash"
    );

    let r = run("sdapi_note", "delete_permanently", json!({ "ids": [id] })).await;
    assert_eq!(r.status.as_u16(), 200, "{}", r.raw);

    // Gone from the table itself, so not even the trash has it.
    assert_eq!(deleted_at(id).await, None, "the row was removed for good");
    let trash = list("sdapi_note", "?trash=1").await;
    assert!(
        !column(&trash, "title").contains(&"Delta note".to_string()),
        "{}",
        trash.raw
    );
}

#[tokio::test]
async fn a_model_that_is_not_soft_delete_has_no_trash() {
    boot().await;
    sqlx::query("INSERT INTO sdapi_tag (name) VALUES ('rust')")
        .execute(&umbral::db::pool())
        .await
        .expect("seed tag");

    // `?trash=1` is ignored: the list is the ordinary one and says so.
    let r = list("sdapi_tag", "?trash=1").await;
    assert_eq!(r.body["trash"], false, "{}", r.raw);
    assert_eq!(r.body["soft_delete"], false, "{}", r.raw);
    assert!(
        column(&r, "name").contains(&"rust".to_string()),
        "the ordinary list is still served: {}",
        r.raw
    );

    // And there is no restore to run.
    let r = run("sdapi_tag", "restore_selected", json!({ "ids": [1] })).await;
    assert_eq!(r.status.as_u16(), 404, "{}", r.raw);
}
