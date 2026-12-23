#![allow(dead_code, private_interfaces)]

//! gaps8 #84: the destructive-migration gate calls a drop "DESTROY DATA" only when there is
//! data to destroy.
//!
//! `check_pending_safety_in` classifies every pending operation, and the gate refuses the
//! `Unsafe` ones (`DropTable`, `DropColumn`, `DropM2MTable`) unless the migration is
//! pre-approved. It used to classify each operation in isolation, so on a FRESH database,
//! where every migration is pending, a historical drop of a table that an EARLIER migration
//! of the same run creates was refused as if it would destroy rows. Nothing exists to destroy
//! there. A migration written before the gate existed (gaps8 #23) that contains an intended
//! drop therefore failed `migrate` and `serve` on every fresh deploy and CI database.
//!
//! The rule under test: a `DropTable` / `DropColumn` / `DropM2MTable` whose table was created
//! by an earlier pending operation of this run (including a table renamed in this run) is
//! `Safe`; a drop of anything that existed before the run stays `Unsafe`. Both halves matter:
//! the first stops the false refusal, the second keeps the gate fully on for existing data.
//!
//! Three situations, against one fixture tree, on SQLite:
//!
//! 1. fresh database, nothing applied: no operation is `Unsafe`;
//! 2. the first migration applied and a row inserted: every drop of a pre-existing table or
//!    column is `Unsafe`, exactly the expected set;
//! 3. the same, plus a new pending migration that creates and drops its own table: that drop
//!    is `Safe`, and the unsafe set from (2) does not change.

use std::path::Path;

use serde::{Deserialize, Serialize};
use tokio::sync::OnceCell;
use umbral::migrate::{
    Column, MigrationFile, Operation, Snapshot, check_pending_safety_in, run_in,
};
use umbral::orm::SqlType;

/// A model so the `app` plugin is registered and `App::build` has something to build.
#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "dr_boot_anchor")]
struct Anchor {
    id: i64,
    name: String,
}

static BOOT: OnceCell<()> = OnceCell::const_new();

async fn boot() {
    BOOT.get_or_init(|| async {
        let settings = umbral::Settings::from_env().expect("settings load in test env");
        let pool = umbral::db::connect_sqlite("sqlite::memory:")
            .await
            .expect("in-memory sqlite connects");
        umbral::App::builder()
            .settings(settings)
            .database("default", pool)
            .model::<Anchor>()
            .build()
            .expect("App::build");
    })
    .await;
}

fn col(name: &str, primary_key: bool) -> Column {
    Column {
        name: name.to_string(),
        ty: if primary_key {
            SqlType::BigInt
        } else {
            SqlType::Text
        },
        primary_key,
        nullable: !primary_key,
        ..Column::default()
    }
}

fn create(table: &str, columns: &[&str]) -> Operation {
    Operation::CreateTable {
        table: table.to_string(),
        columns: columns
            .iter()
            .enumerate()
            .map(|(i, c)| col(c, i == 0))
            .collect(),
        unique_together: Vec::new(),
        indexes: Vec::new(),
    }
}

fn drop_table(table: &str) -> Operation {
    Operation::DropTable {
        table: table.to_string(),
    }
}

fn write_migration(dir: &Path, id: &str, operations: Vec<Operation>) {
    let file = MigrationFile {
        id: id.to_string(),
        plugin: "app".to_string(),
        depends_on: Vec::new(),
        operations,
        snapshot_after: Snapshot::default(),
        replaces: Vec::new(),
        allow_destructive: false,
    };
    let plugin_dir = dir.join("app");
    std::fs::create_dir_all(&plugin_dir).expect("create the app migrations dir");
    std::fs::write(
        plugin_dir.join(format!("{id}.json")),
        serde_json::to_string_pretty(&file).expect("serialize the fixture"),
    )
    .expect("write the fixture");
}

/// `0001`: creates every table the later migrations drop or rename.
fn migration_0001() -> Vec<Operation> {
    vec![
        create("dr_fresh", &["id", "label"]),
        create("dr_keeper", &["id", "k"]),
        create("dr_ren_a", &["id"]),
        Operation::CreateM2MTable {
            junction_table: "dr_junction".to_string(),
            parent_table: "dr_keeper".to_string(),
            parent_col: "keeper_id".to_string(),
            child_table: "dr_fresh".to_string(),
            child_col: "fresh_id".to_string(),
            parent_ty: SqlType::BigInt,
            child_ty: SqlType::BigInt,
        },
    ]
}

/// `0002`: the intended drops of things `0001` created. Junction first, then its tables.
fn migration_0002() -> Vec<Operation> {
    vec![
        Operation::DropM2MTable {
            junction_table: "dr_junction".to_string(),
        },
        drop_table("dr_fresh"),
        Operation::DropColumn {
            table: "dr_keeper".to_string(),
            column: "k".to_string(),
            new_columns: None,
            unique_together: Vec::new(),
            indexes: Vec::new(),
        },
        Operation::RenameTable {
            from: "dr_ren_a".to_string(),
            to: "dr_ren_b".to_string(),
        },
    ]
}

/// `0003`: drops the table `0002` renamed (a table created in one migration, renamed in the
/// next, dropped in the third).
fn migration_0003() -> Vec<Operation> {
    vec![drop_table("dr_ren_b")]
}

/// `0004`: creates a table and drops it again in the same migration.
fn migration_0004() -> Vec<Operation> {
    vec![create("dr_scratch", &["id"]), drop_table("dr_scratch")]
}

fn describe(op: &Operation) -> String {
    match op {
        Operation::DropTable { table } => format!("DropTable {table}"),
        Operation::DropM2MTable { junction_table } => format!("DropM2MTable {junction_table}"),
        Operation::DropColumn { table, column, .. } => format!("DropColumn {table}.{column}"),
        other => format!("{other:?}"),
    }
}

/// The operations the gate would refuse, as sorted `"DropTable x"` strings.
async fn unsafe_ops(dir: &Path) -> Vec<String> {
    let mut out: Vec<String> = check_pending_safety_in(dir)
        .await
        .expect("classify the pending migrations")
        .iter()
        .filter(|c| c.safety.is_unsafe())
        .map(|c| describe(&c.op))
        .collect();
    out.sort();
    out
}

#[tokio::test(flavor = "multi_thread")]
async fn a_drop_is_destructive_only_when_the_table_existed_before_the_run() {
    boot().await;
    let tmp = tempfile::tempdir().expect("tempdir");
    let full = tmp.path().join("full");
    let first_only = tmp.path().join("first_only");
    write_migration(&full, "0001_create", migration_0001());
    write_migration(&full, "0002_drop", migration_0002());
    write_migration(&full, "0003_drop_renamed", migration_0003());
    write_migration(&first_only, "0001_create", migration_0001());

    // 1. A FRESH database: every migration is pending, so every drop is of a table an earlier
    //    pending migration creates. There is nothing to destroy, so nothing is refused.
    let fresh = unsafe_ops(&full).await;
    assert!(
        fresh.is_empty(),
        "on a fresh database no drop destroys anything, but the gate would refuse: {fresh:?}"
    );

    // 2. The first migration is applied and a row exists. Now the drops of what it created are
    //    real, and so is the drop of the renamed table, which existed before this run.
    let applied = run_in(&first_only).await.expect("apply 0001");
    assert_eq!(applied, 1, "exactly the first migration is applied");
    sqlx::query("INSERT INTO dr_fresh (id, label) VALUES (1, 'precious')")
        .execute(&umbral::db::pool())
        .await
        .expect("insert a row that a drop would destroy");
    let expected = vec![
        "DropColumn dr_keeper.k".to_string(),
        "DropM2MTable dr_junction".to_string(),
        "DropTable dr_fresh".to_string(),
        "DropTable dr_ren_b".to_string(),
    ];
    assert_eq!(
        unsafe_ops(&full).await,
        expected,
        "against existing data the gate stays fully on: every drop of a pre-existing table or \
         column is still refused"
    );

    // 3. A pending migration that creates and drops its OWN table adds a Safe drop and changes
    //    nothing in the refused set.
    write_migration(&full, "0004_scratch", migration_0004());
    assert_eq!(
        unsafe_ops(&full).await,
        expected,
        "a table created and dropped inside the pending run is safe; the refused set is unchanged"
    );
}
