//! One record through the JSON API: `GET`, `POST`, `PATCH` and `DELETE` on
//! `<admin base>/api/models/{table}[/{id}]`.
//!
//! The write endpoints are a second TRANSPORT onto the template admin's one
//! write pipeline (readonly / noform / privileged guards, `validate_form`, the
//! atomic parent + M2M transaction, the audit log), so a JSON write and a form
//! write cannot diverge. These tests pin what the SPA depends on:
//!
//! - the detail document: typed values, link targets `{ id, table, label }`
//!   for every related record, M2M selections, reverse relations, and the
//!   actions the viewer has on the record;
//! - writes are validated per field (422), mass assignment is closed (readonly
//!   and secret columns), and a duplicate surfaces on the offending field;
//! - PATCH is partial: a field that is not in the body keeps its value, and so
//!   does an M2M relation that is not in the body;
//! - every mutation is CSRF-protected and writes an audit entry.

#![allow(dead_code)]

mod api_support;

use api_support::{Browser, Reply, signed_in, sqlite_pool};
use axum::http::Method;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::OnceCell;

use umbral::orm::{ForeignKey, M2M};
use umbral_admin::AdminPlugin;
use umbral_auth::{AuthPlugin, AuthUser};
use umbral_sessions::SessionsPlugin;

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "recauthor")]
struct RecAuthor {
    id: i64,
    #[umbral(string)]
    name: String,
}

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "rectag")]
struct RecTag {
    id: i64,
    #[umbral(string)]
    label: String,
}

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "recpost")]
struct RecPost {
    id: i64,
    #[umbral(max_length = 20, unique)]
    title: String,
    subtitle: Option<String>,
    views: i64,
    published: bool,
    /// An instant: RFC 3339 on the wire.
    published_at: Option<chrono::DateTime<chrono::Utc>>,
    author: Option<ForeignKey<RecAuthor>>,
    /// Not editable through the admin: a write that names it must not land.
    #[umbral(noedit)]
    source: Option<String>,
    /// Never serialized to a client and never advertised by the schema.
    #[umbral(secret)]
    api_token: Option<String>,
    /// Junction table: `recpost_tags`.
    #[sqlx(skip)]
    #[umbral(m2m = "rectag")]
    tags: M2M<RecTag>,
}

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "reccomment")]
struct RecComment {
    id: i64,
    post: ForeignKey<RecPost>,
    text: String,
}

struct Fixture {
    router: axum::Router,
    staff: Browser,
    ada: i64,
    rust: i64,
    web: i64,
}

static BOOT: OnceCell<Fixture> = OnceCell::const_new();

async fn boot() -> &'static Fixture {
    BOOT.get_or_init(|| async {
        let settings = umbral::Settings::from_env().expect("settings");
        let pool = sqlite_pool("api_records").await;
        let app = umbral::App::builder()
            .settings(settings)
            .database("default", pool)
            .plugin(AuthPlugin::<AuthUser>::default())
            .plugin(SessionsPlugin::default().without_auto_layer())
            .plugin(AdminPlugin::default())
            .model::<RecAuthor>()
            .model::<RecTag>()
            .model::<RecPost>()
            .model::<RecComment>()
            .build()
            .expect("App::build");
        umbral::migrate::create_tables_for_tests()
            .await
            .expect("create the test schema");
        let router = app.into_router();

        let pool = umbral::db::pool();
        let ada = sqlx::query("INSERT INTO recauthor (name) VALUES ('Ada')")
            .execute(&pool)
            .await
            .expect("seed author")
            .last_insert_rowid();
        let rust = sqlx::query("INSERT INTO rectag (label) VALUES ('rust')")
            .execute(&pool)
            .await
            .expect("seed tag")
            .last_insert_rowid();
        let web = sqlx::query("INSERT INTO rectag (label) VALUES ('web')")
            .execute(&pool)
            .await
            .expect("seed tag")
            .last_insert_rowid();

        let staff = signed_in(&router, "rec_staff", true, false).await;
        Fixture {
            router,
            staff,
            ada,
            rust,
            web,
        }
    })
    .await
}

/// Insert a post directly and return its id. `title` must be unique and at most
/// 20 characters.
async fn seed_post(title: &str, views: i64, author: Option<i64>) -> i64 {
    // Every helper that touches the ambient pool boots the app first, so a
    // test may call it before any request helper without depending on order.
    boot().await;
    let pool = umbral::db::pool();
    sqlx::query(
        "INSERT INTO recpost (title, views, published, author, api_token) \
         VALUES (?, ?, 0, ?, 'TOPSECRET')",
    )
    .bind(title)
    .bind(views)
    .bind(author)
    .execute(&pool)
    .await
    .expect("seed post")
    .last_insert_rowid()
}

async fn link_tag(post: i64, tag: i64) {
    // Every helper that touches the ambient pool boots the app first, so a
    // test may call it before any request helper without depending on order.
    boot().await;
    let pool = umbral::db::pool();
    sqlx::query("INSERT INTO recpost_tags (parent_id, child_id) VALUES (?, ?)")
        .bind(post)
        .bind(tag)
        .execute(&pool)
        .await
        .expect("seed junction");
}

async fn count_where_title(title: &str) -> i64 {
    // Every helper that touches the ambient pool boots the app first, so a
    // test may call it before any request helper without depending on order.
    boot().await;
    let pool = umbral::db::pool();
    sqlx::query_scalar("SELECT COUNT(*) FROM recpost WHERE title = ?")
        .bind(title)
        .fetch_one(&pool)
        .await
        .expect("count")
}

fn record_uri(id: i64) -> String {
    format!("/admin/api/models/recpost/{id}")
}

async fn create(body: Value) -> Reply {
    let f = boot().await;
    f.staff
        .send(
            &f.router,
            Method::POST,
            "/admin/api/models/recpost",
            Some(body),
        )
        .await
}

async fn patch(id: i64, body: Value) -> Reply {
    let f = boot().await;
    f.staff
        .send(&f.router, Method::PATCH, &record_uri(id), Some(body))
        .await
}

async fn show(id: i64) -> Reply {
    let f = boot().await;
    f.staff.get(&f.router, &record_uri(id)).await
}

fn assert_ok(r: &Reply, status: u16) {
    assert_eq!(r.status.as_u16(), status, "status; body: {}", r.raw);
    assert!(r.is_json(), "must be JSON; body: {}", r.raw);
}

fn assert_error(r: &Reply, status: u16, code: &str) {
    assert_eq!(r.status.as_u16(), status, "status; body: {}", r.raw);
    assert!(r.is_json(), "must be JSON; body: {}", r.raw);
    assert_eq!(r.body["error"]["code"], code, "code; body: {}", r.raw);
}

fn tag_ids(doc: &Value) -> Vec<i64> {
    let mut ids: Vec<i64> = doc["m2m"]["tags"]
        .as_array()
        .unwrap_or_else(|| panic!("no m2m.tags array: {doc}"))
        .iter()
        .map(|t| t["id"].as_i64().expect("tag id"))
        .collect();
    ids.sort();
    ids
}

async fn audit_actions(id: i64) -> Vec<String> {
    // Every helper that touches the ambient pool boots the app first, so a
    // test may call it before any request helper without depending on order.
    boot().await;
    umbral_admin::models::audit_for_object("recpost", &id.to_string(), 20)
        .await
        .expect("audit lookup")
        .into_iter()
        .map(|e| e.action)
        .collect()
}

// ---------------------------------------------------------------------------
// GET one record
// ---------------------------------------------------------------------------

#[tokio::test]
async fn detail_requires_a_session_and_names_a_missing_record() {
    let f = boot().await;

    let anon = api_support::get(&f.router, &record_uri(1), None).await;
    assert_error(&anon, 401, "unauthenticated");

    let no_model = f.staff.get(&f.router, "/admin/api/models/nope/1").await;
    assert_error(&no_model, 404, "not_found");

    let no_row = show(987_654).await;
    assert_error(&no_row, 404, "not_found");
}

#[tokio::test]
async fn detail_returns_the_typed_record_with_link_targets() {
    let f = boot().await;
    let post = seed_post("detail-post", 40, Some(f.ada)).await;
    link_tag(post, f.rust).await;
    link_tag(post, f.web).await;
    let pool = umbral::db::pool();
    for text in ["c1", "c2"] {
        sqlx::query("INSERT INTO reccomment (post, text) VALUES (?, ?)")
            .bind(post)
            .bind(text)
            .execute(&pool)
            .await
            .expect("seed comment");
    }

    let r = show(post).await;

    assert_ok(&r, 200);
    let rec = &r.body["record"];
    assert_eq!(rec["id"], post);
    assert_eq!(rec["title"], "detail-post");
    assert_eq!(rec["views"], 40, "a number stays a number");
    assert_eq!(rec["published"], false, "a boolean stays a boolean");
    assert!(rec["subtitle"].is_null());
    assert!(
        rec.get("api_token").is_none(),
        "a secret column is never returned: {rec}"
    );

    // Every related record is a link target the client does not have to guess.
    assert_eq!(
        rec["author"],
        json!({ "id": f.ada, "table": "recauthor", "label": "Ada" })
    );
    assert_eq!(
        r.body["link"],
        json!({ "id": post, "table": "recpost", "label": "detail-post" }),
        "the record names itself as a link target (breadcrumbs, history, ⌘K)"
    );
    assert_eq!(r.body["label"], "detail-post");
    assert_eq!(r.body["table"], "recpost");
    assert_eq!(r.body["pk"], "id");
    assert_eq!(r.body["soft_delete"], false);
    assert_eq!(r.body["inlines"], json!([]), "no inlines declared");

    // Many-to-many selections are link targets too.
    let tags = r.body["m2m"]["tags"].as_array().expect("tags");
    assert_eq!(tags.len(), 2, "{}", r.raw);
    for tag in tags {
        assert_eq!(tag["table"], "rectag");
        assert!(tag["label"].is_string(), "{tag}");
    }
    assert_eq!(tag_ids(&r.body), {
        let mut want = vec![f.rust, f.web];
        want.sort();
        want
    });

    // Reverse relations name the related list to open, with a count.
    let reverse = r.body["reverse"].as_array().expect("reverse array");
    let comments = reverse
        .iter()
        .find(|rel| rel["table"] == "reccomment")
        .unwrap_or_else(|| panic!("no reccomment reverse relation: {}", r.raw));
    assert_eq!(comments["field"], "post");
    assert_eq!(comments["count"], 2);

    // What the viewer can do with this record.
    assert_eq!(r.body["perms"]["change"], true);
    assert_eq!(r.body["row_actions"], json!(["view", "edit", "delete"]));
}

// ---------------------------------------------------------------------------
// POST: create
// ---------------------------------------------------------------------------

#[tokio::test]
async fn create_inserts_the_row_relations_and_an_audit_entry() {
    let f = boot().await;

    let r = create(json!({
        "title": "created-one",
        "views": 5,
        "published": true,
        "subtitle": null,
        "author": f.ada,
        "tags": [f.rust, f.web],
    }))
    .await;

    assert_ok(&r, 201);
    let id = r.body["record"]["id"].as_i64().expect("new id");
    assert_eq!(r.body["record"]["title"], "created-one");
    assert_eq!(r.body["record"]["views"], 5);
    assert_eq!(r.body["record"]["published"], true);
    assert_eq!(
        r.body["record"]["author"],
        json!({ "id": f.ada, "table": "recauthor", "label": "Ada" })
    );
    assert_eq!(tag_ids(&r.body).len(), 2, "relations saved: {}", r.raw);
    assert_eq!(
        count_where_title("created-one").await,
        1,
        "the row is really there"
    );
    assert!(
        audit_actions(id).await.contains(&"create".to_string()),
        "a create is audit-logged"
    );

    // And the read endpoint agrees with what the write returned.
    let again = show(id).await;
    assert_eq!(again.body["record"], r.body["record"]);
}

#[tokio::test]
async fn create_reports_every_invalid_field_at_once_and_writes_nothing() {
    let missing = create(json!({})).await;
    assert_error(&missing, 422, "validation_failed");
    assert!(
        missing.body["error"]["fields"]["title"][0].is_string(),
        "{}",
        missing.raw
    );
    assert!(
        missing.body["error"]["fields"]["views"][0].is_string(),
        "{}",
        missing.raw
    );

    let too_long = create(json!({ "title": "x".repeat(21), "views": 1, "published": false })).await;
    assert_error(&too_long, 422, "validation_failed");
    assert!(
        too_long.body["error"]["fields"]["title"][0]
            .as_str()
            .is_some_and(|m| m.contains("20")),
        "the max_length is named: {}",
        too_long.raw
    );

    let not_a_number =
        create(json!({ "title": "bad-num", "views": "abc", "published": false })).await;
    assert_error(&not_a_number, 422, "validation_failed");
    assert!(not_a_number.body["error"]["fields"]["views"][0].is_string());

    assert_eq!(
        count_where_title("bad-num").await,
        0,
        "a rejected create writes nothing"
    );
}

#[tokio::test]
async fn create_closes_mass_assignment_on_readonly_and_secret_columns() {
    // A column the schema does not list (a secret) is unknown, not silently
    // writable: a client can only write what the schema tells it about.
    let secret = create(json!({
        "title": "mass-secret", "views": 1, "published": false, "api_token": "owned"
    }))
    .await;
    assert_error(&secret, 422, "validation_failed");
    assert!(
        secret.body["error"]["fields"]["api_token"][0].is_string(),
        "{}",
        secret.raw
    );
    assert_eq!(count_where_title("mass-secret").await, 0);

    // An unknown name is rejected the same way.
    let unknown = create(json!({
        "title": "mass-unknown", "views": 1, "published": false, "nonsense": 1
    }))
    .await;
    assert_error(&unknown, 422, "validation_failed");
    assert!(unknown.body["error"]["fields"]["nonsense"][0].is_string());

    // The primary key is ignored, so a client can echo a whole record back without
    // error, but cannot set it. `source` is `noedit`: a value supplied ONCE, when
    // the record is created (gaps8 #87), so a create writes it. What an UPDATE does
    // with it is `api_write_once.rs`.
    let ok = create(json!({
        "id": 987_654, "title": "mass-readonly", "views": 1, "published": false,
        "source": "imported"
    }))
    .await;
    assert_ok(&ok, 201);
    assert_ne!(
        ok.body["record"]["id"], 987_654,
        "the primary key is server-assigned"
    );
    assert_eq!(ok.body["record"]["source"], "imported", "{}", ok.raw);
    let pool = umbral::db::pool();
    let stored: Option<String> =
        sqlx::query_scalar("SELECT source FROM recpost WHERE title = 'mass-readonly'")
            .fetch_one(&pool)
            .await
            .expect("read back");
    assert_eq!(
        stored.as_deref(),
        Some("imported"),
        "the noedit column holds the value the create supplied"
    );
}

#[tokio::test]
async fn create_reports_a_duplicate_on_the_offending_field_not_as_a_500() {
    let first = create(json!({ "title": "dup-title", "views": 1, "published": false })).await;
    assert_ok(&first, 201);

    let second = create(json!({ "title": "dup-title", "views": 2, "published": false })).await;

    assert_error(&second, 422, "validation_failed");
    assert_eq!(
        second.body["error"]["fields"]["title"],
        json!(["Another record already has this value."]),
        "the duplicate is attributed to `title`, in words that name no column and quote no value: {}",
        second.raw
    );
    assert_eq!(count_where_title("dup-title").await, 1);
}

#[tokio::test]
async fn create_rejects_a_reference_to_a_row_that_does_not_exist() {
    let f = boot().await;

    let r = create(json!({
        "title": "ref-missing", "views": 1, "published": false,
        "author": 987_654,
        "tags": [f.rust, 987_655],
    }))
    .await;

    assert_error(&r, 422, "validation_failed");
    assert!(
        r.body["error"]["fields"]["author"][0]
            .as_str()
            .is_some_and(|m| m.contains("987654")),
        "the missing author is named on `author`: {}",
        r.raw
    );
    assert!(
        r.body["error"]["fields"]["tags"][0]
            .as_str()
            .is_some_and(|m| m.contains("987655")),
        "the missing tag is named on `tags`: {}",
        r.raw
    );
    assert_eq!(
        count_where_title("ref-missing").await,
        0,
        "nothing was written"
    );
}

#[tokio::test]
async fn create_takes_an_instant_as_rfc3339_and_keeps_the_moment() {
    // 08:06:07 at +03:00 is 05:06:07 UTC.
    let r = create(json!({
        "title": "instant", "views": 1, "published": false,
        "published_at": "2026-03-04T08:06:07+03:00",
    }))
    .await;

    assert_ok(&r, 201);
    let back = r.body["record"]["published_at"]
        .as_str()
        .unwrap_or_else(|| panic!("published_at is an RFC 3339 string: {}", r.raw));
    let got = chrono::DateTime::parse_from_rfc3339(back).expect("RFC 3339 back");
    let want = chrono::DateTime::parse_from_rfc3339("2026-03-04T05:06:07Z").expect("literal");
    assert_eq!(
        got, want,
        "the same instant, whatever offset it is written in"
    );
}

// ---------------------------------------------------------------------------
// PATCH: partial update
// ---------------------------------------------------------------------------

#[tokio::test]
async fn patch_changes_only_the_fields_it_names_and_audits() {
    let id = seed_post("patch-me", 1, None).await;
    // A PUBLISHED row: an HTML form omits an unchecked checkbox, but a JSON PATCH
    // that omits a key means "leave it alone". A partial update must never reset
    // a boolean it did not name.
    sqlx::query("UPDATE recpost SET published = 1 WHERE id = ?")
        .bind(id)
        .execute(&umbral::db::pool())
        .await
        .expect("publish the row");

    let r = patch(id, json!({ "views": 99 })).await;

    assert_ok(&r, 200);
    assert_eq!(r.body["record"]["views"], 99);
    assert_eq!(
        r.body["record"]["title"], "patch-me",
        "an absent field keeps its value"
    );
    assert_eq!(
        r.body["record"]["published"], true,
        "an absent boolean keeps its value (it is not an unchecked checkbox)"
    );
    assert!(audit_actions(id).await.contains(&"update".to_string()));

    // The write is real, not just echoed.
    assert_eq!(show(id).await.body["record"]["views"], 99);
}

#[tokio::test]
async fn patch_leaves_a_relation_alone_unless_the_body_names_it() {
    let f = boot().await;
    let id = seed_post("patch-tags", 1, None).await;
    link_tag(id, f.rust).await;
    link_tag(id, f.web).await;

    // A one-field edit must NOT wipe the relation (the form save path treats an
    // absent M2M field as "nothing selected").
    let untouched = patch(id, json!({ "views": 7 })).await;
    assert_ok(&untouched, 200);
    assert_eq!(
        tag_ids(&untouched.body).len(),
        2,
        "tags survived: {}",
        untouched.raw
    );

    let replaced = patch(id, json!({ "tags": [f.web] })).await;
    assert_ok(&replaced, 200);
    assert_eq!(tag_ids(&replaced.body), vec![f.web]);

    let cleared = patch(id, json!({ "tags": [] })).await;
    assert_ok(&cleared, 200);
    assert!(
        tag_ids(&cleared.body).is_empty(),
        "an explicit empty list clears it"
    );
}

#[tokio::test]
async fn patch_validates_only_the_fields_it_sends() {
    let id = seed_post("patch-valid", 1, None).await;

    // Nothing sent, nothing to validate, nothing changed.
    let nothing = patch(id, json!({})).await;
    assert_ok(&nothing, 200);
    assert_eq!(nothing.body["record"]["title"], "patch-valid");

    // A required field cannot be emptied.
    let blank = patch(id, json!({ "title": "" })).await;
    assert_error(&blank, 422, "validation_failed");
    assert!(
        blank.body["error"]["fields"]["title"][0].is_string(),
        "{}",
        blank.raw
    );
    assert!(
        blank.body["error"]["fields"].get("views").is_none(),
        "a field that was not sent is not reported: {}",
        blank.raw
    );

    let bad = patch(id, json!({ "views": "x" })).await;
    assert_error(&bad, 422, "validation_failed");
    assert_eq!(
        show(id).await.body["record"]["title"],
        "patch-valid",
        "nothing was written"
    );
}

#[tokio::test]
async fn patch_accepts_the_record_it_just_read() {
    let f = boot().await;
    let made = create(json!({
        "title": "echo-me", "views": 3, "published": true,
        "author": f.ada, "published_at": "2026-03-04T05:06:07Z",
        "tags": [f.rust],
    }))
    .await;
    assert_ok(&made, 201);
    let id = made.body["record"]["id"].as_i64().expect("new id");
    let before = show(id).await;

    // A client that sends back exactly what it read: the foreign key as the link
    // it was given, the primary key, a null column and a readonly column. None
    // of that may be an error, and none of it may change the row.
    let echoed = patch(id, before.body["record"].clone()).await;

    assert_ok(&echoed, 200);
    assert_eq!(echoed.body["record"], before.body["record"]);
    assert_eq!(
        tag_ids(&echoed.body),
        vec![f.rust],
        "a relation the body does not name is untouched"
    );
}

#[tokio::test]
async fn patch_names_a_missing_record_and_a_duplicate() {
    let missing = patch(987_655, json!({ "views": 1 })).await;
    assert_error(&missing, 404, "not_found");

    seed_post("patch-dup-a", 1, None).await;
    let b = seed_post("patch-dup-b", 1, None).await;
    let dup = patch(b, json!({ "title": "patch-dup-a" })).await;
    assert_error(&dup, 422, "validation_failed");
    assert_eq!(
        dup.body["error"]["fields"]["title"],
        json!(["Another record already has this value."]),
        "{}",
        dup.raw
    );
}

// ---------------------------------------------------------------------------
// DELETE
// ---------------------------------------------------------------------------

#[tokio::test]
async fn delete_removes_the_row_and_audits_it() {
    let f = boot().await;
    let id = seed_post("delete-me", 1, None).await;

    let r = f
        .staff
        .send(&f.router, Method::DELETE, &record_uri(id), None)
        .await;

    assert_eq!(r.status.as_u16(), 204, "body: {}", r.raw);
    assert_eq!(count_where_title("delete-me").await, 0, "the row is gone");
    assert_error(&show(id).await, 404, "not_found");
    assert!(audit_actions(id).await.contains(&"delete".to_string()));

    let again = f
        .staff
        .send(&f.router, Method::DELETE, &record_uri(id), None)
        .await;
    assert_error(&again, 404, "not_found");
}

#[tokio::test]
async fn deleting_a_referenced_record_is_a_conflict_not_a_server_error() {
    let f = boot().await;
    let id = seed_post("referenced", 1, None).await;
    sqlx::query("INSERT INTO reccomment (post, text) VALUES (?, 'still here')")
        .bind(id)
        .execute(&umbral::db::pool())
        .await
        .expect("seed comment");

    let r = f
        .staff
        .send(&f.router, Method::DELETE, &record_uri(id), None)
        .await;

    assert_error(&r, 409, "conflict");
    assert_eq!(
        count_where_title("referenced").await,
        1,
        "the row is still there"
    );
}

// ---------------------------------------------------------------------------
// CSRF and sessions on mutations
// ---------------------------------------------------------------------------

#[tokio::test]
async fn every_mutation_needs_a_csrf_token_and_writes_nothing_without_one() {
    let f = boot().await;
    let id = seed_post("csrf-guard", 5, None).await;

    let created = f
        .staff
        .send_without_csrf(
            &f.router,
            Method::POST,
            "/admin/api/models/recpost",
            Some(json!({ "title": "csrf-new", "views": 1, "published": false })),
        )
        .await;
    assert_error(&created, 403, "csrf_failed");

    let patched = f
        .staff
        .send_without_csrf(
            &f.router,
            Method::PATCH,
            &record_uri(id),
            Some(json!({ "views": 6 })),
        )
        .await;
    assert_error(&patched, 403, "csrf_failed");

    let deleted = f
        .staff
        .send_without_csrf(&f.router, Method::DELETE, &record_uri(id), None)
        .await;
    assert_error(&deleted, 403, "csrf_failed");

    assert_eq!(count_where_title("csrf-new").await, 0, "no create");
    assert_eq!(
        show(id).await.body["record"]["views"],
        5,
        "no update, no delete"
    );
}

#[tokio::test]
async fn a_mutation_without_a_session_is_a_401_not_a_write() {
    let f = boot().await;
    // The token a fresh browser holds, but no session.
    let grant = api_support::get(&f.router, "/admin/api/bootstrap", None).await;
    let token = grant.body["error"]["csrf"]["token"]
        .as_str()
        .expect("token")
        .to_string();
    let cookie = format!("umbral_csrf_token={token}");

    let r = api_support::call(
        &f.router,
        Method::POST,
        "/admin/api/models/recpost",
        Some(&cookie),
        &[("X-CSRF-Token", token.as_str())],
        Some(json!({ "title": "no-session", "views": 1, "published": false })),
    )
    .await;

    assert_error(&r, 401, "unauthenticated");
    assert_eq!(count_where_title("no-session").await, 0);
}
