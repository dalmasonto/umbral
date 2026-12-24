//! `prune-media`: clear the `media_file` rows of files that are no longer stored (gaps8 #128 left
//! such rows behind in every app that deleted a record holding a file before 0.0.14).
//!
//! Real rows in the real table, a real `StoragePlugin` (so the command is the one the app gets),
//! and a backend that answers the way each kind of backend does:
//!
//! - `…-present.pdf`: the object is there;
//! - `…-gone.pdf`: the backend reports it absent (not found);
//! - `…-down.pdf`: the backend cannot answer at all (a bucket that is down): `exists` says
//!   `false`, the way the trait's default `exists` does for ANY failure, and opening it fails with
//!   a backend error, not "not found";
//! - `…-liar.pdf`: `exists` says `false` but the object IS there (opening it works).
//!
//! The rule under test: a row goes only when the backend says the object is **absent**. Anything
//! else keeps the row.

use std::sync::Arc;

use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
use tokio::sync::{Mutex, OnceCell};
use umbral::plugin::Plugin;
use umbral::storage::{ByteStream, Storage, StorageError, StoredFile};
use umbral_storage::{MediaFile, StoragePlugin, media_file, prune_media};

/// The backend, keyed on the name a key ends with.
struct Backend;

#[umbral::storage::async_trait]
impl Storage for Backend {
    async fn store(
        &self,
        _filename: &str,
        _content_type: &str,
        _bytes: &[u8],
    ) -> Result<StoredFile, StorageError> {
        Err(StorageError::Backend("these tests never store".into()))
    }
    async fn retrieve(&self, key: &str) -> Result<Vec<u8>, StorageError> {
        if key.ends_with("-present.pdf") || key.ends_with("-liar.pdf") {
            Ok(b"%PDF".to_vec())
        } else if key.ends_with("-down.pdf") {
            Err(StorageError::Backend("the bucket is down".into()))
        } else {
            Err(StorageError::NotFound)
        }
    }
    async fn retrieve_stream(&self, key: &str) -> Result<ByteStream, StorageError> {
        let bytes = self.retrieve(key).await?;
        Ok(Box::pin(futures_util::stream::once(async move {
            Ok::<_, std::io::Error>(bytes::Bytes::from(bytes))
        })))
    }
    async fn exists(&self, key: &str) -> Result<bool, StorageError> {
        // `present` is vouched for; every other key, `liar` and `down` included, is "no", which is
        // what the trait's default does for any failure.
        Ok(key.ends_with("-present.pdf"))
    }
    async fn delete(&self, _key: &str) -> Result<(), StorageError> {
        Ok(())
    }
    fn url(&self, key: &str) -> String {
        format!("/media/{key}")
    }
}

static BOOT: OnceCell<()> = OnceCell::const_new();
/// The tests share one table and `prune-media --apply` removes every absent row it finds, so they
/// take turns.
static TURN: Mutex<()> = Mutex::const_new(());

async fn boot() {
    BOOT.get_or_init(|| async {
        let settings = umbral::Settings::from_env().expect("figment defaults load");
        let tmp = tempfile::tempdir().expect("db tempdir");
        let db_path = tmp.path().join("prune.sqlite");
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
        umbral::App::builder()
            .settings(settings)
            .database("default", pool)
            .plugin(StoragePlugin::new().media_with_storage("/media", Arc::new(Backend)))
            .build()
            .expect("App::build");
        umbral::migrate::create_tables_for_tests()
            .await
            .expect("create the test schema");
    })
    .await;
}

/// Start from an empty ledger.
async fn clean_ledger() {
    boot().await;
    MediaFile::objects()
        .filter(media_file::ID.gt(0))
        .delete()
        .await
        .expect("empty the ledger");
}

async fn seed(name: &str, status: &str) -> MediaFile {
    MediaFile::objects()
        .create(MediaFile {
            id: 0,
            key: format!("5c9498e0-a95a-4444-8dda-388074fd3418-{name}"),
            filename: name.to_string(),
            content_type: "application/pdf".to_string(),
            size: 4,
            uploaded_at: chrono::Utc::now(),
            status: status.to_string(),
            owner: None,
        })
        .await
        .expect("seed a ledger row")
}

async fn keys() -> Vec<String> {
    let mut keys: Vec<String> = MediaFile::objects()
        .order_by(media_file::ID.asc())
        .fetch()
        .await
        .expect("read the ledger")
        .into_iter()
        .map(|row| row.key)
        .collect();
    keys.sort();
    keys
}

fn key_of(name: &str) -> String {
    format!("5c9498e0-a95a-4444-8dda-388074fd3418-{name}")
}

#[tokio::test]
async fn a_dry_run_lists_the_rows_whose_file_is_gone_and_changes_nothing_then_apply_removes_them() {
    let _turn = TURN.lock().await;
    clean_ledger().await;
    seed("a-present.pdf", "ready").await;
    seed("a-gone.pdf", "ready").await;
    seed("b-gone.pdf", "ready").await;
    let before = keys().await;

    let dry = prune_media(&Backend, false).await.expect("dry run");
    assert_eq!(dry.checked, 3);
    let mut listed: Vec<&str> = dry.absent.iter().map(|r| r.filename.as_str()).collect();
    listed.sort();
    assert_eq!(
        listed,
        vec!["a-gone.pdf", "b-gone.pdf"],
        "the gone rows are listed"
    );
    assert_eq!(dry.removed, 0, "a dry run removes nothing");
    assert!(dry.unchecked.is_empty());
    assert_eq!(keys().await, before, "a dry run changes nothing");

    let applied = prune_media(&Backend, true).await.expect("apply");
    assert_eq!(applied.removed, 2);
    assert_eq!(
        keys().await,
        vec![key_of("a-present.pdf")],
        "the rows whose file is gone are removed, and the one whose file is there stays"
    );

    // Run again: nothing left to find.
    let again = prune_media(&Backend, true).await.expect("second apply");
    assert!(again.absent.is_empty());
    assert_eq!(again.removed, 0);
}

#[tokio::test]
async fn a_backend_that_cannot_answer_keeps_the_row_and_says_so() {
    let _turn = TURN.lock().await;
    clean_ledger().await;
    // `exists` says "no" for this key (as the trait's default does for any failure), but the
    // backend is down, not missing the object: it must not be taken for absent.
    seed("c-down.pdf", "ready").await;
    seed("c-gone.pdf", "ready").await;

    let applied = prune_media(&Backend, true).await.expect("apply");

    assert_eq!(
        applied.removed, 1,
        "only the file the backend reports absent"
    );
    assert_eq!(
        keys().await,
        vec![key_of("c-down.pdf")],
        "the row of a file the backend could not be asked about stays"
    );
    assert_eq!(applied.unchecked.len(), 1);
    let (row, why) = &applied.unchecked[0];
    assert_eq!(row.filename, "c-down.pdf");
    assert!(
        why.contains("the bucket is down"),
        "the reason is reported: {why}"
    );
}

#[tokio::test]
async fn an_object_exists_does_not_vouch_for_is_confirmed_before_its_row_is_judged() {
    let _turn = TURN.lock().await;
    clean_ledger().await;
    // `exists` answers "no" but the object opens: the row is for a file that is there.
    seed("d-liar.pdf", "ready").await;

    let applied = prune_media(&Backend, true).await.expect("apply");

    assert!(
        applied.absent.is_empty(),
        "an object that opens is not absent"
    );
    assert_eq!(applied.removed, 0);
    assert_eq!(keys().await, vec![key_of("d-liar.pdf")]);
}

#[tokio::test]
async fn only_ready_rows_are_looked_at() {
    let _turn = TURN.lock().await;
    clean_ledger().await;
    // A deferred upload's bytes may not be written yet, and a failed row is the record of a write
    // that did not finish: neither is "a file that was deleted".
    seed("e-gone.pdf", "processing").await;
    seed("f-gone.pdf", "failed").await;
    seed("g-gone.pdf", "ready").await;

    let applied = prune_media(&Backend, true).await.expect("apply");

    assert_eq!(applied.checked, 1);
    assert_eq!(applied.not_ready, 2);
    assert_eq!(applied.removed, 1);
    assert_eq!(
        keys().await,
        vec![key_of("e-gone.pdf"), key_of("f-gone.pdf")],
        "the processing and the failed rows stay"
    );
}

#[tokio::test]
async fn a_ledger_longer_than_a_page_is_walked_to_its_end() {
    let _turn = TURN.lock().await;
    clean_ledger().await;
    let rows: Vec<MediaFile> = (0..1100)
        .map(|n| MediaFile {
            id: 0,
            key: format!("5c9498e0-a95a-4444-8dda-388074fd3418-{n}-gone.pdf"),
            filename: format!("{n}-gone.pdf"),
            content_type: "application/pdf".to_string(),
            size: 4,
            uploaded_at: chrono::Utc::now(),
            status: "ready".to_string(),
            owner: None,
        })
        .collect();
    MediaFile::objects()
        .bulk_create(rows)
        .await
        .expect("seed a long ledger");

    // A dry run is enough to prove the walk: it reads every page and lists what it found.
    let dry = prune_media(&Backend, false).await.expect("dry run");

    assert_eq!(
        dry.checked, 1100,
        "every row was looked at, not just the first page"
    );
    assert_eq!(dry.absent.len(), 1100);
    assert_eq!(keys().await.len(), 1100, "and a dry run removed none");
}

/// The command the app gets: contributed with a media side, absent without one, and it exits with
/// an error (so a script notices) when some rows could not be checked.
#[tokio::test]
async fn the_command_is_the_apps_and_dry_by_default() {
    let _turn = TURN.lock().await;
    clean_ledger().await;
    seed("h-gone.pdf", "ready").await;

    let plugin = StoragePlugin::new().media_with_storage("/media", Arc::new(Backend));
    let commands = plugin.commands();
    let command = commands
        .iter()
        .find(|c| c.command().get_name() == "prune-media")
        .expect("a plugin with a media side contributes prune-media");
    assert!(
        StoragePlugin::new()
            .commands()
            .iter()
            .all(|c| c.command().get_name() != "prune-media"),
        "with no media side there is no media_file table to prune"
    );

    // No flag: a dry run.
    let dry = command.command().get_matches_from(["prune-media"]);
    command.run(&dry).await.expect("dry run");
    assert_eq!(
        keys().await,
        vec![key_of("h-gone.pdf")],
        "no --apply, nothing changes"
    );

    // `--apply` removes it.
    let apply = command
        .command()
        .get_matches_from(["prune-media", "--apply"]);
    command.run(&apply).await.expect("apply");
    assert!(keys().await.is_empty());

    // A row that cannot be checked is kept, and the command says so by failing.
    seed("i-down.pdf", "ready").await;
    let apply = command
        .command()
        .get_matches_from(["prune-media", "--apply"]);
    let err = command
        .run(&apply)
        .await
        .expect_err("an unchecked row is an error exit");
    assert!(err.to_string().contains("could not be checked"), "{err}");
    assert_eq!(keys().await, vec![key_of("i-down.pdf")]);
}
