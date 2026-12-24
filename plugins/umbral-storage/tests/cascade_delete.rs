//! gaps8 #26: automatic post-commit cascade-delete of attached files (and
//! thumbnail variants) on hard-delete, keeping files intact on soft-delete and
//! rolled-back transactions.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use umbral::orm::FileField;
use umbral::prelude::*;
use umbral_storage::StoragePlugin;

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, Model)]
#[umbral(table = "auto_cleanup_doc")]
struct AutoCleanupDoc {
    pub id: i64,
    pub title: String,
    pub attachment: FileField,
}

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, Model)]
#[umbral(table = "soft_cleanup_doc", soft_delete)]
struct SoftCleanupDoc {
    pub id: i64,
    pub title: String,
    pub attachment: FileField,
    pub deleted_at: Option<DateTime<Utc>>,
}

/// How many `media_file` ledger rows name `key`. An upload through the tracked storage writes
/// one; deleting the record that held the file must not leave it behind (gaps8 #128).
async fn ledger_rows(key: &str) -> i64 {
    umbral_storage::MediaFile::objects()
        .filter(umbral_storage::media_file::KEY.eq(key))
        .count()
        .await
        .expect("count ledger rows")
}

#[tokio::test]
async fn cascade_delete_auto_soft_tx_and_variants() {
    let media_dir = tempfile::tempdir().unwrap();
    let db_file = tempfile::NamedTempFile::new().unwrap();
    let db_url = format!("sqlite://{}?mode=rwc", db_file.path().display());
    let pool = umbral::db::connect(&db_url).await.unwrap();

    // Notice: NO `.cleanup_on_delete::<AutoCleanupDoc>()` or
    // `.cleanup_on_delete::<SoftCleanupDoc>()` — auto-discovery handles both!
    let storage_plugin = StoragePlugin::new()
        .media("/media", media_dir.path())
        .media_public()
        .cleanup_variants(&["thumb"]);

    let mut settings = Settings::from_env().unwrap();
    settings.database_url = db_url.clone();
    let _app = App::builder()
        .settings(settings)
        .database("default", pool)
        .model::<AutoCleanupDoc>()
        .model::<SoftCleanupDoc>()
        .plugin(storage_plugin)
        .build()
        .unwrap();
    umbral::migrate::create_tables_for_tests().await.unwrap();

    let storage = umbral::storage::storage();

    // 1. Zero-config auto-cleanup on `Manager::delete_instance` + variant removal.
    let stored1 = storage
        .store("photo.png", "image/png", b"primary-bytes")
        .await
        .unwrap();
    let thumb1_key = {
        let (stem, ext) = stored1.key.rsplit_once('.').unwrap();
        format!("{stem}__thumb.{ext}")
    };
    let thumb1_path = media_dir.path().join(&thumb1_key);
    std::fs::write(&thumb1_path, b"thumb-bytes").unwrap();
    assert!(storage.exists(&stored1.key).await.unwrap());
    assert!(storage.exists(&thumb1_key).await.unwrap());
    assert_eq!(
        ledger_rows(&stored1.key).await,
        1,
        "an upload through the tracked storage is in the ledger"
    );

    let doc1 = AutoCleanupDoc::objects()
        .save(AutoCleanupDoc {
            id: 0,
            title: "doc1".into(),
            attachment: FileField::from(stored1.key.clone()),
        })
        .await
        .unwrap();
    AutoCleanupDoc::objects()
        .delete_instance(&doc1)
        .await
        .unwrap();

    assert!(
        !storage.exists(&stored1.key).await.unwrap(),
        "hard delete_instance must remove attached blob automatically"
    );
    assert!(
        !storage.exists(&thumb1_key).await.unwrap(),
        "hard delete_instance must also remove thumbnail variant"
    );
    assert_eq!(
        ledger_rows(&stored1.key).await,
        0,
        "and its media_file row: the ledger must not say a deleted file is ready"
    );

    // 2. Zero-config auto-cleanup on bulk `QuerySet::delete()`.
    let stored2 = storage
        .store("report.txt", "text/plain", b"bulk-delete-bytes")
        .await
        .unwrap();
    let doc2 = AutoCleanupDoc::objects()
        .save(AutoCleanupDoc {
            id: 0,
            title: "doc2".into(),
            attachment: FileField::from(stored2.key.clone()),
        })
        .await
        .unwrap();
    let deleted = AutoCleanupDoc::objects()
        .filter(auto_cleanup_doc::ID.eq(doc2.id))
        .delete()
        .await
        .unwrap();
    assert_eq!(deleted, 1);
    assert!(
        !storage.exists(&stored2.key).await.unwrap(),
        "bulk QuerySet::delete() must remove attached blob automatically"
    );
    assert_eq!(
        ledger_rows(&stored2.key).await,
        0,
        "bulk QuerySet::delete() must remove the media_file row too"
    );

    // 3. Soft-delete keeps blobs intact (both delete_instance and QuerySet::delete),
    //    while hard-delete / purge deletes the blob.
    let stored3 = storage
        .store("soft.txt", "text/plain", b"soft-keep")
        .await
        .unwrap();
    let soft1 = SoftCleanupDoc::objects()
        .save(SoftCleanupDoc {
            id: 0,
            title: "soft1".into(),
            attachment: FileField::from(stored3.key.clone()),
            deleted_at: None,
        })
        .await
        .unwrap();
    SoftCleanupDoc::objects()
        .delete_instance(&soft1)
        .await
        .unwrap();
    assert!(
        storage.exists(&stored3.key).await.unwrap(),
        "soft delete_instance must NOT delete attached blob"
    );
    assert_eq!(
        ledger_rows(&stored3.key).await,
        1,
        "a soft delete keeps the file, so it keeps its ledger row"
    );

    let stored4 = storage
        .store("soft2.txt", "text/plain", b"soft-keep-bulk")
        .await
        .unwrap();
    let soft2 = SoftCleanupDoc::objects()
        .save(SoftCleanupDoc {
            id: 0,
            title: "soft2".into(),
            attachment: FileField::from(stored4.key.clone()),
            deleted_at: None,
        })
        .await
        .unwrap();
    SoftCleanupDoc::objects()
        .filter(soft_cleanup_doc::ID.eq(soft2.id))
        .delete()
        .await
        .unwrap();
    assert!(
        storage.exists(&stored4.key).await.unwrap(),
        "soft QuerySet::delete() must NOT delete attached blob"
    );

    // Now hard-delete (purge) both soft-deleted rows → blobs MUST be deleted.
    let purged = SoftCleanupDoc::objects()
        .with_deleted()
        .hard_delete()
        .delete()
        .await
        .unwrap();
    assert_eq!(purged, 2);
    assert!(
        !storage.exists(&stored3.key).await.unwrap(),
        "hard_delete purge must delete blob"
    );
    assert!(
        !storage.exists(&stored4.key).await.unwrap(),
        "hard_delete purge must delete second blob"
    );
    for key in [&stored3.key, &stored4.key] {
        assert_eq!(
            ledger_rows(key).await,
            0,
            "a purge removes the ledger row with the blob"
        );
    }

    // 4. Rolled-back transaction delete MUST leave the blob intact;
    //    committed transaction delete MUST remove it.
    let stored5 = storage
        .store("tx.txt", "text/plain", b"tx-safety")
        .await
        .unwrap();
    let doc5 = AutoCleanupDoc::objects()
        .save(AutoCleanupDoc {
            id: 0,
            title: "tx-doc".into(),
            attachment: FileField::from(stored5.key.clone()),
        })
        .await
        .unwrap();

    let doc5_id = doc5.id;
    let rolled_back: Result<(), sqlx::Error> = umbral::transaction(move |tx| {
        Box::pin(async move {
            let n = AutoCleanupDoc::objects()
                .filter(auto_cleanup_doc::ID.eq(doc5_id))
                .on_tx(tx)
                .delete()
                .await?;
            assert_eq!(n, 1);
            Err(sqlx::Error::Protocol("abort transaction".into()))
        })
    })
    .await;
    assert!(rolled_back.is_err());
    assert!(
        storage.exists(&stored5.key).await.unwrap(),
        "rolled-back transaction delete MUST NOT wipe live blob"
    );
    assert_eq!(
        ledger_rows(&stored5.key).await,
        1,
        "a rolled-back delete keeps the ledger row"
    );

    let committed: Result<(), sqlx::Error> = umbral::transaction(move |tx| {
        Box::pin(async move {
            let n2 = AutoCleanupDoc::objects()
                .filter(auto_cleanup_doc::ID.eq(doc5_id))
                .on_tx(tx)
                .delete()
                .await?;
            assert_eq!(n2, 1);
            Ok(())
        })
    })
    .await;
    assert!(committed.is_ok());
    assert!(
        !storage.exists(&stored5.key).await.unwrap(),
        "committed transaction delete MUST remove attached blob"
    );
    assert_eq!(
        ledger_rows(&stored5.key).await,
        0,
        "a committed delete removes the ledger row"
    );

    // 5. The admin deletes a record through the dynamic path, not the typed one. It runs the same
    //    cleanup, so a file deleted from the admin leaves no ledger row either (gaps8 #128).
    let stored6 = storage
        .store("admin.txt", "text/plain", b"admin-delete")
        .await
        .unwrap();
    let doc6 = AutoCleanupDoc::objects()
        .save(AutoCleanupDoc {
            id: 0,
            title: "admin-doc".into(),
            attachment: FileField::from(stored6.key.clone()),
        })
        .await
        .unwrap();
    assert_eq!(ledger_rows(&stored6.key).await, 1);
    let meta = umbral::migrate::ModelMeta::for_::<AutoCleanupDoc>();
    let removed = umbral::orm::DynQuerySet::for_meta(&meta)
        .filter_eq_string("id", &doc6.id.to_string())
        .delete()
        .await
        .unwrap();
    assert_eq!(removed, 1);
    assert!(
        !storage.exists(&stored6.key).await.unwrap(),
        "a dynamic delete removes the blob"
    );
    assert_eq!(
        ledger_rows(&stored6.key).await,
        0,
        "and the ledger row, as the field's own Remove does"
    );
}
