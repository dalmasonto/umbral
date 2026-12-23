//! gaps8 #84: `migrate` must apply a history that CREATES a table and later DROPS it onto a
//! FRESH database without `--allow-destructive`.
//!
//! The destructive gate (audit_2 core-migrate #6) refuses a pending `DropTable` unless the
//! migration is pre-approved. It used to judge each pending operation alone, so on a fresh
//! database, where every migration is pending, the intended drop of a table an earlier
//! migration of the same run creates was refused as if it would destroy rows. Both `migrate`
//! and `serve`'s auto-migrate run this gate, so a pre-gate app (the shop and derive-demo
//! examples' `permissions/0002_auto`, GroupPermission → M2M) could not boot on a fresh
//! database or in CI. The twin of this test, `migrate_destructive_existing_rows.rs`, proves
//! the gate is still fully on when the table already holds rows.
//!
//! Sole test in its binary: it sets the process cwd (so the default `migrations` dir resolves
//! to a fixture tree) and builds one ambient App.

use umbral::migrate::{APP_PLUGIN_NAME, Column, MigrationFile, Operation, Snapshot};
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
        // NOT pre-approved: the point is that nothing needs approving on a fresh database.
        allow_destructive: false,
    };
    std::fs::write(
        dir.join(format!("{id}.json")),
        umbral::_serde_json::to_string_pretty(&file).expect("serialize"),
    )
    .expect("write fixture");
}

fn id_only_table(name: &str) -> Operation {
    Operation::CreateTable {
        table: name.to_string(),
        columns: vec![Column {
            name: "id".to_string(),
            ty: SqlType::BigInt,
            primary_key: true,
            nullable: false,
            ..Column::default()
        }],
        unique_together: Vec::new(),
        indexes: Vec::new(),
    }
}

#[tokio::test]
async fn migrate_applies_a_create_then_drop_history_to_a_fresh_database() {
    // Two migrations, both pending on a fresh database: 0001 creates `legacy` and `kept`,
    // 0002 drops `legacy` (an intended drop written before the gate existed).
    let tmp = tempfile::tempdir().expect("tempdir");
    let app_mig = tmp.path().join("migrations").join(APP_PLUGIN_NAME);
    std::fs::create_dir_all(&app_mig).expect("mkdir migrations/app");
    write_migration(
        &app_mig,
        "0001_create",
        vec![id_only_table("legacy"), id_only_table("kept")],
    );
    write_migration(
        &app_mig,
        "0002_drop_legacy",
        vec![Operation::DropTable {
            table: "legacy".to_string(),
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

    // `--allow-in-memory`: this test deliberately migrates an ephemeral database (gaps3 #61).
    // There is NO `--allow-destructive` and the migration carries no pre-approval.
    let argv: Vec<std::ffi::OsString> = vec![
        "umbral".into(),
        "migrate".into(),
        "--allow-in-memory".into(),
    ];
    let result = umbral_cli::dispatch_with_argv(app, argv).await;

    if let Some(cwd) = original_cwd {
        let _ = std::env::set_current_dir(cwd);
    }

    result.expect(
        "a fresh database has nothing to destroy: the drop of a table the same run creates \
         must not be refused",
    );

    let tables: Vec<String> = umbral::_sqlx::query_scalar(
        "SELECT name FROM sqlite_master WHERE type = 'table' AND name IN ('legacy', 'kept')",
    )
    .fetch_all(&umbral::db::pool())
    .await
    .expect("read sqlite_master");
    assert_eq!(
        tables,
        vec!["kept".to_string()],
        "the drop ran: `legacy` is gone and `kept` is still there"
    );

    let applied: i64 = umbral::_sqlx::query_scalar(
        "SELECT COUNT(*) FROM umbral_migrations WHERE name IN ('0001_create', '0002_drop_legacy')",
    )
    .fetch_one(&umbral::db::pool())
    .await
    .expect("read the tracking table");
    assert_eq!(applied, 2, "both migrations are recorded as applied");
}
