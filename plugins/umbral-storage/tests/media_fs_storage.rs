//! Behavioral tests for `FsStorage`. Moved from umbral-media.

use umbral::storage::{Storage, StorageError};
use umbral_storage::{FsStorage, StoragePlugin};

#[tokio::test]
async fn store_then_retrieve_round_trips_bytes() {
    let dir = tempfile::tempdir().unwrap();
    let fs = FsStorage::new("/media", dir.path());

    let bytes = b"hello, umbral storage";
    let stored = fs
        .store("note.txt", "text/plain", bytes)
        .await
        .expect("store should succeed");

    assert_eq!(stored.url, fs.url(&stored.key));
    assert!(stored.url.starts_with("/media/"));
    assert!(stored.key.ends_with("-note.txt"));

    let got = fs
        .retrieve(&stored.key)
        .await
        .expect("retrieve should find it");
    assert_eq!(got, bytes);

    let on_disk = std::fs::read(dir.path().join(&stored.key)).unwrap();
    assert_eq!(on_disk, bytes);
}

#[tokio::test]
async fn two_stores_of_same_filename_get_distinct_keys() {
    let dir = tempfile::tempdir().unwrap();
    let fs = FsStorage::new("/media", dir.path());

    let a = fs.store("avatar.png", "image/png", b"AAAA").await.unwrap();
    let b = fs.store("avatar.png", "image/png", b"BBBB").await.unwrap();

    assert_ne!(a.key, b.key, "distinct uploads must get distinct keys");

    assert_eq!(fs.retrieve(&a.key).await.unwrap(), b"AAAA");
    assert_eq!(fs.retrieve(&b.key).await.unwrap(), b"BBBB");
}

#[tokio::test]
async fn delete_removes_the_object() {
    let dir = tempfile::tempdir().unwrap();
    let fs = FsStorage::new("/media", dir.path());

    let stored = fs
        .store("doc.pdf", "application/pdf", b"%PDF")
        .await
        .unwrap();
    fs.delete(&stored.key).await.expect("delete should succeed");

    match fs.retrieve(&stored.key).await {
        Err(StorageError::NotFound) => {}
        other => panic!("expected NotFound after delete, got {other:?}"),
    }
    assert!(!dir.path().join(&stored.key).exists());
}

#[tokio::test]
async fn retrieve_missing_key_is_not_found() {
    let dir = tempfile::tempdir().unwrap();
    let fs = FsStorage::new("/media", dir.path());

    match fs.retrieve("does-not-exist").await {
        Err(StorageError::NotFound) => {}
        other => panic!("expected NotFound for a missing key, got {other:?}"),
    }
}

/// `put` writes at the EXACT key (the static-collection path) and `exists`
/// reports presence via a filesystem stat.
#[tokio::test]
async fn put_writes_at_exact_key_and_exists_reflects_it() {
    let dir = tempfile::tempdir().unwrap();
    let fs = FsStorage::new("/media", dir.path());

    assert!(!fs.exists("css/app.css").await.unwrap());
    let stored = fs
        .put("css/app.css", "text/css", b"body{}")
        .await
        .expect("put at exact key");
    assert_eq!(stored.key, "css/app.css", "put must keep the exact key");
    assert_eq!(stored.size, 6);
    assert!(fs.exists("css/app.css").await.unwrap());
    assert_eq!(fs.retrieve("css/app.css").await.unwrap(), b"body{}");
    // It really landed at <dir>/css/app.css.
    assert_eq!(
        std::fs::read(dir.path().join("css/app.css")).unwrap(),
        b"body{}"
    );
}

#[test]
fn url_is_relative_by_default() {
    let fs = FsStorage::new("/media", "./d");
    assert_eq!(fs.url("k.png"), "/media/k.png");
}

#[test]
fn public_base_yields_absolute_url() {
    let plugin = StoragePlugin::new()
        .media("/media", "./d")
        .public_base("http://localhost:8100");
    assert_eq!(
        plugin.storage().url("k.png"),
        "http://localhost:8100/media/k.png"
    );
}

#[test]
fn public_base_trailing_slash_is_normalized() {
    let plugin = StoragePlugin::new()
        .media("/media", "./d")
        .public_base("http://localhost:8100/");
    assert_eq!(
        plugin.storage().url("k.png"),
        "http://localhost:8100/media/k.png"
    );
}

#[tokio::test]
async fn path_traversal_filename_is_sanitised() {
    let dir = tempfile::tempdir().unwrap();
    let fs = FsStorage::new("/media", dir.path());

    let stored = fs
        .store("../../etc/passwd", "text/plain", b"x")
        .await
        .unwrap();

    assert!(!stored.key.contains('/'));
    assert!(dir.path().join(&stored.key).exists());
    assert!(fs.retrieve(&stored.key).await.is_ok());
}

// ---- The storage root is enforced on every operation, whatever the caller validated. ----
//
// `PathBuf::join` is not a containment check: an absolute key REPLACES the base and `..` climbs out of it. A key that
// reached the database before 0.0.14's write-path checks (any string could be stored in a file column through the
// admin's forms and inline rows) must not let a read, a stat, a delete or a write reach outside the storage directory.

/// A storage root inside a sandbox, and a "victim" file next to it (outside the root) that no key may touch.
fn sandbox() -> (tempfile::TempDir, FsStorage, std::path::PathBuf) {
    let sandbox = tempfile::tempdir().unwrap();
    let root = sandbox.path().join("media");
    std::fs::create_dir(&root).unwrap();
    let victim = sandbox.path().join("victim.txt");
    std::fs::write(&victim, b"not yours").unwrap();
    let fs = FsStorage::new("/media", &root);
    (sandbox, fs, victim)
}

/// Keys that escape the root, including the victim by its absolute path and by `..`.
fn escaping_keys(victim: &std::path::Path) -> Vec<String> {
    vec![
        victim.to_string_lossy().into_owned(),
        "../victim.txt".to_string(),
        "a/../../victim.txt".to_string(),
        "./../victim.txt".to_string(),
        "..\\victim.txt".to_string(),
        "victim.txt\0".to_string(),
        "".to_string(),
    ]
}

#[tokio::test]
async fn a_key_that_escapes_the_root_reads_and_stats_as_nothing() {
    let (_sandbox, fs, victim) = sandbox();
    for key in escaping_keys(&victim) {
        assert!(
            matches!(fs.retrieve(&key).await, Err(StorageError::NotFound)),
            "retrieve {key:?} must not read outside the root"
        );
        assert!(
            matches!(fs.retrieve_stream(&key).await, Err(StorageError::NotFound)),
            "retrieve_stream {key:?}"
        );
        assert!(
            !fs.exists(&key).await.expect("exists"),
            "exists {key:?} must be false"
        );
    }
}

#[tokio::test]
async fn a_key_that_escapes_the_root_never_deletes_outside_it() {
    let (_sandbox, fs, victim) = sandbox();
    for key in escaping_keys(&victim) {
        assert!(
            matches!(fs.delete(&key).await, Err(StorageError::NotFound)),
            "delete {key:?}"
        );
        assert_eq!(
            std::fs::read(&victim).unwrap(),
            b"not yours",
            "delete {key:?} removed or changed a file outside the root"
        );
    }
}

#[tokio::test]
async fn a_key_that_escapes_the_root_never_writes_outside_it() {
    let (sandbox, fs, victim) = sandbox();
    for key in escaping_keys(&victim) {
        assert!(
            fs.put(&key, "text/plain", b"overwritten").await.is_err(),
            "put {key:?} must be refused"
        );
        assert!(
            fs.store_at(&key, "text/plain", b"overwritten")
                .await
                .is_err(),
            "store_at {key:?} must be refused"
        );
        assert_eq!(
            std::fs::read(&victim).unwrap(),
            b"not yours",
            "a write to {key:?} changed a file outside the root"
        );
    }
    // Nothing new appeared beside the root either.
    let mut names: Vec<_> = std::fs::read_dir(sandbox.path())
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    names.sort();
    assert_eq!(names, ["media", "victim.txt"]);
}

#[tokio::test]
async fn a_plain_nested_key_still_works() {
    let (_sandbox, fs, _victim) = sandbox();
    fs.put("2026/12/report.txt", "text/plain", b"ok")
        .await
        .expect("a nested relative key is fine");
    assert_eq!(fs.retrieve("2026/12/report.txt").await.unwrap(), b"ok");
    assert!(fs.exists("2026/12/report.txt").await.unwrap());
    fs.delete("2026/12/report.txt").await.unwrap();
    assert!(!fs.exists("2026/12/report.txt").await.unwrap());
}
