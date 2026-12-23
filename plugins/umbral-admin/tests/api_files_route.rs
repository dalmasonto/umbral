#![allow(dead_code, private_interfaces)]
//! gaps8 #112: a stored file reaches the browser from THIS origin, whatever the
//! storage backend is.
//!
//! The backend here is CDN-style: its `url` is an absolute `https://cdn.test/..`
//! address, which a strict `default-src 'self'` policy would block. The admin
//! must never hand that to a client. Real requests against the real router:
//!
//! - a file's descriptor carries a signed same-origin URL in all three places a
//!   client meets one (a list row, a record read, and the answer to an upload);
//! - the signed URL serves the file to the person it was signed for, and to
//!   no one else;
//! - an expired URL, a tampered key, expiry or signature, a missing signature, a
//!   link or `..` as a key, and a missing session are each refused, and a key the
//!   backend does not hold is a 404.
//!
//! The expired and mismatched URLs are signed by this test, in the format the
//! module documents (`HMAC-SHA256(secret_key, key NUL user_id NUL exp)`), so the
//! format is itself under test: a control request with a correctly signed URL
//! must be served, or the refusals would prove nothing.

mod api_support;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use api_support::{Browser, Part, Reply, get, signed_in, sqlite_pool};
use axum::http::Method;
use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::Sha256;
use tokio::sync::OnceCell;

use umbral::orm::{FileField, ImageField};
use umbral::plugin::Plugin;
use umbral::storage::{Storage, StorageError, StoredFile, set_storage};
use umbral_admin::AdminPlugin;
use umbral_auth::{AuthPlugin, AuthUser};
use umbral_sessions::SessionsPlugin;

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "filedoc")]
struct FileDoc {
    id: i64,
    #[umbral(string, unique)]
    name: String,
    photo: Option<ImageField>,
    notes: Option<FileField>,
}

/// A CDN-style backend: it keeps the bytes in memory and says its files live on
/// another origin.
#[derive(Debug, Default)]
struct CdnStorage {
    files: Mutex<HashMap<String, Vec<u8>>>,
}

#[umbral::storage::async_trait]
impl Storage for CdnStorage {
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

static BACKEND: OnceCell<Arc<CdnStorage>> = OnceCell::const_new();

struct CdnMediaPlugin;

impl Plugin for CdnMediaPlugin {
    fn name(&self) -> &'static str {
        "cdn_media"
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
    ada: Browser,
    bob: Browser,
    ada_id: i64,
}

static BOOT: OnceCell<Fixture> = OnceCell::const_new();

async fn boot() -> &'static Fixture {
    BOOT.get_or_init(|| async {
        BACKEND
            .set(Arc::new(CdnStorage::default()))
            .expect("set backend once");
        let settings = umbral::Settings::from_env().expect("settings");
        let pool = sqlite_pool("api_files_route").await;
        let app = umbral::App::builder()
            .settings(settings)
            .database("default", pool)
            .plugin(AuthPlugin::<AuthUser>::default())
            .plugin(SessionsPlugin::default().without_auto_layer())
            .plugin(CdnMediaPlugin)
            .plugin(AdminPlugin::default())
            .model::<FileDoc>()
            .build()
            .expect("App::build");
        umbral::migrate::create_tables_for_tests()
            .await
            .expect("create the test schema");
        let router = app.into_router();
        let ada = signed_in(&router, "files_ada", true, true).await;
        let bob = signed_in(&router, "files_bob", true, true).await;
        let ada_id = user_id(&ada, &router).await;
        Fixture {
            router,
            ada,
            bob,
            ada_id,
        }
    })
    .await
}

async fn user_id(who: &Browser, router: &axum::Router) -> i64 {
    let r = who.get(router, "/admin/api/bootstrap").await;
    r.body["user"]["id"]
        .as_i64()
        .unwrap_or_else(|| panic!("no user id in {}", r.raw))
}

const TABLE: &str = "/admin/api/models/filedoc";

/// A PNG signature and an IHDR chunk: enough to be recognised as a PNG.
fn png() -> Vec<u8> {
    let mut b = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 13];
    b.extend_from_slice(b"IHDR");
    b.extend_from_slice(&8u32.to_be_bytes());
    b.extend_from_slice(&8u32.to_be_bytes());
    b.extend_from_slice(&[8, 6, 0, 0, 0]);
    b
}

const NOTES: &[u8] = b"plain notes for the download";

/// A record with a photo and a notes file, made the way the admin makes one.
async fn doc(name: &str, photo: &str, notes: &str) -> Reply {
    let f = boot().await;
    let body = json!({ "name": name }).to_string();
    let bytes = png();
    let r = f
        .ada
        .send_multipart(
            &f.router,
            Method::POST,
            TABLE,
            &[
                Part::json(&body),
                Part::file("photo", photo, "image/png", &bytes),
                Part::file("notes", notes, "text/plain", NOTES),
            ],
        )
        .await;
    assert_eq!(r.status.as_u16(), 201, "body: {}", r.raw);
    r
}

fn url_of(reply: &Value) -> String {
    reply["url"]
        .as_str()
        .unwrap_or_else(|| panic!("no url in {reply}"))
        .to_string()
}

/// Every place a file's URL reaches a client must be this origin's signed route.
fn assert_signed_route(url: &str, key_path: &str) {
    let prefix = format!("/admin/api/files/{key_path}?exp=");
    assert!(
        url.starts_with(&prefix),
        "expected `{prefix}…`, got `{url}`"
    );
    assert!(url.contains("&sig="), "{url}");
    assert!(
        !url.contains("cdn.test"),
        "a CDN address must never reach the browser: {url}"
    );
}

fn secret() -> String {
    umbral::settings::get_opt()
        .expect("settings are set once the app is built")
        .secret_key
        .clone()
}

/// The module's documented format, written out here on purpose.
fn sign(key: &str, user_id: i64, exp: i64) -> String {
    let mut mac = <Hmac<Sha256>>::new_from_slice(secret().as_bytes()).expect("hmac key");
    mac.update(key.as_bytes());
    mac.update(b"\0");
    mac.update(user_id.to_string().as_bytes());
    mac.update(b"\0");
    mac.update(exp.to_string().as_bytes());
    hex::encode(mac.finalize().into_bytes())
}

fn route(key: &str, query: &str) -> String {
    format!("/admin/api/files/{}?{query}", key.replace(' ', "%20"))
}

fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

#[tokio::test]
async fn a_cdn_backend_is_described_by_a_signed_same_origin_url_everywhere() {
    let f = boot().await;
    let created = doc("described", "described.png", "my described notes.txt").await;
    let id = created.body["link"]["id"].as_i64().expect("id");

    // 1. The answer to the write that stored the files.
    let uploaded = &created.body["uploaded"];
    assert_signed_route(&url_of(&uploaded["photo"]), "uploads/described.png");
    assert_signed_route(
        &url_of(&uploaded["notes"]),
        "uploads/my%20described%20notes.txt",
    );
    // 2. The record the write answered with.
    assert_signed_route(
        &url_of(&created.body["record"]["photo"]),
        "uploads/described.png",
    );
    // 3. A record read.
    let read = f.ada.get(&f.router, &format!("{TABLE}/{id}")).await;
    assert_eq!(read.status.as_u16(), 200, "body: {}", read.raw);
    assert_signed_route(
        &url_of(&read.body["record"]["photo"]),
        "uploads/described.png",
    );
    assert_signed_route(
        &url_of(&read.body["record"]["notes"]),
        "uploads/my%20described%20notes.txt",
    );
    // 4. A list row.
    let list = f.ada.get(&f.router, TABLE).await;
    let row = list.body["rows"]
        .as_array()
        .expect("rows")
        .iter()
        .find(|r| r["id"] == id)
        .unwrap_or_else(|| panic!("row {id} in {}", list.raw));
    assert_signed_route(&url_of(&row["photo"]), "uploads/described.png");
    // 5. The editor's upload endpoint.
    let bytes = png();
    let editor = f
        .ada
        .send_multipart(
            &f.router,
            Method::POST,
            "/admin/api/uploads",
            &[Part::file("file", "editor-shot.png", "image/png", &bytes)],
        )
        .await;
    assert_eq!(editor.status.as_u16(), 201, "body: {}", editor.raw);
    assert_signed_route(&url_of(&editor.body), "uploads/editor-shot.png");
}

#[tokio::test]
async fn the_signed_url_serves_the_file_to_the_person_it_was_signed_for() {
    let f = boot().await;
    let created = doc("served", "served.png", "served notes.txt").await;
    let uploaded = &created.body["uploaded"];

    let notes = f.ada.get(&f.router, &url_of(&uploaded["notes"])).await;

    assert_eq!(notes.status.as_u16(), 200, "body: {}", notes.raw);
    assert_eq!(notes.raw.as_bytes(), NOTES, "the stored bytes, unchanged");
    let h = &notes.headers;
    assert_eq!(h["x-content-type-options"], "nosniff");
    assert!(
        h["cache-control"].to_str().unwrap().contains("private"),
        "{:?}",
        h["cache-control"]
    );
    assert!(
        h["content-disposition"]
            .to_str()
            .unwrap()
            .starts_with("attachment"),
        "a text file is a download: {:?}",
        h["content-disposition"]
    );

    let photo = f.ada.get(&f.router, &url_of(&uploaded["photo"])).await;

    assert_eq!(photo.status.as_u16(), 200);
    assert_eq!(photo.headers["content-type"], "image/png");
    assert_eq!(
        photo.headers["content-disposition"], "inline",
        "a raster image is shown, not downloaded"
    );
    assert!(photo.raw.contains("IHDR"), "the picture's own bytes");
}

#[tokio::test]
async fn another_persons_url_is_refused() {
    let f = boot().await;
    let created = doc("not-yours", "not-yours.png", "not yours.txt").await;
    let url = url_of(&created.body["uploaded"]["photo"]);

    let theirs = f.bob.get(&f.router, &url).await;

    assert_eq!(theirs.status.as_u16(), 403, "body: {}", theirs.raw);
    assert_eq!(theirs.body["error"]["code"], "forbidden");
    assert!(
        !theirs.raw.contains("IHDR"),
        "no bytes leave with a refusal"
    );
}

#[tokio::test]
async fn a_correctly_signed_url_is_served_and_an_expired_one_is_not() {
    let f = boot().await;
    let key = "uploads/expiry.png";
    doc("expiry", "expiry.png", "expiry.txt").await;
    let live = now() + 600;
    let stale = now() - 5;

    let control = f
        .ada
        .get(
            &f.router,
            &route(
                key,
                &format!("exp={live}&sig={}", sign(key, f.ada_id, live)),
            ),
        )
        .await;
    let expired = f
        .ada
        .get(
            &f.router,
            &route(
                key,
                &format!("exp={stale}&sig={}", sign(key, f.ada_id, stale)),
            ),
        )
        .await;

    assert_eq!(
        control.status.as_u16(),
        200,
        "the test's signer must match the server's: {}",
        control.raw
    );
    assert_eq!(expired.status.as_u16(), 403, "body: {}", expired.raw);
    assert!(
        expired.body["error"]["message"]
            .as_str()
            .unwrap_or_default()
            .contains("expired"),
        "{}",
        expired.raw
    );
}

/// `GET` the route for `key` with `query`, as Ada.
async fn fetch(key: &str, query: &str) -> Reply {
    let f = boot().await;
    f.ada.get(&f.router, &route(key, query)).await
}

#[tokio::test]
async fn a_tampered_key_expiry_or_signature_is_refused() {
    let f = boot().await;
    doc("tamper", "tamper.png", "tamper.txt").await;
    doc("other", "other.png", "other.txt").await;
    let key = "uploads/tamper.png";
    let other = "uploads/other.png";
    let exp = now() + 600;
    let sig = sign(key, f.ada_id, exp);

    // The control: the unmodified URL is served, so every refusal below is the
    // change and not the setup.
    let control = fetch(key, &format!("exp={exp}&sig={sig}")).await;
    assert_eq!(control.status.as_u16(), 200, "body: {}", control.raw);

    let mut flipped = sig.clone();
    let last = flipped.pop().expect("a signature");
    flipped.push(if last == '0' { '1' } else { '0' });
    let cases = [
        (
            "a changed signature",
            key,
            format!("exp={exp}&sig={flipped}"),
        ),
        ("another file's key", other, format!("exp={exp}&sig={sig}")),
        ("a later expiry", key, format!("exp={}&sig={sig}", exp + 1)),
        ("no signature", key, format!("exp={exp}")),
        ("no expiry", key, format!("sig={sig}")),
        (
            "an expiry that is not a number",
            key,
            format!("exp=soon&sig={sig}"),
        ),
        ("no query at all", key, String::new()),
    ];
    for (what, key, query) in cases {
        let r = fetch(key, &query).await;
        assert_eq!(r.status.as_u16(), 403, "{what}: {}", r.raw);
        assert_eq!(r.body["error"]["code"], "forbidden", "{what}");
    }
}

#[tokio::test]
async fn no_session_is_a_401() {
    let f = boot().await;
    let created = doc("anonymous", "anonymous.png", "anonymous.txt").await;
    let url = url_of(&created.body["uploaded"]["photo"]);

    let r = get(&f.router, &url, None).await;

    assert_eq!(r.status.as_u16(), 401, "body: {}", r.raw);
    assert!(!r.raw.contains("IHDR"));
}

#[tokio::test]
async fn a_link_or_a_traversal_is_not_a_file_even_when_signed() {
    let f = boot().await;
    let exp = now() + 600;
    for key in [
        "https://example.com/a.png",
        "http://example.com/a.png",
        "uploads/../../etc/passwd",
        "/etc/passwd",
    ] {
        // The backend HOLDS these exact keys, so only the route's own key check stands
        // between a request and their bytes: without it each would be a 200.
        BACKEND
            .get()
            .expect("backend")
            .files
            .lock()
            .unwrap()
            .insert(key.to_string(), b"must never be served".to_vec());
        let sig = sign(key, f.ada_id, exp);
        // Percent-encode the characters that would change the path's meaning.
        let encoded = key.replace("../", "%2e%2e/");
        let r = f
            .ada
            .get(
                &f.router,
                &format!("/admin/api/files/{encoded}?exp={exp}&sig={sig}"),
            )
            .await;
        assert_eq!(r.status.as_u16(), 404, "{key}: {}", r.raw);
        assert!(!r.raw.contains("must never be served"), "{key}");
    }
}

#[tokio::test]
async fn a_key_the_backend_does_not_hold_is_a_404() {
    let f = boot().await;
    let key = "uploads/never-stored.png";
    let exp = now() + 600;

    let r = f
        .ada
        .get(
            &f.router,
            &route(key, &format!("exp={exp}&sig={}", sign(key, f.ada_id, exp))),
        )
        .await;

    assert_eq!(r.status.as_u16(), 404, "body: {}", r.raw);
    assert_eq!(r.body["error"]["code"], "not_found");
}
