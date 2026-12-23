#![allow(dead_code)]
//! Inline rows on the TEMPLATE admin's form: the child model's own permissions,
//! and `InlineModel::can_delete(false)`, enforced on the server.
//!
//! The parent's change form saves its inline rows in the same transaction. A
//! row is a write to a DIFFERENT model, so the child model's permission applies
//! to it (insert → `add`, update → `change`, delete → `delete`), on top of the
//! parent's `change`. One denied row refuses the whole save and writes nothing,
//! the parent edit included. Likewise a posted `…-DELETE` against an inline
//! declared `can_delete(false)` must not be honoured just because the form
//! never rendered the checkbox: the form is client input.
//!
//! The same rules hold for the JSON API (see `api_records_inlines_permissions`
//! and `api_records_inlines_locked`); this file proves the template path.

mod api_support;

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use http_body_util::BodyExt;
use serde::{Deserialize, Serialize};
use tokio::sync::OnceCell;
use tower::ServiceExt;

use api_support::{grant_perm, session_cookie, sqlite_pool};
use umbral::orm::ForeignKey;
use umbral_admin::{AdminModel, AdminPlugin, InlineModel};
use umbral_auth::{AuthPlugin, AuthUser};
use umbral_permissions::PermissionsPlugin;
use umbral_sessions::SessionsPlugin;

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "tipparent")]
struct TipParent {
    id: i64,
    title: String,
}

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "tipfrozen")]
struct TipFrozen {
    id: i64,
    title: String,
}

/// One child model under two parents: `TipParent` lets its rows be deleted,
/// `TipFrozen` declares its inline `can_delete(false)`.
#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "tipline")]
struct TipLine {
    id: i64,
    parent: Option<ForeignKey<TipParent>>,
    frozen: Option<ForeignKey<TipFrozen>>,
    text: String,
    rating: i64,
}

struct Fixture {
    router: axum::Router,
    full: String,
    no_add: String,
    no_change: String,
    no_delete: String,
    blind: String,
    superuser: String,
}

static BOOT: OnceCell<Fixture> = OnceCell::const_new();

async fn boot() -> &'static Fixture {
    BOOT.get_or_init(|| async {
        let settings = umbral::Settings::from_env().expect("settings");
        let pool = sqlite_pool("inlines_permissions").await;
        let parent = AdminModel::new("tipparent").inlines(vec![InlineModel::new(
            "tipline",
            "parent",
            &["text", "rating"],
        )]);
        let frozen = AdminModel::new("tipfrozen").inlines(vec![
            InlineModel::new("tipline", "frozen", &["text", "rating"]).can_delete(false),
        ]);
        let app = umbral::App::builder()
            .settings(settings)
            .database("default", pool)
            .plugin(AuthPlugin::<AuthUser>::default())
            .plugin(SessionsPlugin::default().without_auto_layer())
            .plugin(PermissionsPlugin)
            .plugin(AdminPlugin::default().register(parent).register(frozen))
            .model::<TipParent>()
            .model::<TipFrozen>()
            .model::<TipLine>()
            .build()
            .expect("App::build");

        let migration_dir = tempfile::tempdir().expect("migration dir");
        let migration_dir_path = migration_dir.path().to_path_buf();
        std::mem::forget(migration_dir);
        umbral::migrate::make_in(&migration_dir_path)
            .await
            .expect("make migrations");
        umbral::migrate::run_in(&migration_dir_path)
            .await
            .expect("run migrations");
        umbral_permissions::seed_standard_permissions_for_tests()
            .await
            .expect("seed standard permissions");
        let router = app.into_router();

        let pool = umbral::db::pool();
        let full = session_cookie("tip_full", true, false).await;
        let no_add = session_cookie("tip_no_add", true, false).await;
        let no_change = session_cookie("tip_no_change", true, false).await;
        let no_delete = session_cookie("tip_no_delete", true, false).await;
        let blind = session_cookie("tip_blind", true, false).await;
        let superuser = session_cookie("tip_super", true, true).await;

        for (user, child_verbs) in [
            ("tip_full", &["view", "add", "change", "delete"][..]),
            ("tip_no_add", &["view", "change", "delete"][..]),
            ("tip_no_change", &["view", "add", "delete"][..]),
            ("tip_no_delete", &["view", "add", "change"][..]),
            ("tip_blind", &[][..]),
        ] {
            let id: i64 = sqlx::query_scalar("SELECT id FROM auth_user WHERE username = ?")
                .bind(user)
                .fetch_one(&pool)
                .await
                .expect("user id");
            for verb in ["view", "change"] {
                grant_perm(&pool, id, "app", verb, "tipparent").await;
            }
            for verb in child_verbs {
                grant_perm(&pool, id, "app", verb, "tipline").await;
            }
        }

        Fixture {
            router,
            full,
            no_add,
            no_change,
            no_delete,
            blind,
            superuser,
        }
    })
    .await
}

async fn seed_parent(title: &str) -> i64 {
    boot().await;
    sqlx::query("INSERT INTO tipparent (title) VALUES (?)")
        .bind(title)
        .execute(&umbral::db::pool())
        .await
        .expect("seed parent")
        .last_insert_rowid()
}

async fn seed_frozen(title: &str) -> i64 {
    boot().await;
    sqlx::query("INSERT INTO tipfrozen (title) VALUES (?)")
        .bind(title)
        .execute(&umbral::db::pool())
        .await
        .expect("seed frozen parent")
        .last_insert_rowid()
}

async fn seed_line(column: &str, parent: i64, text: &str, rating: i64) -> i64 {
    boot().await;
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "INSERT INTO tipline ({column}, text, rating) VALUES (?, ?, ?)"
    )))
    .bind(parent)
    .bind(text)
    .bind(rating)
    .execute(&umbral::db::pool())
    .await
    .expect("seed line")
    .last_insert_rowid()
}

async fn title_of(table: &str, id: i64) -> String {
    boot().await;
    sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT title FROM {table} WHERE id = ?"
    )))
    .bind(id)
    .fetch_one(&umbral::db::pool())
    .await
    .expect("read title")
}

async fn line(id: i64) -> Option<(String, i64)> {
    boot().await;
    sqlx::query_as("SELECT text, rating FROM tipline WHERE id = ?")
        .bind(id)
        .fetch_optional(&umbral::db::pool())
        .await
        .expect("read line")
}

async fn lines_of(column: &str, parent: i64) -> i64 {
    boot().await;
    sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT COUNT(*) FROM tipline WHERE {column} = ?"
    )))
    .bind(parent)
    .fetch_one(&umbral::db::pool())
    .await
    .expect("count lines")
}

/// POST the change form of `table/id` the way a browser does.
async fn post_form(cookie: &str, table: &str, id: i64, pairs: &[(&str, &str)]) -> StatusCode {
    let f = boot().await;
    let body = serde_urlencoded::to_string(pairs).expect("form body");
    let resp = f
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(format!("/admin/{table}/{id}/edit"))
                .header(header::COOKIE, cookie)
                .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
                .body(Body::from(body))
                .expect("request"),
        )
        .await
        .expect("oneshot");
    let status = resp.status();
    // Drain the body so the connection is released.
    let _ = resp.into_body().collect().await;
    status
}

/// A save that was refused: a client error (the form comes back with its
/// message), never a redirect to success and never a server error.
fn assert_refused(status: StatusCode) {
    assert!(
        status.is_client_error(),
        "the save must be refused with a client error, got {status}"
    );
}

#[tokio::test]
async fn a_user_without_add_on_the_child_cannot_add_a_row_through_the_form() {
    let f = boot().await;
    let parent = seed_parent("tip-add").await;

    let status = post_form(
        &f.no_add,
        "tipparent",
        parent,
        &[
            ("title", "tip-add-changed"),
            ("inline-tipline-TOTAL", "1"),
            ("inline-tipline-0-id", ""),
            ("inline-tipline-0-text", "smuggled"),
            ("inline-tipline-0-rating", "1"),
        ],
    )
    .await;

    assert_refused(status);
    assert_eq!(lines_of("parent", parent).await, 0, "no row was added");
    assert_eq!(
        title_of("tipparent", parent).await,
        "tip-add",
        "the parent edit rolled back with it"
    );
}

#[tokio::test]
async fn a_user_without_change_on_the_child_cannot_edit_a_row_through_the_form() {
    let f = boot().await;
    let parent = seed_parent("tip-change").await;
    let row = seed_line("parent", parent, "original", 1).await;

    let status = post_form(
        &f.no_change,
        "tipparent",
        parent,
        &[
            ("title", "tip-change-changed"),
            ("inline-tipline-TOTAL", "1"),
            ("inline-tipline-0-id", &row.to_string()),
            ("inline-tipline-0-text", "rewritten"),
            ("inline-tipline-0-rating", "9"),
        ],
    )
    .await;

    assert_refused(status);
    assert_eq!(line(row).await, Some(("original".to_string(), 1)));
    assert_eq!(title_of("tipparent", parent).await, "tip-change");
}

#[tokio::test]
async fn a_user_without_delete_on_the_child_cannot_delete_a_row_through_the_form() {
    let f = boot().await;
    let parent = seed_parent("tip-delete").await;
    let row = seed_line("parent", parent, "keep me", 1).await;

    let status = post_form(
        &f.no_delete,
        "tipparent",
        parent,
        &[
            ("title", "tip-delete-changed"),
            ("inline-tipline-TOTAL", "1"),
            ("inline-tipline-0-id", &row.to_string()),
            ("inline-tipline-0-text", "keep me"),
            ("inline-tipline-0-rating", "1"),
            ("inline-tipline-0-DELETE", "on"),
        ],
    )
    .await;

    assert_refused(status);
    assert_eq!(line(row).await, Some(("keep me".to_string(), 1)));
    assert_eq!(title_of("tipparent", parent).await, "tip-delete");
}

#[tokio::test]
async fn a_user_with_no_permission_on_the_child_cannot_touch_its_rows() {
    let f = boot().await;
    let parent = seed_parent("tip-blind").await;
    let row = seed_line("parent", parent, "untouchable", 1).await;

    let status = post_form(
        &f.blind,
        "tipparent",
        parent,
        &[
            ("title", "tip-blind"),
            ("inline-tipline-TOTAL", "2"),
            ("inline-tipline-0-id", &row.to_string()),
            ("inline-tipline-0-text", "rewritten"),
            ("inline-tipline-0-rating", "9"),
            ("inline-tipline-1-id", ""),
            ("inline-tipline-1-text", "added"),
            ("inline-tipline-1-rating", "1"),
        ],
    )
    .await;

    assert_refused(status);
    assert_eq!(line(row).await, Some(("untouchable".to_string(), 1)));
    assert_eq!(lines_of("parent", parent).await, 1);
}

#[tokio::test]
async fn a_user_with_every_child_permission_still_does_all_three_in_one_save() {
    let f = boot().await;
    let parent = seed_parent("tip-full").await;
    let edited = seed_line("parent", parent, "before", 1).await;
    let removed = seed_line("parent", parent, "doomed", 2).await;

    let status = post_form(
        &f.full,
        "tipparent",
        parent,
        &[
            ("title", "tip-full-changed"),
            ("inline-tipline-TOTAL", "3"),
            ("inline-tipline-0-id", &edited.to_string()),
            ("inline-tipline-0-text", "after"),
            ("inline-tipline-0-rating", "5"),
            ("inline-tipline-1-id", &removed.to_string()),
            ("inline-tipline-1-text", "doomed"),
            ("inline-tipline-1-rating", "2"),
            ("inline-tipline-1-DELETE", "on"),
            ("inline-tipline-2-id", ""),
            ("inline-tipline-2-text", "brand new"),
            ("inline-tipline-2-rating", "3"),
        ],
    )
    .await;

    assert!(
        status.is_redirection() || status.is_success(),
        "a permitted save succeeds, got {status}"
    );
    assert_eq!(title_of("tipparent", parent).await, "tip-full-changed");
    assert_eq!(line(edited).await, Some(("after".to_string(), 5)));
    assert_eq!(line(removed).await, None);
    assert_eq!(lines_of("parent", parent).await, 2);
}

#[tokio::test]
async fn an_inline_that_cannot_delete_does_not_honour_a_forged_delete() {
    let f = boot().await;
    let parent = seed_frozen("tip-frozen").await;
    let row = seed_line("frozen", parent, "survives", 1).await;

    // Even a superuser: `can_delete(false)` is the developer's rule for this
    // inline, not a permission, and the form never rendered the checkbox.
    let status = post_form(
        &f.superuser,
        "tipfrozen",
        parent,
        &[
            ("title", "tip-frozen-changed"),
            ("inline-tipline-TOTAL", "1"),
            ("inline-tipline-0-id", &row.to_string()),
            ("inline-tipline-0-text", "survives"),
            ("inline-tipline-0-rating", "1"),
            ("inline-tipline-0-DELETE", "on"),
        ],
    )
    .await;

    assert_refused(status);
    assert_eq!(
        line(row).await,
        Some(("survives".to_string(), 1)),
        "the row survived the forged delete"
    );
    assert_eq!(
        title_of("tipfrozen", parent).await,
        "tip-frozen",
        "the parent edit rolled back with it"
    );
}

#[tokio::test]
async fn an_inline_that_cannot_delete_still_edits_and_adds() {
    let f = boot().await;
    let parent = seed_frozen("tip-frozen-ok").await;
    let row = seed_line("frozen", parent, "old", 1).await;

    let status = post_form(
        &f.superuser,
        "tipfrozen",
        parent,
        &[
            ("title", "tip-frozen-ok"),
            ("inline-tipline-TOTAL", "2"),
            ("inline-tipline-0-id", &row.to_string()),
            ("inline-tipline-0-text", "new"),
            ("inline-tipline-0-rating", "2"),
            ("inline-tipline-1-id", ""),
            ("inline-tipline-1-text", "added"),
            ("inline-tipline-1-rating", "3"),
        ],
    )
    .await;

    assert!(
        status.is_redirection() || status.is_success(),
        "editing and adding are not deletes, got {status}"
    );
    assert_eq!(line(row).await, Some(("new".to_string(), 2)));
    assert_eq!(lines_of("frozen", parent).await, 2);
}
