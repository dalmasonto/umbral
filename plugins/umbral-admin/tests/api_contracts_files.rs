//! The file wire's contract fixtures: the real answers the single-page admin
//! depends on to draw a file or image field, upload to it and read it back,
//! written to `ui/src/__contracts__/` and compared on every run.
//!
//! It is its own generator (like `api_contracts_audit`) because the exchange needs
//! a storage backend, which the main fixture app deliberately does not install.
//! One fixed app on a fresh database, driven in ONE fixed order, so every id and
//! every storage key in an answer is the same every run.
//!
//! `UPDATE_CONTRACTS=1 cargo test -p umbral-admin --test api_contracts_files`
//! rewrites the fixtures after a deliberate change to the wire.

#![allow(dead_code, private_interfaces)]

mod api_support;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use api_support::{Contracts, Part, signed_in, sqlite_pool};
use axum::http::Method;
use serde::{Deserialize, Serialize};
use serde_json::json;

use umbral::orm::{FileField, ForeignKey, ImageField};
use umbral::plugin::Plugin;
use umbral::storage::{Storage, StorageError, StoredFile, set_storage};
use umbral_admin::{AdminModel, AdminPlugin, FileOptions, InlineKind, InlineModel};
use umbral_auth::{AuthPlugin, AuthUser};
use umbral_sessions::SessionsPlugin;

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "cprofile")]
struct CProfile {
    id: i64,
    #[umbral(string, unique)]
    name: String,
    /// Optional, PNG only and capped small by the `AdminModel`.
    avatar: Option<ImageField>,
    /// Required: a create needs one.
    badge: ImageField,
}

/// A parent with an inline whose rows carry a file column, so the wire shows a stored file,
/// a link and a value written before the column was a file field INSIDE a row.
#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "cfolder")]
struct CFolder {
    id: i64,
    #[umbral(string, unique)]
    name: String,
}

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "cfolderfile")]
struct CFolderFile {
    id: i64,
    folder: ForeignKey<CFolder>,
    #[umbral(max_length = 40)]
    caption: String,
    file: Option<FileField>,
}

/// In-memory storage with a predictable key (`uploads/<filename>`), so a
/// fixture's `key` and `url` are the same every run. The same shape as the one in
/// `api_uploads.rs`.
#[derive(Debug, Default)]
struct MemStorage {
    files: Mutex<HashMap<String, Vec<u8>>>,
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

/// Installs the in-memory storage as the app's backend.
struct MemMediaPlugin(Arc<MemStorage>);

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
        set_storage(self.0.clone());
        Ok(())
    }
}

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

#[tokio::test]
async fn the_file_contract_fixtures_match_the_api() {
    let settings = umbral::Settings::from_env().expect("settings");
    let pool = sqlite_pool("api_contracts_files").await;
    let profiles = AdminModel::new("cprofile").file_field(
        "avatar",
        FileOptions::new().max_size(2048).accept(&["image/png"]),
    );
    let folders = AdminModel::new("cfolder").inlines(vec![
        InlineModel::new("cfolderfile", "folder", &["caption", "file"]).kind(InlineKind::Tabular),
    ]);
    let app = umbral::App::builder()
        .settings(settings)
        .database("default", pool)
        .plugin(AuthPlugin::<AuthUser>::default())
        .plugin(SessionsPlugin::default().without_auto_layer())
        .plugin(MemMediaPlugin(Arc::new(MemStorage::default())))
        .plugin(AdminPlugin::default().register(profiles).register(folders))
        .model::<CProfile>()
        .model::<CFolder>()
        .model::<CFolderFile>()
        .build()
        .expect("App::build");
    umbral::migrate::create_tables_for_tests()
        .await
        .expect("create the test schema");
    let router = app.into_router();
    let root = signed_in(&router, "files_root", true, true).await;

    let mut contracts = Contracts::new();
    let table = "/admin/api/models/cprofile";

    // What each file field accepts, and which is required.
    let r = root.get(&router, &format!("{table}/schema")).await;
    contracts.record("schema.file_field", &format!("GET {table}/schema"), 200, &r);

    // A create that gives the required file but not the optional one is refused
    // with the server's own sentence.
    let body = json!({ "name": "Ada" }).to_string();
    let r = root
        .send_multipart(&router, Method::POST, table, &[Part::json(&body)])
        .await;
    contracts.record(
        "record.file_required",
        &format!("POST {table} (multipart: body only, no badge)"),
        422,
        &r,
    );

    // A create with both files: the answer carries what was stored, with the
    // dimensions of each image.
    let badge = png(64, 64);
    let avatar = png(640, 480);
    let r = root
        .send_multipart(
            &router,
            Method::POST,
            table,
            &[
                Part::json(&body),
                Part::file("badge", "badge.png", "image/png", &badge),
                Part::file("avatar", "ada.png", "image/png", &avatar),
            ],
        )
        .await;
    contracts.record(
        "record.file_created",
        &format!("POST {table} (multipart: body, badge, avatar)"),
        201,
        &r,
    );

    // A read describes each file column as a descriptor, without dimensions.
    let r = root.get(&router, &format!("{table}/1")).await;
    contracts.record("record.file_descriptor", &format!("GET {table}/1"), 200, &r);

    // Too large for this field: nothing is stored and the record is unchanged.
    let mut too_big = png(8, 8);
    too_big.resize(4096, 0);
    let patch = json!({}).to_string();
    let r = root
        .send_multipart(
            &router,
            Method::PATCH,
            &format!("{table}/1"),
            &[
                Part::json(&patch),
                Part::file("avatar", "big.png", "image/png", &too_big),
            ],
        )
        .await;
    contracts.record(
        "record.upload_refused",
        &format!("PATCH {table}/1 (multipart: an avatar over the field's size)"),
        422,
        &r,
    );

    // The wrong type for this field.
    let r = root
        .send_multipart(
            &router,
            Method::PATCH,
            &format!("{table}/1"),
            &[
                Part::json(&patch),
                Part::file("avatar", "cv.pdf", "application/pdf", b"%PDF-1.4"),
            ],
        )
        .await;
    contracts.record(
        "record.upload_type_refused",
        &format!("PATCH {table}/1 (multipart: an avatar of a type the field does not accept)"),
        422,
        &r,
    );

    // An editor's image, outside any record.
    let diagram = png(300, 200);
    let r = root
        .send_multipart(
            &router,
            Method::POST,
            "/admin/api/uploads",
            &[Part::file("file", "diagram.png", "image/png", &diagram)],
        )
        .await;
    contracts.record(
        "upload.editor_image",
        "POST /admin/api/uploads (multipart: file)",
        201,
        &r,
    );

    // A link given instead of an upload: stored as given, never fetched, and read back
    // as a link with nothing a stored file has.
    let r = root
        .send(
            &router,
            Method::POST,
            table,
            Some(json!({
                "name": "Grace",
                "badge": "https://img.example.com/badge.png",
                "avatar": "https://img.example.com/grace.png",
            })),
        )
        .await;
    assert_eq!(r.status.as_u16(), 201, "body: {}", r.raw);
    let r = root.get(&router, &format!("{table}/2")).await;
    contracts.record("record.file_link", &format!("GET {table}/2"), 200, &r);

    // A link that is not `https://` is refused in the sentence the form shows.
    let r = root
        .send(
            &router,
            Method::PATCH,
            &format!("{table}/2"),
            Some(json!({ "avatar": "http://img.example.com/grace.png" })),
        )
        .await;
    contracts.record(
        "record.link_refused",
        &format!("PATCH {table}/2 (JSON: an avatar link that is not https)"),
        422,
        &r,
    );

    // A value written before the column was a file field (here by a typed update, which
    // meets no validator): neither a key nor a link. Reading it never fails, and it comes
    // back as the value as stored.
    let r = root
        .send(
            &router,
            Method::POST,
            table,
            Some(json!({
                "name": "Hedy",
                "badge": "https://img.example.com/badge.png",
                "avatar": "https://img.example.com/hedy.png",
            })),
        )
        .await;
    assert_eq!(r.status.as_u16(), 201, "body: {}", r.raw);
    CProfile::objects()
        .filter(c_profile::ID.eq(3))
        .update_values(
            [
                ("badge".to_string(), json!("/static/badge.png")),
                (
                    "avatar".to_string(),
                    json!("http://img.example.com/hedy.png"),
                ),
            ]
            .into_iter()
            .collect::<serde_json::Map<_, _>>(),
        )
        .await
        .expect("store the legacy values");
    let r = root.get(&router, &format!("{table}/3")).await;
    contracts.record("record.file_invalid", &format!("GET {table}/3"), 200, &r);

    // The same three values INSIDE an inline row. A row is read as the record's own file
    // column is: a stored file's descriptor, a link, or an invalid value as stored.
    let folder = "/admin/api/models/cfolder";
    let r = root
        .send(
            &router,
            Method::POST,
            folder,
            Some(json!({
                "name": "Docs",
                "inlines": { "cfolderfile": [
                    { "caption": "spec", "file": "https://docs.example.com/spec.pdf" },
                ] },
            })),
        )
        .await;
    contracts.record(
        "record.inline_file_created",
        &format!("POST {folder} (JSON: one inline row with a link)"),
        201,
        &r,
    );
    let r = root
        .send(
            &router,
            Method::PATCH,
            &format!("{folder}/1"),
            Some(json!({ "inlines": { "cfolderfile": [
                { "caption": "stored" },
                { "caption": "legacy" },
            ] } })),
        )
        .await;
    assert_eq!(r.status.as_u16(), 200, "body: {}", r.raw);
    // A stored key and a value written before the rule, put in the one way that meets no
    // validator: a typed update.
    for (id, value) in [(2, "uploads/ada.png"), (3, "/static/old.png")] {
        CFolderFile::objects()
            .filter(c_folder_file::ID.eq(id))
            .update_values(
                [("file".to_string(), json!(value))]
                    .into_iter()
                    .collect::<serde_json::Map<_, _>>(),
            )
            .await
            .expect("store the raw value");
    }
    let r = root.get(&router, &format!("{folder}/1")).await;
    contracts.record(
        "record.inline_files",
        &format!("GET {folder}/1 (inline rows: a link, a stored file, an invalid value)"),
        200,
        &r,
    );
    // The rows sent back as they were read are unchanged; a bare key is refused.
    let r = root
        .send(
            &router,
            Method::PATCH,
            &format!("{folder}/1"),
            Some(json!({ "inlines": { "cfolderfile": [
                { "id": 1, "file": "uploads/somebody-elses.pdf" },
            ] } })),
        )
        .await;
    contracts.record(
        "record.inline_file_refused",
        &format!("PATCH {folder}/1 (JSON: an inline row names a storage key)"),
        422,
        &r,
    );

    contracts.finish();
}
