#![allow(dead_code, private_interfaces)]
//! A file or image field takes an `https://` link as well as an upload, stored as
//! given and never fetched; `#[umbral(nolink)]` turns that off for one field.
//!
//! Real requests against the real router, the way the single-page admin sends them:
//!
//! - a link is written as a bare string or as `{ "url": ... }`, stored exactly as given,
//!   and read back as `{ kind: "link", url, host }` with nothing a stored file has;
//! - a bad link is refused in the sentences the form shows;
//! - a field marked `nolink` refuses a link and says so in the schema (`takes_link`),
//!   but a link it already holds is read, may be sent back unchanged with the rest of
//!   the record, and can be cleared;
//! - a link counts as a value for a required file field, and cannot be sent together
//!   with an upload for the same field;
//! - replacing a stored file with a link deletes the file, and replacing a link with a
//!   file never tries to delete the link.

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
use umbral_admin::AdminPlugin;
use umbral_auth::{AuthPlugin, AuthUser};
use umbral_sessions::SessionsPlugin;

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "linkprofile")]
struct LinkProfile {
    id: i64,
    #[umbral(string, unique)]
    name: String,
    /// Takes an upload or a link.
    attachment: Option<FileField>,
    /// Takes an upload only.
    #[umbral(nolink)]
    cover: Option<ImageField>,
    /// Required: a create needs a file or a link.
    badge: ImageField,
}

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
        let pool = sqlite_pool("api_file_links").await;
        let app = umbral::App::builder()
            .settings(settings)
            .database("default", pool)
            .plugin(AuthPlugin::<AuthUser>::default())
            .plugin(SessionsPlugin::default().without_auto_layer())
            .plugin(MemMediaPlugin)
            .plugin(AdminPlugin::default())
            .model::<LinkProfile>()
            .build()
            .expect("App::build");
        umbral::migrate::create_tables_for_tests()
            .await
            .expect("create the test schema");
        let router = app.into_router();
        let root = signed_in(&router, "links_root", true, true).await;
        Fixture { router, root }
    })
    .await
}

fn storage() -> &'static Arc<MemStorage> {
    BACKEND.get().expect("backend")
}

const TABLE: &str = "/admin/api/models/linkprofile";

const SPEC: &str = "https://docs.example.com/files/spec.pdf?v=2";
const BADGE: &str = "https://img.example.com/badge.png";

fn png() -> Vec<u8> {
    let mut b = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 13];
    b.extend_from_slice(b"IHDR");
    b.extend_from_slice(&8u32.to_be_bytes());
    b.extend_from_slice(&8u32.to_be_bytes());
    b.extend_from_slice(&[8, 6, 0, 0, 0]);
    b
}

/// A JSON create: `body` as the request.
async fn create(body: Value) -> Reply {
    let f = boot().await;
    f.root
        .send(&f.router, Method::POST, TABLE, Some(body))
        .await
}

async fn patch(id: i64, body: Value) -> Reply {
    let f = boot().await;
    f.root
        .send(
            &f.router,
            Method::PATCH,
            &format!("{TABLE}/{id}"),
            Some(body),
        )
        .await
}

async fn read(id: i64) -> Reply {
    let f = boot().await;
    f.root.get(&f.router, &format!("{TABLE}/{id}")).await
}

/// A profile with both links, made the way the admin makes one; returns its id.
async fn linked(name: &str) -> i64 {
    let r = create(json!({ "name": name, "attachment": SPEC, "badge": BADGE })).await;
    assert_eq!(r.status.as_u16(), 201, "body: {}", r.raw);
    r.body["link"]["id"].as_i64().expect("the new id")
}

fn fields_of(r: &Reply) -> Value {
    r.body["error"]["fields"].clone()
}

fn link_descriptor(url: &str, host: &str) -> Value {
    json!({ "kind": "link", "url": url, "host": host })
}

#[tokio::test]
async fn a_link_is_stored_as_given_and_read_back_as_a_link_and_nothing_more() {
    let r = create(json!({
        "name": "stored-as-given",
        "attachment": { "url": SPEC },
        "badge": BADGE,
    }))
    .await;

    assert_eq!(r.status.as_u16(), 201, "body: {}", r.raw);
    let record = &r.body["record"];
    assert_eq!(
        record["attachment"],
        link_descriptor(SPEC, "docs.example.com"),
        "nothing a stored file has: no key, size, type, dimensions or thumbnail"
    );
    assert_eq!(record["badge"], link_descriptor(BADGE, "img.example.com"));
    assert!(
        r.body.get("uploaded").is_none(),
        "a link is not an upload: {}",
        r.raw
    );

    let id = r.body["link"]["id"].as_i64().expect("id");
    // The column holds exactly what was given.
    let row = LinkProfile::objects()
        .filter(link_profile::ID.eq(id))
        .get()
        .await
        .expect("the row");
    assert_eq!(row.attachment.expect("attachment").key(), SPEC);
    assert_eq!(row.badge.key(), BADGE);
    // And every read describes it the same way.
    let read = read(id).await;
    assert_eq!(
        read.body["record"]["attachment"],
        link_descriptor(SPEC, "docs.example.com")
    );
    let f = boot().await;
    let list = f.root.get(&f.router, TABLE).await;
    let list_row = list.body["rows"]
        .as_array()
        .expect("rows")
        .iter()
        .find(|row| row["id"] == id)
        .unwrap_or_else(|| panic!("row {id} in {}", list.raw));
    assert_eq!(
        list_row["attachment"],
        link_descriptor(SPEC, "docs.example.com")
    );
}

#[tokio::test]
async fn a_bad_link_is_refused_in_the_sentences_the_form_uses() {
    let cases = [
        (
            "http://docs.example.com/a.pdf",
            "The link must start with https://",
        ),
        (
            "ftp://docs.example.com/a.pdf",
            "The link must start with https://",
        ),
        ("javascript:alert(1)", "The link must start with https://"),
        (
            "https://user:pw@docs.example.com/a.pdf",
            "The link must not contain a user name or password.",
        ),
        ("https:///a.pdf", "This is not a link."),
    ];
    for (value, sentence) in cases {
        let r = create(json!({ "name": "bad link", "attachment": value, "badge": BADGE })).await;
        assert_eq!(r.status.as_u16(), 422, "{value}: {}", r.raw);
        assert_eq!(
            fields_of(&r)["attachment"],
            json!([sentence]),
            "{value}: {}",
            r.raw
        );
    }
    // A string that is not a link is a key someone named, which is still refused.
    let r = create(json!({
        "name": "named a key",
        "attachment": "uploads/somebody-elses.png",
        "badge": BADGE,
    }))
    .await;
    assert_eq!(r.status.as_u16(), 422);
    assert_eq!(
        fields_of(&r)["attachment"],
        json!(["Upload a file, send an https link, or send null to remove it."])
    );
}

#[tokio::test]
async fn a_field_that_turned_links_off_refuses_one_and_the_schema_says_so() {
    let r = create(json!({
        "name": "no link on cover",
        "cover": "https://img.example.com/cover.png",
        "badge": BADGE,
    }))
    .await;
    assert_eq!(r.status.as_u16(), 422, "body: {}", r.raw);
    assert_eq!(
        fields_of(&r)["cover"],
        json!(["This field does not take a link."])
    );
    // The same field, naming a key: the sentence does not offer a link it refuses.
    let named = create(json!({ "name": "named", "cover": "uploads/x.png", "badge": BADGE })).await;
    assert_eq!(
        fields_of(&named)["cover"],
        json!(["Upload a file, or send null to remove it."])
    );

    let f = boot().await;
    let schema = f.root.get(&f.router, &format!("{TABLE}/schema")).await;
    let takes = |name: &str| {
        schema.body["fields"]
            .as_array()
            .expect("fields")
            .iter()
            .find(|field| field["name"] == name)
            .unwrap_or_else(|| panic!("no {name} in {}", schema.raw))["takes_link"]
            .clone()
    };
    assert_eq!(takes("attachment"), json!(true));
    assert_eq!(takes("badge"), json!(true));
    assert_eq!(takes("cover"), json!(false));
    assert_eq!(takes("name"), json!(false), "a field that is not a file");
}

#[tokio::test]
async fn a_link_counts_as_a_value_for_a_required_file_field() {
    let without = create(json!({ "name": "no badge" })).await;
    assert_eq!(without.status.as_u16(), 422, "body: {}", without.raw);
    assert!(
        fields_of(&without).get("badge").is_some(),
        "the required badge is named: {}",
        without.raw
    );

    let with = create(json!({ "name": "a linked badge", "badge": BADGE })).await;

    assert_eq!(with.status.as_u16(), 201, "body: {}", with.raw);
}

#[tokio::test]
async fn an_upload_and_a_link_for_the_same_field_are_refused_and_nothing_is_stored() {
    let f = boot().await;
    let body = json!({ "name": "both", "attachment": SPEC, "badge": BADGE }).to_string();
    let notes = b"an uploaded file";

    let r = f
        .root
        .send_multipart(
            &f.router,
            Method::POST,
            TABLE,
            &[
                Part::json(&body),
                Part::file("attachment", "both.txt", "text/plain", notes),
            ],
        )
        .await;

    assert_eq!(r.status.as_u16(), 422, "body: {}", r.raw);
    assert_eq!(
        fields_of(&r)["attachment"],
        json!(["Send a file or a link, not both."])
    );
    assert!(
        !storage().has("uploads/both.txt"),
        "a refused request stores nothing"
    );
}

#[tokio::test]
async fn replacing_a_file_with_a_link_deletes_the_file_and_replacing_a_link_with_a_file_keeps_going()
 {
    let f = boot().await;
    let bytes = png();
    let created = f
        .root
        .send_multipart(
            &f.router,
            Method::POST,
            TABLE,
            &[
                Part::json(&json!({ "name": "swap" }).to_string()),
                Part::file("badge", "swap-badge.png", "image/png", &bytes),
                Part::file("attachment", "swap-notes.txt", "text/plain", b"first notes"),
            ],
        )
        .await;
    assert_eq!(created.status.as_u16(), 201, "body: {}", created.raw);
    let id = created.body["link"]["id"].as_i64().expect("id");
    let first = created.body["record"]["attachment"]["key"]
        .as_str()
        .expect("the stored key")
        .to_string();
    assert!(storage().has(&first));

    // file -> link: the stored file goes once the record has saved.
    let to_link = patch(id, json!({ "attachment": SPEC })).await;
    assert_eq!(to_link.status.as_u16(), 200, "body: {}", to_link.raw);
    assert_eq!(
        to_link.body["record"]["attachment"],
        link_descriptor(SPEC, "docs.example.com")
    );
    assert!(
        !storage().has(&first),
        "the file the link replaced is deleted"
    );

    // link -> file: nothing in storage was named by the link, so nothing is deleted
    // for it, and the new file is described as a file.
    let to_file = f
        .root
        .send_multipart(
            &f.router,
            Method::PATCH,
            &format!("{TABLE}/{id}"),
            &[
                Part::json("{}"),
                Part::file(
                    "attachment",
                    "swap-again.txt",
                    "text/plain",
                    b"second notes",
                ),
            ],
        )
        .await;
    assert_eq!(to_file.status.as_u16(), 200, "body: {}", to_file.raw);
    let record = &to_file.body["record"]["attachment"];
    assert_eq!(record["key"], "uploads/swap-again.txt", "{record}");
    assert!(record.get("kind").is_none(), "a stored file has no `kind`");
    assert!(
        storage().has("uploads/swap-again.txt"),
        "the new file is stored"
    );
}

#[tokio::test]
async fn a_link_a_no_link_field_holds_is_read_cleared_and_may_be_sent_back_unchanged() {
    let held = "https://img.example.com/old-cover.png";
    let id = linked("holds a cover link").await;
    // How a link got into a field that took links before it opted out: written by a path
    // that runs no validator.
    LinkProfile::objects()
        .filter(link_profile::ID.eq(id))
        .update_values(
            [("cover".to_string(), json!(held))]
                .into_iter()
                .collect::<serde_json::Map<_, _>>(),
        )
        .await
        .expect("store the link");

    let seen = read(id).await;
    assert_eq!(
        seen.body["record"]["cover"],
        link_descriptor(held, "img.example.com"),
        "reading never refuses"
    );

    // The record sent back as it was read, with another field changed.
    let mut echoed = seen.body["record"].clone();
    echoed["name"] = json!("renamed with its cover link");
    let saved = patch(id, echoed).await;
    assert_eq!(saved.status.as_u16(), 200, "body: {}", saved.raw);
    assert_eq!(saved.body["record"]["name"], "renamed with its cover link");
    assert_eq!(
        saved.body["record"]["cover"],
        link_descriptor(held, "img.example.com")
    );

    // A different link is a new link.
    let other = patch(id, json!({ "cover": "https://img.example.com/other.png" })).await;
    assert_eq!(other.status.as_u16(), 422, "body: {}", other.raw);
    assert_eq!(
        fields_of(&other)["cover"],
        json!(["This field does not take a link."])
    );
    assert_eq!(
        read(id).await.body["record"]["cover"],
        link_descriptor(held, "img.example.com"),
        "the refused write changed nothing"
    );

    // A clear is always allowed.
    let cleared = patch(id, json!({ "cover": null })).await;
    assert_eq!(cleared.status.as_u16(), 200, "body: {}", cleared.raw);
    assert!(cleared.body["record"]["cover"].is_null());
}

// ---------------------------------------------------------------------------
// Values written before the column was a file field
// ---------------------------------------------------------------------------

/// Store `value` in `field` of the profile `id` the one way that meets no validator
/// (a typed `update_values`): what a plain text column held before it became a file
/// field, a raw-SQL write, an import.
async fn store_raw(id: i64, field: &str, value: &str) {
    LinkProfile::objects()
        .filter(link_profile::ID.eq(id))
        .update_values(
            [(field.to_string(), json!(value))]
                .into_iter()
                .collect::<serde_json::Map<_, _>>(),
        )
        .await
        .expect("store the raw value");
}

fn invalid_descriptor(value: &str) -> Value {
    json!({ "kind": "invalid", "value": value })
}

/// "Existing rows are the test": a value that is neither a key nor an `https://` link
/// is read, never refused, and is shown as stored, with nothing a file has and nothing
/// that could be opened. The list and the record say the same.
#[tokio::test]
async fn a_value_written_before_the_rule_is_read_as_invalid_in_the_record_and_the_list() {
    for (n, (attachment, cover)) in [
        ("/static/x.png", "/static/c.png"),
        ("http://docs.example.com/old.pdf", "uploads\\c.png"),
        ("../x.pdf", "javascript:alert(1)"),
    ]
    .into_iter()
    .enumerate()
    {
        let id = linked(&format!("legacy read {n}")).await;
        store_raw(id, "attachment", attachment).await;
        store_raw(id, "cover", cover).await;

        let seen = read(id).await;
        assert_eq!(
            seen.status.as_u16(),
            200,
            "a read never fails: {}",
            seen.raw
        );
        assert_eq!(
            seen.body["record"]["attachment"],
            invalid_descriptor(attachment),
            "the value as stored and nothing else"
        );
        assert_eq!(seen.body["record"]["cover"], invalid_descriptor(cover));
        assert_eq!(
            seen.body["record"]["badge"],
            link_descriptor(BADGE, "img.example.com"),
            "a usable value in the same record is described as before"
        );

        let f = boot().await;
        let list = f.root.get(&f.router, TABLE).await;
        assert_eq!(list.status.as_u16(), 200, "body: {}", list.raw);
        let row = list.body["rows"]
            .as_array()
            .expect("rows")
            .iter()
            .find(|row| row["id"] == id)
            .unwrap_or_else(|| panic!("row {id} in {}", list.raw));
        assert_eq!(row["attachment"], invalid_descriptor(attachment));
        assert_eq!(row["cover"], invalid_descriptor(cover));
    }
}

/// A legacy value never blocks saving the rest of its record, a new invalid value is
/// refused as before, and replacing or clearing one never hands it to storage.
#[tokio::test]
async fn a_record_holding_a_legacy_value_saves_replaces_and_clears_it_without_touching_storage() {
    let legacy = "uploads\\held-by-mistake.pdf";
    // The backend holds an object under exactly that name: if the admin ever handed the
    // legacy value to storage as a key, the replace below would delete it. The backend is
    // installed by `boot`, so boot first.
    boot().await;
    storage()
        .files
        .lock()
        .unwrap()
        .insert(legacy.to_string(), b"not ours to delete".to_vec());
    let id = linked("legacy write").await;
    store_raw(id, "attachment", legacy).await;
    store_raw(id, "cover", "/static/c.png").await;

    // The record as it was read, sent back with another field changed.
    let seen = read(id).await;
    let mut echoed = seen.body["record"].clone();
    echoed["name"] = json!("renamed with a legacy value");
    let saved = patch(id, echoed).await;
    assert_eq!(saved.status.as_u16(), 200, "body: {}", saved.raw);
    assert_eq!(saved.body["record"]["name"], "renamed with a legacy value");
    assert_eq!(
        saved.body["record"]["attachment"],
        invalid_descriptor(legacy)
    );
    let row = LinkProfile::objects()
        .filter(link_profile::ID.eq(id))
        .get()
        .await
        .expect("the row");
    assert_eq!(
        row.attachment.expect("attachment").key(),
        legacy,
        "an echoed legacy value is unchanged, not rewritten"
    );

    // A NEW value that breaks the rule is refused, in the sentences the form uses.
    let key_like = patch(id, json!({ "attachment": "/static/y.pdf" })).await;
    assert_eq!(key_like.status.as_u16(), 422, "body: {}", key_like.raw);
    assert_eq!(
        fields_of(&key_like)["attachment"],
        json!(["Upload a file, send an https link, or send null to remove it."])
    );
    let plain_http = patch(id, json!({ "attachment": "http://docs.example.com/y.pdf" })).await;
    assert_eq!(plain_http.status.as_u16(), 422, "body: {}", plain_http.raw);
    assert_eq!(
        fields_of(&plain_http)["attachment"],
        json!(["The link must start with https://"])
    );
    assert_eq!(
        read(id).await.body["record"]["attachment"],
        invalid_descriptor(legacy),
        "a refused write changed nothing"
    );

    // A usable value replaces it, and null clears the other one.
    let fixed = patch(id, json!({ "attachment": SPEC, "cover": null })).await;
    assert_eq!(fixed.status.as_u16(), 200, "body: {}", fixed.raw);
    assert_eq!(
        fixed.body["record"]["attachment"],
        link_descriptor(SPEC, "docs.example.com")
    );
    assert!(fixed.body["record"]["cover"].is_null());
    assert!(
        storage().has(legacy),
        "the replaced legacy value is not a key, so storage was never asked to delete it"
    );
}
