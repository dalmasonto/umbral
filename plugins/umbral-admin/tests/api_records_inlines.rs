//! Inline child rows through the record endpoints.
//!
//! An `AdminModel` can declare inlines: a child model's rows (those whose
//! foreign key points at the record) edited right on the parent. Through the
//! JSON API they travel inside the parent's own document and write:
//!
//! - read: `GET …/{id}` carries `inlines: [{ model, fk_field, label, …, fields,
//!   rows }]`, each `fields` entry shaped like the schema's, so a client renders
//!   a child row with the same field renderers as the parent;
//! - write: `{ "inlines": { "<child table>": [ { id?, <field>…, _delete? } ] } }`
//!   in the parent's `POST` / `PATCH`, saved in the parent's one transaction.
//!
//! The write is a second transport onto the template admin's
//! `save_parent_and_inlines`, so what these tests pin is what the API adds:
//! per-row errors, ownership of the row ids a client names, and the closed
//! mass-assignment surface. A failure anywhere rolls back the parent and every
//! other row.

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
#[umbral(table = "inlorder")]
struct InlOrder {
    id: i64,
    #[umbral(max_length = 20, unique)]
    number: String,
}

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "inlline")]
struct InlLine {
    id: i64,
    parent: ForeignKey<InlOrder>,
    #[umbral(max_length = 10)]
    sku: String,
    qty: i64,
    /// Not editable through the admin, and not one of the inline's fields.
    #[umbral(noedit)]
    note: Option<String>,
    /// Never serialized to a client and never advertised.
    #[umbral(secret)]
    cost_token: Option<String>,
}

struct Fixture {
    router: axum::Router,
    staff: Browser,
}

static BOOT: OnceCell<Fixture> = OnceCell::const_new();

async fn boot() -> &'static Fixture {
    BOOT.get_or_init(|| async {
        let settings = umbral::Settings::from_env().expect("settings");
        let pool = sqlite_pool("api_records_inlines").await;
        let orders = AdminModel::new("inlorder").inlines(vec![
            InlineModel::new("inlline", "parent", &["sku", "qty"])
                .kind(InlineKind::Tabular)
                .extra(1),
        ]);
        let app = umbral::App::builder()
            .settings(settings)
            .database("default", pool)
            .plugin(AuthPlugin::<AuthUser>::default())
            .plugin(SessionsPlugin::default().without_auto_layer())
            .plugin(AdminPlugin::default().register(orders))
            .model::<InlOrder>()
            .model::<InlLine>()
            .build()
            .expect("App::build");
        umbral::migrate::create_tables_for_tests()
            .await
            .expect("create the test schema");
        let router = app.into_router();
        let staff = signed_in(&router, "inl_staff", true, false).await;
        Fixture { router, staff }
    })
    .await
}

// ---------------------------------------------------------------------------
// Fixtures and helpers
// ---------------------------------------------------------------------------

async fn seed_order(number: &str) -> i64 {
    boot().await;
    sqlx::query("INSERT INTO inlorder (number) VALUES (?)")
        .bind(number)
        .execute(&umbral::db::pool())
        .await
        .expect("seed order")
        .last_insert_rowid()
}

async fn seed_line(parent: i64, sku: &str, qty: i64) -> i64 {
    boot().await;
    sqlx::query("INSERT INTO inlline (parent, sku, qty, cost_token) VALUES (?, ?, ?, 'TOPSECRET')")
        .bind(parent)
        .bind(sku)
        .bind(qty)
        .execute(&umbral::db::pool())
        .await
        .expect("seed line")
        .last_insert_rowid()
}

/// `(parent, sku, qty, note)` of one line, straight from the table.
async fn line(id: i64) -> Option<(i64, String, i64, Option<String>)> {
    boot().await;
    sqlx::query_as("SELECT parent, sku, qty, note FROM inlline WHERE id = ?")
        .bind(id)
        .fetch_optional(&umbral::db::pool())
        .await
        .expect("read line")
}

/// The SKUs of an order's lines, sorted.
async fn skus_of(parent: i64) -> Vec<String> {
    boot().await;
    let mut skus: Vec<String> = sqlx::query_scalar("SELECT sku FROM inlline WHERE parent = ?")
        .bind(parent)
        .fetch_all(&umbral::db::pool())
        .await
        .expect("read skus");
    skus.sort();
    skus
}

async fn number_of(order: i64) -> Option<String> {
    boot().await;
    sqlx::query_scalar("SELECT number FROM inlorder WHERE id = ?")
        .bind(order)
        .fetch_optional(&umbral::db::pool())
        .await
        .expect("read order")
}

async fn count_orders_numbered(number: &str) -> i64 {
    boot().await;
    sqlx::query_scalar("SELECT COUNT(*) FROM inlorder WHERE number = ?")
        .bind(number)
        .fetch_one(&umbral::db::pool())
        .await
        .expect("count")
}

fn order_uri(id: i64) -> String {
    format!("/admin/api/models/inlorder/{id}")
}

async fn show_order(id: i64) -> Reply {
    let f = boot().await;
    f.staff.get(&f.router, &order_uri(id)).await
}

async fn patch_order(id: i64, body: Value) -> Reply {
    let f = boot().await;
    f.staff
        .send(&f.router, Method::PATCH, &order_uri(id), Some(body))
        .await
}

async fn create_order(body: Value) -> Reply {
    let f = boot().await;
    f.staff
        .send(
            &f.router,
            Method::POST,
            "/admin/api/models/inlorder",
            Some(body),
        )
        .await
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

/// The messages on one error key, or empty.
fn messages<'a>(r: &'a Reply, key: &str) -> &'a [Value] {
    r.body["error"]["fields"][key]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or(&[])
}

fn assert_flagged(r: &Reply, key: &str) {
    assert!(
        !messages(r, key).is_empty(),
        "expected an error on `{key}`: {}",
        r.raw
    );
}

fn assert_not_flagged(r: &Reply, key: &str) {
    assert!(
        messages(r, key).is_empty(),
        "unexpected error on `{key}`: {}",
        r.raw
    );
}

fn inline_rows(doc: &Value) -> &Vec<Value> {
    doc["inlines"][0]["rows"]
        .as_array()
        .unwrap_or_else(|| panic!("no inlines[0].rows: {doc}"))
}

// ---------------------------------------------------------------------------
// Reading
// ---------------------------------------------------------------------------

#[tokio::test]
async fn the_record_document_lists_each_inline_with_its_rows_and_field_entries() {
    let a = seed_order("inl-doc-a").await;
    let b = seed_order("inl-doc-b").await;
    let first = seed_line(a, "S1", 2).await;
    let second = seed_line(a, "S2", 3).await;
    seed_line(b, "OTHER", 9).await;

    let r = show_order(a).await;

    assert_ok(&r, 200);
    let inlines = r.body["inlines"].as_array().expect("inlines");
    assert_eq!(inlines.len(), 1, "{}", r.raw);
    let inline = &inlines[0];
    assert_eq!(inline["model"], "inlline");
    assert_eq!(inline["fk_field"], "parent");
    assert_eq!(inline["kind"], "tabular");
    assert_eq!(inline["extra"], 1);
    assert_eq!(inline["can_delete"], true);
    assert_eq!(inline["label_singular"], "Inl Line");
    assert_eq!(inline["label"], "Inl lines", "{}", r.raw);
    assert_eq!(
        inline["perms"],
        json!({ "add": true, "change": true, "delete": true })
    );

    // Full field entries (the schema's shape), only the inline's own columns:
    // not the key, not the foreign key back to the parent, never a secret.
    let fields = inline["fields"].as_array().expect("fields");
    let names: Vec<&str> = fields.iter().filter_map(|f| f["name"].as_str()).collect();
    assert_eq!(names, ["sku", "qty"], "{}", r.raw);
    assert_eq!(fields[0]["max_length"], 10);
    assert_eq!(fields[0]["required"], true);
    assert!(fields[0]["kind"].is_string() && fields[0]["type"].is_string());

    // Only this record's rows, typed, in a stable order, with nothing else.
    assert_eq!(
        inline["rows"],
        json!([
            { "id": first, "sku": "S1", "qty": 2 },
            { "id": second, "sku": "S2", "qty": 3 },
        ])
    );
}

#[tokio::test]
async fn a_record_with_no_inlines_has_an_empty_list() {
    let f = boot().await;
    let order = seed_order("inl-no-inlines").await;
    let line_id = seed_line(order, "X", 1).await;

    let r = f
        .staff
        .get(&f.router, &format!("/admin/api/models/inlline/{line_id}"))
        .await;

    assert_ok(&r, 200);
    assert_eq!(r.body["inlines"], json!([]), "{}", r.raw);
}

// ---------------------------------------------------------------------------
// Writing: one transaction with the parent
// ---------------------------------------------------------------------------

#[tokio::test]
async fn patch_inserts_updates_and_deletes_rows_in_one_write() {
    let order = seed_order("inl-mix").await;
    let keep = seed_line(order, "KEEP", 1).await;
    let gone = seed_line(order, "GONE", 2).await;

    let r = patch_order(
        order,
        json!({
            "number": "inl-mix-2",
            "inlines": { "inlline": [
                { "id": keep, "qty": 7 },
                { "sku": "NEW", "qty": 1 },
                { "id": gone, "_delete": true },
            ] },
        }),
    )
    .await;

    assert_ok(&r, 200);
    // Read back from the tables, not from the answer.
    assert_eq!(number_of(order).await.as_deref(), Some("inl-mix-2"));
    assert_eq!(
        line(keep).await,
        Some((order, "KEEP".to_string(), 7, None)),
        "an update changes only the columns the row names"
    );
    assert_eq!(line(gone).await, None, "the deleted row is gone");
    assert_eq!(skus_of(order).await, ["KEEP", "NEW"]);
    // The answer is the record as it now is.
    assert_eq!(inline_rows(&r.body).len(), 2, "{}", r.raw);
}

#[tokio::test]
async fn an_unnamed_inline_and_an_empty_list_both_leave_the_rows_alone() {
    let order = seed_order("inl-alone").await;
    let id = seed_line(order, "STAY", 4).await;

    let without = patch_order(order, json!({ "number": "inl-alone-2" })).await;
    assert_ok(&without, 200);

    // An empty list means "no row operations", never "delete them all".
    let empty = patch_order(order, json!({ "inlines": { "inlline": [] } })).await;
    assert_ok(&empty, 200);

    assert_eq!(line(id).await, Some((order, "STAY".to_string(), 4, None)));
}

#[tokio::test]
async fn inline_rows_can_be_echoed_back_unchanged() {
    let order = seed_order("inl-echo").await;
    seed_line(order, "E1", 1).await;
    seed_line(order, "E2", 2).await;
    let before = show_order(order).await;

    let echoed = patch_order(
        order,
        json!({ "inlines": { "inlline": before.body["inlines"][0]["rows"].clone() } }),
    )
    .await;

    assert_ok(&echoed, 200);
    assert_eq!(echoed.body["inlines"], before.body["inlines"]);
}

#[tokio::test]
async fn create_takes_inline_rows_and_ties_them_to_the_new_record() {
    let r = create_order(json!({
        "number": "inl-create",
        "inlines": { "inlline": [
            { "sku": "C1", "qty": 1 },
            { "sku": "C2", "qty": 2 },
        ] },
    }))
    .await;

    assert_ok(&r, 201);
    let id = r.body["record"]["id"].as_i64().expect("new id");
    assert_eq!(skus_of(id).await, ["C1", "C2"], "{}", r.raw);
    assert_eq!(inline_rows(&r.body).len(), 2, "{}", r.raw);
}

// ---------------------------------------------------------------------------
// Ownership and mass assignment
// ---------------------------------------------------------------------------

#[tokio::test]
async fn a_row_id_that_belongs_to_another_record_is_refused_and_nothing_is_written() {
    let mine = seed_order("inl-own-a").await;
    let theirs = seed_order("inl-own-b").await;
    let foreign = seed_line(theirs, "THEIRS", 5).await;

    // An update of someone else's row, next to a valid insert and a parent edit.
    let update = patch_order(
        mine,
        json!({
            "number": "inl-own-changed",
            "inlines": { "inlline": [
                { "sku": "OK", "qty": 1 },
                { "id": foreign, "qty": 99 },
            ] },
        }),
    )
    .await;
    assert_invalid(&update);
    assert_flagged(&update, "inlines.inlline.1");
    assert_not_flagged(&update, "inlines.inlline.0");
    assert_eq!(
        line(foreign).await,
        Some((theirs, "THEIRS".to_string(), 5, None)),
        "someone else's row is untouched"
    );
    assert_eq!(
        number_of(mine).await.as_deref(),
        Some("inl-own-a"),
        "the parent edit rolled back too"
    );
    assert!(skus_of(mine).await.is_empty(), "the valid insert too");

    // And a delete of someone else's row.
    let delete = patch_order(
        mine,
        json!({ "inlines": { "inlline": [ { "id": foreign, "_delete": true } ] } }),
    )
    .await;
    assert_invalid(&delete);
    assert_flagged(&delete, "inlines.inlline.0");
    assert!(
        line(foreign).await.is_some(),
        "someone else's row is not deleted"
    );
}

#[tokio::test]
async fn a_new_record_cannot_claim_an_existing_row() {
    let other = seed_order("inl-claim-owner").await;
    let existing = seed_line(other, "OWNED", 1).await;

    let r = create_order(json!({
        "number": "inl-claim",
        "inlines": { "inlline": [ { "id": existing, "qty": 50 } ] },
    }))
    .await;

    assert_invalid(&r);
    assert_flagged(&r, "inlines.inlline.0");
    assert_eq!(count_orders_numbered("inl-claim").await, 0);
    assert_eq!(
        line(existing).await,
        Some((other, "OWNED".to_string(), 1, None))
    );
}

#[tokio::test]
async fn a_row_cannot_reparent_itself_or_write_what_it_does_not_list() {
    let mine = seed_order("inl-mass-a").await;
    let other = seed_order("inl-mass-b").await;
    let own = seed_line(mine, "OWN", 1).await;

    // The key and the foreign key back to the parent are ignored (a client may echo a
    // whole row), never written. `note` is `noedit`: a NEW row is a create, where it is
    // writable, so a new row naming it (it is not one of this inline's fields) is refused
    // by name; an EXISTING row that changes it is refused by name too, because a `noedit`
    // column is read-only once the row exists (gaps8 #87 and #104, `api_write_once.rs`).
    let ok = patch_order(
        mine,
        json!({ "inlines": { "inlline": [
            { "id": own, "parent": other, "qty": 3 },
            { "sku": "NEW", "qty": 1, "parent": other },
        ] } }),
    )
    .await;
    assert_ok(&ok, 200);
    assert_eq!(
        line(own).await,
        Some((mine, "OWN".to_string(), 3, None)),
        "still this record's, with only `qty` changed"
    );
    assert_eq!(
        skus_of(mine).await,
        ["NEW", "OWN"],
        "the new row is this record's"
    );
    assert!(
        skus_of(other).await.is_empty(),
        "nothing was filed under another record"
    );

    // An existing row that CHANGES its `noedit` column (`note` was NULL) is refused, and nothing
    // it carries lands.
    let noedit = patch_order(
        mine,
        json!({ "inlines": { "inlline": [ { "id": own, "qty": 9, "note": "hacked" } ] } }),
    )
    .await;
    assert_invalid(&noedit);
    assert_flagged(&noedit, "inlines.inlline.0.note");
    assert_eq!(
        line(own).await,
        Some((mine, "OWN".to_string(), 3, None)),
        "the refused row is untouched: `qty` did not change"
    );

    // A secret column is not one of the inline's fields: refused, by name.
    let secret = patch_order(
        mine,
        json!({ "inlines": { "inlline": [ { "sku": "S", "qty": 1, "cost_token": "owned" } ] } }),
    )
    .await;
    assert_invalid(&secret);
    assert_flagged(&secret, "inlines.inlline.0.cost_token");
    assert_eq!(skus_of(mine).await, ["NEW", "OWN"], "nothing was written");
}

// ---------------------------------------------------------------------------
// Errors are per row, and a failure rolls everything back
// ---------------------------------------------------------------------------

#[tokio::test]
async fn row_errors_are_reported_per_row_and_roll_the_whole_write_back() {
    let order = seed_order("inl-err").await;
    let existing = seed_line(order, "BASE", 1).await;

    let r = patch_order(
        order,
        json!({
            "number": "inl-err-2",
            "inlines": { "inlline": [
                { "sku": "FINE", "qty": 1 },
                { "sku": "WAY-TOO-LONG-SKU", "qty": "x" },
                { "id": existing, "qty": "abc" },
                { "qty": 2 },
            ] },
        }),
    )
    .await;

    assert_invalid(&r);
    assert_not_flagged(&r, "inlines.inlline.0.sku");
    assert!(
        messages(&r, "inlines.inlline.1.sku")
            .first()
            .and_then(Value::as_str)
            .is_some_and(|m| m.contains("10")),
        "the max_length is named on the row's own field: {}",
        r.raw
    );
    assert_flagged(&r, "inlines.inlline.1.qty");
    assert_flagged(&r, "inlines.inlline.2.qty");
    assert_flagged(&r, "inlines.inlline.3.sku");

    assert_eq!(
        number_of(order).await.as_deref(),
        Some("inl-err"),
        "the parent is unchanged"
    );
    assert_eq!(skus_of(order).await, ["BASE"], "no row was added");
    assert_eq!(
        line(existing).await,
        Some((order, "BASE".to_string(), 1, None))
    );
}

#[tokio::test]
async fn a_failed_create_leaves_no_record_behind() {
    let r = create_order(json!({
        "number": "inl-create-bad",
        "inlines": { "inlline": [ { "sku": "WAY-TOO-LONG-SKU", "qty": 1 } ] },
    }))
    .await;

    assert_invalid(&r);
    assert_flagged(&r, "inlines.inlline.0.sku");
    assert_eq!(count_orders_numbered("inl-create-bad").await, 0);
}

#[tokio::test]
async fn a_malformed_inlines_body_is_named_not_ignored() {
    let order = seed_order("inl-shape").await;

    let not_an_object = patch_order(order, json!({ "inlines": [] })).await;
    assert_invalid(&not_an_object);
    assert_flagged(&not_an_object, "inlines");

    let unknown = patch_order(order, json!({ "inlines": { "nope": [] } })).await;
    assert_invalid(&unknown);
    assert_flagged(&unknown, "inlines.nope");

    let not_a_list = patch_order(order, json!({ "inlines": { "inlline": "x" } })).await;
    assert_invalid(&not_a_list);
    assert_flagged(&not_a_list, "inlines.inlline");

    let not_a_row = patch_order(order, json!({ "inlines": { "inlline": [5] } })).await;
    assert_invalid(&not_a_row);
    assert_flagged(&not_a_row, "inlines.inlline.0");

    let delete_nothing = patch_order(
        order,
        json!({ "inlines": { "inlline": [ { "_delete": true } ] } }),
    )
    .await;
    assert_invalid(&delete_nothing);
    assert_flagged(&delete_nothing, "inlines.inlline.0");
}

#[tokio::test]
async fn an_inline_list_is_bounded() {
    let order = seed_order("inl-cap").await;
    let rows: Vec<Value> = (0..501).map(|_| json!({ "sku": "S", "qty": 1 })).collect();

    let r = patch_order(order, json!({ "inlines": { "inlline": rows } })).await;

    assert_invalid(&r);
    assert!(
        messages(&r, "inlines.inlline")
            .first()
            .and_then(Value::as_str)
            .is_some_and(|m| m.contains("500")),
        "the cap is named: {}",
        r.raw
    );
    assert!(skus_of(order).await.is_empty(), "nothing was written");
}
