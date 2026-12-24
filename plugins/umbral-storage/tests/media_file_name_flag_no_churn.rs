//! MF2: naming a media file by its `filename` (the `string` flag moved off `key`) must not make
//! an app that upgrades write a migration.
//!
//! `is_string_repr` is admin rendering, not schema, so the autodetector leaves it out of the
//! diff. But it IS written into every migration snapshot, and a snapshot is hashed. An app that
//! upgrades has a `storage` migration written BEFORE the move (`key` flagged, `filename` not)
//! applied to its database, and a registry that now says the opposite. This drives the real
//! engine through that situation, against a database that holds a row:
//!
//! 1. `makemigrations` writes the `storage` migration, with the flag where the model puts it now;
//! 2. the file is rewritten to what the previous release wrote;
//! 3. a second `makemigrations` says "no changes", the two snapshots diff to nothing, and
//!    `migrate` applies the old-shaped file to a database that keeps its row;
//! 4. the drift report finds nothing wrong.

use serde_json::Value;
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
use umbral::migrate::{MigrateError, MigrationFile, Snapshot};
use umbral_storage::StoragePlugin;

/// Set `is_string_repr` on the `media_file` column named `column`, wherever a column of that
/// name appears in the migration JSON (the create-table operation and the snapshot).
fn flag(json: &mut Value, column: &str, on: bool) -> usize {
    match json {
        Value::Object(map) => {
            let mut n = 0;
            if map.get("name").and_then(Value::as_str) == Some(column)
                && map.contains_key("is_string_repr")
            {
                map.insert("is_string_repr".into(), Value::Bool(on));
                n += 1;
            }
            for v in map.values_mut() {
                n += flag(v, column, on);
            }
            n
        }
        Value::Array(items) => items.iter_mut().map(|v| flag(v, column, on)).sum(),
        _ => 0,
    }
}

#[tokio::test]
async fn moving_the_name_flag_to_filename_writes_no_migration_for_an_app_that_upgrades() {
    let settings = umbral::Settings::from_env().expect("figment defaults");
    let tmp = tempfile::tempdir().expect("tempdir");
    let media = tmp.path().join("media");
    std::fs::create_dir_all(&media).unwrap();
    let pool = SqlitePoolOptions::new()
        .max_connections(5)
        .connect_with(
            SqliteConnectOptions::new()
                .busy_timeout(std::time::Duration::from_secs(5))
                .filename(tmp.path().join("no_churn.sqlite"))
                .create_if_missing(true),
        )
        .await
        .expect("pool");

    umbral::App::builder()
        .settings(settings)
        .database("default", pool)
        .plugin(StoragePlugin::new().media("/media", &media))
        .build()
        .expect("App::build");

    let migrations = tmp.path().join("migrations");

    // 1. The migration as written today: the name flag is on `filename`.
    umbral::migrate::make_in(&migrations)
        .await
        .expect("first makemigrations");
    let file = migrations
        .join("storage")
        .join("0001_create_media_file.json");
    let mut json: Value = serde_json::from_str(&std::fs::read_to_string(&file).expect("read"))
        .expect("the migration is JSON");
    let parsed: MigrationFile = serde_json::from_value(json.clone()).expect("a migration file");
    let named_by: Vec<&str> = parsed.snapshot_after.models[0]
        .fields
        .iter()
        .filter(|c| c.is_string_repr)
        .map(|c| c.name.as_str())
        .collect();
    assert_eq!(
        named_by,
        vec!["filename"],
        "a media file is named by its filename"
    );

    // 2. The same migration as the release before wrote it: named by `key`.
    assert!(
        flag(&mut json, "key", true) >= 2,
        "key appears in the operation and the snapshot"
    );
    assert!(flag(&mut json, "filename", false) >= 2);
    std::fs::write(&file, serde_json::to_string_pretty(&json).unwrap()).expect("write back");
    let previous = serde_json::from_value::<MigrationFile>(json)
        .expect("the old-shaped file reads")
        .snapshot_after;
    let current = Snapshot::current_for("storage");
    assert_ne!(
        previous, current,
        "the point of this check is that the two sides DIFFER in the flag"
    );

    // 3. Nothing to migrate: the engine neither writes a file nor sees an operation.
    match umbral::migrate::make_in(&migrations).await {
        Err(MigrateError::NoChanges) => {}
        other => {
            panic!("makemigrations over the old-shaped snapshot must say no changes, got {other:?}")
        }
    }
    let ops = umbral::migrate::diff(&previous, &current).expect("diff");
    assert!(ops.is_empty(), "the name flag produced operations: {ops:?}");

    // The old-shaped migration applies, and a row that is already there survives the
    // upgrade's `migrate` (a no-op for a table that exists, run against real data).
    umbral::migrate::run_in(&migrations)
        .await
        .expect("apply the migration");
    sqlx::query(
        "INSERT INTO media_file (key, filename, content_type, size, uploaded_at, status) \
         VALUES ('a-report.pdf', 'report.pdf', 'application/pdf', 4, '2026-12-24T09:00:00+00:00', 'ready')",
    )
    .execute(&umbral::db::pool())
    .await
    .expect("a row exists before the upgrade");
    umbral::migrate::run_in(&migrations)
        .await
        .expect("migrate again, as the upgraded app does on boot");
    let (kept,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM media_file")
        .fetch_one(&umbral::db::pool())
        .await
        .expect("count");
    assert_eq!(kept, 1, "the row the app already held is still there");

    // 4. Nothing is flagged as drifted.
    let report = umbral::migrate::drift_report_in(&migrations)
        .await
        .expect("drift report");
    assert!(
        !report.has_critical_drift(),
        "the applied migration must not be flagged as drifted"
    );
    match umbral::migrate::make_in(&migrations).await {
        Err(MigrateError::NoChanges) => {}
        other => panic!("makemigrations after migrate must report no changes, got {other:?}"),
    }
}
