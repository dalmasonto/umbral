#![allow(dead_code, private_interfaces)]
//! What a record is CALLED when its name comes from a file or image column (IN2).
//!
//! A record is named by its `#[umbral(string)]` column, else its first text column, and a file
//! column is a text column holding a storage key, so a product picture used to be titled with the
//! key a backend minted for it: `5c9498e0-...-designer-check-picture.png`, or the whole link. The
//! name comes from one function (`labels::label_for_row`) that the sheet's title, the list, a link
//! to the record, the palette and the audit log all read. These pin it through the API: a stored
//! file is named by its own file name, a link by its site, a value that is neither by the next text
//! column, and a link to the record from another record says the same.

mod api_support;

use api_support::{Browser, signed_in, sqlite_pool};
use serde::{Deserialize, Serialize};
use serde_json::json;
use tokio::sync::OnceCell;

use umbral::orm::{ForeignKey, ImageField};
use umbral::plugin::Plugin;
use umbral::storage::{Storage, StorageError, StoredFile, set_storage};
use umbral_admin::AdminPlugin;
use umbral_auth::{AuthPlugin, AuthUser};
use umbral_sessions::SessionsPlugin;

/// Named by its picture: the first text column is a file column.
#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "namepic")]
struct NamePic {
    id: i64,
    image: Option<ImageField>,
    #[umbral(max_length = 40)]
    alt: Option<String>,
}

/// Points at a picture, so a link to one is drawn from another record's page.
#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "nameowner")]
struct NameOwner {
    id: i64,
    pic: ForeignKey<NamePic>,
}

#[derive(Debug)]
struct NoFiles;

#[umbral::storage::async_trait]
impl Storage for NoFiles {
    async fn store(&self, _: &str, _: &str, _: &[u8]) -> Result<StoredFile, StorageError> {
        Err(StorageError::Backend("not used".into()))
    }
    async fn retrieve(&self, _: &str) -> Result<Vec<u8>, StorageError> {
        Err(StorageError::NotFound)
    }
    async fn delete(&self, _: &str) -> Result<(), StorageError> {
        Ok(())
    }
    fn url(&self, key: &str) -> String {
        format!("https://cdn.test/{key}")
    }
}

struct NoFilesPlugin;

impl Plugin for NoFilesPlugin {
    fn name(&self) -> &'static str {
        "no_files"
    }
    fn provides_storage(&self) -> bool {
        true
    }
    fn on_ready(
        &self,
        _ctx: &umbral::plugin::AppContext,
    ) -> Result<(), umbral::plugin::PluginError> {
        set_storage(std::sync::Arc::new(NoFiles));
        Ok(())
    }
}

struct Fixture {
    router: axum::Router,
    staff: Browser,
}

static BOOT: OnceCell<Fixture> = OnceCell::const_new();

async fn boot() -> &'static Fixture {
    BOOT.get_or_init(|| async {
        let settings = umbral::Settings::from_env().expect("settings");
        let pool = sqlite_pool("api_record_names").await;
        let app = umbral::App::builder()
            .settings(settings)
            .database("default", pool)
            .plugin(AuthPlugin::<AuthUser>::default())
            .plugin(SessionsPlugin::default().without_auto_layer())
            .plugin(NoFilesPlugin)
            .plugin(AdminPlugin::default())
            .model::<NamePic>()
            .model::<NameOwner>()
            .build()
            .expect("App::build");
        umbral::migrate::create_tables_for_tests()
            .await
            .expect("create the test schema");
        let router = app.into_router();
        let staff = signed_in(&router, "names_staff", true, true).await;
        Fixture { router, staff }
    })
    .await
}

const UUID: &str = "5c9498e0-a95a-4444-8dda-388074fd3418";

async fn seed(image: Option<&str>, alt: Option<&str>) -> (i64, i64) {
    boot().await;
    let pic = sqlx::query("INSERT INTO namepic (image, alt) VALUES (?, ?)")
        .bind(image)
        .bind(alt)
        .execute(&umbral::db::pool())
        .await
        .expect("seed pic")
        .last_insert_rowid();
    let owner = sqlx::query("INSERT INTO nameowner (pic) VALUES (?)")
        .bind(pic)
        .execute(&umbral::db::pool())
        .await
        .expect("seed owner")
        .last_insert_rowid();
    (pic, owner)
}

/// What the picture's own sheet calls it, and what a record that points at it calls it.
async fn names(pic: i64, owner: i64) -> (serde_json::Value, serde_json::Value) {
    let f = boot().await;
    let own = f
        .staff
        .get(&f.router, &format!("/admin/api/models/namepic/{pic}"))
        .await;
    assert_eq!(own.status.as_u16(), 200, "{}", own.raw);
    let from_owner = f
        .staff
        .get(&f.router, &format!("/admin/api/models/nameowner/{owner}"))
        .await;
    assert_eq!(from_owner.status.as_u16(), 200, "{}", from_owner.raw);
    (
        own.body["label"].clone(),
        from_owner.body["record"]["pic"]["label"].clone(),
    )
}

#[tokio::test]
async fn a_stored_file_names_its_record_by_its_own_file_name_everywhere() {
    let key = format!("{UUID}-designer-check-picture.png");
    let (pic, owner) = seed(Some(&key), Some("Front")).await;
    let (sheet, link) = names(pic, owner).await;
    assert_eq!(sheet, json!("designer-check-picture.png"));
    assert_eq!(
        link,
        json!("designer-check-picture.png"),
        "a link to it says the same"
    );
}

#[tokio::test]
async fn a_link_names_its_record_by_its_site() {
    let (pic, owner) = seed(Some("https://pics.example.com/a/front.png"), None).await;
    let (sheet, link) = names(pic, owner).await;
    assert_eq!(sheet, json!("pics.example.com"));
    assert_eq!(link, json!("pics.example.com"));
}

#[tokio::test]
async fn a_value_that_is_neither_falls_back_to_the_next_text_column_then_to_the_key() {
    let (pic, owner) = seed(Some("javascript:alert(1)"), Some("Front view")).await;
    let (sheet, link) = names(pic, owner).await;
    assert_eq!(sheet, json!("Front view"));
    assert_eq!(link, json!("Front view"));

    let (bare, bare_owner) = seed(Some("http://example.com/a.png"), None).await;
    let (sheet, link) = names(bare, bare_owner).await;
    assert_eq!(
        sheet,
        json!(bare.to_string()),
        "no name at all: the sheet falls back to the record's key"
    );
    assert_eq!(
        link,
        json!(null),
        "and a link to it carries no label, so a client shows the key"
    );
    for shown in [&sheet, &link] {
        assert!(
            !shown.to_string().contains("javascript") && !shown.to_string().contains("http://"),
            "a legacy value is never a title: {shown}"
        );
    }
}
