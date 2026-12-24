//! The built-in Delete as a bulk action.
//!
//! A model that lists no actions of its own still has to be deletable a
//! selection at a time: the built-in `delete` is offered at `scope: "both"` (one
//! row from its menu, or the rows picked in the table), and the run endpoint
//! deletes exactly the rows it was sent. A model whose developer already lists
//! `Action::delete_selected()` keeps the built-in at `row`, so the bulk bar does
//! not offer two Deletes.

#![allow(dead_code)]

mod api_support;

use api_support::{Browser, Reply, signed_in, sqlite_pool};
use axum::http::Method;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::OnceCell;

use umbral_admin::{Action, AdminModel, AdminPlugin};
use umbral_auth::{AuthPlugin, AuthUser};
use umbral_sessions::SessionsPlugin;

/// No actions of its own.
#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "bdplain")]
struct BdPlain {
    id: i64,
    #[umbral(string)]
    title: String,
}

/// Lists the framework's own bulk delete.
#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "bdlisted")]
struct BdListed {
    id: i64,
    #[umbral(string)]
    title: String,
}

/// Its own table for the toast test: `BdPlain`'s test reads the whole table back, so a second
/// test seeding and deleting there at the same time would change what that one sees.
#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "bdtoast")]
struct BdToast {
    id: i64,
    #[umbral(string)]
    title: String,
}

struct Fixture {
    router: axum::Router,
    staff: Browser,
}

static BOOT: OnceCell<Fixture> = OnceCell::const_new();

async fn boot() -> &'static Fixture {
    BOOT.get_or_init(|| async {
        let settings = umbral::Settings::from_env().expect("settings");
        let pool = sqlite_pool("api_actions_builtin_delete").await;
        let app = umbral::App::builder()
            .settings(settings)
            .database("default", pool)
            .plugin(AuthPlugin::<AuthUser>::default())
            .plugin(SessionsPlugin::default().without_auto_layer())
            .plugin(
                AdminPlugin::default()
                    .register(AdminModel::new("bdplain"))
                    .register(AdminModel::new("bdtoast"))
                    .register(AdminModel::new("bdlisted").actions(vec![Action::delete_selected()])),
            )
            .model::<BdPlain>()
            .model::<BdListed>()
            .model::<BdToast>()
            .build()
            .expect("App::build");
        umbral::migrate::create_tables_for_tests()
            .await
            .expect("create the test schema");
        let router = app.into_router();
        let staff = signed_in(&router, "bd_staff", true, true).await;
        Fixture { router, staff }
    })
    .await
}

async fn delete_entry(table: &str) -> Value {
    let f = boot().await;
    let r = f
        .staff
        .get(&f.router, &format!("/admin/api/models/{table}/schema"))
        .await;
    assert_eq!(r.status.as_u16(), 200, "body: {}", r.raw);
    r.body["actions"]
        .as_array()
        .and_then(|all| all.iter().find(|a| a["key"] == "delete"))
        .unwrap_or_else(|| panic!("no built-in delete in {}", r.raw))
        .clone()
}

async fn seed(table: &str, titles: &[&str]) -> Vec<i64> {
    boot().await;
    let mut ids = Vec::new();
    for title in titles {
        let id: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
            "INSERT INTO {table} (title) VALUES (?) RETURNING id"
        )))
        .bind(title)
        .fetch_one(&umbral::db::pool())
        .await
        .expect("seed a row");
        ids.push(id);
    }
    ids
}

async fn remaining(table: &str) -> Vec<i64> {
    sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT id FROM {table} ORDER BY id"
    )))
    .fetch_all(&umbral::db::pool())
    .await
    .expect("read the rows left")
}

async fn run_delete(table: &str, ids: &[i64]) -> Reply {
    let f = boot().await;
    f.staff
        .send(
            &f.router,
            Method::POST,
            &format!("/admin/api/models/{table}/actions/delete"),
            Some(json!({ "ids": ids })),
        )
        .await
}

#[tokio::test]
async fn a_model_with_no_actions_of_its_own_offers_delete_for_a_row_and_for_a_selection() {
    let delete = delete_entry("bdplain").await;

    assert_eq!(delete["scope"], "both", "{delete}");
    assert_eq!(delete["variant"], "danger", "{delete}");
    assert_eq!(delete["requires_confirm"], true, "{delete}");
    assert_eq!(delete["builtin"], true, "{delete}");
}

#[tokio::test]
async fn the_built_in_delete_removes_the_selected_rows_and_only_those() {
    let ids = seed("bdplain", &["one", "two", "three"]).await;

    let r = run_delete("bdplain", &[ids[0], ids[2]]).await;

    assert_eq!(r.status.as_u16(), 200, "body: {}", r.raw);
    assert_eq!(r.body["matched"], 2, "{}", r.raw);
    assert_eq!(
        remaining("bdplain").await,
        vec![ids[1]],
        "the two selected rows are gone and the third stays"
    );
}

#[tokio::test]
async fn the_delete_toast_names_what_was_deleted_in_the_models_own_words() {
    let ids = seed("bdtoast", &["solo", "pair a", "pair b"]).await;

    // One row: "the <thing>".
    let one = run_delete("bdtoast", &[ids[0]]).await;
    assert_eq!(one.status.as_u16(), 200, "body: {}", one.raw);
    assert_eq!(
        one.body["result"]["message"], "Deleted the bd toast.",
        "{}",
        one.raw
    );
    assert_eq!(one.body["result"]["level"], "success", "{}", one.raw);

    // Several: the count and the plural, the nouns the confirm dialog uses.
    let two = run_delete("bdtoast", &[ids[1], ids[2]]).await;
    assert_eq!(two.status.as_u16(), 200, "body: {}", two.raw);
    assert_eq!(
        two.body["result"]["message"], "Deleted 2 bd toasts.",
        "{}",
        two.raw
    );
    assert!(
        !two.raw.contains("record(s)"),
        "the old count-of-records wording is gone: {}",
        two.raw
    );
}

#[tokio::test]
async fn a_model_that_lists_delete_selected_keeps_the_built_in_at_row_scope() {
    let delete = delete_entry("bdlisted").await;

    assert_eq!(
        delete["scope"], "row",
        "the framework's own bulk delete is already in the bar: {delete}"
    );
}
