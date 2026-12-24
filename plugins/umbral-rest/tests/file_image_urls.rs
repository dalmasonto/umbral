//! REST file/image fields resolve to their public Storage URL, not the
//! raw storage key.
//!
//! A `FileField`/`ImageField` stores an opaque storage KEY in a TEXT
//! column. The REST response should surface the resolved public URL
//! (`storage().url(key)`), so a consumer can fetch the asset directly.
//! This boots an App with a model carrying an `ImageField` (+ a nullable
//! `FileField`), wires an in-memory `Storage` whose `url(key)` returns
//! `/media/<key>`, and asserts:
//!
//!   1. a non-empty image key comes back as `/media/<key>` (list + detail);
//!   2. a null nullable file field stays `null`;
//!   3. an empty-string key is NOT turned into a bare `/media/`;
//!   4. an `https://` link a file or image field holds comes back as that link,
//!      never as `/media/https://...` (a link already is the URL, and storage is
//!      not asked about it), including a link that was just POSTed.
//!
//! Dedicated test binary so the storage / settings OnceLocks aren't
//! shared with the other rest test binaries.

#![allow(dead_code, private_interfaces)]

use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
use std::sync::Arc;
use tokio::sync::OnceCell;
use tower::ServiceExt;

use umbral::orm::{FileField, ImageField};
use umbral::plugin::Plugin;
use umbral::storage::{Storage, StorageError, StoredFile, set_storage};
use umbral_rest::{AllowAny, RestPlugin};

#[derive(Debug, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
struct Brand {
    id: i64,
    name: String,
    // Non-null image: a stored key resolves to a URL.
    logo: ImageField,
    // Nullable file: `None` stays null, a key resolves to a URL.
    spec_sheet: Option<FileField>,
}

/// In-memory storage whose `url(key)` returns `/media/<key>` — the exact
/// public-URL shape the fix is meant to surface.
#[derive(Debug, Default)]
struct MediaUrlStorage;

#[umbral::storage::async_trait]
impl Storage for MediaUrlStorage {
    async fn store(
        &self,
        filename: &str,
        _content_type: &str,
        _bytes: &[u8],
    ) -> Result<StoredFile, StorageError> {
        let key = filename.to_string();
        let url = format!("/media/{key}");
        Ok(StoredFile {
            key,
            url,
            size: _bytes.len() as u64,
        })
    }
    async fn retrieve(&self, _key: &str) -> Result<Vec<u8>, StorageError> {
        Err(StorageError::NotFound)
    }
    async fn delete(&self, _key: &str) -> Result<(), StorageError> {
        Ok(())
    }
    fn url(&self, key: &str) -> String {
        format!("/media/{key}")
    }
}

/// Reports `provides_storage()` so the boot system check passes for the
/// file/image columns, and registers the backend in `on_ready` (the
/// production posture — backends register there).
struct MediaPlugin;

impl Plugin for MediaPlugin {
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
        set_storage(Arc::new(MediaUrlStorage));
        Ok(())
    }
}

static BOOT: OnceCell<axum::Router> = OnceCell::const_new();

async fn boot() -> &'static axum::Router {
    BOOT.get_or_init(|| async {
        let settings = umbral::Settings::from_env().expect("figment defaults");
        let tmp = tempfile::tempdir().expect("tempdir");
        let path = tmp.path().join("rest_file_urls.sqlite");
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
            .model::<Brand>()
            .plugin(MediaPlugin)
            .plugin(RestPlugin::default().default_permission(AllowAny))
            .build()
            .expect("App::build");

        umbral::migrate::create_tables_for_tests()
            .await
            .expect("create the test schema");

        let pool = umbral::db::pool();
        // Row 1: image key + file key, both non-empty.
        // Row 2: null spec_sheet (nullable) + empty-string logo.
        // Row 3: an https link in both columns (a link is its own URL).
        sqlx::query(
            "INSERT INTO brand (name, logo, spec_sheet) VALUES \
             ('apple', 'c457-apple-touch-icon.png', 'datasheet.pdf'), \
             ('blank', '', NULL), \
             ('linked', 'https://cdn.example.com/logo.png', 'https://docs.example.com/spec.pdf?v=2')",
        )
        .execute(&pool)
        .await
        .expect("seed");

        app.into_router()
    })
    .await
}

async fn get_json(router: axum::Router, uri: &str) -> (StatusCode, Value) {
    let req = Request::builder()
        .method("GET")
        .uri(uri)
        .body(Body::empty())
        .unwrap();
    let resp = router.oneshot(req).await.expect("oneshot");
    let status = resp.status();
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    let parsed: Value = serde_json::from_slice(&bytes).expect("valid json");
    (status, parsed)
}

#[tokio::test]
async fn detail_resolves_image_and_file_keys_to_urls() {
    let router = boot().await.clone();
    let (status, body) = get_json(router, "/api/brand/1").await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    assert_eq!(
        body["logo"],
        Value::String("/media/c457-apple-touch-icon.png".into()),
        "image field resolves to the public URL, not the raw key: {body}"
    );
    assert_eq!(
        body["spec_sheet"],
        Value::String("/media/datasheet.pdf".into()),
        "nullable file field with a key resolves to the public URL: {body}"
    );
    assert_eq!(
        body["name"],
        Value::String("apple".into()),
        "name untouched"
    );
}

#[tokio::test]
async fn list_resolves_image_and_file_keys_to_urls() {
    let router = boot().await.clone();
    let (status, body) = get_json(router, "/api/brand/").await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    let results = body["results"].as_array().expect("results array");
    let apple = results
        .iter()
        .find(|r| r["name"] == "apple")
        .expect("apple row");
    assert_eq!(
        apple["logo"],
        Value::String("/media/c457-apple-touch-icon.png".into()),
        "list image field resolves to URL: {apple}"
    );
}

#[tokio::test]
async fn null_file_field_stays_null_empty_key_stays_empty() {
    let router = boot().await.clone();
    let (status, body) = get_json(router, "/api/brand/2").await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    // Nullable file field with no upload stays null — never `/media/`.
    assert_eq!(
        body["spec_sheet"],
        Value::Null,
        "null nullable file field stays null: {body}"
    );
    // An empty-string key is NOT turned into a bare `/media/`.
    assert_eq!(
        body["logo"],
        Value::String(String::new()),
        "empty-string key stays empty, never a bare /media/: {body}"
    );
}

#[tokio::test]
async fn a_stored_link_is_served_as_the_link_not_as_a_media_path() {
    let router = boot().await.clone();

    let (status, body) = get_json(router.clone(), "/api/brand/3").await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    assert_eq!(
        body["logo"],
        Value::String("https://cdn.example.com/logo.png".into()),
        "an image link is returned as it is stored: {body}"
    );
    assert_eq!(
        body["spec_sheet"],
        Value::String("https://docs.example.com/spec.pdf?v=2".into()),
        "a file link is returned as it is stored: {body}"
    );

    // The list resolves the same way, next to a row that holds a key.
    let (status, body) = get_json(router, "/api/brand/").await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    let results = body["results"].as_array().expect("results array");
    let linked = results
        .iter()
        .find(|r| r["name"] == "linked")
        .expect("linked row");
    assert_eq!(
        linked["logo"],
        Value::String("https://cdn.example.com/logo.png".into()),
        "list: {linked}"
    );
    let apple = results
        .iter()
        .find(|r| r["name"] == "apple")
        .expect("apple row");
    assert_eq!(
        apple["logo"],
        Value::String("/media/c457-apple-touch-icon.png".into()),
        "a key still resolves through storage next to a link: {apple}"
    );
}

/// The write half of the same promise: a link goes in through the REST write and comes
/// back out as itself, and a key written next to it still resolves through storage.
#[tokio::test]
async fn a_posted_link_is_read_back_as_itself_and_a_posted_key_as_a_media_path() {
    let router = boot().await.clone();
    let req = Request::builder()
        .method("POST")
        .uri("/api/brand/")
        .header(axum::http::header::CONTENT_TYPE, "application/json")
        .body(Body::from(
            r#"{"name":"posted","logo":"https://cdn.example.com/posted.png","spec_sheet":"posted-sheet.pdf"}"#,
        ))
        .unwrap();
    let resp = router.clone().oneshot(req).await.expect("oneshot");
    let status = resp.status();
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    let created: Value = serde_json::from_slice(&bytes).expect("valid json");
    assert_eq!(status, StatusCode::CREATED, "body: {created}");
    let id = created["id"].as_i64().expect("the new id");

    let (status, body) = get_json(router.clone(), &format!("/api/brand/{id}")).await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    assert_eq!(
        body["logo"],
        Value::String("https://cdn.example.com/posted.png".into()),
        "the posted link is read back as the link: {body}"
    );
    assert_eq!(
        body["spec_sheet"],
        Value::String("/media/posted-sheet.pdf".into()),
        "the posted key still resolves through storage: {body}"
    );

    // And a link that is not an https link is refused on the way in.
    let bad = Request::builder()
        .method("POST")
        .uri("/api/brand/")
        .header(axum::http::header::CONTENT_TYPE, "application/json")
        .body(Body::from(
            r#"{"name":"bad","logo":"http://cdn.example.com/bad.png"}"#,
        ))
        .unwrap();
    let resp = router.oneshot(bad).await.expect("oneshot");
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
}
