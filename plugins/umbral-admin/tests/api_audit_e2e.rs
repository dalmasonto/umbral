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

use api_support::{Browser, Reply, get, session_for, signed_in, sqlite_pool};
use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use http_body_util::BodyExt;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::OnceCell;
use tower::ServiceExt;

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
#[umbral(table = "e2eorder", audited)]
struct E2eOrder {
    id: i64,
    #[umbral(max_length = 20)]
    number: String,
}

/// Audited inline child, edited on its parent.
#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "e2eline", audited)]
struct E2eLine {
    id: i64,
    parent: ForeignKey<E2eOrder>,
    #[umbral(max_length = 10)]
    sku: String,
    qty: i64,
}

/// Audited, with a secret column the admin sets through its password dialog.
#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "e2eaccount", audited)]
struct E2eAccount {
    id: i64,
    #[umbral(max_length = 40)]
    name: String,
    #[umbral(secret)]
    pw: String,
}

struct Fixture {
    router: axum::Router,
    alice: Browser,
    alice_id: i64,
    bob: Browser,
    bob_id: i64,
    /// A third person, signed in for the template admin (HTML forms).
    carol_session: String,
    carol_csrf: String,
    carol_id: i64,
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

        let (carol_id, carol_session) = session_for("e2e_carol", true, true).await;
        let grant = get(&router, "/admin/api/bootstrap", None).await;
        let carol_csrf = grant.body["error"]["csrf"]["token"]
            .as_str()
            .unwrap_or_else(|| panic!("no csrf grant: {}", grant.raw))
            .to_string();

        Fixture {
            router,
            alice,
            alice_id,
            bob,
            bob_id,
            carol_session,
            carol_csrf,
            carol_id,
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
// The password dialog: a server-set secret column
// ---------------------------------------------------------------------------

/// One request as the template admin's browser sends it, with a form body.
async fn form_post(uri: &str, cookie: &str, csrf: &str, form: &str) -> (StatusCode, String) {
    let f = boot().await;
    let resp = f
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri(uri)
                .header(header::COOKIE, cookie)
                .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
                .header("X-CSRF-Token", csrf)
                .body(Body::from(form.to_string()))
                .expect("request"),
        )
        .await
        .expect("oneshot");
    let status = resp.status();
    let bytes = resp.into_body().collect().await.expect("body").to_bytes();
    (status, String::from_utf8_lossy(&bytes).into_owned())
}

#[tokio::test]
async fn a_password_change_is_recorded_as_changed_and_the_hash_is_never_shown() {
    let f = boot().await;
    let account: i64 =
        sqlx::query("INSERT INTO e2eaccount (name, pw) VALUES ('svc', 'placeholder')")
            .execute(&umbral::db::pool())
            .await
            .expect("seed account")
            .last_insert_rowid();

    let cookie = format!("{}; umbral_csrf_token={}", f.carol_session, f.carol_csrf);
    let (status, body) = form_post(
        &format!("/admin/e2eaccount/{account}/change-password"),
        &cookie,
        &f.carol_csrf,
        "new_password=correct-horse-battery&confirm_password=correct-horse-battery",
    )
    .await;
    assert!(
        status.is_success() || status.is_redirection(),
        "change password: {status} {body}"
    );
    let stored: String = sqlx::query_scalar("SELECT pw FROM e2eaccount WHERE id = ?")
        .bind(account)
        .fetch_one(&umbral::db::pool())
        .await
        .expect("read pw");
    assert_ne!(stored, "placeholder", "the password was changed");

    let events = history("e2eaccount", account).await;
    assert_eq!(actions(&events), vec!["update"], "{events:?}");
    assert_admin_event(&events[0], "update", f.carol_id);

    let detail = event_detail(&events[0]).await;
    assert_eq!(
        detail["changes"],
        json!([{ "field": "pw", "label": "Pw", "redacted": true }]),
        "a secret column is changed, with no value: {detail}"
    );
    // Neither the new password nor its hash reaches the Audit log.
    let raw = detail.to_string();
    assert!(!raw.contains("correct-horse-battery"), "{raw}");
    assert!(
        !raw.contains(&stored),
        "the hash is in the audit log: {raw}"
    );
}
