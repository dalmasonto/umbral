#![allow(dead_code, private_interfaces)]
//! Files through the Data API: a record's `POST` and `PATCH` take
//! `multipart/form-data`, a stored file is described when it is read, and
//! `POST /api/uploads` stores an editor's image.
//!
//! Real requests against the real router and an in-memory `Storage`, the way
//! the single-page admin sends them. What these tests pin:
//!
//! - a file part is stored, its key lands in the column, and the answer and every
//!   read describe it; a read never carries image dimensions, the write answer
//!   does;
//! - a file reaches a column only by being uploaded: naming a key in JSON is
//!   refused, and the descriptor a read returned, sent back, means "unchanged";
//! - a replaced or removed file is deleted once the record has saved, and kept
//!   when another record still names it;
//! - every file is checked before anything is stored, so a refused request stores
//!   nothing and changes nothing;
//! - the schema says what each file field accepts.

mod api_support;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use api_support::{Browser, Part, Reply, signed_in, sqlite_pool};
use axum::http::Method;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::OnceCell;

use umbral::orm::{FileField, ImageField};
use umbral::plugin::Plugin;
use umbral::storage::{Storage, StorageError, StoredFile, set_storage};
use umbral_admin::{AdminModel, AdminPlugin, FileOptions};
use umbral_auth::{AuthPlugin, AuthUser};
use umbral_sessions::SessionsPlugin;

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "upprofile")]
struct UpProfile {
    id: i64,
    #[umbral(string, unique)]
    name: String,
    /// Optional, capped small and PNG-only by the `AdminModel`.
    avatar: Option<ImageField>,
    /// Optional, no limits of its own.
    cv: Option<FileField>,
    /// Required: a create needs one, and it cannot be removed.
    badge: ImageField,
}

/// A model whose file is supplied once, when the record is created.
#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "updoc")]
struct UpDoc {
    id: i64,
    #[umbral(string)]
    name: String,
    #[umbral(noedit)]
    contract: Option<FileField>,
}

/// In-memory storage that remembers what it holds.
#[derive(Debug, Default)]
struct MemStorage {
    files: Mutex<HashMap<String, Vec<u8>>>,
}

impl MemStorage {
    fn has(&self, key: &str) -> bool {
        self.files.lock().unwrap().contains_key(key)
    }
}

#[umbral::storage::async_trait]
impl Storage for MemStorage {
    async fn store(
        &self,
        filename: &str,
        _content_type: &str,
        bytes: &[u8],
    ) -> Result<StoredFile, StorageError> {
        let key = format!("uploads/{filename}");
        self.files
            .lock()
            .unwrap()
            .insert(key.clone(), bytes.to_vec());
        Ok(StoredFile {
            url: format!("https://cdn.test/{key}"),
            key,
            size: bytes.len() as u64,
        })
    }
    async fn retrieve(&self, key: &str) -> Result<Vec<u8>, StorageError> {
        self.files
            .lock()
            .unwrap()
            .get(key)
            .cloned()
            .ok_or(StorageError::NotFound)
    }
    async fn delete(&self, key: &str) -> Result<(), StorageError> {
        self.files.lock().unwrap().remove(key);
        Ok(())
    }
    fn url(&self, key: &str) -> String {
        format!("https://cdn.test/{key}")
    }
}

static BACKEND: OnceCell<Arc<MemStorage>> = OnceCell::const_new();

struct MemMediaPlugin;

impl Plugin for MemMediaPlugin {
    fn name(&self) -> &'static str {
        "mem_media"
    }
    fn provides_storage(&self) -> bool {
        true
    }
    fn on_ready(
        &self,
        _ctx: &umbral::plugin::AppContext,
    ) -> Result<(), umbral::plugin::PluginError> {
        set_storage(BACKEND.get().cloned().expect("backend set before build"));
        Ok(())
    }
}

struct Fixture {
    router: axum::Router,
    root: Browser,
}

static BOOT: OnceCell<Fixture> = OnceCell::const_new();

async fn boot() -> &'static Fixture {
    BOOT.get_or_init(|| async {
        BACKEND
            .set(Arc::new(MemStorage::default()))
            .expect("set backend once");
        let settings = umbral::Settings::from_env().expect("settings");
        let pool = sqlite_pool("api_uploads").await;
        let profiles = AdminModel::new("upprofile").file_field(
            "avatar",
            FileOptions::new().max_size(2048).accept(&["image/png"]),
        );
        let app = umbral::App::builder()
            .settings(settings)
            .database("default", pool)
            .plugin(AuthPlugin::<AuthUser>::default())
            .plugin(SessionsPlugin::default().without_auto_layer())
            .plugin(MemMediaPlugin)
            .plugin(AdminPlugin::default().register(profiles))
            .model::<UpProfile>()
            .model::<UpDoc>()
            .build()
            .expect("App::build");
        umbral::migrate::create_tables_for_tests()
            .await
            .expect("create the test schema");
        let router = app.into_router();
        let root = signed_in(&router, "up_root", true, true).await;
        Fixture { router, root }
    })
    .await
}

fn storage() -> &'static Arc<MemStorage> {
    BACKEND.get().expect("backend")
}

const TABLE: &str = "/admin/api/models/upprofile";

/// A PNG signature and an IHDR chunk saying `width` by `height`: enough to be
/// recognised as a PNG and measured.
fn png(width: u32, height: u32) -> Vec<u8> {
    let mut b = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 13];
    b.extend_from_slice(b"IHDR");
    b.extend_from_slice(&width.to_be_bytes());
    b.extend_from_slice(&height.to_be_bytes());
    b.extend_from_slice(&[8, 6, 0, 0, 0]);
    b
}

async fn create(body: Value, files: &[Part<'_>]) -> Reply {
    let f = boot().await;
    let body_text = body.to_string();
    let mut parts = vec![Part::json(&body_text)];
    parts.extend(files.iter().map(|p| Part {
        name: p.name,
        filename: p.filename,
        content_type: p.content_type,
        bytes: p.bytes,
    }));
    f.root
        .send_multipart(&f.router, Method::POST, TABLE, &parts)
        .await
}

async fn patch(id: i64, body: Value, files: &[Part<'_>]) -> Reply {
    let f = boot().await;
    let body_text = body.to_string();
    let mut parts = vec![Part::json(&body_text)];
    parts.extend(files.iter().map(|p| Part {
        name: p.name,
        filename: p.filename,
        content_type: p.content_type,
        bytes: p.bytes,
    }));
    f.root
        .send_multipart(&f.router, Method::PATCH, &format!("{TABLE}/{id}"), &parts)
        .await
}

/// A profile with a badge, made the way the admin makes one; returns its id and
/// the badge's key.
async fn profile(name: &str, badge_filename: &str) -> (i64, String) {
    let bytes = png(8, 8);
    let r = create(
        json!({ "name": name }),
        &[Part::file("badge", badge_filename, "image/png", &bytes)],
    )
    .await;
    assert_eq!(r.status.as_u16(), 201, "body: {}", r.raw);
    let id = r.body["link"]["id"].as_i64().expect("the new id");
    let key = r.body["record"]["badge"]["key"]
        .as_str()
        .expect("the badge key")
        .to_string();
    (id, key)
}

fn fields(r: &Reply) -> Value {
    assert_eq!(r.status.as_u16(), 422, "body: {}", r.raw);
    assert_eq!(r.body["error"]["code"], "validation_failed", "{}", r.raw);
    r.body["error"]["fields"].clone()
}

async fn record(id: i64) -> Reply {
    let f = boot().await;
    f.root.get(&f.router, &format!("{TABLE}/{id}")).await
}

#[tokio::test]
async fn the_schema_says_what_each_file_field_accepts() {
    let f = boot().await;

    let r = f.root.get(&f.router, &format!("{TABLE}/schema")).await;

    assert_eq!(r.status.as_u16(), 200, "body: {}", r.raw);
    let all = r.body["fields"].as_array().expect("fields");
    let field = |name: &str| {
        all.iter()
            .find(|f| f["name"] == name)
            .unwrap_or_else(|| panic!("no `{name}` in {}", r.raw))
    };
    // The AdminModel's own limits.
    assert_eq!(field("avatar")["kind"], "image");
    assert_eq!(field("avatar")["max_size"], 2048);
    assert_eq!(field("avatar")["accept"], json!(["image/png"]));
    // An image field with no options: 10 MiB and the image types.
    assert_eq!(field("badge")["max_size"], 10 * 1024 * 1024);
    assert_eq!(
        field("badge")["accept"],
        json!([
            "image/png",
            "image/jpeg",
            "image/gif",
            "image/webp",
            "image/svg+xml"
        ])
    );
    // A file field with no options accepts anything.
    assert_eq!(field("cv")["kind"], "file");
    assert_eq!(field("cv")["accept"], json!([]));
    // `badge` is not nullable and has no default, so it is required.
    assert_eq!(field("badge")["required"], true);
    assert_eq!(field("avatar")["required"], false);
    // A field that is not a file carries neither key.
    assert!(field("name").get("max_size").is_none(), "{}", field("name"));
    assert!(field("name").get("accept").is_none(), "{}", field("name"));
}

#[tokio::test]
async fn an_upload_is_stored_and_the_answer_and_every_read_describe_it() {
    let bytes = png(640, 480);

    let created = create(
        json!({ "name": "describe" }),
        &[
            Part::file("badge", "describe-badge.png", "image/png", &png(1, 1)),
            Part::file("avatar", "describe-avatar.png", "image/png", &bytes),
        ],
    )
    .await;

    assert_eq!(created.status.as_u16(), 201, "body: {}", created.raw);
    // The write answer carries the dimensions of what was just uploaded.
    let uploaded = &created.body["uploaded"]["avatar"];
    assert_eq!(uploaded["filename"], "describe-avatar.png", "{uploaded}");
    assert_eq!(uploaded["mime"], "image/png");
    assert_eq!(uploaded["size"], bytes.len());
    assert_eq!(uploaded["width"], 640);
    assert_eq!(uploaded["height"], 480);
    assert_eq!(uploaded["preview_kind"], "image");
    let key = uploaded["key"].as_str().expect("key").to_string();
    // The backend's own URL is on another origin and never reaches a client:
    // the descriptor carries this origin's signed route instead (gaps8 #112).
    let url = uploaded["url"].as_str().expect("url");
    assert!(
        url.starts_with(&format!("/admin/api/files/{key}?exp=")) && !url.contains("cdn.test"),
        "{url}"
    );
    assert_eq!(
        storage().retrieve(&key).await.expect("stored bytes"),
        bytes,
        "the bytes are in storage"
    );
    // The record holds the key, described. A read has no dimensions.
    let id = created.body["link"]["id"].as_i64().expect("id");
    let read = record(id).await;
    let avatar = &read.body["record"]["avatar"];
    assert_eq!(avatar["key"], key, "{avatar}");
    assert_eq!(avatar["filename"], "describe-avatar.png");
    assert!(
        avatar["width"].is_null() && avatar["height"].is_null(),
        "{avatar}"
    );
    // A list row describes it too.
    let f = boot().await;
    let list = f.root.get(&f.router, TABLE).await;
    let row = list.body["rows"]
        .as_array()
        .expect("rows")
        .iter()
        .find(|r| r["id"] == id)
        .unwrap_or_else(|| panic!("row {id} in {}", list.raw));
    assert_eq!(row["avatar"]["key"], key, "{row}");
}

#[tokio::test]
async fn a_patch_without_the_field_leaves_the_file_alone_and_a_new_file_replaces_it() {
    let (id, badge) = profile("replace", "replace-badge.png").await;
    let first = create_avatar(id, "replace-one.png", &png(4, 4)).await;

    let renamed = patch(id, json!({ "name": "replace renamed" }), &[]).await;
    assert_eq!(renamed.status.as_u16(), 200, "body: {}", renamed.raw);
    assert_eq!(renamed.body["record"]["avatar"]["key"], first, "untouched");
    assert!(storage().has(&first));

    let second = patch(
        id,
        json!({}),
        &[Part::file(
            "avatar",
            "replace-two.png",
            "image/png",
            &png(5, 5),
        )],
    )
    .await;

    assert_eq!(second.status.as_u16(), 200, "body: {}", second.raw);
    let new_key = second.body["record"]["avatar"]["key"]
        .as_str()
        .expect("key");
    assert_ne!(new_key, first);
    assert!(storage().has(new_key));
    assert!(
        !storage().has(&first),
        "the replaced file is deleted once the record saved"
    );
    assert!(storage().has(&badge), "the other file field is untouched");
}

/// Upload an avatar to profile `id` and return its key.
async fn create_avatar(id: i64, filename: &str, bytes: &[u8]) -> String {
    let r = patch(
        id,
        json!({}),
        &[Part::file("avatar", filename, "image/png", bytes)],
    )
    .await;
    assert_eq!(r.status.as_u16(), 200, "body: {}", r.raw);
    r.body["record"]["avatar"]["key"]
        .as_str()
        .expect("avatar key")
        .to_string()
}

#[tokio::test]
async fn null_removes_a_file_and_a_required_file_cannot_be_removed() {
    let (id, badge) = profile("remove", "remove-badge.png").await;
    let avatar = create_avatar(id, "remove-avatar.png", &png(3, 3)).await;

    let removed = patch(id, json!({ "avatar": null }), &[]).await;

    assert_eq!(removed.status.as_u16(), 200, "body: {}", removed.raw);
    assert!(
        removed.body["record"]["avatar"].is_null(),
        "{}",
        removed.raw
    );
    assert!(!storage().has(&avatar), "the removed file is deleted");

    let refused = patch(id, json!({ "badge": null }), &[]).await;
    assert!(
        fields(&refused)["badge"][0]
            .as_str()
            .is_some_and(|m| m.contains("cannot be removed")),
        "{}",
        refused.raw
    );
    assert!(storage().has(&badge), "the required file stays");
}

#[tokio::test]
async fn a_file_cannot_be_attached_by_naming_a_key_and_an_echoed_descriptor_means_unchanged() {
    let (id, badge) = profile("echo", "echo-badge.png").await;

    let forged = patch(id, json!({ "avatar": badge }), &[]).await;
    assert!(
        fields(&forged)["avatar"][0]
            .as_str()
            .is_some_and(|m| m.contains("Upload a file")),
        "{}",
        forged.raw
    );

    // A client sends the record back as it read it.
    let read = record(id).await;
    let echoed = patch(id, read.body["record"].clone(), &[]).await;
    assert_eq!(echoed.status.as_u16(), 200, "body: {}", echoed.raw);
    assert_eq!(echoed.body["record"]["badge"]["key"], badge);
    assert!(
        storage().has(&badge),
        "echoing a descriptor deletes nothing"
    );
}

#[tokio::test]
async fn a_file_that_is_refused_stores_nothing_and_changes_nothing() {
    let (id, badge) = profile("refused", "refused-badge.png").await;

    let too_big = vec![0u8; 3000];
    let r = patch(
        id,
        json!({ "name": "must not change" }),
        &[
            Part::file("avatar", "big.png", "image/png", &too_big),
            Part::file("cv", "ok.txt", "text/plain", b"a cv"),
        ],
    )
    .await;
    let f = fields(&r);
    assert!(
        f["avatar"][0]
            .as_str()
            .is_some_and(|m| m.contains("larger than 2 KB")),
        "{f}"
    );
    // The other, valid file was not stored either, and the name did not change.
    assert!(!storage().has("uploads/ok.txt"), "nothing was stored");
    assert!(!storage().has("uploads/big.png"), "nothing was stored");
    assert_eq!(record(id).await.body["record"]["name"], "refused");

    let wrong_type = patch(
        id,
        json!({}),
        &[Part::file(
            "avatar",
            "doc.pdf",
            "application/pdf",
            b"%PDF-1.4",
        )],
    )
    .await;
    assert!(
        fields(&wrong_type)["avatar"][0]
            .as_str()
            .is_some_and(|m| m.contains("not allowed") && m.contains("PNG")),
        "{}",
        wrong_type.raw
    );

    let script = patch(
        id,
        json!({}),
        &[Part::file(
            "avatar",
            "x.png",
            "image/png",
            b"<script>alert(1)</script>",
        )],
    )
    .await;
    assert!(
        fields(&script)["avatar"][0]
            .as_str()
            .is_some_and(|m| m.contains("does not look like a PNG")),
        "{}",
        script.raw
    );

    let empty = patch(
        id,
        json!({}),
        &[Part::file("avatar", "e.png", "image/png", b"")],
    )
    .await;
    assert_eq!(fields(&empty)["avatar"][0], "The file is empty.");
    for name in ["doc.pdf", "x.png", "e.png"] {
        assert!(
            !storage().has(&format!("uploads/{name}")),
            "{name} was stored"
        );
    }
    assert!(storage().has(&badge));
}

#[tokio::test]
async fn a_file_for_a_field_that_takes_none_or_for_a_field_also_cleared_is_refused() {
    let (id, _) = profile("misplaced", "misplaced-badge.png").await;
    let avatar = create_avatar(id, "misplaced-avatar.png", &png(2, 2)).await;

    let not_a_file_field = patch(
        id,
        json!({}),
        &[Part::file("name", "n.png", "image/png", &png(1, 1))],
    )
    .await;
    assert_eq!(
        fields(&not_a_file_field)["name"][0],
        "This field does not take a file."
    );

    let unknown = patch(
        id,
        json!({}),
        &[Part::file("nope", "n.png", "image/png", &png(1, 1))],
    )
    .await;
    assert_eq!(fields(&unknown)["nope"][0], "Unknown field.");

    let both = patch(
        id,
        json!({ "avatar": null }),
        &[Part::file("avatar", "b.png", "image/png", &png(1, 1))],
    )
    .await;
    assert_eq!(fields(&both)["avatar"][0], "Send a file or null, not both.");
    assert!(storage().has(&avatar), "refused, so nothing was deleted");
}

#[tokio::test]
async fn a_create_without_a_required_file_is_refused_and_stores_nothing() {
    let r = create(
        json!({ "name": "no badge" }),
        &[Part::file(
            "avatar",
            "nobadge-avatar.png",
            "image/png",
            &png(2, 2),
        )],
    )
    .await;

    assert_eq!(fields(&r)["badge"][0], "This file is required.");
    assert!(
        !storage().has("uploads/nobadge-avatar.png"),
        "the avatar was not stored either"
    );
}

#[tokio::test]
async fn a_replaced_file_that_another_record_still_names_is_kept() {
    let (first, _) = profile("shared one", "shared-badge-1.png").await;
    let (second, _) = profile("shared two", "shared-badge-2.png").await;
    let shared = create_avatar(first, "shared-avatar.png", &png(6, 6)).await;
    // A record that names the same key by hand (imported, or copied).
    sqlx::query("UPDATE upprofile SET avatar = ? WHERE id = ?")
        .bind(&shared)
        .bind(second)
        .execute(&umbral::db::pool())
        .await
        .expect("name the key by hand");

    let r = patch(
        first,
        json!({}),
        &[Part::file(
            "avatar",
            "shared-new.png",
            "image/png",
            &png(7, 7),
        )],
    )
    .await;

    assert_eq!(r.status.as_u16(), 200, "body: {}", r.raw);
    assert!(storage().has(&shared), "another record still names it");
}

#[tokio::test]
async fn the_editor_upload_stores_an_image_and_describes_it() {
    let f = boot().await;
    let bytes = png(32, 16);

    let r = f
        .root
        .send_multipart(
            &f.router,
            Method::POST,
            "/admin/api/uploads",
            &[Part::file("file", "editor.png", "image/png", &bytes)],
        )
        .await;

    assert_eq!(r.status.as_u16(), 201, "body: {}", r.raw);
    assert_eq!(r.body["filename"], "editor.png");
    assert_eq!(r.body["mime"], "image/png");
    assert_eq!(r.body["width"], 32);
    assert_eq!(r.body["height"], 16);
    let key = r.body["key"].as_str().expect("key");
    assert!(storage().has(key));
    let url = r.body["url"].as_str().expect("url");
    assert!(
        url.starts_with(&format!("/admin/api/files/{key}?exp=")) && !url.contains("cdn.test"),
        "{url}"
    );
}

#[tokio::test]
async fn the_editor_upload_refuses_what_is_not_an_image_and_needs_the_csrf_header() {
    let f = boot().await;

    let pdf = f
        .root
        .send_multipart(
            &f.router,
            Method::POST,
            "/admin/api/uploads",
            &[Part::file("file", "x.pdf", "application/pdf", b"%PDF-1.4")],
        )
        .await;
    let wrong_part = f
        .root
        .send_multipart(
            &f.router,
            Method::POST,
            "/admin/api/uploads",
            &[Part::file("upload", "x.png", "image/png", &png(1, 1))],
        )
        .await;
    let no_csrf = f
        .root
        .send_multipart_without_csrf(
            &f.router,
            Method::POST,
            "/admin/api/uploads",
            &[Part::file("file", "x.png", "image/png", &png(1, 1))],
        )
        .await;

    assert!(
        fields(&pdf)["file"][0]
            .as_str()
            .is_some_and(|m| m.contains("not allowed")),
        "{}",
        pdf.raw
    );
    assert!(
        fields(&wrong_part)["file"][0].is_string(),
        "{}",
        wrong_part.raw
    );
    assert_eq!(no_csrf.status.as_u16(), 403, "body: {}", no_csrf.raw);
}

#[tokio::test]
async fn files_stored_for_a_write_the_database_then_refuses_are_removed_again() {
    profile("duplicate", "duplicate-first-badge.png").await;

    // The same name again: the files are checked and stored, and the INSERT then
    // fails on the unique name.
    let r = create(
        json!({ "name": "duplicate" }),
        &[Part::file(
            "badge",
            "duplicate-second-badge.png",
            "image/png",
            &png(3, 3),
        )],
    )
    .await;

    assert!(
        fields(&r)["name"].is_array(),
        "the duplicate is a field error: {}",
        r.raw
    );
    assert!(
        !storage().has("uploads/duplicate-second-badge.png"),
        "the file stored for the refused write is removed again"
    );
    assert!(storage().has("uploads/duplicate-first-badge.png"));
}

/// `noedit` is "supplied once, when the record is created": a file column that
/// carries it takes its file on a create, and a file part for it on an update is a
/// change, so it is refused BY NAME (it is never silently dropped) and nothing is
/// stored. Sending the descriptor a read returned is the "unchanged" form and is
/// accepted.
#[tokio::test]
async fn a_noedit_file_takes_its_file_on_create_and_refuses_a_new_one_on_update() {
    let f = boot().await;
    let table = "/admin/api/models/updoc";
    let body = json!({ "name": "noedit-doc" }).to_string();

    let created = f
        .root
        .send_multipart(
            &f.router,
            Method::POST,
            table,
            &[
                Part::json(&body),
                Part::file("contract", "noedit-first.txt", "text/plain", b"signed once"),
            ],
        )
        .await;
    assert_eq!(created.status.as_u16(), 201, "body: {}", created.raw);
    let id = created.body["link"]["id"].as_i64().expect("id");
    assert_eq!(
        created.body["record"]["contract"]["key"], "uploads/noedit-first.txt",
        "{}",
        created.raw
    );

    // A new file for the same column is a change: refused by name, nothing stored.
    let renamed = json!({ "name": "noedit-doc renamed" }).to_string();
    let refused = f
        .root
        .send_multipart(
            &f.router,
            Method::PATCH,
            &format!("{table}/{id}"),
            &[
                Part::json(&renamed),
                Part::file("contract", "noedit-second.txt", "text/plain", b"resigned"),
            ],
        )
        .await;
    assert_eq!(
        fields(&refused)["contract"][0],
        "This field cannot be changed after it is created."
    );
    assert!(
        !storage().has("uploads/noedit-second.txt"),
        "a refused request stores nothing"
    );
    let read = f.root.get(&f.router, &format!("{table}/{id}")).await;
    assert_eq!(read.body["record"]["name"], "noedit-doc", "nothing changed");
    assert_eq!(
        read.body["record"]["contract"]["key"],
        "uploads/noedit-first.txt"
    );

    // The descriptor the read returned, sent back with the rest of the record,
    // means "unchanged": the update goes through and the file stays.
    let echoed = f
        .root
        .send(
            &f.router,
            Method::PATCH,
            &format!("{table}/{id}"),
            Some(json!({
                "name": "noedit-doc renamed",
                "contract": read.body["record"]["contract"]
            })),
        )
        .await;
    assert_eq!(echoed.status.as_u16(), 200, "body: {}", echoed.raw);
    assert_eq!(echoed.body["record"]["name"], "noedit-doc renamed");
    assert_eq!(
        echoed.body["record"]["contract"]["key"],
        "uploads/noedit-first.txt"
    );
    assert!(storage().has("uploads/noedit-first.txt"));
}

/// gaps8 #104, the other side of the descriptor echo above. Sending the descriptor back means
/// "unchanged" and is accepted, but that is the ONLY value a `noedit` file column lets through
/// unjudged: `null` would remove the file, which is a change like any other, so it is refused by
/// name, the file stays stored, and the record is as it was. A column that already holds no file
/// has nothing to remove, so `null` there is an echo and is accepted.
#[tokio::test]
async fn a_noedit_file_cannot_be_removed_with_null_on_update() {
    let f = boot().await;
    let table = "/admin/api/models/updoc";
    let body = json!({ "name": "noedit-null" }).to_string();

    let created = f
        .root
        .send_multipart(
            &f.router,
            Method::POST,
            table,
            &[
                Part::json(&body),
                Part::file("contract", "noedit-keep.txt", "text/plain", b"keep me"),
            ],
        )
        .await;
    assert_eq!(created.status.as_u16(), 201, "body: {}", created.raw);
    let id = created.body["link"]["id"].as_i64().expect("id");

    let removed = f
        .root
        .send(
            &f.router,
            Method::PATCH,
            &format!("{table}/{id}"),
            Some(json!({ "name": "noedit-null renamed", "contract": null })),
        )
        .await;
    assert_eq!(
        fields(&removed)["contract"][0],
        "This field cannot be changed after it is created."
    );
    assert!(
        storage().has("uploads/noedit-keep.txt"),
        "a refused request deletes nothing"
    );
    let read = f.root.get(&f.router, &format!("{table}/{id}")).await;
    assert_eq!(
        read.body["record"]["name"], "noedit-null",
        "nothing changed"
    );
    assert_eq!(
        read.body["record"]["contract"]["key"],
        "uploads/noedit-keep.txt"
    );

    // A record that never had a file: `null` removes nothing, so it is accepted.
    let bare = f
        .root
        .send(
            &f.router,
            Method::POST,
            table,
            Some(json!({ "name": "noedit-bare" })),
        )
        .await;
    assert_eq!(bare.status.as_u16(), 201, "body: {}", bare.raw);
    let bare_id = bare.body["link"]["id"].as_i64().expect("id");
    let nulled = f
        .root
        .send(
            &f.router,
            Method::PATCH,
            &format!("{table}/{bare_id}"),
            Some(json!({ "name": "noedit-bare renamed", "contract": null })),
        )
        .await;
    assert_eq!(nulled.status.as_u16(), 200, "body: {}", nulled.raw);
    assert_eq!(nulled.body["record"]["name"], "noedit-bare renamed");
}
