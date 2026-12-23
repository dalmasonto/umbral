//! gaps8 #31: marking framework models `#[umbral(internal)]` must not cause
//! migration churn.
//!
//! Every built-in plugin model now carries `internal: true` in its `ModelMeta`,
//! and a migration snapshot is serialized model state. An app that upgrades from
//! 0.0.13 has snapshot files written WITHOUT the flag, applied migrations recorded
//! in `umbral_migrations`, and a registry that now says `internal: true`. If the
//! flag leaked into snapshots or into the diff, `makemigrations` would emit a
//! migration for tables nobody touched.
//!
//! The flag is runtime API-exposure policy, not schema, so it is
//! `#[serde(skip)]`: it is never written to a snapshot, and it is never read back
//! (a deserialized snapshot always says `false`). This drives the real engine
//! (auth + sessions + permissions + tasks, the four built-ins an upgrading app
//! carries migrations for) through the whole loop and checks every consequence:
//!
//! 1. the files `makemigrations` writes never contain the flag, so they are
//!    byte-for-byte what 0.0.13 wrote;
//! 2. a second `makemigrations` over the same models says "no changes";
//! 3. the upgrade situation itself (snapshot says `internal: false`, registry says
//!    `true`) diffs to zero operations and hashes identically, so the hash recorded
//!    when the migration was applied still matches what the engine computes now;
//! 4. applying them and asking for a drift report reports nothing wrong.

use std::path::Path;

use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
use umbral::migrate::{MigrateError, MigrationFile, Snapshot};
use umbral_auth::{AuthPlugin, AuthUser};
use umbral_permissions::PermissionsPlugin;
use umbral_sessions::SessionsPlugin;
use umbral_tasks::TasksPlugin;

fn migration_files(dir: &Path) -> Vec<std::path::PathBuf> {
    let mut out = Vec::new();
    let Ok(plugins) = std::fs::read_dir(dir) else {
        return out;
    };
    for plugin in plugins.flatten() {
        if plugin.path().is_dir() {
            for f in std::fs::read_dir(plugin.path()).unwrap().flatten() {
                if f.path().extension().is_some_and(|e| e == "json") {
                    out.push(f.path());
                }
            }
        }
    }
    out.sort();
    out
}

#[tokio::test]
async fn internal_flag_causes_no_migration_churn() {
    let settings = umbral::Settings::from_env().expect("figment defaults");
    let tmp = tempfile::tempdir().expect("tempdir");
    let db_path = tmp.path().join("no_churn.sqlite");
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

    umbral::App::builder()
        .settings(settings)
        .database("default", pool)
        .plugin(SessionsPlugin::default())
        .plugin(
            AuthPlugin::<AuthUser>::default()
                .disable_password_validation()
                .disable_throttle(),
        )
        .plugin(PermissionsPlugin)
        .plugin(TasksPlugin::default())
        .build()
        .expect("App::build");

    // Non-vacuity: the registry really does carry the flag on these models.
    let internal_tables: Vec<String> = umbral::migrate::registered_models()
        .into_iter()
        .filter(|m| m.internal)
        .map(|m| m.table)
        .collect();
    for expected in [
        "auth_user",
        "auth_token",
        "auth_challenge",
        "session",
        "permissions_permission",
        "task_row",
        "periodic_task",
    ] {
        assert!(
            internal_tables.iter().any(|t| t == expected),
            "`{expected}` should be registered as internal; got {internal_tables:?}"
        );
    }

    let migrations = tmp.path().join("migrations");

    // 1. makemigrations writes the first migrations, and the flag is not in them.
    let written = umbral::migrate::make_in(&migrations)
        .await
        .expect("first makemigrations");
    assert!(!written.is_empty());
    let files = migration_files(&migrations);
    assert!(
        files.len() >= 4,
        "expected a migration for each built-in plugin; got {files:?}"
    );
    for file in &files {
        let text = std::fs::read_to_string(file).unwrap();
        assert!(
            !text.contains("\"internal\""),
            "`internal` leaked into the snapshot written to {}",
            file.display()
        );
    }

    // 2. Nothing changed, so a second makemigrations has nothing to say.
    match umbral::migrate::make_in(&migrations).await {
        Err(MigrateError::NoChanges) => {}
        other => panic!("a second makemigrations must report no changes, got {other:?}"),
    }

    // 3. The upgrade situation, plugin by plugin: the snapshot on disk (as 0.0.13
    // wrote it) says `internal: false`; the registry says `true`.
    let mut compared = 0;
    for file in &files {
        let parsed: MigrationFile =
            serde_json::from_str(&std::fs::read_to_string(file).unwrap()).unwrap();
        let previous = parsed.snapshot_after;
        let current = Snapshot::current_for(&parsed.plugin);
        if !current.models.iter().any(|m| m.internal) {
            continue;
        }
        compared += 1;

        assert!(
            previous.models.iter().all(|m| !m.internal),
            "a snapshot read back from disk must never claim `internal`"
        );
        assert_ne!(
            previous, current,
            "plugin `{}`: the point of this check is that the two sides DIFFER in the flag",
            parsed.plugin
        );
        let ops = umbral::migrate::diff(&previous, &current).expect("diff");
        assert!(
            ops.is_empty(),
            "plugin `{}`: the internal flag produced migration operations: {ops:?}",
            parsed.plugin
        );
        assert_eq!(
            previous.hash(),
            current.hash(),
            "plugin `{}`: the snapshot hash changed because of the internal flag, so the hash \
             recorded when the migration was applied no longer matches",
            parsed.plugin
        );
    }
    assert!(
        compared >= 4,
        "expected to compare auth, sessions, permissions and tasks; compared {compared}"
    );

    // 4. Apply, then ask for the drift report: nothing is missing or out of order.
    umbral::migrate::run_in(&migrations)
        .await
        .expect("apply the migrations");
    let report = umbral::migrate::drift_report_in(&migrations)
        .await
        .expect("drift report");
    assert!(
        !report.has_critical_drift(),
        "applied framework migrations must not be flagged as drifted"
    );
    match umbral::migrate::make_in(&migrations).await {
        Err(MigrateError::NoChanges) => {}
        other => panic!("makemigrations after migrate must report no changes, got {other:?}"),
    }
}
