//! gaps8 #91: `#[umbral(admin_create = false)]` refuses a create through the admin.
//!
//! `noedit` used to stop the admin creating the framework's own tables by accident (every
//! column was skipped, so the insert had nothing to write). Letting `noedit` mean "supplied
//! once, when the record is created" (gaps8 #87) would open that door: a `MediaFile` row is
//! how the file access gate learns who owns a stored file, so a row made by hand (an
//! arbitrary `key`, an empty `owner`) would publish or claim a file. A permission cannot
//! close the door, because a superuser holds every one. So a model says, once, that the
//! framework owns its rows.
//!
//! These tests sign in as a SUPERUSER and go through the real JSON API:
//!
//! - a create of an opted-out model is a 403 that names the real reason, and writes nothing;
//! - the schema, the sidebar and the record document report `add: false`, so a client leaves
//!   its "New" button out;
//! - everything else about the model still works: an existing row can be edited and deleted;
//! - an ordinary model is untouched;
//! - a new inline row of an opted-out child model is refused too (a parent must not be a way
//!   round), while the existing rows of that child stay editable;
//! - the framework's own tables carry the flag: `MediaFile` (umbral-storage) and the admin's
//!   own per-user preference row.

#![allow(dead_code)]

mod api_support;

use api_support::{Browser, Reply, signed_in, sqlite_pool};
use axum::http::Method;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::OnceCell;

use umbral::orm::{ForeignKey, Model};
use umbral_admin::{AdminModel, AdminPlugin, InlineKind, InlineModel};
use umbral_auth::{AuthPlugin, AuthUser};
use umbral_sessions::SessionsPlugin;

/// The framework owns these rows.
#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "acfowned", admin_create = false)]
struct AcfOwned {
    id: i64,
    #[umbral(max_length = 40)]
    name: String,
}

/// An ordinary model, beside it.
#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "acffree")]
struct AcfFree {
    id: i64,
    #[umbral(max_length = 40)]
    name: String,
}

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "acforder")]
struct AcfOrder {
    id: i64,
    #[umbral(max_length = 20, unique)]
    number: String,
}

/// A child the framework owns, shown as an inline of an ordinary parent.
#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "acfpart", admin_create = false)]
struct AcfPart {
    id: i64,
    parent: ForeignKey<AcfOrder>,
    #[umbral(max_length = 10)]
    sku: String,
    qty: i64,
}

struct Fixture {
    router: axum::Router,
    superuser: Browser,
}

static BOOT: OnceCell<Fixture> = OnceCell::const_new();

async fn boot() -> &'static Fixture {
    BOOT.get_or_init(|| async {
        let settings = umbral::Settings::from_env().expect("settings");
        let pool = sqlite_pool("api_admin_create_flag").await;
        let orders = AdminModel::new("acforder").inlines(vec![
            InlineModel::new("acfpart", "parent", &["sku", "qty"])
                .kind(InlineKind::Tabular)
                .extra(1),
        ]);
        let app = umbral::App::builder()
            .settings(settings)
            .database("default", pool)
            .plugin(AuthPlugin::<AuthUser>::default())
            .plugin(SessionsPlugin::default().without_auto_layer())
            .plugin(AdminPlugin::default().register(orders))
            .model::<AcfOwned>()
            .model::<AcfFree>()
            .model::<AcfOrder>()
            .model::<AcfPart>()
            .model::<umbral_storage::MediaFile>()
            .build()
            .expect("App::build");
        umbral::migrate::create_tables_for_tests()
            .await
            .expect("create the test schema");
        let router = app.into_router();
        // A superuser: it holds every permission, so only the MODEL can refuse a create.
        let superuser = signed_in(&router, "acf_root", true, true).await;
        Fixture { router, superuser }
    })
    .await
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

async fn get(uri: &str) -> Reply {
    let f = boot().await;
    f.superuser.get(&f.router, uri).await
}

async fn send(method: Method, uri: &str, body: Option<Value>) -> Reply {
    let f = boot().await;
    f.superuser.send(&f.router, method, uri, body).await
}

/// Rows of `table` whose `column` is `value`. The tests in this binary share one database and
/// run in parallel, and some of them seed rows into the very tables another one expects to see
/// untouched, so "nothing was written" is asserted on the marker the refused request carried,
/// never on the table's total.
async fn count_where(table: &str, column: &str, value: &str) -> i64 {
    boot().await;
    sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT COUNT(*) FROM {table} WHERE {column} = ?"
    )))
    .bind(value)
    .fetch_one(&umbral::db::pool())
    .await
    .expect("count")
}

fn assert_refused_by_the_model(r: &Reply) {
    assert_eq!(r.status.as_u16(), 403, "status; body: {}", r.raw);
    assert!(r.is_json(), "must be JSON; body: {}", r.raw);
    assert_eq!(r.body["error"]["code"], "forbidden", "body: {}", r.raw);
    let message = r.body["error"]["message"].as_str().unwrap_or_default();
    assert!(
        message.contains("created by the framework"),
        "the refusal must say the MODEL refuses, not that a permission is missing; got: {}",
        r.raw
    );
}

fn perms_of<'a>(doc: &'a Value, what: &str) -> &'a Value {
    let perms = &doc["perms"];
    assert!(perms.is_object(), "{what} carries no perms: {doc}");
    perms
}

// ---------------------------------------------------------------------------
// The create is refused, and the client is told
// ---------------------------------------------------------------------------

#[tokio::test]
async fn a_superuser_is_refused_creating_a_model_that_opted_out() {
    let r = send(
        Method::POST,
        "/admin/api/models/acfowned",
        Some(json!({ "name": "forged" })),
    )
    .await;

    assert_refused_by_the_model(&r);
    assert_eq!(
        count_where("acfowned", "name", "forged").await,
        0,
        "nothing was written"
    );
}

#[tokio::test]
async fn the_schema_and_the_sidebar_say_a_model_that_opted_out_cannot_be_added_to() {
    let schema = get("/admin/api/models/acfowned/schema").await;
    assert_eq!(schema.status.as_u16(), 200, "{}", schema.raw);
    let perms = perms_of(&schema.body, "the schema");
    assert_eq!(perms["add"], false, "the model refuses creation");
    assert_eq!(perms["change"], true, "editing is untouched");
    assert_eq!(perms["delete"], true, "deleting is untouched");

    let nav = get("/admin/api/nav").await;
    assert_eq!(nav.status.as_u16(), 200, "{}", nav.raw);
    let entry = |table: &str| -> Value {
        nav.body["apps"]
            .as_array()
            .into_iter()
            .flatten()
            .flat_map(|app| app["models"].as_array().into_iter().flatten())
            .find(|m| m["table"] == table)
            .cloned()
            .unwrap_or_else(|| panic!("no sidebar entry for `{table}`: {}", nav.raw))
    };
    assert_eq!(entry("acfowned")["perms"]["add"], false);
    assert_eq!(
        entry("acffree")["perms"]["add"],
        true,
        "an ordinary model keeps its New button"
    );
}

#[tokio::test]
async fn an_existing_row_of_a_model_that_opted_out_can_still_be_edited_and_deleted() {
    boot().await;
    let id = sqlx::query("INSERT INTO acfowned (name) VALUES ('seeded')")
        .execute(&umbral::db::pool())
        .await
        .expect("seed")
        .last_insert_rowid();
    let uri = format!("/admin/api/models/acfowned/{id}");

    let doc = get(&uri).await;
    assert_eq!(doc.status.as_u16(), 200, "{}", doc.raw);
    assert_eq!(perms_of(&doc.body, "the record")["add"], false);

    let patched = send(Method::PATCH, &uri, Some(json!({ "name": "renamed" }))).await;
    assert_eq!(patched.status.as_u16(), 200, "{}", patched.raw);
    let stored: String = sqlx::query_scalar("SELECT name FROM acfowned WHERE id = ?")
        .bind(id)
        .fetch_one(&umbral::db::pool())
        .await
        .expect("read back");
    assert_eq!(stored, "renamed");

    let deleted = send(Method::DELETE, &uri, None).await;
    assert_eq!(deleted.status.as_u16(), 204, "{}", deleted.raw);
    assert_eq!(
        count_where("acfowned", "name", "renamed").await,
        0,
        "the row is gone"
    );
}

#[tokio::test]
async fn an_ordinary_model_is_not_affected() {
    let r = send(
        Method::POST,
        "/admin/api/models/acffree",
        Some(json!({ "name": "fine" })),
    )
    .await;

    assert_eq!(r.status.as_u16(), 201, "{}", r.raw);
    assert_eq!(count_where("acffree", "name", "fine").await, 1);
}

// ---------------------------------------------------------------------------
// A parent is not a way round
// ---------------------------------------------------------------------------

#[tokio::test]
async fn a_new_inline_row_of_a_child_that_opted_out_is_refused_and_the_parent_is_not_made() {
    let r = send(
        Method::POST,
        "/admin/api/models/acforder",
        Some(json!({
            "number": "acf-1",
            "inlines": { "acfpart": [ { "sku": "P1", "qty": 1 } ] },
        })),
    )
    .await;

    assert_eq!(r.status.as_u16(), 403, "status; body: {}", r.raw);
    assert_eq!(
        count_where("acfpart", "sku", "P1").await,
        0,
        "no child row was written"
    );
    assert_eq!(
        count_where("acforder", "number", "acf-1").await,
        0,
        "and the parent was not made around it"
    );
}

#[tokio::test]
async fn an_existing_row_of_a_child_that_opted_out_can_still_be_edited_through_its_parent() {
    boot().await;
    let pool = umbral::db::pool();
    let order = sqlx::query("INSERT INTO acforder (number) VALUES ('acf-2')")
        .execute(&pool)
        .await
        .expect("seed order")
        .last_insert_rowid();
    let part = sqlx::query("INSERT INTO acfpart (parent, sku, qty) VALUES (?, 'P2', 1)")
        .bind(order)
        .execute(&pool)
        .await
        .expect("seed part")
        .last_insert_rowid();

    let r = send(
        Method::PATCH,
        &format!("/admin/api/models/acforder/{order}"),
        Some(json!({ "inlines": { "acfpart": [ { "id": part, "qty": 9 } ] } })),
    )
    .await;

    assert_eq!(r.status.as_u16(), 200, "{}", r.raw);
    let qty: i64 = sqlx::query_scalar("SELECT qty FROM acfpart WHERE id = ?")
        .bind(part)
        .fetch_one(&pool)
        .await
        .expect("read back");
    assert_eq!(qty, 9);
}

// ---------------------------------------------------------------------------
// The framework's own tables carry the flag
// ---------------------------------------------------------------------------

#[tokio::test]
async fn a_superuser_cannot_create_a_media_tracking_row_through_the_admin() {
    let r = send(
        Method::POST,
        "/admin/api/models/media_file",
        Some(json!({
            "key": "uploads/forged.png",
            "filename": "forged.png",
            "content_type": "image/png",
            "size": 1,
        })),
    )
    .await;

    assert_refused_by_the_model(&r);
    assert_eq!(
        count_where("media_file", "key", "uploads/forged.png").await,
        0,
        "no tracking row was made"
    );
}

/// The per-user preferences model carries `admin_create = false` too, but that is no
/// longer what keeps a hand-made row out: the admin does not serve the table as a model
/// at all (see `api_own_state_tables.rs`), so there is no create to refuse and the answer
/// is the one for a table that does not exist.
#[tokio::test]
async fn a_superuser_cannot_create_a_preference_row_through_the_admin() {
    let table = <umbral_admin::models::AdminUserPref as Model>::TABLE;
    let before = count_where(table, "user_id", "7777").await;
    let r = send(
        Method::POST,
        &format!("/admin/api/models/{table}"),
        Some(json!({ "user_id": 7777 })),
    )
    .await;

    assert_eq!(r.status.as_u16(), 404, "{}", r.raw);
    assert_eq!(r.body["error"]["code"], "not_found", "{}", r.raw);
    assert_eq!(
        count_where(table, "user_id", "7777").await,
        before,
        "no preferences row was made"
    );
}
