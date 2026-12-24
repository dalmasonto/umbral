//! gaps8 #73 / #80: EVERY write entry point of an `#[umbral(audited)]` model must leave an
//! `umbral_audit` row.
//!
//! The audit hook was wired path by path, and the paths drifted: the single-row dynamic
//! writes and the typed `QuerySet` recorded, while the dynamic form writes, the
//! transaction-bound dynamic writes (`*_in_tx`, which REST bulk writes and the admin run
//! on) and the single-cell edit recorded NOTHING, for every release since `audited`
//! shipped. This is the second path-by-path gap of its kind, so this file is the guard
//! against a third: it lists every typed and dynamic write entry point in one place and
//! runs each against ONE audited model. A write path added later without the hook fails
//! here, by name, instead of surfacing as an empty Audit log.
//!
//! For every path the assertion is the same, and read back from `umbral_audit` with raw
//! SQL (so it does not depend on any ORM read path):
//!
//! - exactly ONE audit row for the record the path wrote, with the right action;
//! - `actor` and `source` are the ones in scope when the write ran (the writes run inside
//!   `route_context_scope(user)` + `with_audit_source(..)`; core records whatever ambient
//!   context is set, it does not invent one);
//! - when the write set the secret column, `changes` holds the bare string `"changed"` for
//!   it and neither the old nor the new value appears anywhere in the row (gaps8 #31);
//! - a transaction that rolls back leaves no audit row (the audit write is part of it).
//!
//! The checks run in one test and are reported together, so a RED run names every path that
//! is missing the hook.

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicU32, Ordering};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use tokio::sync::OnceCell;
use umbral::db::{RouteContext, route_context_scope};
use umbral::migrate::ModelMeta;
use umbral::orm::audit::{AUDIT_TABLE, with_audit_source};
use umbral::orm::write::WriteError;
use umbral::orm::{DynError, DynQuerySet};
use umbral::prelude::*;

const ACTOR: &str = "42";
const SOURCE: &str = "admin";

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, Model)]
#[umbral(table = "audit_paths_ledger", audited)]
struct Ledger {
    pub id: i64,
    pub label: String,
    #[umbral(secret, max_length = 128)]
    pub api_key: String,
}

/// A soft-delete model: a delete is an UPDATE of `deleted_at`, and still a `delete` event.
#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, Model)]
#[umbral(table = "audit_paths_soft", audited, soft_delete)]
struct SoftLedger {
    pub id: i64,
    pub label: String,
    pub deleted_at: Option<chrono::DateTime<chrono::Utc>>,
}

static BOOT: OnceCell<()> = OnceCell::const_new();
static NEXT: AtomicU32 = AtomicU32::new(1);

async fn boot() {
    BOOT.get_or_init(|| async {
        let tmp = tempfile::tempdir().unwrap();
        let url = format!(
            "sqlite://{}?mode=rwc",
            tmp.path().join("audit_write_paths.sqlite").display()
        );
        std::mem::forget(tmp);
        let pool = umbral::db::connect(&url).await.unwrap();
        let mut settings = Settings::from_env().unwrap();
        settings.database_url = url.clone();
        let _app = App::builder()
            .settings(settings)
            .database("default", pool)
            .model::<Ledger>()
            .model::<SoftLedger>()
            .build()
            .unwrap();
        umbral::migrate::create_tables_for_tests().await.unwrap();
    })
    .await;
}

/// A tag unique to this call, so each path's plaintext secrets are distinguishable.
fn tag(what: &str) -> String {
    format!("{what}-{}-PLAINTEXT", NEXT.fetch_add(1, Ordering::SeqCst))
}

/// Run `fut` the way a signed-in admin's request runs it: the caller in the route context and
/// a change-origin tag, which core records but never invents.
async fn as_admin<F: Future>(fut: F) -> F::Output {
    route_context_scope(
        RouteContext::new().with_user(ACTOR),
        with_audit_source(SOURCE, fut),
    )
    .await
}

/// A ledger row inserted with RAW SQL, so it has no audit row of its own: whatever
/// `umbral_audit` holds for it afterwards was written by the path under test.
async fn seed(label: &str, key: &str) -> i64 {
    sqlx::query("INSERT INTO audit_paths_ledger (label, api_key) VALUES (?, ?)")
        .bind(label)
        .bind(key)
        .execute(&umbral::db::pool())
        .await
        .unwrap();
    id_of("audit_paths_ledger", label).await
}

async fn seed_soft(label: &str) -> i64 {
    sqlx::query("INSERT INTO audit_paths_soft (label) VALUES (?)")
        .bind(label)
        .execute(&umbral::db::pool())
        .await
        .unwrap();
    id_of("audit_paths_soft", label).await
}

async fn id_of(table: &str, label: &str) -> i64 {
    sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT id FROM {table} WHERE label = ?"
    )))
    .bind(label)
    .fetch_one(&umbral::db::pool())
    .await
    .unwrap_or_else(|e| panic!("no {table} row labelled {label:?}: {e}"))
}

type AuditRow = (String, Option<String>, Option<String>, String);

/// `(action, actor, source, changes)` of every audit row for this record, oldest first.
async fn audit_rows(table: &str, id: i64) -> Vec<AuditRow> {
    sqlx::query_as::<_, AuditRow>(sqlx::AssertSqlSafe(format!(
        "SELECT action, actor, source, changes FROM {AUDIT_TABLE} \
         WHERE table_name = ? AND row_pk = ? ORDER BY id"
    )))
    .bind(table)
    .bind(id.to_string())
    .fetch_all(&umbral::db::pool())
    .await
    .unwrap()
}

/// The one assertion every path shares. `secrets` are values that must not appear anywhere
/// in the stored `changes`; when `secret_col` is `Some`, that column must read `"changed"`.
async fn expect_one_row(
    path: &str,
    table: &str,
    id: i64,
    action: &str,
    secret_col: Option<&str>,
    secrets: &[&str],
) -> Result<(), String> {
    let rows = audit_rows(table, id).await;
    if rows.len() != 1 {
        return Err(format!(
            "{path}: expected exactly 1 audit row for {table}/{id}, found {} ({rows:?})",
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

type Check<'a> = Pin<Box<dyn Future<Output = Result<(), String>> + 'a>>;

fn check<'a>(f: impl Future<Output = Result<(), String>> + 'a) -> Check<'a> {
    Box::pin(f)
}

fn ledger_meta() -> ModelMeta {
    ModelMeta::for_::<Ledger>()
}

fn soft_meta() -> ModelMeta {
    ModelMeta::for_::<SoftLedger>()
}

fn form(pairs: &[(&str, &str)]) -> HashMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

fn map(pairs: &[(&str, Value)]) -> Map<String, Value> {
    pairs
        .iter()
        .map(|(k, v)| (k.to_string(), v.clone()))
        .collect()
}

const LEDGER: &str = "audit_paths_ledger";
const SOFT: &str = "audit_paths_soft";

#[tokio::test]
async fn every_write_entry_point_of_an_audited_model_records_an_audit_row() {
    boot().await;
    let meta = ledger_meta();
    let soft = soft_meta();
    let mut checks: Vec<(&str, Check<'_>)> = Vec::new();

    // ── typed QuerySet / Manager ────────────────────────────────────────────

    checks.push((
        "typed create",
        check(async {
            let (label, key) = (tag("t-create"), tag("key"));
            let row = as_admin(Ledger::objects().create(Ledger {
                id: 0,
                label,
                api_key: key.clone(),
            }))
            .await
            .map_err(|e| e.to_string())?;
            expect_one_row(
                "typed create",
                LEDGER,
                row.id,
                "create",
                Some("api_key"),
                &[&key],
            )
            .await
        }),
    ));

    checks.push((
        "typed save (insert)",
        check(async {
            let (label, key) = (tag("t-save-new"), tag("key"));
            let row = as_admin(Ledger::objects().save(Ledger {
                id: 0,
                label,
                api_key: key.clone(),
            }))
            .await
            .map_err(|e| e.to_string())?;
            expect_one_row(
                "typed save (insert)",
                LEDGER,
                row.id,
                "create",
                Some("api_key"),
                &[&key],
            )
            .await
        }),
    ));

    checks.push((
        "typed save (update)",
        check(async {
            let (old, new) = (tag("old-key"), tag("new-key"));
            let id = seed(&tag("t-save-up"), &old).await;
            let mut row = Ledger::objects()
                .filter(ledger::ID.eq(id))
                .first()
                .await
                .map_err(|e| e.to_string())?
                .ok_or("seeded row missing")?;
            row.api_key = new.clone();
            as_admin(Ledger::objects().save(row))
                .await
                .map_err(|e| e.to_string())?;
            expect_one_row(
                "typed save (update)",
                LEDGER,
                id,
                "update",
                Some("api_key"),
                &[&old, &new],
            )
            .await
        }),
    ));

    checks.push((
        "typed update_values",
        check(async {
            let (old, new) = (tag("old-key"), tag("new-key"));
            let id = seed(&tag("t-upd"), &old).await;
            as_admin(
                Ledger::objects()
                    .filter(ledger::ID.eq(id))
                    .update_values(map(&[("api_key", json!(new))])),
            )
            .await
            .map_err(|e| e.to_string())?;
            expect_one_row(
                "typed update_values",
                LEDGER,
                id,
                "update",
                Some("api_key"),
                &[&old, &new],
            )
            .await
        }),
    ));

    checks.push((
        "typed bulk_create",
        check(async {
            let (l1, l2) = (tag("t-bulk-a"), tag("t-bulk-b"));
            as_admin(Ledger::objects().bulk_create(vec![
                Ledger {
                    id: 0,
                    label: l1.clone(),
                    api_key: tag("key"),
                },
                Ledger {
                    id: 0,
                    label: l2.clone(),
                    api_key: tag("key"),
                },
            ]))
            .await
            .map_err(|e| e.to_string())?;
            // The secret marker for bulk_create is gaps8 #49 (known, separate): action,
            // actor and source are asserted here, the marker is not.
            for l in [&l1, &l2] {
                let id = id_of(LEDGER, l).await;
                expect_one_row("typed bulk_create", LEDGER, id, "create", None, &[]).await?;
            }
            Ok(())
        }),
    ));

    checks.push((
        "typed bulk_update",
        check(async {
            let (old, new) = (tag("old-key"), tag("new-key"));
            let id = seed(&tag("t-bulk-up"), &old).await;
            let mut row = Ledger::objects()
                .filter(ledger::ID.eq(id))
                .first()
                .await
                .map_err(|e| e.to_string())?
                .ok_or("seeded row missing")?;
            row.api_key = new.clone();
            as_admin(Ledger::objects().bulk_update(vec![row]))
                .await
                .map_err(|e| e.to_string())?;
            expect_one_row(
                "typed bulk_update",
                LEDGER,
                id,
                "update",
                Some("api_key"),
                &[&old, &new],
            )
            .await
        }),
    ));

    checks.push((
        "typed delete",
        check(async {
            let id = seed(&tag("t-del"), &tag("key")).await;
            as_admin(Ledger::objects().filter(ledger::ID.eq(id)).delete())
                .await
                .map_err(|e| e.to_string())?;
            expect_one_row("typed delete", LEDGER, id, "delete", None, &[]).await
        }),
    ));

    checks.push((
        "typed soft delete",
        check(async {
            let id = seed_soft(&tag("t-soft")).await;
            as_admin(
                SoftLedger::objects()
                    .filter(soft_ledger::ID.eq(id))
                    .delete(),
            )
            .await
            .map_err(|e| e.to_string())?;
            expect_one_row("typed soft delete", SOFT, id, "delete", None, &[]).await
        }),
    ));

    // ── typed, inside a transaction ─────────────────────────────────────────

    checks.push((
        "typed on_tx create",
        check(async {
            let (label, key) = (tag("t-tx-create"), tag("key"));
            let (label_in, key_in) = (label.clone(), key.clone());
            let row = as_admin(umbral::db::transaction::<_, _, WriteError>(move |tx| {
                Box::pin(async move {
                    Ledger::objects()
                        .on_tx(tx)
                        .create(Ledger {
                            id: 0,
                            label: label_in,
                            api_key: key_in,
                        })
                        .await
                })
            }))
            .await
            .map_err(|e| e.to_string())?;
            expect_one_row(
                "typed on_tx create",
                LEDGER,
                row.id,
                "create",
                Some("api_key"),
                &[&key],
            )
            .await
        }),
    ));

    checks.push((
        "typed on_tx update_values",
        check(async {
            let (old, new) = (tag("old-key"), tag("new-key"));
            let id = seed(&tag("t-tx-upd"), &old).await;
            let set = map(&[("api_key", json!(new))]);
            as_admin(umbral::db::transaction::<_, _, WriteError>(move |tx| {
                Box::pin(async move {
                    Ledger::objects()
                        .filter(ledger::ID.eq(id))
                        .on_tx(tx)
                        .update_values(set)
                        .await
                })
            }))
            .await
            .map_err(|e| e.to_string())?;
            expect_one_row(
                "typed on_tx update_values",
                LEDGER,
                id,
                "update",
                Some("api_key"),
                &[&old, &new],
            )
            .await
        }),
    ));

    checks.push((
        "typed on_tx delete",
        check(async {
            let id = seed(&tag("t-tx-del"), &tag("key")).await;
            as_admin(umbral::db::transaction::<_, _, WriteError>(move |tx| {
                Box::pin(async move {
                    Ledger::objects()
                        .filter(ledger::ID.eq(id))
                        .on_tx(tx)
                        .delete()
                        .await
                        .map_err(WriteError::from)
                })
            }))
            .await
            .map_err(|e| e.to_string())?;
            expect_one_row("typed on_tx delete", LEDGER, id, "delete", None, &[]).await
        }),
    ));

    // ── dynamic (DynQuerySet: what REST and the admin run on) ────────────────

    checks.push((
        "dynamic insert_json",
        check(async {
            let (label, key) = (tag("d-ins-json"), tag("key"));
            let out = as_admin(
                DynQuerySet::for_meta(&meta)
                    .insert_json(&map(&[("label", json!(label)), ("api_key", json!(key))])),
            )
            .await
            .map_err(|e| e.to_string())?;
            let id = out
                .get("id")
                .and_then(Value::as_i64)
                .ok_or("no id returned")?;
            expect_one_row(
                "dynamic insert_json",
                LEDGER,
                id,
                "create",
                Some("api_key"),
                &[&key],
            )
            .await
        }),
    ));

    checks.push((
        "dynamic update_json",
        check(async {
            let (old, new) = (tag("old-key"), tag("new-key"));
            let id = seed(&tag("d-upd-json"), &old).await;
            as_admin(
                DynQuerySet::for_meta(&meta)
                    .filter_pk_eq(&json!(id))
                    .update_json(&map(&[("api_key", json!(new))])),
            )
            .await
            .map_err(|e| e.to_string())?;
            expect_one_row(
                "dynamic update_json",
                LEDGER,
                id,
                "update",
                Some("api_key"),
                &[&old, &new],
            )
            .await
        }),
    ));

    checks.push((
        "dynamic delete",
        check(async {
            let id = seed(&tag("d-del"), &tag("key")).await;
            as_admin(
                DynQuerySet::for_meta(&meta)
                    .filter_pk_eq(&json!(id))
                    .delete(),
            )
            .await
            .map_err(|e| e.to_string())?;
            expect_one_row("dynamic delete", LEDGER, id, "delete", None, &[]).await
        }),
    ));

    checks.push((
        "dynamic soft delete",
        check(async {
            let id = seed_soft(&tag("d-soft")).await;
            as_admin(
                DynQuerySet::for_meta(&soft)
                    .filter_pk_eq(&json!(id))
                    .delete(),
            )
            .await
            .map_err(|e| e.to_string())?;
            expect_one_row("dynamic soft delete", SOFT, id, "delete", None, &[]).await
        }),
    ));

    // ── dynamic, the paths that were NOT audited ─────────────────────────────

    checks.push((
        "dynamic insert_form",
        check(async {
            let (label, key) = (tag("d-ins-form"), tag("key"));
            as_admin(DynQuerySet::for_meta(&meta).insert_form(
                &form(&[("label", label.as_str()), ("api_key", key.as_str())]),
                &[],
            ))
            .await
            .map_err(|e| e.to_string())?;
            let id = id_of(LEDGER, &label).await;
            expect_one_row(
                "dynamic insert_form",
                LEDGER,
                id,
                "create",
                Some("api_key"),
                &[&key],
            )
            .await
        }),
    ));

    checks.push((
        "dynamic update_form",
        check(async {
            let (old, new) = (tag("old-key"), tag("new-key"));
            let id = seed(&tag("d-upd-form"), &old).await;
            as_admin(
                DynQuerySet::for_meta(&meta)
                    .filter_pk_eq(&json!(id))
                    .update_form(&form(&[("api_key", new.as_str())]), &["label".to_string()]),
            )
            .await
            .map_err(|e| e.to_string())?;
            expect_one_row(
                "dynamic update_form",
                LEDGER,
                id,
                "update",
                Some("api_key"),
                &[&old, &new],
            )
            .await
        }),
    ));

    checks.push((
        "dynamic insert_form_in_tx",
        check(async {
            let (label, key) = (tag("d-ins-form-tx"), tag("key"));
            let f = form(&[("label", label.as_str()), ("api_key", key.as_str())]);
            as_admin(umbral::db::transaction::<_, _, DynError>(move |tx| {
                Box::pin(async move {
                    let m = ledger_meta();
                    DynQuerySet::for_meta(&m)
                        .insert_form_in_tx(tx, &f, &[])
                        .await
                })
            }))
            .await
            .map_err(|e| e.to_string())?;
            let id = id_of(LEDGER, &label).await;
            expect_one_row(
                "dynamic insert_form_in_tx",
                LEDGER,
                id,
                "create",
                Some("api_key"),
                &[&key],
            )
            .await
        }),
    ));

    checks.push((
        "dynamic update_form_in_tx",
        check(async {
            let (old, new) = (tag("old-key"), tag("new-key"));
            let id = seed(&tag("d-upd-form-tx"), &old).await;
            let f = form(&[("api_key", new.as_str())]);
            as_admin(umbral::db::transaction::<_, _, DynError>(move |tx| {
                Box::pin(async move {
                    let m = ledger_meta();
                    DynQuerySet::for_meta(&m)
                        .filter_pk_eq(&json!(id))
                        .update_form_in_tx(tx, &f, &["label".to_string()])
                        .await
                })
            }))
            .await
            .map_err(|e| e.to_string())?;
            expect_one_row(
                "dynamic update_form_in_tx",
                LEDGER,
                id,
                "update",
                Some("api_key"),
                &[&old, &new],
            )
            .await
        }),
    ));

    checks.push((
        "dynamic insert_json_in_tx (REST bulk create)",
        check(async {
            let (label, key) = (tag("d-ins-json-tx"), tag("key"));
            let body = map(&[("label", json!(label)), ("api_key", json!(key))]);
            let out = as_admin(umbral::db::transaction::<_, _, WriteError>(move |tx| {
                Box::pin(async move {
                    let m = ledger_meta();
                    DynQuerySet::for_meta(&m).insert_json_in_tx(&body, tx).await
                })
            }))
            .await
            .map_err(|e| e.to_string())?;
            let id = out
                .get("id")
                .and_then(Value::as_i64)
                .ok_or("no id returned")?;
            expect_one_row(
                "dynamic insert_json_in_tx",
                LEDGER,
                id,
                "create",
                Some("api_key"),
                &[&key],
            )
            .await
        }),
    ));

    checks.push((
        "dynamic update_json_in_tx (REST bulk update)",
        check(async {
            let (old, new) = (tag("old-key"), tag("new-key"));
            let id = seed(&tag("d-upd-json-tx"), &old).await;
            let body = map(&[("api_key", json!(new))]);
            as_admin(umbral::db::transaction::<_, _, WriteError>(move |tx| {
                Box::pin(async move {
                    let m = ledger_meta();
                    DynQuerySet::for_meta(&m)
                        .filter_pk_eq(&json!(id))
                        .update_json_in_tx(&body, tx)
                        .await
                })
            }))
            .await
            .map_err(|e| e.to_string())?;
            expect_one_row(
                "dynamic update_json_in_tx",
                LEDGER,
                id,
                "update",
                Some("api_key"),
                &[&old, &new],
            )
            .await
        }),
    ));

    checks.push((
        "dynamic delete_in_tx (REST bulk delete, admin inline delete)",
        check(async {
            let id = seed(&tag("d-del-tx"), &tag("key")).await;
            as_admin(umbral::db::transaction::<_, _, DynError>(move |tx| {
                Box::pin(async move {
                    let m = ledger_meta();
                    DynQuerySet::for_meta(&m)
                        .filter_pk_eq(&json!(id))
                        .delete_in_tx(tx)
                        .await
                })
            }))
            .await
            .map_err(|e| e.to_string())?;
            expect_one_row("dynamic delete_in_tx", LEDGER, id, "delete", None, &[]).await
        }),
    ));

    checks.push((
        "dynamic update_one (admin inline cell edit)",
        check(async {
            let (old, new) = (tag("old-key"), tag("new-key"));
            let id = seed(&tag("d-upd-one"), &old).await;
            as_admin(
                DynQuerySet::for_meta(&meta)
                    .filter_pk_eq(&json!(id))
                    .update_one("api_key", &new),
            )
            .await
            .map_err(|e| e.to_string())?;
            expect_one_row(
                "dynamic update_one",
                LEDGER,
                id,
                "update",
                Some("api_key"),
                &[&old, &new],
            )
            .await
        }),
    ));

    checks.push((
        "dynamic update_server_column (admin password change)",
        check(async {
            let (old, new) = (tag("old-key"), tag("new-key"));
            let id = seed(&tag("d-upd-srv"), &old).await;
            as_admin(
                DynQuerySet::for_meta(&meta)
                    .filter_pk_eq(&json!(id))
                    .update_server_column("api_key", &new),
            )
            .await
            .map_err(|e| e.to_string())?;
            expect_one_row(
                "dynamic update_server_column",
                LEDGER,
                id,
                "update",
                Some("api_key"),
                &[&old, &new],
            )
            .await
        }),
    ));

    // ── the audit write is part of the transaction ───────────────────────────

    checks.push((
        "a rolled-back transaction leaves no audit row",
        check(async {
            let (old, new) = (tag("old-key"), tag("new-key"));
            let id = seed(&tag("rollback"), &old).await;
            let body = map(&[("api_key", json!(new))]);
            let result = as_admin(umbral::db::transaction::<_, (), WriteError>(move |tx| {
                Box::pin(async move {
                    let m = ledger_meta();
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
            let rows = audit_rows(LEDGER, id).await;
            if !rows.is_empty() {
                return Err(format!("a rolled-back write left audit rows: {rows:?}"));
            }
            let key: String =
                sqlx::query_scalar("SELECT api_key FROM audit_paths_ledger WHERE id = ?")
                    .bind(id)
                    .fetch_one(&umbral::db::pool())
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
        "write entry points of an audited model that do not record a correct umbral_audit row:\n{}",
        failures.join("\n")
    );
}
