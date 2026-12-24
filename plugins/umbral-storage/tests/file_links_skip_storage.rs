//! A file column can hold an `https://` link instead of a stored key. A link names
//! nothing in storage, so the code that treats a column's value as a key must skip it:
//! deleting a row or replacing a file must not try to delete the link from the backend
//! (nor the thumbnail "variants" derived from it).
//!
//! The backend here is a real `FsStorage`, whose `delete` of the key
//! `https://cdn.example.com/decoy.png` resolves to `<dir>/https:/cdn.example.com/decoy.png`.
//! A decoy file is planted at exactly that path, so a delete that is wrongly attempted
//! removes it and the test fails; a delete that is correctly skipped leaves it. The real
//! blob beside it proves the cleanup itself ran.

use std::path::PathBuf;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
use tokio::sync::OnceCell;
use umbral::orm::FileField;
use umbral::storage::Storage;
use umbral_storage::{FsStorage, StoragePlugin};

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "link_cleanup_doc")]
pub struct LinkCleanupDoc {
    pub id: i64,
    pub title: String,
    pub attachment: FileField,
}

static DIR: OnceCell<PathBuf> = OnceCell::const_new();
static BOOT: OnceCell<()> = OnceCell::const_new();

const LINK: &str = "https://cdn.example.com/decoy.png";
const OTHER_LINK: &str = "https://cdn.example.com/other-decoy.png";

async fn boot() {
    BOOT.get_or_init(|| async {
        let settings = umbral::Settings::from_env().expect("settings");
        let tmp = tempfile::tempdir().expect("db tempdir");
        let db_path = tmp.path().join("links.sqlite");
        std::mem::forget(tmp);
        let pool = SqlitePoolOptions::new()
            .max_connections(5)
            .connect_with(
                SqliteConnectOptions::new()
                    .busy_timeout(std::time::Duration::from_secs(5))
                    .filename(&db_path)
                    .create_if_missing(true),
            )
            .await
            .expect("pool");
        let media = tempfile::tempdir().expect("media tempdir");
        let media_path = media.path().to_path_buf();
        std::mem::forget(media);
        DIR.set(media_path.clone()).expect("dir set once");
        let fs: Arc<dyn Storage> = Arc::new(FsStorage::new("/media", media_path));
        umbral::App::builder()
            .settings(settings)
            .database("default", pool)
            .model::<LinkCleanupDoc>()
            .plugin(
                StoragePlugin::new()
                    .media_with_storage("/media", fs)
                    .media_public()
                    .cleanup_variants(&["thumb"])
                    .cleanup_on_delete::<LinkCleanupDoc>(),
            )
            .build()
            .expect("App::build");
        umbral::migrate::create_tables_for_tests()
            .await
            .expect("create the test schema");
    })
    .await;
}

/// Plant a file where a delete of the key `link` would remove it, and where a delete of
/// its derived thumbnail variant (`<stem>__thumb.<ext>`) would too.
fn plant_decoys(link: &str) -> (PathBuf, PathBuf) {
    let dir = DIR.get().expect("dir");
    let path = dir.join(link);
    let (stem, ext) = link.rsplit_once('.').expect("an extension");
    let variant = dir.join(format!("{stem}__thumb.{ext}"));
    for p in [&path, &variant] {
        std::fs::create_dir_all(p.parent().expect("parent")).expect("decoy dir");
        std::fs::write(p, b"decoy: a link is not a stored file").expect("decoy");
    }
    (path, variant)
}

async fn store_blob(name: &str) -> String {
    umbral::storage::storage()
        .store(name, "application/octet-stream", b"real bytes")
        .await
        .expect("store")
        .key
}

async fn exists(key: &str) -> bool {
    umbral::storage::storage()
        .exists(key)
        .await
        .expect("exists")
}

fn doc(title: &str, value: &str) -> LinkCleanupDoc {
    LinkCleanupDoc {
        id: 0,
        title: title.to_string(),
        attachment: FileField::from(value),
    }
}

#[tokio::test]
async fn deleting_a_row_that_holds_a_link_deletes_nothing_but_a_real_blob_beside_it_goes() {
    boot().await;
    let (decoy, decoy_variant) = plant_decoys(LINK);
    let key = store_blob("beside.bin").await;
    let linked = LinkCleanupDoc::objects()
        .create(doc("linked", LINK))
        .await
        .expect("a link is a value a file column takes");
    let stored = LinkCleanupDoc::objects()
        .create(doc("stored", &key))
        .await
        .expect("create");

    LinkCleanupDoc::objects()
        .delete_instance(&linked)
        .await
        .expect("delete the linked row");
    LinkCleanupDoc::objects()
        .delete_instance(&stored)
        .await
        .expect("delete the stored row");

    assert!(
        !exists(&key).await,
        "the cleanup ran: the real blob is deleted"
    );
    assert!(
        decoy.exists(),
        "a link is not a stored file: nothing deleted"
    );
    assert!(
        decoy_variant.exists(),
        "and no thumbnail variant of a link is looked for either"
    );
}

#[tokio::test]
async fn replacing_a_link_deletes_nothing_and_replacing_a_key_with_a_link_deletes_the_key() {
    boot().await;
    let (decoy, decoy_variant) = plant_decoys(OTHER_LINK);
    let old_key = store_blob("replaced.bin").await;
    let new_key = store_blob("replacement.bin").await;

    // link -> key: the old value is a link, so there is no old blob to remove.
    let linked = LinkCleanupDoc::objects()
        .create(doc("link then key", OTHER_LINK))
        .await
        .expect("create");
    let mut changed = linked.clone();
    changed.attachment = FileField::from(new_key.as_str());
    LinkCleanupDoc::objects()
        .save(changed)
        .await
        .expect("replace the link with a key");

    // key -> link: the old key is a real blob and is deleted.
    let stored = LinkCleanupDoc::objects()
        .create(doc("key then link", &old_key))
        .await
        .expect("create");
    let mut changed = stored.clone();
    changed.attachment = FileField::from(LINK);
    LinkCleanupDoc::objects()
        .save(changed)
        .await
        .expect("replace the key with a link");

    assert!(
        !exists(&old_key).await,
        "the key a link replaced is deleted, as any replaced file is"
    );
    assert!(exists(&new_key).await, "the new key is kept");
    assert!(decoy.exists(), "a replaced link deletes nothing");
    assert!(decoy_variant.exists(), "nor any variant of it");
}
