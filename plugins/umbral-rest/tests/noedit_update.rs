//! gaps8 #104: an update that CHANGES a `#[umbral(noedit)]` column is refused, naming the column.
//!
//! `noedit` is a value supplied ONCE, when the record is created, and read-only afterwards
//! (gaps8 #87 / #91). The admin JSON API enforces that, and this is the REST half. Before
//! this, `PATCH` / `PUT` over REST wrote a `noedit` column like any other: the ORM's JSON
//! update path stripped `noform` columns and not `noedit` ones, while the REST docs said the
//! ORM stripped both. So one model meant "set once" in the admin and "freely writable" over
//! REST, which for an owner or key column is exactly the thing `noedit` is for.
//!
//! The rule is a refusal, not a silent drop: a client that tries to change the column learns it
//! cannot, in the same flat field-error body every other REST validation error uses (`400`,
//! `code`, and the field name mapping to a list of messages), and the whole write is refused, so
//! nothing else in the body lands either. A value EQUAL to the stored one is not a change: a PUT
//! must carry the whole object, so a client that reads a record and PUTs it back sends every
//! `noedit` column unchanged, and that is accepted and writes nothing to the column.
//!
//! These tests go through the real router and read the rows back with raw SQL:
//!
//! - a create writes a `noedit` column (the half that must keep working);
//! - a `PATCH` and a bulk `PATCH` that change it are refused, by name, and change nothing;
//! - a `PUT` echoing the record back is accepted and changes nothing, and a `PUT` that echoes the
//!   `noedit` column while editing another still saves the edit;
//! - an update that does not name it still works.

#![allow(dead_code, private_interfaces)]

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use http_body_util::BodyExt;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
use tokio::sync::OnceCell;
use tower::ServiceExt;
use umbral_rest::{AllowAny, ResourceConfig, RestPlugin};

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "ne_account")]
struct NeAccount {
    id: i64,
    /// Supplied once, when the account is created.
    #[umbral(noedit, unique, max_length = 40)]
    handle: String,
    #[umbral(max_length = 60)]
    display: String,
}

static BOOT: OnceCell<axum::Router> = OnceCell::const_new();

async fn boot() -> axum::Router {
    BOOT.get_or_init(|| async {
        let settings = umbral::Settings::from_env().expect("figment defaults");
        let tmp = tempfile::tempdir().expect("tempdir");
        let path = tmp.path().join("noedit_update.sqlite");
        std::mem::forget(tmp);
        let pool = SqlitePoolOptions::new()
            .max_connections(5)
            .connect_with(
                SqliteConnectOptions::new()
                    .busy_timeout(std::time::Duration::from_secs(5))
                    .filename(&path)
                    .create_if_missing(true),
            )
            .await
            .expect("pool");

        let app = umbral::App::builder()
            .settings(settings)
            .database("default", pool)
            .model::<NeAccount>()
            .plugin(
                RestPlugin::default()
                    .default_permission(AllowAny)
                    .resource(ResourceConfig::for_::<NeAccount>().bulk()),
            )
            .build()
            .expect("App::build");
        umbral::migrate::create_tables_for_tests()
            .await
            .expect("create the test schema");
        app.into_router()
    })
    .await
    .clone()
}

async fn send(method: &str, uri: &str, body: Value) -> (StatusCode, Value) {
    let router = boot().await;
    let req = Request::builder()
        .method(method)
        .uri(uri)
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(body.to_string()))
        .unwrap();
    let resp = router.oneshot(req).await.expect("oneshot");
    let status = resp.status();
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    let parsed: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, parsed)
}

/// Create an account over REST and return its id (a create is allowed to name `handle`).
async fn create(handle: &str, display: &str) -> i64 {
    let (status, body) = send(
        "POST",
        "/api/ne_account/",
        json!({ "handle": handle, "display": display }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "create; body: {body}");
    body["id"]
        .as_i64()
        .unwrap_or_else(|| panic!("no id in {body}"))
}

/// Boot the app so the ambient pool (`umbral::db::pool()`) is set.
///
/// `row` reads the table through that pool, not through the router, so the `Router` that `boot`
/// returns is not needed here and is dropped on purpose (it is `#[must_use]`, so a bare
/// `boot().await;` is a clippy error under `-D warnings`).
async fn ensure_booted() {
    let _ = boot().await;
}

/// `(handle, display)` of one account, straight from the table.
async fn row(id: i64) -> (String, String) {
    ensure_booted().await;
    sqlx::query_as("SELECT handle, display FROM ne_account WHERE id = ?")
        .bind(id)
        .fetch_one(&umbral::db::pool())
        .await
        .expect("read account")
}

/// A refusal that names `field` in the flat field-error body, with a message that says why.
fn assert_refused_naming(status: StatusCode, body: &Value, field: &str) {
    assert_eq!(status, StatusCode::BAD_REQUEST, "status; body: {body}");
    let messages = body[field]
        .as_array()
        .unwrap_or_else(|| panic!("no error under `{field}`: {body}"));
    assert!(
        messages.iter().any(|m| m
            .as_str()
            .is_some_and(|m| m.contains("after it is created"))),
        "the message must say the column cannot change once created; got: {body}"
    );
}

// ---------------------------------------------------------------------------
// A create writes it; an update that names it is refused
// ---------------------------------------------------------------------------

#[tokio::test]
async fn a_create_writes_a_noedit_column() {
    let id = create("ada", "Ada L.").await;

    assert_eq!(row(id).await, ("ada".to_string(), "Ada L.".to_string()));
}

#[tokio::test]
async fn a_patch_that_changes_a_noedit_column_is_refused_by_name_and_changes_nothing() {
    let id = create("grace", "Grace").await;

    let (status, body) = send(
        "PATCH",
        &format!("/api/ne_account/{id}"),
        json!({ "handle": "hopper", "display": "Grace H." }),
    )
    .await;

    assert_refused_naming(status, &body, "handle");
    assert_eq!(
        row(id).await,
        ("grace".to_string(), "Grace".to_string()),
        "the whole write is refused: `display` did not change either"
    );
}

#[tokio::test]
async fn a_put_echoing_the_record_back_is_accepted_and_changes_nothing() {
    let id = create("hedy", "Hedy").await;

    let (status, body) = send(
        "PUT",
        &format!("/api/ne_account/{id}"),
        json!({ "id": id, "handle": "hedy", "display": "Hedy" }),
    )
    .await;

    assert_eq!(status, StatusCode::OK, "echo; body: {body}");
    assert_eq!(row(id).await, ("hedy".to_string(), "Hedy".to_string()));
}

#[tokio::test]
async fn a_put_that_echoes_the_noedit_column_and_edits_another_still_saves_the_edit() {
    let id = create("lise", "Lise").await;

    let (status, body) = send(
        "PUT",
        &format!("/api/ne_account/{id}"),
        json!({ "handle": "lise", "display": "Lise M." }),
    )
    .await;

    assert_eq!(status, StatusCode::OK, "echo plus edit; body: {body}");
    assert_eq!(
        row(id).await,
        ("lise".to_string(), "Lise M.".to_string()),
        "`display` changed; `handle` was echoed unchanged"
    );
}

#[tokio::test]
async fn a_bulk_patch_with_one_changed_noedit_column_is_refused_and_no_item_lands() {
    let first = create("bulk-a", "A").await;
    let second = create("bulk-b", "B").await;

    // The first item echoes its `noedit` column unchanged and edits another (fine on its own);
    // the second CHANGES it. The batch is one transaction, so the first lands nowhere either.
    let (status, body) = send(
        "PATCH",
        "/api/ne_account/",
        json!([
            { "id": first, "handle": "bulk-a", "display": "A2" },
            { "id": second, "handle": "bulk-z" },
        ]),
    )
    .await;

    assert_eq!(status, StatusCode::BAD_REQUEST, "status; body: {body}");
    assert!(
        body.to_string().contains("handle"),
        "the refusal names the column; got: {body}"
    );
    assert_eq!(
        row(first).await,
        ("bulk-a".to_string(), "A".to_string()),
        "the bulk update is one transaction: the item before the refused one rolled back"
    );
    assert_eq!(row(second).await, ("bulk-b".to_string(), "B".to_string()));
}

#[tokio::test]
async fn an_update_that_does_not_name_the_noedit_column_still_works() {
    let id = create("katherine", "Katherine").await;

    let (status, body) = send(
        "PATCH",
        &format!("/api/ne_account/{id}"),
        json!({ "display": "Katherine J." }),
    )
    .await;

    assert_eq!(status, StatusCode::OK, "update; body: {body}");
    assert_eq!(
        row(id).await,
        ("katherine".to_string(), "Katherine J.".to_string()),
        "`display` changed and `handle` is as it was created"
    );
}
