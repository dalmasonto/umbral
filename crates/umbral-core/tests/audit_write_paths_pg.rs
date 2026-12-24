//! gaps8 #73 / #80, on POSTGRES: the audit rows the fixed write paths record must be right
//! on the production backend, not only on SQLite.
//!
//! `audit_write_paths.rs` lists every write entry point and asserts each against an
//! in-memory SQLite database; that left "the audit rows are correct on Postgres" unshown.
//! The Postgres differences that matter are all on the transaction paths: the audit insert
//! runs inside a SAVEPOINT in the caller's transaction (a failed statement aborts a Postgres
//! transaction, SQLite tolerates it), the returned primary key comes from `RETURNING`, and
//! the actor / source / secret-marker values travel through `umbral_audit`'s Postgres
//! column types.
//!
//! So this file runs a representative path of each kind, and reads every audit row back
//! with RAW SQL (so it depends on no ORM read path):
//!
//! - `insert_form`: a form create (the `RETURNING` primary key, then the after-image by PK);
//! - `delete_in_tx`: a transactional delete (savepoint around the audit insert);
//! - `update_server_column`: the admin's password-change path (the secret marker);
//! - a rolled-back transaction leaves no audit row.
//!
//! For every row: the action, the actor and the source that were in scope when the write ran,
//! and a secret column recorded as `"changed"` with neither the old nor the new value anywhere
//! in the row.
//!
//! Gated on `UMBRAL_TEST_POSTGRES_URL`. Its own binary (`App::build` publishes process-global
//! state) and a single test (a pooled Postgres connection is tied to the runtime that opened
//! it).

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use umbral::db::{RouteContext, route_context_scope};
use umbral::migrate::ModelMeta;
use umbral::orm::audit::{AUDIT_TABLE, with_audit_source};
use umbral::orm::write::WriteError;
use umbral::orm::{DynError, DynQuerySet};
use umbral::prelude::*;

const ACTOR: &str = "42";
const SOURCE: &str = "admin";
const TABLE: &str = "audit_paths_pg_ledger";

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, Model)]
#[umbral(table = "audit_paths_pg_ledger", audited)]
struct PgLedger {
    pub id: i64,
    pub label: String,
    #[umbral(secret, max_length = 128)]
    pub api_key: String,
}

type Check<'a> = Pin<Box<dyn Future<Output = Result<(), String>> + 'a>>;

fn check<'a>(f: impl Future<Output = Result<(), String>> + 'a) -> Check<'a> {
    Box::pin(f)
}

/// Run `fut` the way a signed-in admin's request runs it.
async fn as_admin<F: Future>(fut: F) -> F::Output {
    route_context_scope(
        RouteContext::new().with_user(ACTOR),
        with_audit_source(SOURCE, fut),
    )
    .await
}

fn form(pairs: &[(&str, &str)]) -> HashMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

type AuditRow = (String, Option<String>, Option<String>, String);

/// `(action, actor, source, changes)` of every audit row for this record, oldest first.
async fn audit_rows(pool: &sqlx::PgPool, id: i64) -> Result<Vec<AuditRow>, String> {
    sqlx::query_as::<_, AuditRow>(sqlx::AssertSqlSafe(format!(
        "SELECT action, actor, source, changes FROM {AUDIT_TABLE} \
         WHERE table_name = $1 AND row_pk = $2 ORDER BY id"
    )))
    .bind(TABLE)
    .bind(id.to_string())
    .fetch_all(pool)
    .await
    .map_err(|e| format!("could not read umbral_audit: {e}"))
}

/// The one assertion every path shares: exactly one audit row for the record, with the right
/// action, the ambient actor and source, and (when `secret_col` is set) that column recorded
/// as `"changed"` with none of `secrets` anywhere in the stored row.
async fn expect_one_row(
    pool: &sqlx::PgPool,
    path: &str,
    id: i64,
    action: &str,
    secret_col: Option<&str>,
    secrets: &[&str],
) -> Result<(), String> {
    let rows = audit_rows(pool, id).await?;
    if rows.len() != 1 {
        return Err(format!(
            "{path}: expected exactly 1 audit row for {TABLE}/{id}, found {} ({rows:?})",
            rows.len()
        ));
    }
    let (got_action, actor, source, changes) = &rows[0];
    let mut wrong: Vec<String> = Vec::new();
    if got_action != action {
        wrong.push(format!("action is {got_action:?}, expected {action:?}"));
    }
    if actor.as_deref() != Some(ACTOR) {
        wrong.push(format!("actor is {actor:?}, expected {ACTOR:?}"));
    }
    if source.as_deref() != Some(SOURCE) {
        wrong.push(format!("source is {source:?}, expected {SOURCE:?}"));
    }
    if let Some(col) = secret_col {
        let parsed: Value = serde_json::from_str(changes).unwrap_or(Value::Null);
        if parsed[col] != "changed" {
            wrong.push(format!(
                "secret column `{col}` must read \"changed\", changes: {changes}"
            ));
        }
    }
    for needle in secrets {
        if changes.contains(needle) {
            wrong.push(format!(
                "the secret value {needle:?} reached umbral_audit: {changes}"
            ));
        }
    }
    if wrong.is_empty() {
        Ok(())
    } else {
        Err(format!("{path}: {}", wrong.join("; ")))
    }
}

/// A ledger row inserted with RAW SQL, so it has no audit row of its own.
async fn seed(pool: &sqlx::PgPool, label: &str, key: &str) -> i64 {
    sqlx::query_scalar(
        "INSERT INTO audit_paths_pg_ledger (label, api_key) VALUES ($1, $2) RETURNING id",
    )
    .bind(label)
    .bind(key)
    .fetch_one(pool)
    .await
    .unwrap()
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs UMBRAL_TEST_POSTGRES_URL; run isolated"]
async fn audit_rows_are_right_on_postgres() {
    let url =
        std::env::var("UMBRAL_TEST_POSTGRES_URL").expect("UMBRAL_TEST_POSTGRES_URL must be set");
    let db = umbral::db::connect(&url).await.expect("connect");
    let umbral::db::DbPool::Postgres(pool) = &db else {
        panic!("UMBRAL_TEST_POSTGRES_URL must be a Postgres URL");
    };
    let pool = pool.clone();

    sqlx::query("DROP TABLE IF EXISTS audit_paths_pg_ledger")
        .execute(&pool)
        .await
        .unwrap();

    let mut settings = umbral::Settings::from_env().expect("settings");
    settings.database_url = url.clone();
    umbral::App::builder()
        .settings(settings)
        .database("default", db.clone())
        .model::<PgLedger>()
        .build()
        .expect("App::build");
    umbral_core::migrate::create_tables_for_tests()
        .await
        .expect("create the test schema");

    let meta = ModelMeta::for_::<PgLedger>();
    let mut checks: Vec<(&str, Check<'_>)> = Vec::new();

    checks.push((
        "dynamic insert_form",
        check(async {
            let (label, key) = ("pg-ins-form".to_string(), "pg-ins-form-KEY-PLAINTEXT");
            as_admin(
                DynQuerySet::for_meta(&meta)
                    .insert_form(&form(&[("label", label.as_str()), ("api_key", key)]), &[]),
            )
            .await
            .map_err(|e| e.to_string())?;
            let id: i64 =
                sqlx::query_scalar("SELECT id FROM audit_paths_pg_ledger WHERE label = $1")
                    .bind(&label)
                    .fetch_one(&pool)
                    .await
                    .map_err(|e| format!("the inserted row is missing: {e}"))?;
            expect_one_row(
                &pool,
                "dynamic insert_form",
                id,
                "create",
                Some("api_key"),
                &[key],
            )
            .await
        }),
    ));

    checks.push((
        "dynamic delete_in_tx",
        check(async {
            let id = seed(&pool, "pg-del-tx", "pg-del-tx-KEY-PLAINTEXT").await;
            as_admin(umbral::db::transaction::<_, _, DynError>(move |tx| {
                Box::pin(async move {
                    let m = ModelMeta::for_::<PgLedger>();
                    DynQuerySet::for_meta(&m)
                        .filter_pk_eq(&json!(id))
                        .delete_in_tx(tx)
                        .await
                })
            }))
            .await
            .map_err(|e| e.to_string())?;
            expect_one_row(&pool, "dynamic delete_in_tx", id, "delete", None, &[]).await
        }),
    ));

    checks.push((
        "dynamic update_server_column (admin password change)",
        check(async {
            let (old, new) = ("pg-srv-OLD-PLAINTEXT", "pg-srv-NEW-PLAINTEXT");
            let id = seed(&pool, "pg-upd-srv", old).await;
            as_admin(
                DynQuerySet::for_meta(&meta)
                    .filter_pk_eq(&json!(id))
                    .update_server_column("api_key", new),
            )
            .await
            .map_err(|e| e.to_string())?;
            expect_one_row(
                &pool,
                "dynamic update_server_column",
                id,
                "update",
                Some("api_key"),
                &[old, new],
            )
            .await
        }),
    ));

    checks.push((
        "a rolled-back transaction leaves no audit row",
        check(async {
            let (old, new) = ("pg-rb-OLD-PLAINTEXT", "pg-rb-NEW-PLAINTEXT");
            let id = seed(&pool, "pg-rollback", old).await;
            let body = serde_json::Map::from_iter([("api_key".to_string(), json!(new))]);
            let result = as_admin(umbral::db::transaction::<_, (), WriteError>(move |tx| {
                Box::pin(async move {
                    let m = ModelMeta::for_::<PgLedger>();
                    DynQuerySet::for_meta(&m)
                        .filter_pk_eq(&json!(id))
                        .update_json_in_tx(&body, tx)
                        .await?;
                    Err(WriteError::Sqlx(sqlx::Error::Protocol(
                        "force a rollback".into(),
                    )))
                })
            }))
            .await;
            if result.is_ok() {
                return Err("the forced rollback did not roll back".into());
            }
            let rows = audit_rows(&pool, id).await?;
            if !rows.is_empty() {
                return Err(format!("a rolled-back write left audit rows: {rows:?}"));
            }
            let key: String =
                sqlx::query_scalar("SELECT api_key FROM audit_paths_pg_ledger WHERE id = $1")
                    .bind(id)
                    .fetch_one(&pool)
                    .await
                    .map_err(|e| e.to_string())?;
            if key != old {
                return Err(format!("the business write was not rolled back: {key:?}"));
            }
            Ok(())
        }),
    ));

    let mut failures = Vec::new();
    for (name, check) in checks {
        if let Err(why) = check.await {
            failures.push(format!("  - {name}: {why}"));
        }
    }
    assert!(
        failures.is_empty(),
        "audit rows that are wrong on Postgres:\n{}",
        failures.join("\n")
    );
}
