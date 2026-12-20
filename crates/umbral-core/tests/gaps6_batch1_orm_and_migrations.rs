//! End-to-end tests for gaps6 Batch 1:
//! - #22: `FieldSpec::max_length` enforced pre-DB across all write paths (char count, post-trim).
//! - #23: `cleaners::apply` runs on typed `QuerySet::update_values` and `QuerySetTx::update_values`.
//! - #27: `QuerySet::update_values_and_emit` & `QuerySetTx::update_values_and_emit` emit per-row `post_save`.
//! - #31: `migrate::diff` emits `CreateTable` before `AddColumn` FK, and reversed files fail with `InvalidFkOrder`.

#![allow(dead_code)]

use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
use tokio::sync::OnceCell;
use umbral::migrate::{MigrateError, MigrationFile, ModelMeta, Operation, Snapshot, diff, run_in};
use umbral::orm::{DynQuerySet, ForeignKey, WriteError};

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "g6_doc")]
struct G6Doc {
    id: i64,
    #[umbral(max_length = 4)]
    code: String,
    #[umbral(trim, max_length = 10)]
    summary: String,
    body: String,
    #[umbral(signal_skip)]
    secret_note: String,
}

// Helper models solely for building clean `ModelMeta` snapshots in the #31 tests.
#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "g6_workflow")]
struct G6Workflow {
    id: i64,
    name: String,
}

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "g6_task")]
struct G6TaskBefore {
    id: i64,
    title: String,
}

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "g6_task")]
struct G6TaskAfter {
    id: i64,
    title: String,
    workflow: Option<ForeignKey<G6Workflow>>,
}

static BOOT: OnceCell<()> = OnceCell::const_new();

async fn boot() {
    BOOT.get_or_init(|| async {
        let tmp = tempfile::tempdir().expect("tempdir");
        let path = tmp.path().join("g6_b1.sqlite");
        std::mem::forget(tmp);
        let pool = SqlitePoolOptions::new()
            .max_connections(5)
            .connect_with(
                SqliteConnectOptions::new()
                    .busy_timeout(std::time::Duration::from_secs(5))
                    .filename(&path)
                    .create_if_missing(true),
            )
            .await
            .expect("sqlite pool");

        umbral::App::builder()
            .settings(umbral::Settings::from_env().expect("settings"))
            .database("default", pool)
            .model::<G6Doc>()
            .build()
            .expect("App::build");

        umbral::migrate::create_tables_for_tests()
            .await
            .expect("create tables");
    })
    .await;
}

fn json_map(v: Value) -> Map<String, Value> {
    v.as_object().cloned().unwrap()
}

// ── #22: FieldSpec::max_length enforced pre-DB ──────────────────────────────

#[tokio::test]
async fn max_length_enforced_pre_db_on_all_write_paths_by_char_count_post_trim() {
    boot().await;
    let meta = ModelMeta::for_::<G6Doc>();

    // Exactly at cap with multibyte UTF-8 (4 chars = 8 bytes) AND trimmed 10-char summary passes!
    let ok_doc = G6Doc::objects()
        .create(G6Doc {
            id: 0,
            code: "éééé".to_string(),
            summary: "  1234567890  ".to_string(),
            body: "x".repeat(500), // uncapped (max_length = 0)
            secret_note: "top-secret".to_string(),
        })
        .await
        .expect("at-cap UTF-8 + post-trim summary must succeed");
    assert_eq!(ok_doc.code, "éééé");
    assert_eq!(ok_doc.summary, "1234567890");

    // 1 over cap on typed create -> WriteError::Validator naming `code` + limit + actual.
    let err = G6Doc::objects()
        .create(G6Doc {
            id: 0,
            code: "12345".to_string(),
            summary: "ok".to_string(),
            body: "ok".to_string(),
            secret_note: "s".to_string(),
        })
        .await
        .expect_err("5 chars on max_length=4 must fail");
    let fe = err.field_errors();
    let msgs = fe.get("code").expect("code error key");
    assert!(
        msgs.iter().any(|m| m.contains("4") && m.contains("5")),
        "expected limit & actual in `{msgs:?}`"
    );

    // 1 over cap on dynamic insert_json -> rejects `summary` (11 chars > 10), leaves `code` alone.
    let dyn_err = DynQuerySet::for_meta(&meta)
        .insert_json(&json_map(json!({
            "code": "ABCD",
            "summary": "12345678901",
            "body": "ok",
            "secret_note": "s"
        })))
        .await
        .expect_err("11 chars on max_length=10 must fail");
    let dyn_fe = dyn_err.field_errors();
    assert!(
        dyn_fe.contains_key("summary"),
        "expected summary error: {dyn_fe:?}"
    );
    assert!(!dyn_fe.contains_key("code"));

    // 1 over cap on typed `update_values` -> rejected pre-DB!
    let upd_err = G6Doc::objects()
        .filter(G6Doc::ID.eq(ok_doc.id))
        .update_values(json_map(json!({ "code": "TOOLONG" })))
        .await
        .expect_err("over-cap typed update_values must fail");
    assert!(upd_err.field_errors().contains_key("code"));
}

// ── #23: cleaners::apply fires on typed update_values ───────────────────────

#[tokio::test]
async fn registered_cleaner_fires_on_typed_update_values_and_tx_update_values() {
    boot().await;

    umbral_core::orm::cleaners::register_cleaner::<G6Doc>("body", |val| {
        let Some(s) = val.as_str() else {
            return Ok(val.clone());
        };
        if s.contains("FORBIDDEN") {
            return Err("banned word detected".to_string());
        }
        if s.contains("rewrite_me") {
            return Ok(Value::String(s.replace("rewrite_me", "cleaned")));
        }
        Ok(val.clone())
    });

    let doc = G6Doc::objects()
        .create(G6Doc {
            id: 0,
            code: "C1".to_string(),
            summary: "init".to_string(),
            body: "clean".to_string(),
            secret_note: "s".to_string(),
        })
        .await
        .expect("create");

    // 1. Cleaner rejects banned content on typed `update_values`.
    let err = G6Doc::objects()
        .filter(G6Doc::ID.eq(doc.id))
        .update_values(json_map(json!({ "body": "has FORBIDDEN word" })))
        .await
        .expect_err("cleaner must reject on typed update_values");
    assert!(matches!(err, WriteError::Validator { ref field, .. } if field == "body"));

    // 2. Cleaner transforms value on typed `update_values`.
    let n = G6Doc::objects()
        .filter(G6Doc::ID.eq(doc.id))
        .update_values(json_map(json!({ "body": "please rewrite_me now" })))
        .await
        .expect("cleaned update succeeds");
    assert_eq!(n, 1);
    let refreshed = G6Doc::objects()
        .get(G6Doc::ID.eq(doc.id))
        .await
        .expect("get");
    assert_eq!(refreshed.body, "please cleaned now");

    // 3. Unrelated field update is unaffected.
    let n2 = G6Doc::objects()
        .filter(G6Doc::ID.eq(doc.id))
        .update_values(json_map(json!({ "summary": "other" })))
        .await
        .expect("unrelated field passes");
    assert_eq!(n2, 1);

    // 4. Cleaner ALSO rejects on transactional `on_tx().update_values`.
    let tx_res: Result<u64, WriteError> = umbral_core::db::transaction(|tx| {
        let id = doc.id;
        Box::pin(async move {
            G6Doc::objects()
                .filter(G6Doc::ID.eq(id))
                .on_tx(tx)
                .update_values(json_map(json!({ "body": "FORBIDDEN in tx" })))
                .await
        })
    })
    .await;
    assert!(matches!(
        tx_res,
        Err(WriteError::Validator { ref field, .. }) if field == "body"
    ));
}

// ── #27: update_values_and_emit + umbral::signals::emit_post_save ───────────

#[tokio::test]
async fn update_values_and_emit_fires_per_row_post_save_redacting_signal_skip() {
    boot().await;

    let d1 = G6Doc::objects()
        .create(G6Doc {
            id: 0,
            code: "E1".to_string(),
            summary: "batch_emit".to_string(),
            body: "old1".to_string(),
            secret_note: "do-not-leak-1".to_string(),
        })
        .await
        .expect("d1");
    let d2 = G6Doc::objects()
        .create(G6Doc {
            id: 0,
            code: "E2".to_string(),
            summary: "batch_emit".to_string(),
            body: "old2".to_string(),
            secret_note: "do-not-leak-2".to_string(),
        })
        .await
        .expect("d2");
    let d3 = G6Doc::objects()
        .create(G6Doc {
            id: 0,
            code: "E3".to_string(),
            summary: "untouched".to_string(),
            body: "stay".to_string(),
            secret_note: "stay".to_string(),
        })
        .await
        .expect("d3");

    let events: Arc<Mutex<Vec<Value>>> = Arc::new(Mutex::new(Vec::new()));
    let events_c = events.clone();
    umbral::signals::subscribe("post_save:g6_doc", move |payload| {
        events_c.lock().unwrap().push(payload.clone());
    });

    let updated = G6Doc::objects()
        .filter(G6Doc::SUMMARY.eq("batch_emit"))
        .update_values_and_emit(json_map(json!({ "body": "fresh_live_value" })))
        .await
        .expect("update_values_and_emit");

    assert_eq!(updated.len(), 2);
    assert!(updated.iter().all(|r| r.body == "fresh_live_value"));

    let got = events.lock().unwrap().clone();
    assert_eq!(
        got.len(),
        2,
        "expected 2 per-row post_save events, got {got:?}"
    );
    for ev in &got {
        assert_eq!(ev["created"], Value::Bool(false));
        assert_eq!(ev["instance"]["body"], "fresh_live_value");
        assert!(
            ev["instance"].get("secret_note").is_none(),
            "#[umbral(signal_skip)] field leaked into post_save payload: {ev}"
        );
    }
    let fired_ids: Vec<i64> = got
        .iter()
        .filter_map(|e| e["instance"]["id"].as_i64())
        .collect();
    assert!(fired_ids.contains(&d1.id));
    assert!(fired_ids.contains(&d2.id));
    assert!(!fired_ids.contains(&d3.id));

    // Also prove the public facade `umbral::signals::emit_post_save` is exported and works.
    umbral::signals::emit_post_save(&d3, false).await;
    assert_eq!(events.lock().unwrap().len(), 3);
}

// ── #31: makemigrations FK order + reversed-file rejection ──────────────────

#[test]
fn diff_emits_create_table_before_add_column_fk_targeting_it() {
    let mut task_prev = ModelMeta::for_::<G6TaskBefore>();
    task_prev.name = "G6Task".to_string();

    let mut task_curr = ModelMeta::for_::<G6TaskAfter>();
    task_curr.name = "G6Task".to_string();

    let workflow = ModelMeta::for_::<G6Workflow>();

    let prev = Snapshot {
        models: vec![task_prev],
    };
    let curr = Snapshot {
        models: vec![task_curr, workflow],
    };

    let ops = diff(&prev, &curr).expect("diff succeeds");
    let create_pos = ops
        .iter()
        .position(|op| matches!(op, Operation::CreateTable { table, .. } if table == "g6_workflow"))
        .expect("CreateTable g6_workflow missing");
    let add_col_pos = ops
        .iter()
        .position(|op| {
            matches!(op, Operation::AddColumn { table, column } if table == "g6_task" && column.name == "workflow")
        })
        .expect("AddColumn g6_task.workflow missing");
    assert!(
        create_pos < add_col_pos,
        "CreateTable(g6_workflow) must precede AddColumn(g6_task.workflow -> g6_workflow); ops = {ops:?}"
    );
}

#[tokio::test]
async fn migrate_rejects_hand_reversed_add_column_before_create_table_on_sqlite() {
    boot().await;
    let tmp = tempfile::tempdir().expect("tempdir");
    let plugin_dir = tmp.path().join("app");
    std::fs::create_dir_all(&plugin_dir).unwrap();

    let workflow = ModelMeta::for_::<G6Workflow>();
    let task_after = ModelMeta::for_::<G6TaskAfter>();
    let wf_col = task_after
        .fields
        .iter()
        .find(|c| c.name == "workflow")
        .cloned()
        .unwrap();

    // Hand-write a reversed migration file (exact TaskFlow 0013_auto failure shape).
    let reversed = MigrationFile {
        id: "0001_reversed".to_string(),
        plugin: "app".to_string(),
        depends_on: Vec::new(),
        replaces: Vec::new(),
        allow_destructive: false,
        operations: vec![
            Operation::AddColumn {
                table: "g6_task".to_string(),
                column: wf_col,
            },
            Operation::CreateTable {
                table: workflow.table.clone(),
                columns: workflow.fields.clone(),
                unique_together: Vec::new(),
                indexes: Vec::new(),
            },
        ],
        snapshot_after: Snapshot { models: Vec::new() },
    };
    std::fs::write(
        plugin_dir.join("0001_reversed.json"),
        serde_json::to_string_pretty(&reversed).unwrap(),
    )
    .unwrap();

    let err = run_in(tmp.path())
        .await
        .expect_err("reversed FK migration must fail before applying");
    assert!(
        matches!(
            err,
            MigrateError::InvalidFkOrder {
                ref table,
                ref column,
                ref target,
                ..
            } if table == "g6_task" && column == "workflow" && target == "g6_workflow"
        ),
        "expected InvalidFkOrder, got: {err}"
    );
}
