//! gaps8 #87: `#[umbral(noedit)]` is a value supplied ONCE, when the record is created.
//!
//! `Column::noedit` documents it that way ("a value the user supplies once at signup
//! (`email`, `username`) but isn't supposed to change later through the admin"), but the
//! admin treated it as read-only on a create too, so a NOT NULL `noedit` column such as
//! `auth_user.email` could never be filled in: the schema called it read-only and not
//! required, the write skipped it, and the insert failed in the database. The admin could
//! not create a user.
//!
//! These tests go through the real JSON API (`POST` / `PATCH` / `GET .../schema`) and read
//! the rows back with raw SQL, for the parent record and for an inline child row:
//!
//! - a create WRITES a `noedit` column, and reports a missing NOT NULL one as required;
//! - an update that CHANGES it is refused by name, and the whole write is refused with it
//!   (gaps8 #104: silently dropping it was the same silent drop unknown filters used to be);
//!   an update that echoes the stored value, or leaves it out, works; a `noform` column is
//!   still skipped silently on both (the mass-assignment guard);
//! - the schema says which is which: `readonly` is the state of a record that exists,
//!   `readonly_on_create` that of the form that makes one, and `required` is the create
//!   form's;
//! - a NEW inline row writes its `noedit` column, an existing row that CHANGES one is refused
//!   by name, and a new row that names a `noedit` column the inline does not list is
//!   refused by name like any other unlisted column.

#![allow(dead_code)]

mod api_support;

use api_support::{Browser, Reply, signed_in, sqlite_pool};
use axum::http::Method;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::OnceCell;

use umbral::orm::ForeignKey;
use umbral_admin::{AdminModel, AdminPlugin, InlineKind, InlineModel};
use umbral_auth::{AuthPlugin, AuthUser};
use umbral_sessions::SessionsPlugin;

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "woaccount")]
struct WoAccount {
    id: i64,
    /// Supplied once, when the account is created: NOT NULL, no default.
    #[umbral(noedit, unique, max_length = 40)]
    handle: String,
    #[umbral(max_length = 60)]
    display: String,
    /// Never written by the admin, on a create or an update.
    #[umbral(noform)]
    stamp: Option<String>,
}

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "woorder")]
struct WoOrder {
    id: i64,
    #[umbral(max_length = 20, unique)]
    number: String,
}

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "woline")]
struct WoLine {
    id: i64,
    parent: ForeignKey<WoOrder>,
    /// Supplied once, when the line is added: NOT NULL, no default.
    #[umbral(noedit, max_length = 10)]
    sku: String,
    qty: i64,
    /// `noedit`, and NOT one of the inline's fields.
    #[umbral(noedit)]
    note: Option<String>,
}

struct Fixture {
    router: axum::Router,
    staff: Browser,
}

static BOOT: OnceCell<Fixture> = OnceCell::const_new();

async fn boot() -> &'static Fixture {
    BOOT.get_or_init(|| async {
        let settings = umbral::Settings::from_env().expect("settings");
        let pool = sqlite_pool("api_write_once").await;
        let orders = AdminModel::new("woorder").inlines(vec![
            InlineModel::new("woline", "parent", &["sku", "qty"])
                .kind(InlineKind::Tabular)
                .extra(1),
        ]);
        let app = umbral::App::builder()
            .settings(settings)
            .database("default", pool)
            .plugin(AuthPlugin::<AuthUser>::default())
            .plugin(SessionsPlugin::default().without_auto_layer())
            .plugin(AdminPlugin::default().register(orders))
            .model::<WoAccount>()
            .model::<WoOrder>()
            .model::<WoLine>()
            .build()
            .expect("App::build");
        umbral::migrate::create_tables_for_tests()
            .await
            .expect("create the test schema");
        let router = app.into_router();
        let staff = signed_in(&router, "wo_staff", true, false).await;
        Fixture { router, staff }
    })
    .await
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

async fn send(method: Method, uri: &str, body: Option<Value>) -> Reply {
    let f = boot().await;
    f.staff.send(&f.router, method, uri, body).await
}

async fn create_account(body: Value) -> Reply {
    send(Method::POST, "/admin/api/models/woaccount", Some(body)).await
}

async fn patch_account(id: i64, body: Value) -> Reply {
    send(
        Method::PATCH,
        &format!("/admin/api/models/woaccount/{id}"),
        Some(body),
    )
    .await
}

async fn create_order(body: Value) -> Reply {
    send(Method::POST, "/admin/api/models/woorder", Some(body)).await
}

async fn patch_order(id: i64, body: Value) -> Reply {
    send(
        Method::PATCH,
        &format!("/admin/api/models/woorder/{id}"),
        Some(body),
    )
    .await
}

/// `(handle, display, stamp)` of one account, straight from the table.
async fn account(id: i64) -> Option<(String, String, Option<String>)> {
    boot().await;
    sqlx::query_as("SELECT handle, display, stamp FROM woaccount WHERE id = ?")
        .bind(id)
        .fetch_optional(&umbral::db::pool())
        .await
        .expect("read account")
}

async fn seed_account(handle: &str, display: &str) -> i64 {
    boot().await;
    sqlx::query("INSERT INTO woaccount (handle, display) VALUES (?, ?)")
        .bind(handle)
        .bind(display)
        .execute(&umbral::db::pool())
        .await
        .expect("seed account")
        .last_insert_rowid()
}

async fn count_displayed(display: &str) -> i64 {
    boot().await;
    sqlx::query_scalar("SELECT COUNT(*) FROM woaccount WHERE display = ?")
        .bind(display)
        .fetch_one(&umbral::db::pool())
        .await
        .expect("count")
}

/// `(id, sku, qty, note)` of every line of an order, by id.
async fn lines_of(order: i64) -> Vec<(i64, String, i64, Option<String>)> {
    boot().await;
    sqlx::query_as("SELECT id, sku, qty, note FROM woline WHERE parent = ? ORDER BY id")
        .bind(order)
        .fetch_all(&umbral::db::pool())
        .await
        .expect("read lines")
}

fn assert_ok(r: &Reply, status: u16) {
    assert_eq!(r.status.as_u16(), status, "status; body: {}", r.raw);
    assert!(r.is_json(), "must be JSON; body: {}", r.raw);
}

fn assert_invalid(r: &Reply) {
    assert_eq!(r.status.as_u16(), 422, "status; body: {}", r.raw);
    assert!(r.is_json(), "must be JSON; body: {}", r.raw);
    assert_eq!(
        r.body["error"]["code"], "validation_failed",
        "body: {}",
        r.raw
    );
}

fn assert_flagged(r: &Reply, key: &str) {
    let flagged = r.body["error"]["fields"][key]
        .as_array()
        .is_some_and(|messages| !messages.is_empty());
    assert!(flagged, "expected an error on `{key}`: {}", r.raw);
}

fn new_id(r: &Reply) -> i64 {
    r.body["record"]["id"]
        .as_i64()
        .unwrap_or_else(|| panic!("no record id: {}", r.raw))
}

// ---------------------------------------------------------------------------
// A create writes `noedit`; an update does not
// ---------------------------------------------------------------------------

#[tokio::test]
async fn a_noedit_column_is_written_when_the_record_is_created() {
    let r = create_account(json!({ "handle": "ada", "display": "Ada L." })).await;

    assert_ok(&r, 201);
    assert_eq!(r.body["record"]["handle"], "ada", "{}", r.raw);
    assert_eq!(
        account(new_id(&r)).await,
        Some(("ada".to_string(), "Ada L.".to_string(), None)),
        "the row holds the handle the create supplied"
    );
}

#[tokio::test]
async fn a_not_null_noedit_column_is_required_on_create_not_a_database_error() {
    let r = create_account(json!({ "display": "Nobody" })).await;

    assert_invalid(&r);
    assert_flagged(&r, "handle");
    assert_eq!(
        count_displayed("Nobody").await,
        0,
        "a rejected create writes nothing"
    );
}

#[tokio::test]
async fn an_update_that_changes_a_noedit_column_is_refused_by_name_and_changes_nothing() {
    let id = seed_account("grace", "Grace").await;

    let r = patch_account(id, json!({ "handle": "hopper", "display": "Grace H." })).await;

    assert_invalid(&r);
    assert_flagged(&r, "handle");
    let message = r.body["error"]["fields"]["handle"][0]
        .as_str()
        .unwrap_or_default();
    assert!(
        message.contains("after it is created"),
        "the message says why; got: {}",
        r.raw
    );
    assert_eq!(
        account(id).await,
        Some(("grace".to_string(), "Grace".to_string(), None)),
        "the whole write is refused: `display` did not change either"
    );
}

#[tokio::test]
async fn echoing_the_stored_noedit_value_is_accepted_and_changes_nothing() {
    let id = seed_account("hedy", "Hedy").await;

    // A client echoing the whole record back sends the `noedit` column unchanged.
    let echo = patch_account(id, json!({ "handle": "hedy", "display": "Hedy" })).await;
    assert_ok(&echo, 200);
    assert_eq!(
        account(id).await,
        Some(("hedy".to_string(), "Hedy".to_string(), None))
    );

    let edit = patch_account(id, json!({ "handle": "hedy", "display": "Hedy L." })).await;
    assert_ok(&edit, 200);
    assert_eq!(
        account(id).await,
        Some(("hedy".to_string(), "Hedy L.".to_string(), None)),
        "`display` changed; the echoed `handle` is as it was"
    );
}

#[tokio::test]
async fn an_update_that_leaves_the_noedit_column_out_still_works() {
    let id = seed_account("katherine", "Katherine").await;

    let r = patch_account(id, json!({ "display": "Katherine J." })).await;

    assert_ok(&r, 200);
    assert_eq!(
        account(id).await,
        Some(("katherine".to_string(), "Katherine J.".to_string(), None)),
        "`display` changed and `handle` is as it was created"
    );
}

#[tokio::test]
async fn a_noform_column_is_never_written_on_a_create_or_an_update() {
    let created = create_account(json!({
        "handle": "noform-a", "display": "NF", "stamp": "forged"
    }))
    .await;
    assert_ok(&created, 201);
    let id = new_id(&created);
    assert_eq!(
        account(id).await,
        Some(("noform-a".to_string(), "NF".to_string(), None)),
        "noform holds on a create"
    );

    let patched = patch_account(id, json!({ "display": "NF2", "stamp": "forged" })).await;
    assert_ok(&patched, 200);
    assert_eq!(
        account(id).await,
        Some(("noform-a".to_string(), "NF2".to_string(), None)),
        "noform holds on an update"
    );
}

// ---------------------------------------------------------------------------
// The schema tells a client which form is which
// ---------------------------------------------------------------------------

#[tokio::test]
async fn the_schema_separates_read_only_after_create_from_read_only_on_create() {
    let f = boot().await;
    let r = f
        .staff
        .get(&f.router, "/admin/api/models/woaccount/schema")
        .await;
    assert_ok(&r, 200);
    let field = |name: &str| -> &Value {
        r.body["fields"]
            .as_array()
            .and_then(|fields| fields.iter().find(|f| f["name"] == name))
            .unwrap_or_else(|| panic!("no field `{name}`: {}", r.raw))
    };

    let handle = field("handle");
    assert_eq!(handle["readonly"], true, "read-only once the record exists");
    assert_eq!(
        handle["readonly_on_create"], false,
        "but the create form fills it in"
    );
    assert_eq!(
        handle["required"], true,
        "a NOT NULL noedit column is required on the create form"
    );

    let display = field("display");
    assert_eq!(display["readonly"], false);
    assert_eq!(display["readonly_on_create"], false);
    assert_eq!(display["required"], true);

    let id = field("id");
    assert_eq!(id["readonly"], true);
    assert_eq!(
        id["readonly_on_create"], true,
        "the key is server-assigned on a create too"
    );

    let stamp = field("stamp");
    assert_eq!(stamp["readonly"], true, "noform: read-only after create");
    assert_eq!(
        stamp["readonly_on_create"], true,
        "noform: and on create (the mass-assignment guard)"
    );
}

// ---------------------------------------------------------------------------
// Inline rows follow the same rule
// ---------------------------------------------------------------------------

#[tokio::test]
async fn a_new_inline_row_writes_its_noedit_column() {
    let created = create_order(json!({
        "number": "wo-inline",
        "inlines": { "woline": [ { "sku": "S1", "qty": 2 } ] },
    }))
    .await;

    assert_ok(&created, 201);
    let lines = lines_of(new_id(&created)).await;
    assert_eq!(lines.len(), 1, "one line was created");
    assert_eq!(lines[0].1, "S1", "the new row wrote its noedit column");
}

#[tokio::test]
async fn an_existing_inline_row_that_changes_a_noedit_column_is_refused_and_nothing_changes() {
    let created = create_order(json!({
        "number": "wo-existing",
        "inlines": { "woline": [ { "sku": "E1", "qty": 2 } ] },
    }))
    .await;
    assert_ok(&created, 201);
    let order = new_id(&created);
    let line = lines_of(order).await[0].0;

    let patched = patch_order(
        order,
        json!({ "inlines": { "woline": [ { "id": line, "sku": "CHANGED", "qty": 5 } ] } }),
    )
    .await;

    assert_invalid(&patched);
    assert_flagged(&patched, "inlines.woline.0.sku");
    assert_eq!(
        lines_of(order).await,
        vec![(line, "E1".to_string(), 2, None)],
        "the row is untouched: `qty` did not change either"
    );
}

#[tokio::test]
async fn an_existing_inline_row_echoing_its_noedit_column_is_updated() {
    let created = create_order(json!({
        "number": "wo-echo",
        "inlines": { "woline": [ { "sku": "C1", "qty": 2 } ] },
    }))
    .await;
    assert_ok(&created, 201);
    let order = new_id(&created);
    let line = lines_of(order).await[0].0;

    let patched = patch_order(
        order,
        json!({ "inlines": { "woline": [ { "id": line, "sku": "C1", "qty": 4 } ] } }),
    )
    .await;

    assert_ok(&patched, 200);
    assert_eq!(
        lines_of(order).await,
        vec![(line, "C1".to_string(), 4, None)],
        "`qty` changed; the echoed `sku` is as it was"
    );
}

#[tokio::test]
async fn an_existing_inline_row_that_leaves_the_noedit_column_out_is_updated() {
    let created = create_order(json!({
        "number": "wo-leave-out",
        "inlines": { "woline": [ { "sku": "L1", "qty": 2 } ] },
    }))
    .await;
    assert_ok(&created, 201);
    let order = new_id(&created);
    let line = lines_of(order).await[0].0;

    let patched = patch_order(
        order,
        json!({ "inlines": { "woline": [ { "id": line, "qty": 7 } ] } }),
    )
    .await;

    assert_ok(&patched, 200);
    assert_eq!(
        lines_of(order).await,
        vec![(line, "L1".to_string(), 7, None)],
        "`qty` changed; `sku` is as the row was created"
    );
}

#[tokio::test]
async fn a_new_inline_row_naming_an_unlisted_noedit_column_is_refused_by_name() {
    let created = create_order(json!({ "number": "wo-unlisted" })).await;
    assert_ok(&created, 201);
    let order = new_id(&created);

    // `note` is noedit, so it is writable on a create, but this inline does not list it:
    // the same answer as any other column the inline does not offer.
    let r = patch_order(
        order,
        json!({ "inlines": { "woline": [ { "sku": "N1", "qty": 1, "note": "x" } ] } }),
    )
    .await;

    assert_invalid(&r);
    assert_flagged(&r, "inlines.woline.0.note");
    assert!(lines_of(order).await.is_empty(), "nothing was written");
}
