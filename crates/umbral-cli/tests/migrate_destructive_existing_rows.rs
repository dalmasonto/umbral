//! gaps8 #84, the half that must NOT change: against a database that already holds rows,
//! `migrate` still REFUSES a pending drop that is not pre-approved.
//!
//! The fix for fresh databases (`migrate_destructive_fresh_db.rs`) teaches the gate that a
//! drop of a table created by an earlier migration of the SAME run destroys nothing. That
//! must not weaken the gate where it matters: here `0001` is already applied and `legacy`
//! holds a row, so the pending `0002` drop is real, and `migrate` must refuse it before any
//! SQL runs, leave the row alone and not record `0002` as applied.
//!
//! Sole test in its binary: it sets the process cwd (so the default `migrations` dir resolves
//! to a fixture tree) and builds one ambient App.

use umbral::migrate::{APP_PLUGIN_NAME, Column, MigrationFile, Operation, Snapshot, run_in};
use umbral::orm::SqlType;
use umbral::{App, Settings};

fn write_migration(dir: &std::path::Path, id: &str, operations: Vec<Operation>) {
    let file = MigrationFile {
        id: id.to_string(),
        plugin: APP_PLUGIN_NAME.to_string(),
        depends_on: Vec::new(),
        operations,
        snapshot_after: Snapshot::default(),
        replaces: Vec::new(),
        allow_destructive: false,
    };
    std::fs::write(
        dir.join(format!("{id}.json")),
        umbral::_serde_json::to_string_pretty(&file).expect("serialize"),
    )
    .expect("write fixture");
}

#[tokio::test]
async fn migrate_still_refuses_a_pending_drop_when_the_table_holds_rows() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let migrations = tmp.path().join("migrations");
    let app_mig = migrations.join(APP_PLUGIN_NAME);
    std::fs::create_dir_all(&app_mig).expect("mkdir migrations/app");

    // Only 0001 exists while the database is brought to "0001 applied".
    write_migration(
        &app_mig,
        "0001_create",
        vec![Operation::CreateTable {
            table: "legacy".to_string(),
            columns: vec![Column {
                name: "id".to_string(),
                ty: SqlType::BigInt,
                primary_key: true,
                nullable: false,
                ..Column::default()
            }],
            unique_together: Vec::new(),
            indexes: Vec::new(),
        }],
    );

    let original_cwd = std::env::current_dir().ok();
    std::env::set_current_dir(tmp.path()).expect("chdir into fixture");

    let settings = Settings::from_env().expect("figment defaults");
    let pool = umbral::db::connect_sqlite("sqlite::memory:")
        .await
        .expect("in-memory sqlite");
    let app = App::builder()
        .settings(settings)
        .database("default", pool)
        .build_deferred()
        .expect("App::build_deferred");

    let applied = run_in(&migrations).await.expect("apply 0001");
    assert_eq!(applied, 1, "exactly 0001 is applied");
    umbral::_sqlx::query("INSERT INTO legacy (id) VALUES (1)")
        .execute(&umbral::db::pool())
        .await
        .expect("insert the row a drop would destroy");

    // NOW the drop arrives, pending against a database that has the table AND a row.
    write_migration(
        &app_mig,
        "0002_drop_legacy",
        vec![Operation::DropTable {
            table: "legacy".to_string(),
        }],
    );

    let argv: Vec<std::ffi::OsString> = vec![
        "umbral".into(),
        "migrate".into(),
        "--allow-in-memory".into(),
    ];
    let result = umbral_cli::dispatch_with_argv(app, argv).await;

    if let Some(cwd) = original_cwd {
        let _ = std::env::set_current_dir(cwd);
    }

    let err = result.expect_err("migrate must REFUSE a drop of a table that holds rows");
    let msg = format!("{err}").to_lowercase();
    assert!(
        msg.contains("destructive"),
        "the error must name the destructive gate; got: {msg}"
    );

    let rows: i64 = umbral::_sqlx::query_scalar("SELECT COUNT(*) FROM legacy")
        .fetch_one(&umbral::db::pool())
        .await
        .expect("the table must still exist");
    assert_eq!(rows, 1, "the row survived: nothing was dropped");

    let recorded: i64 = umbral::_sqlx::query_scalar(
        "SELECT COUNT(*) FROM umbral_migrations WHERE name = '0002_drop_legacy'",
    )
    .fetch_one(&umbral::db::pool())
    .await
    .expect("read the tracking table");
    assert_eq!(
        recorded, 0,
        "the refused migration was not recorded as applied"
    );
}
