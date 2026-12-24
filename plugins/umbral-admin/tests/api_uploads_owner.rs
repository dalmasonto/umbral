#![allow(dead_code, private_interfaces)]
//! A file uploaded through the Data API on top of the real `umbral-storage`
//! plugin: it gets a `media_file` row bound to the person who uploaded it, the
//! media mount serves it to that person and refuses everyone else, and a read
//! describes it from that row.
//!
//! The upload goes through the ambient storage seam, which `umbral-storage` wraps
//! so the upload mints its key, passes the active-content guard and is tracked;
//! the admin then stamps the row's `owner`, which is what the owner gate compares.
//! Without that stamp the gate would refuse the file to everyone, or (worse) a
//! hand-written upload site would serve it to the wrong person.

mod api_support;

use api_support::{Browser, Part, signed_in, sqlite_pool};
use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::json;
use tokio::sync::OnceCell;
use tower::ServiceExt;

use umbral::orm::ImageField;
use umbral_admin::{AdminModel, AdminPlugin};
use umbral_auth::{AuthPlugin, AuthUser};
use umbral_sessions::SessionsPlugin;
use umbral_storage::StoragePlugin;

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "ownprofile")]
struct OwnProfile {
    id: i64,
    #[umbral(string)]
    name: String,
    avatar: Option<ImageField>,
}

struct Fixture {
    router: axum::Router,
    staff: Browser,
    staff_id: i64,
    other_id: i64,
    media_dir: std::path::PathBuf,
}

static BOOT: OnceCell<Fixture> = OnceCell::const_new();

async fn boot() -> &'static Fixture {
    BOOT.get_or_init(|| async {
        let settings = umbral::Settings::from_env().expect("settings");
        let pool = sqlite_pool("api_uploads_owner").await;
        let media_dir = tempfile::tempdir().expect("media dir");
        let media_path = media_dir.path().to_path_buf();
        std::mem::forget(media_dir);
        let app = umbral::App::builder()
            .settings(settings)
            .database("default", pool)
            // The caller the media gate resolves: the `x-user` header is an id.
            .authentication(umbral::auth::FnAuthentication::new(
                |headers: umbral::web::HeaderMap| async move {
                    let uid: i64 = headers.get("x-user")?.to_str().ok()?.parse().ok()?;
                    Some(umbral::auth::Identity::user(uid))
                },
            ))
            .plugin(AuthPlugin::<AuthUser>::default())
            .plugin(SessionsPlugin::default().without_auto_layer())
            .plugin(
                StoragePlugin::new()
                    .media("/media", &media_path)
                    .media_access_owner(),
            )
            .plugin(AdminPlugin::default().register(AdminModel::new("ownprofile")))
            .model::<OwnProfile>()
            .build()
            .expect("App::build");
        umbral::migrate::create_tables_for_tests()
            .await
            .expect("create the test schema");
        let router = app.into_router();
        let staff = signed_in(&router, "own_staff", true, true).await;
        let other = signed_in(&router, "own_other", true, true).await;
        let _ = other;
        let id_of = |name: &'static str| async move {
            sqlx::query_scalar::<_, i64>("SELECT id FROM auth_user WHERE username = ?")
                .bind(name)
                .fetch_one(&umbral::db::pool())
                .await
                .expect("user id")
        };
        Fixture {
            staff_id: id_of("own_staff").await,
            other_id: id_of("own_other").await,
            router,
            staff,
            media_dir: media_path,
        }
    })
    .await
}

fn png() -> Vec<u8> {
    let mut b = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 13];
    b.extend_from_slice(b"IHDR");
    b.extend_from_slice(&40u32.to_be_bytes());
    b.extend_from_slice(&30u32.to_be_bytes());
    b.extend_from_slice(&[8, 6, 0, 0, 0]);
    b
}

async fn media_status(key: &str, user: i64) -> StatusCode {
    let f = boot().await;
    f.router
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/media/{key}"))
                .header("x-user", user.to_string())
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .expect("request")
        .status()
}

async fn owner_of(key: &str) -> Option<String> {
    sqlx::query_scalar::<_, Option<String>>("SELECT owner FROM media_file WHERE key = ?")
        .bind(key)
        .fetch_one(&umbral::db::pool())
        .await
        .expect("media_file row")
}

async fn upload_avatar(name: &str, filename: &str) -> (i64, String, Vec<u8>) {
    let f = boot().await;
    let bytes = png();
    let body = json!({ "name": name }).to_string();
    let r = f
        .staff
        .send_multipart(
            &f.router,
            Method::POST,
            "/admin/api/models/ownprofile",
            &[
                Part::json(&body),
                Part::file("avatar", filename, "image/png", &bytes),
            ],
        )
        .await;
    assert_eq!(r.status.as_u16(), 201, "body: {}", r.raw);
    let id = r.body["link"]["id"].as_i64().expect("id");
    let key = r.body["record"]["avatar"]["key"]
        .as_str()
        .expect("key")
        .to_string();
    (id, key, bytes)
}

#[tokio::test]
async fn an_uploaded_file_is_bound_to_the_person_who_uploaded_it_and_served_to_them_alone() {
    let f = boot().await;

    let (_, key, bytes) = upload_avatar("owned", "owned.png").await;

    assert_eq!(
        owner_of(&key).await,
        Some(f.staff_id.to_string()),
        "the media_file row carries its owner"
    );
    assert_eq!(media_status(&key, f.staff_id).await, StatusCode::OK);
    assert_eq!(
        media_status(&key, f.other_id).await,
        StatusCode::FORBIDDEN,
        "anyone else is refused"
    );
    let on_disk = std::fs::read(f.media_dir.join(&key)).expect("the file is on disk");
    assert_eq!(on_disk, bytes);
}

#[tokio::test]
async fn a_read_describes_the_file_from_its_media_file_row() {
    let f = boot().await;
    let (id, key, bytes) = upload_avatar("described", "described.png").await;

    let r = f
        .staff
        .get(&f.router, &format!("/admin/api/models/ownprofile/{id}"))
        .await;

    let avatar = &r.body["record"]["avatar"];
    assert_eq!(avatar["key"], key, "{avatar}");
    assert_eq!(avatar["filename"], "described.png", "{avatar}");
    assert_eq!(avatar["mime"], "image/png", "{avatar}");
    assert_eq!(avatar["size"], bytes.len(), "{avatar}");
    assert_eq!(avatar["preview_kind"], "image", "{avatar}");
    // The URL is the media mount's, which the gate decides: not a path on disk.
    assert_eq!(avatar["url"], format!("/media/{key}"), "{avatar}");
}

#[tokio::test]
async fn a_replaced_file_goes_with_its_media_file_row() {
    let f = boot().await;
    let (id, old_key, _) = upload_avatar("replaced", "replaced-old.png").await;
    let body = json!({}).to_string();

    let r = f
        .staff
        .send_multipart(
            &f.router,
            Method::PATCH,
            &format!("/admin/api/models/ownprofile/{id}"),
            &[
                Part::json(&body),
                Part::file("avatar", "replaced-new.png", "image/png", &png()),
            ],
        )
        .await;

    assert_eq!(r.status.as_u16(), 200, "body: {}", r.raw);
    let new_key = r.body["record"]["avatar"]["key"].as_str().expect("key");
    assert_ne!(new_key, old_key);
    assert!(!f.media_dir.join(&old_key).exists(), "the old file is gone");
    let rows: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM media_file WHERE key = ?")
        .bind(&old_key)
        .fetch_one(&umbral::db::pool())
        .await
        .expect("count");
    assert_eq!(rows, 0, "and so is its tracking row");
    assert_eq!(owner_of(new_key).await, Some(f.staff_id.to_string()));
}

/// How many `media_file` rows name `key`.
async fn ledger_rows(key: &str) -> i64 {
    sqlx::query_scalar("SELECT COUNT(*) FROM media_file WHERE key = ?")
        .bind(key)
        .fetch_one(&umbral::db::pool())
        .await
        .expect("count")
}

/// A file deleted WITH its record and a file taken OFF its field end in the same state: no blob
/// on disk and no `media_file` row (gaps8 #128). Deleting the record used to remove the blob and
/// keep the row, so the Media files table listed a file that was gone, still "ready".
#[tokio::test]
async fn a_file_deleted_with_its_record_leaves_no_media_file_row_just_as_a_removed_one_does() {
    let f = boot().await;

    // Deleted with its record.
    let (gone_id, gone_key, _) = upload_avatar("deleted-whole", "deleted-whole.png").await;
    assert!(f.media_dir.join(&gone_key).exists());
    assert_eq!(ledger_rows(&gone_key).await, 1, "the upload is tracked");
    let deleted = f
        .staff
        .send(
            &f.router,
            Method::DELETE,
            &format!("/admin/api/models/ownprofile/{gone_id}"),
            None,
        )
        .await;
    assert!(
        deleted.status.is_success(),
        "delete: {} {}",
        deleted.status,
        deleted.raw
    );
    assert!(!f.media_dir.join(&gone_key).exists(), "the file is gone");
    assert_eq!(
        ledger_rows(&gone_key).await,
        0,
        "and so is its row: the table must not call a deleted file ready"
    );

    // Taken off its field.
    let (kept_id, kept_key, _) = upload_avatar("removed-field", "removed-field.png").await;
    assert_eq!(ledger_rows(&kept_key).await, 1);
    let removed = f
        .staff
        .send(
            &f.router,
            Method::PATCH,
            &format!("/admin/api/models/ownprofile/{kept_id}"),
            Some(json!({ "avatar": null })),
        )
        .await;
    assert_eq!(removed.status.as_u16(), 200, "body: {}", removed.raw);
    assert!(!f.media_dir.join(&kept_key).exists(), "the file is gone");
    assert_eq!(ledger_rows(&kept_key).await, 0, "and so is its row");
}
