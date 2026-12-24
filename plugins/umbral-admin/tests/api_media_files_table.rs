#![allow(dead_code)]
//! The Media files table, the storage plugin's ledger of every file it holds (MF2, MF3).
//!
//! - **MF2.** A media file is named by the filename the client sent, never by the
//!   `<uuid>-<name>` key it is stored under: the sheet's title, the list's first column and the
//!   search palette all read the one name function.
//! - **MF3.** The table is shown and not written. A row is how the file access gate learns who
//!   owns a file, and the file and its row go together, so a `key` or an `owner` changed by
//!   hand, or a row deleted by hand, breaks the tie. A permission cannot stop it (a superuser
//!   holds every one), so the admin treats the table as read-only: a change and a delete are
//!   refused with the reason, the schema says so, and the owner arrives as stored (the uploading
//!   user's primary key, or null for a public file) for the client to word.
//!
//! Real rows and the real JSON API, as a SUPERUSER.

mod api_support;

use api_support::{Browser, Reply, signed_in, sqlite_pool};
use axum::http::Method;
use serde_json::{Value, json};
use tokio::sync::OnceCell;

use umbral_admin::AdminPlugin;
use umbral_auth::{AuthPlugin, AuthUser};
use umbral_sessions::SessionsPlugin;

struct Fixture {
    router: axum::Router,
    superuser: Browser,
    /// An upload owned by user 1.
    owned: i64,
    /// A public file: no owner.
    public: i64,
}

static BOOT: OnceCell<Fixture> = OnceCell::const_new();

const UUID: &str = "5c9498e0-a95a-4444-8dda-388074fd3418";

async fn boot() -> &'static Fixture {
    BOOT.get_or_init(|| async {
        let settings = umbral::Settings::from_env().expect("settings");
        let pool = sqlite_pool("api_media_files_table").await;
        let app = umbral::App::builder()
            .settings(settings)
            .database("default", pool)
            .plugin(AuthPlugin::<AuthUser>::default())
            .plugin(SessionsPlugin::default().without_auto_layer())
            .plugin(AdminPlugin::default())
            .model::<umbral_storage::MediaFile>()
            .build()
            .expect("App::build");
        umbral::migrate::create_tables_for_tests()
            .await
            .expect("create the test schema");
        let router = app.into_router();
        let superuser = signed_in(&router, "mft_root", true, true).await;
        let insert = |key: String, filename: &'static str, owner: Option<&'static str>| async move {
            sqlx::query(
                "INSERT INTO media_file (key, filename, content_type, size, uploaded_at, status, owner) \
                 VALUES (?, ?, 'application/pdf', 12, '2026-12-24T09:00:00+00:00', 'ready', ?)",
            )
            .bind(key)
            .bind(filename)
            .bind(owner)
            .execute(&umbral::db::pool())
            .await
            .expect("seed a media file")
            .last_insert_rowid()
        };
        let owned = insert(format!("{UUID}-quarterly-report.pdf"), "quarterly-report.pdf", Some("1")).await;
        let public = insert(
            "7d1f0c52-1a2b-4c3d-8e4f-5a6b7c8d9e0f-brochure.pdf".to_string(),
            "brochure.pdf",
            None,
        )
        .await;
        Fixture {
            router,
            superuser,
            owned,
            public,
        }
    })
    .await
}

async fn send(method: Method, uri: &str, body: Option<Value>) -> Reply {
    let f = boot().await;
    f.superuser.send(&f.router, method, uri, body).await
}

async fn get(uri: &str) -> Reply {
    let f = boot().await;
    f.superuser.get(&f.router, uri).await
}

async fn row(id: i64) -> (String, String, Option<String>) {
    boot().await;
    sqlx::query_as("SELECT key, filename, owner FROM media_file WHERE id = ?")
        .bind(id)
        .fetch_optional(&umbral::db::pool())
        .await
        .expect("read the row")
        .unwrap_or_else(|| panic!("media_file {id} is gone"))
}

#[tokio::test]
async fn a_media_file_is_named_by_its_filename_not_by_its_key() {
    let f = boot().await;

    // The sheet's title.
    let r = get(&format!("/admin/api/models/media_file/{}", f.owned)).await;
    assert_eq!(r.status.as_u16(), 200, "{}", r.raw);
    assert_eq!(r.body["label"], "quarterly-report.pdf", "{}", r.raw);
    assert_eq!(r.body["link"]["label"], "quarterly-report.pdf", "{}", r.raw);

    // The list's first column is the name, and the key is still there beside it.
    let list = get("/admin/api/models/media_file").await;
    assert_eq!(list.status.as_u16(), 200, "{}", list.raw);
    let columns: Vec<&str> = list.body["columns"]
        .as_array()
        .expect("columns")
        .iter()
        .map(|c| c["key"].as_str().expect("key"))
        .collect();
    assert_eq!(columns.first().copied(), Some("filename"), "{columns:?}");
    // The key is an unbounded text column, so the changelist leaves it out as it does any long
    // value; it is still on the sheet, where the full storage key can be read and copied.
    assert_eq!(
        r.body["record"]["key"],
        format!("{UUID}-quarterly-report.pdf"),
        "{}",
        r.raw
    );

    // The palette finds it and calls it by that name.
    let found = get("/admin/api/search?q=quarterly").await;
    assert_eq!(found.status.as_u16(), 200, "{}", found.raw);
    let hit = found.body["results"]
        .as_array()
        .expect("results")
        .iter()
        .find(|hit| hit["table"] == "media_file")
        .unwrap_or_else(|| panic!("no media file in {}", found.raw));
    assert_eq!(hit["label"], "quarterly-report.pdf", "{hit}");
}

#[tokio::test]
async fn the_table_is_visible_and_says_it_can_be_neither_changed_nor_deleted() {
    let f = boot().await;

    let schema = get("/admin/api/models/media_file/schema").await;
    assert_eq!(schema.status.as_u16(), 200, "{}", schema.raw);
    assert_eq!(
        schema.body["perms"],
        json!({ "view": true, "add": false, "change": false, "delete": false }),
        "a superuser holds every permission, so it is the table that says no: {}",
        schema.raw
    );

    let record = get(&format!("/admin/api/models/media_file/{}", f.owned)).await;
    assert_eq!(
        record.body["perms"],
        json!({ "view": true, "add": false, "change": false, "delete": false }),
        "{}",
        record.raw
    );
    // What a row offers is named in plain keys: it can be opened, and that is all.
    assert_eq!(
        record.body["row_actions"],
        json!(["view"]),
        "{}",
        record.raw
    );
    let list = get("/admin/api/models/media_file").await;
    assert_eq!(
        list.body["row_actions"][f.owned.to_string()],
        json!(["view"]),
        "{}",
        list.raw
    );
    // And the table offers no bulk delete in its action catalog.
    let offered: Vec<&str> = schema.body["actions"]
        .as_array()
        .expect("actions")
        .iter()
        .filter_map(|a| a["key"].as_str())
        .collect();
    assert!(
        offered.contains(&"view"),
        "the catalog was read: {offered:?}"
    );
    assert!(
        !offered.contains(&"delete") && !offered.contains(&"edit"),
        "no edit or delete is offered on a read-only table: {offered:?}"
    );
}

#[tokio::test]
async fn a_change_a_delete_and_a_bulk_delete_are_refused_with_the_reason_and_write_nothing() {
    let f = boot().await;
    let before = row(f.owned).await;
    let sentence =
        "This is the framework's own record of what it stores. It can be read here, not changed.";

    // Changing the key or the owner by hand would publish or hide a file.
    let changed = send(
        Method::PATCH,
        &format!("/admin/api/models/media_file/{}", f.owned),
        Some(json!({ "owner": "999", "status": "failed" })),
    )
    .await;
    assert_eq!(changed.status.as_u16(), 403, "{}", changed.raw);
    assert_eq!(
        changed.body["error"]["message"], sentence,
        "{}",
        changed.raw
    );

    let deleted = send(
        Method::DELETE,
        &format!("/admin/api/models/media_file/{}", f.owned),
        None,
    )
    .await;
    assert_eq!(deleted.status.as_u16(), 403, "{}", deleted.raw);
    assert_eq!(
        deleted.body["error"]["message"], sentence,
        "{}",
        deleted.raw
    );

    let bulk = send(
        Method::POST,
        "/admin/api/models/media_file/actions/delete",
        Some(json!({ "ids": [f.owned, f.public] })),
    )
    .await;
    assert_eq!(bulk.status.as_u16(), 403, "{}", bulk.raw);
    assert_eq!(
        bulk.body["error"]["message"], sentence,
        "the route that deletes a selection says what the one that deletes a record says: {}",
        bulk.raw
    );

    assert_eq!(row(f.owned).await, before, "nothing was written");
    row(f.public).await;
}

/// The owner arrives as it is stored: the uploading user's key, or null for a public file. The
/// client words it ("User 1", "No owner"); the server does not put words in a column's value.
#[tokio::test]
async fn the_owner_arrives_as_stored() {
    let f = boot().await;

    let owned = get(&format!("/admin/api/models/media_file/{}", f.owned)).await;
    assert_eq!(owned.body["record"]["owner"], "1", "{}", owned.raw);
    let public = get(&format!("/admin/api/models/media_file/{}", f.public)).await;
    assert!(public.body["record"]["owner"].is_null(), "{}", public.raw);
}
