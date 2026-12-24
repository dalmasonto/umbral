//! End to end: a write made through the admin lands in `GET audit`.
//!
//! `api_audit.rs` proves the READ side (what the endpoint shows, withholds and
//! filters) from history it seeds through paths that are audited. This suite
//! proves the other half, the one a human relies on: a person edits an
//! `#[umbral(audited)]` model in the admin, and the Audit log then says what
//! changed, who did it, and that it was done in the admin.
//!
//! Every write below goes through the admin's REAL write path, the router, a
//! signed-in session and the CSRF header the single-page admin sends; nothing is
//! inserted into `umbral_audit` by hand. The answer is read back through the
//! same endpoint the Audit log screen uses. Two different people write, so "the
//! right actor" is a comparison between two ids, not "somebody".
//!
//! It needs two things the admin does not provide alone:
//!
//! - the core records the write at all (the dynamic form paths, the transactional
//!   paths and the server-column update the admin runs on used to record
//!   nothing, gaps8 #80), and
//! - the admin says who wrote and from where (`write_scope`, gaps8 #82:
//!   `actor` is the signed-in user and `source` is `"admin"`).
//!
//! A secret column is recorded as "changed" with no value, and the endpoint
//! shows it as `redacted`; the password change is how a client sets one.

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

/// Audited, with an ordinary column.
#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "e2enote", audited)]
struct E2eNote {
    id: i64,
    #[umbral(max_length = 40)]
    title: String,
}

/// Audited parent of [`E2eLine`].
#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "e2eorder", audited, display = "Order")]
struct E2eOrder {
    id: i64,
    #[umbral(max_length = 20)]
    number: String,
}

/// Audited inline child, edited on its parent.
#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "e2eline", audited, display = "Line")]
struct E2eLine {
    id: i64,
    parent: ForeignKey<E2eOrder>,
    #[umbral(max_length = 10)]
    sku: String,
    qty: i64,
}

/// Audited, with a secret column the admin sets through the record's `password` key.
#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "e2eaccount", audited, display = "Account")]
struct E2eAccount {
    id: i64,
    #[umbral(max_length = 40)]
    name: String,
    #[umbral(secret)]
    pw: String,
}

/// Audited, with its columns declared in an order that is NOT alphabetical, so
/// "in the model's order" and "in the order the stored JSON is read" differ.
#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "e2eticket", audited)]
struct E2eTicket {
    id: i64,
    #[umbral(max_length = 40)]
    subject: String,
    #[umbral(max_length = 20)]
    status: String,
    #[umbral(max_length = 40)]
    assignee: String,
    #[umbral(max_length = 80)]
    body: String,
}

struct Fixture {
    router: axum::Router,
    alice: Browser,
    alice_id: i64,
    bob: Browser,
    bob_id: i64,
}

static BOOT: OnceCell<Fixture> = OnceCell::const_new();

async fn boot() -> &'static Fixture {
    BOOT.get_or_init(|| async {
        let settings = umbral::Settings::from_env().expect("settings");
        let pool = sqlite_pool("api_audit_e2e").await;
        let orders = AdminModel::new("e2eorder").inlines(vec![
            InlineModel::new("e2eline", "parent", &["sku", "qty"])
                .kind(InlineKind::Tabular)
                .extra(1),
        ]);
        let accounts = AdminModel::new("e2eaccount").password_field("pw");
        let app = umbral::App::builder()
            .settings(settings)
            .database("default", pool)
            .plugin(AuthPlugin::<AuthUser>::default())
            .plugin(SessionsPlugin::default().without_auto_layer())
            .plugin(AdminPlugin::default().register(orders).register(accounts))
            .model::<E2eNote>()
            .model::<E2eOrder>()
            .model::<E2eLine>()
            .model::<E2eAccount>()
            .model::<E2eTicket>()
            .build()
            .expect("App::build");

        // The audit table is created by the migration engine, like in production.
        let migration_dir = tempfile::tempdir().expect("migration dir");
        let migration_dir_path = migration_dir.path().to_path_buf();
        std::mem::forget(migration_dir);
        umbral::migrate::make_in(&migration_dir_path)
            .await
            .expect("make migrations");
        umbral::migrate::run_in(&migration_dir_path)
            .await
            .expect("run migrations");
        let router = app.into_router();

        let alice = signed_in(&router, "e2e_alice", true, true).await;
        let bob = signed_in(&router, "e2e_bob", true, true).await;
        let alice_id = user_id(&alice, &router).await;
        let bob_id = user_id(&bob, &router).await;

        Fixture {
            router,
            alice,
            alice_id,
            bob,
            bob_id,
        }
    })
    .await
}

/// The id the bootstrap document reports for a signed-in browser.
async fn user_id(who: &Browser, router: &axum::Router) -> i64 {
    let r = who.get(router, "/admin/api/bootstrap").await;
    r.body["user"]["id"]
        .as_i64()
        .unwrap_or_else(|| panic!("no user id in {}", r.raw))
}

// ---------------------------------------------------------------------------
// Writing through the admin, and reading the Audit log back
// ---------------------------------------------------------------------------

async fn create_as(who: &Browser, table: &str, body: Value) -> (Reply, i64) {
    let f = boot().await;
    let r = who
        .send(
            &f.router,
            Method::POST,
            &format!("/admin/api/models/{table}"),
            Some(body),
        )
        .await;
    assert_eq!(r.status.as_u16(), 201, "create {table}: {}", r.raw);
    let id = r.body["record"]["id"]
        .as_i64()
        .unwrap_or_else(|| panic!("no id in {}", r.raw));
    (r, id)
}

async fn patch_as(who: &Browser, table: &str, id: i64, body: Value) -> Reply {
    let f = boot().await;
    who.send(
        &f.router,
        Method::PATCH,
        &format!("/admin/api/models/{table}/{id}"),
        Some(body),
    )
    .await
}

/// The events about one record, oldest first.
async fn history(table: &str, row: i64) -> Vec<Value> {
    let f = boot().await;
    let r = f
        .alice
        .get(
            &f.router,
            &format!("/admin/api/audit?model={table}&row={row}&page_size=200"),
        )
        .await;
    assert_eq!(r.status.as_u16(), 200, "audit list: {}", r.raw);
    assert_eq!(r.body["enabled"], true, "{}", r.raw);
    let mut events = r.body["rows"].as_array().expect("rows").clone();
    events.reverse();
    events
}

async fn event_detail(event: &Value) -> Value {
    let f = boot().await;
    let r = f
        .alice
        .get(&f.router, &format!("/admin/api/audit/{}", event["id"]))
        .await;
    assert_eq!(r.status.as_u16(), 200, "audit detail: {}", r.raw);
    r.body
}

/// One event is what the admin did: the action, by `writer`, in the admin.
fn assert_admin_event(event: &Value, action: &str, writer: i64) {
    assert_eq!(event["action"], action, "{event}");
    assert_eq!(
        event["actor"]["id"],
        writer.to_string(),
        "the actor is the person who made the change: {event}"
    );
    assert_eq!(event["actor"]["target"], "model", "{event}");
    assert_eq!(
        event["source"], "admin",
        "the change says it was made in the admin: {event}"
    );
}

fn actions(events: &[Value]) -> Vec<&str> {
    events
        .iter()
        .map(|e| e["action"].as_str().expect("action"))
        .collect()
}

// ---------------------------------------------------------------------------
// Records
// ---------------------------------------------------------------------------

#[tokio::test]
async fn a_create_in_the_admin_is_recorded_with_who_made_it_and_where() {
    let f = boot().await;
    let (_, id) = create_as(&f.alice, "e2enote", json!({ "title": "first" })).await;

    let events = history("e2enote", id).await;
    assert_eq!(actions(&events), vec!["create"], "{events:?}");
    assert_admin_event(&events[0], "create", f.alice_id);

    let detail = event_detail(&events[0]).await;
    let title = detail["changes"]
        .as_array()
        .expect("changes")
        .iter()
        .find(|c| c["field"] == "title")
        .unwrap_or_else(|| panic!("a create records the title: {detail}"));
    assert_eq!(title["after"], "first", "{title}");
}

#[tokio::test]
async fn an_update_is_recorded_against_the_person_who_made_it_not_the_creator() {
    let f = boot().await;
    let (_, id) = create_as(&f.alice, "e2enote", json!({ "title": "before" })).await;
    let r = patch_as(&f.bob, "e2enote", id, json!({ "title": "after" })).await;
    assert_eq!(r.status.as_u16(), 200, "{}", r.raw);

    let events = history("e2enote", id).await;
    assert_eq!(actions(&events), vec!["create", "update"], "{events:?}");
    assert_admin_event(&events[0], "create", f.alice_id);
    assert_admin_event(&events[1], "update", f.bob_id);
    assert_eq!(events[1]["fields"], json!(["title"]), "{}", events[1]);
    assert_eq!(
        events[1]["field_labels"],
        json!(["Title"]),
        "the labels follow the names: {}",
        events[1]
    );

    let detail = event_detail(&events[1]).await;
    assert_eq!(
        detail["changes"],
        json!([{ "field": "title", "label": "Title", "before": "before", "after": "after" }]),
        "{detail}"
    );
}

/// The fields of one event, as the list names them and as the detail shows them,
/// are in the order the model declares its columns, whatever order they are stored in.
#[tokio::test]
async fn an_events_fields_come_in_the_models_order_in_the_list_and_in_the_detail() {
    let f = boot().await;
    let (_, id) = create_as(
        &f.alice,
        "e2eticket",
        json!({ "subject": "s", "status": "open", "assignee": "a", "body": "b" }),
    )
    .await;
    let r = patch_as(
        &f.bob,
        "e2eticket",
        id,
        json!({ "subject": "s2", "status": "closed", "assignee": "a2", "body": "b2" }),
    )
    .await;
    assert_eq!(r.status.as_u16(), 200, "{}", r.raw);

    let events = history("e2eticket", id).await;
    assert_eq!(actions(&events), vec!["create", "update"], "{events:?}");
    for event in &events {
        let action = event["action"].as_str().expect("action");
        // A create records every column, the key first; an update records the ones it changed.
        let (declared, labels) = if action == "create" {
            (
                json!(["id", "subject", "status", "assignee", "body"]),
                json!(["ID", "Subject", "Status", "Assignee", "Body"]),
            )
        } else {
            (
                json!(["subject", "status", "assignee", "body"]),
                json!(["Subject", "Status", "Assignee", "Body"]),
            )
        };
        assert_eq!(event["fields"], declared, "{action} list: {event}");
        assert_eq!(event["field_labels"], labels, "{action} list: {event}");

        let detail = event_detail(event).await;
        let in_detail: Vec<&Value> = detail["changes"]
            .as_array()
            .expect("changes")
            .iter()
            .map(|c| &c["field"])
            .collect();
        assert_eq!(
            json!(in_detail),
            declared,
            "{action} detail names them in the same order: {detail}"
        );
        assert_eq!(detail["fields"], declared, "{action} detail: {detail}");
    }
}

/// An event made in the admin is "Admin" to a person; the tag the filter takes
/// is still the stored `admin`.
#[tokio::test]
async fn an_event_made_in_the_admin_says_it_came_from_admin_in_words() {
    let f = boot().await;
    let (_, id) = create_as(&f.alice, "e2enote", json!({ "title": "sourced" })).await;
    let events = history("e2enote", id).await;
    assert_eq!(events.len(), 1, "{events:?}");
    assert_eq!(events[0]["source"], "admin", "{}", events[0]);
    assert_eq!(events[0]["source_label"], "Admin", "{}", events[0]);

    let detail = event_detail(&events[0]).await;
    assert_eq!(detail["source"], "admin", "{detail}");
    assert_eq!(detail["source_label"], "Admin", "{detail}");
}

#[tokio::test]
async fn a_delete_is_recorded() {
    let f = boot().await;
    let (_, id) = create_as(&f.alice, "e2enote", json!({ "title": "doomed" })).await;
    let r = f
        .bob
        .send(
            &f.router,
            Method::DELETE,
            &format!("/admin/api/models/e2enote/{id}"),
            None,
        )
        .await;
    assert!(r.status.is_success(), "delete: {} {}", r.status, r.raw);

    let events = history("e2enote", id).await;
    assert_eq!(actions(&events), vec!["create", "delete"], "{events:?}");
    assert_admin_event(&events[1], "delete", f.bob_id);
    assert_eq!(events[1]["record"]["exists"], false, "{}", events[1]);
}

#[tokio::test]
async fn a_bulk_delete_records_every_row_it_removed() {
    let f = boot().await;
    let (_, a) = create_as(&f.alice, "e2enote", json!({ "title": "bulk a" })).await;
    let (_, b) = create_as(&f.alice, "e2enote", json!({ "title": "bulk b" })).await;
    let (_, kept) = create_as(&f.alice, "e2enote", json!({ "title": "bulk kept" })).await;

    let r = f
        .bob
        .send(
            &f.router,
            Method::POST,
            "/admin/api/models/e2enote/actions/delete",
            Some(json!({ "ids": [a, b] })),
        )
        .await;
    assert!(r.status.is_success(), "bulk delete: {} {}", r.status, r.raw);

    for removed in [a, b] {
        let events = history("e2enote", removed).await;
        assert_eq!(actions(&events), vec!["create", "delete"], "{events:?}");
        assert_admin_event(&events[1], "delete", f.bob_id);
    }
    // A row the action did not touch has no delete event.
    assert_eq!(actions(&history("e2enote", kept).await), vec!["create"]);
}

// ---------------------------------------------------------------------------
// Inline rows, saved in the parent's transaction
// ---------------------------------------------------------------------------

async fn line_ids(parent: i64) -> Vec<i64> {
    boot().await;
    sqlx::query_scalar("SELECT id FROM e2eline WHERE parent = ? ORDER BY id")
        .bind(parent)
        .fetch_all(&umbral::db::pool())
        .await
        .expect("read lines")
}

#[tokio::test]
async fn an_inline_row_saved_with_its_parent_is_recorded_on_the_child() {
    let f = boot().await;
    let (_, order) = create_as(
        &f.alice,
        "e2eorder",
        json!({ "number": "A-1", "inlines": { "e2eline": [{ "sku": "X1", "qty": 1 }] } }),
    )
    .await;
    let lines = line_ids(order).await;
    assert_eq!(lines.len(), 1, "the line was created with its parent");
    let line = lines[0];

    let created = history("e2eline", line).await;
    assert_eq!(actions(&created), vec!["create"], "{created:?}");
    assert_admin_event(&created[0], "create", f.alice_id);

    let r = patch_as(
        &f.bob,
        "e2eorder",
        order,
        json!({ "inlines": { "e2eline": [{ "id": line, "qty": 5 }] } }),
    )
    .await;
    assert_eq!(r.status.as_u16(), 200, "{}", r.raw);

    let events = history("e2eline", line).await;
    assert_eq!(actions(&events), vec!["create", "update"], "{events:?}");
    assert_admin_event(&events[1], "update", f.bob_id);
    assert_eq!(events[1]["fields"], json!(["qty"]), "{}", events[1]);
    assert_eq!(events[1]["field_labels"], json!(["Qty"]), "{}", events[1]);
}

/// The audit row is written in the same transaction as the write it describes,
/// so a save the admin refuses leaves neither the change nor an event for it.
#[tokio::test]
async fn a_refused_save_leaves_no_audit_row() {
    let f = boot().await;
    let (_, order) = create_as(&f.alice, "e2eorder", json!({ "number": "B-1" })).await;
    // The create IS in the trail: without this the count below would be zero
    // before and after, and the test would pass whether or not audit worked.
    let before = history("e2eorder", order).await.len();
    assert_eq!(before, 1, "the create of the order is recorded");

    // The parent's own change is fine; the inline row is not (a `sku` over its
    // `max_length`), so the whole save is refused and rolled back.
    let r = patch_as(
        &f.bob,
        "e2eorder",
        order,
        json!({
            "number": "B-2",
            "inlines": { "e2eline": [{ "sku": "this-sku-is-far-too-long", "qty": 1 }] }
        }),
    )
    .await;
    assert_eq!(r.status.as_u16(), 422, "{}", r.raw);

    let number: String = sqlx::query_scalar("SELECT number FROM e2eorder WHERE id = ?")
        .bind(order)
        .fetch_one(&umbral::db::pool())
        .await
        .expect("read order");
    assert_eq!(number, "B-1", "the refused save changed nothing");
    assert_eq!(
        history("e2eorder", order).await.len(),
        before,
        "an event for a change that never happened"
    );
    assert!(line_ids(order).await.is_empty());
}

// ---------------------------------------------------------------------------
// A password set through the record's own `PATCH`: a server-set secret column
// ---------------------------------------------------------------------------

/// A password the policy accepts. The test looks for it in the Audit log, so it
/// is a constant rather than a literal in two places.
const NEW_PASSWORD: &str = "Correct-Horse-9-Battery!";

#[tokio::test]
async fn a_password_change_is_recorded_as_changed_and_the_hash_is_never_shown() {
    let f = boot().await;
    let account: i64 =
        sqlx::query("INSERT INTO e2eaccount (name, pw) VALUES ('svc', 'placeholder')")
            .execute(&umbral::db::pool())
            .await
            .expect("seed account")
            .last_insert_rowid();

    let changed = patch_as(
        &f.alice,
        "e2eaccount",
        account,
        json!({ "password": NEW_PASSWORD, "password_confirm": NEW_PASSWORD }),
    )
    .await;
    assert_eq!(
        changed.status.as_u16(),
        200,
        "change password: {}",
        changed.raw
    );
    let stored: String = sqlx::query_scalar("SELECT pw FROM e2eaccount WHERE id = ?")
        .bind(account)
        .fetch_one(&umbral::db::pool())
        .await
        .expect("read pw");
    assert_ne!(stored, "placeholder", "the password was changed");

    let events = history("e2eaccount", account).await;
    assert_eq!(actions(&events), vec!["update"], "{events:?}");
    assert_admin_event(&events[0], "update", f.alice_id);

    let detail = event_detail(&events[0]).await;
    assert_eq!(
        detail["changes"],
        json!([{ "field": "pw", "label": "Pw", "redacted": true }]),
        "a secret column is changed, with no value: {detail}"
    );
    // Neither the new password nor its hash reaches the Audit log.
    let raw = detail.to_string();
    assert!(!raw.contains(NEW_PASSWORD), "{raw}");
    assert!(
        !raw.contains(&stored),
        "the hash is in the audit log: {raw}"
    );
}

// ---------------------------------------------------------------------------
// What a record's History says (HS1)
// ---------------------------------------------------------------------------

/// The sentences of a record's own History, newest first.
async fn sheet_history(table: &str, id: i64) -> Vec<String> {
    let f = boot().await;
    let r = f
        .alice
        .get(
            &f.router,
            &format!("/admin/api/models/{table}/{id}/history"),
        )
        .await;
    assert_eq!(r.status.as_u16(), 200, "history: {}", r.raw);
    r.body["entries"]
        .as_array()
        .expect("entries")
        .iter()
        .map(|e| e["summary"].as_str().expect("summary").to_string())
        .collect()
}

/// Fields and inline rows saved together are one list, in words, with no counts and no
/// `inlines ... +1 ~0 -0` notation.
#[tokio::test]
async fn a_save_of_fields_and_inline_rows_reads_as_one_list_of_what_changed() {
    let f = boot().await;
    let (_, order) = create_as(
        &f.alice,
        "e2eorder",
        json!({ "number": "H-1", "inlines": { "e2eline": [{ "sku": "X1", "qty": 1 }] } }),
    )
    .await;

    let inline_only = patch_as(
        &f.alice,
        "e2eorder",
        order,
        json!({ "inlines": { "e2eline": [{ "sku": "X2", "qty": 2 }] } }),
    )
    .await;
    assert_eq!(inline_only.status.as_u16(), 200, "{}", inline_only.raw);
    let both = patch_as(
        &f.alice,
        "e2eorder",
        order,
        json!({ "number": "H-2", "inlines": { "e2eline": [{ "sku": "X3", "qty": 3 }] } }),
    )
    .await;
    assert_eq!(both.status.as_u16(), 200, "{}", both.raw);

    assert_eq!(
        sheet_history("e2eorder", order).await,
        [
            "changed number and lines",
            "changed lines",
            "created this order"
        ]
    );
}

/// A password change says THAT the password changed, as a change like any other.
#[tokio::test]
async fn a_password_change_reads_as_changing_the_password() {
    let f = boot().await;
    let account: i64 =
        sqlx::query("INSERT INTO e2eaccount (name, pw) VALUES ('hist-svc', 'placeholder')")
            .execute(&umbral::db::pool())
            .await
            .expect("seed account")
            .last_insert_rowid();

    let changed = patch_as(
        &f.alice,
        "e2eaccount",
        account,
        json!({ "password": NEW_PASSWORD, "password_confirm": NEW_PASSWORD }),
    )
    .await;
    assert_eq!(changed.status.as_u16(), 200, "{}", changed.raw);

    assert_eq!(
        sheet_history("e2eaccount", account).await,
        ["changed password"]
    );
}
