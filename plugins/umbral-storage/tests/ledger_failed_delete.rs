//! The ledger follows the blob, in both directions (gaps8 #128).
//!
//! Deleting a record deletes the files it held, and the `media_file` row that names each goes
//! with its file. Two cases decide whether that is honest, and the cascade and replace tests
//! (a healthy backend) cannot tell them apart:
//!
//! - **The backend refuses the delete** (a bucket that is down, a permission error). The file is
//!   still there, so its row must stay: a ledger that forgot a file it still holds hides it from
//!   the admin's Media files table, from the file gate's owner lookup, and from every later
//!   cleanup. The record delete itself still succeeds (cleanup is best effort).
//! - **The file is already gone.** Nothing is left to track, so its row goes: a ledger that says
//!   "ready" about a file that is not there is the stale entry the table is meant not to have.
//!
//! The backend here wraps the real filesystem one and misbehaves for the two keys the tests name
//! (by the filename the key ends with), so the tests share no switch and cannot race.

use std::path::PathBuf;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
use tokio::sync::OnceCell;
use umbral::orm::FileField;
use umbral::storage::{Storage, StorageError, StoredFile};
use umbral_storage::{FsStorage, StoragePlugin};

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "ledger_doc")]
pub struct LedgerDoc {
    pub id: i64,
    pub title: String,
    pub attachment: FileField,
}

/// The filesystem backend, except that a delete of `*-down.pdf` is refused by the "backend" and
/// a delete of `*-absent.pdf` reports the object as not there.
struct Flaky {
    inner: FsStorage,
}

#[umbral::storage::async_trait]
impl Storage for Flaky {
    async fn store(
        &self,
        filename: &str,
        content_type: &str,
        bytes: &[u8],
    ) -> Result<StoredFile, StorageError> {
        self.inner.store(filename, content_type, bytes).await
    }
    async fn retrieve(&self, key: &str) -> Result<Vec<u8>, StorageError> {
        self.inner.retrieve(key).await
    }
    async fn delete(&self, key: &str) -> Result<(), StorageError> {
        if key.ends_with("-down.pdf") {
            return Err(StorageError::Backend("the bucket is down".into()));
        }
        if key.ends_with("-absent.pdf") {
            return Err(StorageError::NotFound);
        }
        self.inner.delete(key).await
    }
    fn url(&self, key: &str) -> String {
        self.inner.url(key)
    }
}

static MEDIA_DIR: OnceCell<PathBuf> = OnceCell::const_new();
static BOOT: OnceCell<()> = OnceCell::const_new();

async fn boot() {
    BOOT.get_or_init(|| async {
        let settings = umbral::Settings::from_env().expect("figment defaults load");
        let tmp = tempfile::tempdir().expect("db tempdir");
        let db_path = tmp.path().join("ledger.sqlite");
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
            .expect("sqlite tempfile pool");
        let media = tempfile::tempdir().expect("media tempdir");
        let media_path = media.path().to_path_buf();
        std::mem::forget(media);
        MEDIA_DIR.set(media_path.clone()).expect("set once");
        let flaky: Arc<dyn Storage> = Arc::new(Flaky {
            inner: FsStorage::new("/media", media_path),
        });
        umbral::App::builder()
            .settings(settings)
            .database("default", pool)
            .model::<LedgerDoc>()
            .plugin(
                StoragePlugin::new()
                    .media_with_storage("/media", flaky)
                    .cleanup_on_delete::<LedgerDoc>(),
            )
            .build()
            .expect("App::build");
        umbral::migrate::create_tables_for_tests()
            .await
            .expect("create the test schema");
    })
    .await;
}

/// Upload `filename` through the ambient storage (so the ledger gets its row), and attach it to
/// a new record. Returns `(record id, key)`.
async fn doc_with_file(filename: &str) -> (i64, String) {
    boot().await;
    let key = umbral::storage::storage()
        .store(filename, "application/pdf", b"%PDF")
        .await
        .expect("store")
        .key;
    assert_eq!(ledger_rows(&key).await, 1, "an upload is in the ledger");
    let doc = LedgerDoc::objects()
        .create(LedgerDoc {
            id: 0,
            title: filename.to_string(),
            attachment: FileField::from(key.clone()),
        })
        .await
        .expect("create the record");
    (doc.id, key)
}

async fn delete_doc(id: i64) {
    let deleted = LedgerDoc::objects()
        .filter(ledger_doc::ID.eq(id))
        .delete()
        .await
        .expect("the record delete itself succeeds, whatever cleanup does");
    assert_eq!(deleted, 1);
}

async fn ledger_rows(key: &str) -> i64 {
    umbral_storage::MediaFile::objects()
        .filter(umbral_storage::media_file::KEY.eq(key))
        .count()
        .await
        .expect("count ledger rows")
}

#[tokio::test]
async fn a_file_the_backend_would_not_delete_keeps_its_ledger_row() {
    let (id, key) = doc_with_file("down.pdf").await;

    delete_doc(id).await;

    assert!(
        umbral::storage::storage().retrieve(&key).await.is_ok(),
        "the backend refused the delete, so the file is still held"
    );
    assert_eq!(
        ledger_rows(&key).await,
        1,
        "a file that is still held stays in the ledger, where the admin and the file gate can see it"
    );
}

#[tokio::test]
async fn a_file_that_is_already_gone_leaves_no_ledger_row() {
    let (id, key) = doc_with_file("absent.pdf").await;
    // Take the object away behind the framework's back, as an operator clearing a bucket would.
    std::fs::remove_file(MEDIA_DIR.get().expect("booted").join(&key)).expect("remove the blob");

    delete_doc(id).await;

    assert_eq!(
        ledger_rows(&key).await,
        0,
        "the ledger does not say `ready` about a file that is not there"
    );
}
