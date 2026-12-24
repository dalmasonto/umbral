//! gaps8 #74: `audited` is a guarantee, so an audited write that cannot be recorded is not made.
//!
//! Before the write runs, an audited model reads the rows it is about to change (the BEFORE
//! image). That read used to end in `.unwrap_or_default()`: when it failed (a dropped
//! connection, a statement timeout, a column the table no longer has) the write went ahead
//! with no audit row and nothing in the log. This file pins the opposite behaviour, on every
//! path that reads a before-image:
//!
//! - the write returns the underlying error, the row is unchanged, and `umbral_audit` has no
//!   row for it;
//! - inside a transaction the whole transaction rolls back (a row created earlier in the same
//!   transaction is gone too);
//! - a non-audited model with the same shape is not affected (it never reads a before-image);
//! - a failed AFTER image (the write happened, the row cannot be read back) is recorded as
//!   `"_after_unavailable": true` with the columns the write set, not as an empty after-image
//!   that reads as "this update wiped the row".
//!
//! Two failure injections, because no single one reaches every path:
//!
//! - **a column the table lacks** (`Ghost*`): the model declares `ghost`, the real table does
//!   not, so the audit SELECT fails while a write that names only `label` still succeeds;
//! - **a value of the wrong type** (`Typed`): `n` is an integer column holding the text
//!   `'junk'` (SQLite allows it), so every decode of that row fails, including the typed paths
//!   that decode the whole model.
//!
//! The after-image checks use a SQLite trigger that corrupts `n` right after the write, so the
//! before image reads fine and the after image does not.
//!
//! The checks run in one test and are reported together, so a RED run names every path that
//! still lets the write through.

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicU32, Ordering};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use tokio::sync::OnceCell;
use umbral::migrate::ModelMeta;
use umbral::orm::audit::AUDIT_TABLE;
use umbral::orm::write::WriteError;
use umbral::orm::{DynError, DynQuerySet, F};
use umbral::prelude::*;

/// Audited; the table lacks the `ghost` column (see `boot`).
#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, Model)]
#[umbral(table = "fc_ghost", audited)]
struct Ghost {
    pub id: i64,
    pub label: String,
    pub ghost: Option<String>,
}

/// Audited soft-delete; the table lacks `ghost`.
#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, Model)]
#[umbral(table = "fc_ghost_soft", audited, soft_delete)]
struct GhostSoft {
    pub id: i64,
    pub label: String,
    pub ghost: Option<String>,
    pub deleted_at: Option<chrono::DateTime<chrono::Utc>>,
}

/// The same shape as `Ghost`, NOT audited: it must never read a before-image.
#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, Model)]
#[umbral(table = "fc_plain_ghost")]
struct PlainGhost {
    pub id: i64,
    pub label: String,
    pub ghost: Option<String>,
}

/// Audited; its rows are seeded with the text `'junk'` in the integer column `n`.
#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, Model)]
#[umbral(table = "fc_typed", audited)]
struct Typed {
    pub id: i64,
    pub label: String,
    pub n: i64,
}

/// Audited; triggers corrupt `n` right after a write whose label starts `upd-new` / `ins-form`.
#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, Model)]
#[umbral(table = "fc_trig", audited)]
struct Trig {
    pub id: i64,
    pub label: String,
    pub n: i64,
}

/// A plain row written first inside a transaction, to prove the whole transaction rolled back.
#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, Model)]
#[umbral(table = "fc_breadcrumb")]
struct Breadcrumb {
    pub id: i64,
    pub tag: String,
}

const GHOST: &str = "fc_ghost";
const SOFT: &str = "fc_ghost_soft";
const PLAIN: &str = "fc_plain_ghost";
const TYPED: &str = "fc_typed";
const TRIG: &str = "fc_trig";

static BOOT: OnceCell<()> = OnceCell::const_new();
static NEXT: AtomicU32 = AtomicU32::new(1);

async fn boot() {
    BOOT.get_or_init(|| async {
        let tmp = tempfile::tempdir().unwrap();
        let url = format!(
            "sqlite://{}?mode=rwc",
            tmp.path().join("audit_fail_closed.sqlite").display()
        );
        std::mem::forget(tmp);
        let pool = umbral::db::connect(&url).await.unwrap();
        let mut settings = Settings::from_env().unwrap();
        settings.database_url = url.clone();
        let _app = App::builder()
            .settings(settings)
            .database("default", pool)
            .model::<Ghost>()
            .model::<GhostSoft>()
            .model::<PlainGhost>()
            .model::<Typed>()
            .model::<Trig>()
            .model::<Breadcrumb>()
            .build()
            .unwrap();
        umbral::migrate::create_tables_for_tests().await.unwrap();

        // The ghost tables are rebuilt WITHOUT the `ghost` column the models declare, so the
        // audit SELECT (which lists every model column) fails while a write that names only
        // `label` / `deleted_at` is valid SQL. The trigger tables get their triggers here too.
        let pool = umbral::db::pool();
        for sql in [
            "DROP TABLE fc_ghost",
            "CREATE TABLE fc_ghost (id INTEGER PRIMARY KEY AUTOINCREMENT, label TEXT NOT NULL)",
            "DROP TABLE fc_ghost_soft",
            "CREATE TABLE fc_ghost_soft (id INTEGER PRIMARY KEY AUTOINCREMENT, \
             label TEXT NOT NULL, deleted_at TEXT)",
            "DROP TABLE fc_plain_ghost",
            "CREATE TABLE fc_plain_ghost (id INTEGER PRIMARY KEY AUTOINCREMENT, \
             label TEXT NOT NULL)",
            "CREATE TRIGGER fc_trig_corrupt_after_update AFTER UPDATE OF label ON fc_trig \
             WHEN NEW.label LIKE 'upd-new%' \
             BEGIN UPDATE fc_trig SET n = 'junk' WHERE id = NEW.id; END",
            "CREATE TRIGGER fc_trig_corrupt_after_insert AFTER INSERT ON fc_trig \
             WHEN NEW.label LIKE 'ins-form%' \
             BEGIN UPDATE fc_trig SET n = 'junk' WHERE id = NEW.id; END",
        ] {
            sqlx::query(sql)
                .execute(&pool)
                .await
                .unwrap_or_else(|e| panic!("setup statement failed: {sql}: {e}"));
        }
    })
    .await;
}

/// A tag unique to this call, so rows and labels never collide between checks.
fn tag(what: &str) -> String {
    format!("{what}-{}-X", NEXT.fetch_add(1, Ordering::SeqCst))
}

/// A row inserted with RAW SQL (so it has no audit row of its own), by label.
async fn seed(table: &str, label: &str) -> i64 {
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "INSERT INTO {table} (label) VALUES (?)"
    )))
    .bind(label)
    .execute(&umbral::db::pool())
    .await
    .unwrap();
    id_of(table, label).await
}

/// A `fc_typed` row whose integer column `n` holds the text `'junk'`.
async fn seed_corrupt(label: &str) -> i64 {
    sqlx::query("INSERT INTO fc_typed (label, n) VALUES (?, 'junk')")
        .bind(label)
        .execute(&umbral::db::pool())
        .await
        .unwrap();
    id_of(TYPED, label).await
}

/// A healthy `fc_trig` row (`n` = 3); the trigger corrupts it only after a write.
async fn seed_trig(label: &str) -> i64 {
    sqlx::query("INSERT INTO fc_trig (label, n) VALUES (?, 3)")
        .bind(label)
        .execute(&umbral::db::pool())
        .await
        .unwrap();
    id_of(TRIG, label).await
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

/// The row's label, or `None` when the row is gone.
async fn label_of(table: &str, id: i64) -> Option<String> {
    sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT label FROM {table} WHERE id = ?"
    )))
    .bind(id)
    .fetch_optional(&umbral::db::pool())
    .await
    .unwrap()
}

async fn audit_count(table: &str, id: i64) -> i64 {
    sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT COUNT(*) FROM {AUDIT_TABLE} WHERE table_name = ? AND row_pk = ?"
    )))
    .bind(table)
    .bind(id.to_string())
    .fetch_one(&umbral::db::pool())
    .await
    .unwrap()
}

#[derive(Default)]
struct Opts<'a> {
    /// A substring the returned error must carry (the cause of the failed read).
    cause: Option<&'a str>,
    /// The row is soft-deleted by this write, so `deleted_at` must still be NULL.
    soft: bool,
    /// The `fc_typed` row's `n` must still be the text it was seeded with.
    junk_n: bool,
    /// A `fc_breadcrumb` row written first inside the same transaction: it must be gone.
    crumb: Option<&'a str>,
}

/// The one assertion every before-image path shares: the write ERRORED, and neither the row
/// nor `umbral_audit` changed (and, in a transaction, nothing written earlier in it survived).
async fn expect_refused<T, E: std::fmt::Display>(
    path: &str,
    res: Result<T, E>,
    table: &str,
    id: i64,
    label: &str,
    opts: Opts<'_>,
) -> Result<(), String> {
    let mut wrong: Vec<String> = Vec::new();
    match &res {
        Ok(_) => wrong.push(
            "the write SUCCEEDED although the before-image of the row could not be read".into(),
        ),
        Err(e) => {
            if let Some(cause) = opts.cause
                && !e.to_string().contains(cause)
            {
                wrong.push(format!("the error does not carry the cause {cause:?}: {e}"));
            }
        }
    }
    match label_of(table, id).await {
        Some(l) if l == label => {}
        other => wrong.push(format!(
            "the row changed: its label is {other:?}, expected {label:?}"
        )),
    }
    if opts.soft {
        let live: Option<bool> = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
            "SELECT deleted_at IS NULL FROM {table} WHERE id = ?"
        )))
        .bind(id)
        .fetch_optional(&umbral::db::pool())
        .await
        .unwrap();
        if live != Some(true) {
            wrong.push(format!("the row was soft-deleted anyway ({live:?})"));
        }
    }
    if opts.junk_n {
        let ty: Option<String> = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
            "SELECT typeof(n) FROM {table} WHERE id = ?"
        )))
        .bind(id)
        .fetch_optional(&umbral::db::pool())
        .await
        .unwrap();
        if ty.as_deref() != Some("text") {
            wrong.push(format!("column n was overwritten (typeof is {ty:?})"));
        }
    }
    let rows = audit_count(table, id).await;
    if rows != 0 {
        wrong.push(format!(
            "{rows} audit row(s) were written for the refused write"
        ));
    }
    if let Some(crumb) = opts.crumb {
        let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM fc_breadcrumb WHERE tag = ?")
            .bind(crumb)
            .fetch_one(&umbral::db::pool())
            .await
            .unwrap();
        if n != 0 {
            wrong.push("the transaction did not roll back: a row written first survived".into());
        }
    }
    if wrong.is_empty() {
        Ok(())
    } else {
        Err(format!("{path}: {}", wrong.join("; ")))
    }
}

/// The after-image checks: the write HAPPENED, and the audit row says so, with the columns the
/// write set and `"_after_unavailable": true`, instead of an after-image of nothing.
async fn expect_unavailable(
    path: &str,
    table: &str,
    id: i64,
    action: &str,
    col: &str,
    old: Option<&str>,
    new: &str,
) -> Result<(), String> {
    let mut wrong: Vec<String> = Vec::new();
    if label_of(table, id).await.as_deref() != Some(new) {
        wrong.push(format!(
            "the write itself did not happen (label is {:?}, expected {new:?})",
            label_of(table, id).await
        ));
    }
    let rows: Vec<(String, String)> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT action, changes FROM {AUDIT_TABLE} WHERE table_name = ? AND row_pk = ? ORDER BY id"
    )))
    .bind(table)
    .bind(id.to_string())
    .fetch_all(&umbral::db::pool())
    .await
    .unwrap();
    if rows.len() != 1 {
        return Err(format!(
            "{path}: expected exactly 1 audit row for {table}/{id}, found {} ({rows:?})",
            rows.len()
        ));
    }
    let (got_action, changes) = &rows[0];
    let parsed: Value = serde_json::from_str(changes).unwrap_or(Value::Null);
    if got_action != action {
        wrong.push(format!("action is {got_action:?}, expected {action:?}"));
    }
    if parsed["_after_unavailable"] != json!(true) {
        wrong.push(format!(
            "changes does not say the after-image was unavailable: {changes}"
        ));
    }
    if parsed[col]["to"] != json!("unavailable") {
        wrong.push(format!(
            "column `{col}` must read to = \"unavailable\", changes: {changes}"
        ));
    }
    let want_from = old.map_or(Value::Null, |o| json!(o));
    if parsed[col]["from"] != want_from {
        wrong.push(format!(
            "column `{col}` must keep its before value {want_from}, changes: {changes}"
        ));
    }
    if action == "update" && parsed.get("n").is_some() {
        wrong.push(format!(
            "an empty after-image was diffed against the before-image (column n is listed as \
             changed): {changes}"
        ));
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

/// `DynError` into the error type the transaction closures below return.
fn dyn_to_write(e: DynError) -> WriteError {
    match e {
        DynError::Write(w) => w,
        DynError::Sqlx(s) => WriteError::Sqlx(s),
    }
}

#[tokio::test]
async fn an_audited_write_whose_before_image_cannot_be_read_is_refused() {
    boot().await;
    let mut checks: Vec<(&str, Check<'_>)> = Vec::new();

    // ── typed, on the pool ───────────────────────────────────────────────────

    checks.push((
        "typed update_values",
        check(async {
            let label = tag("seed-t-upd");
            let id = seed(GHOST, &label).await;
            let res = Ghost::objects()
                .filter(ghost::ID.eq(id))
                .update_values(map(&[("label", json!(tag("new")))]))
                .await;
            expect_refused(
                "typed update_values",
                res,
                GHOST,
                id,
                &label,
                Opts {
                    cause: Some("ghost"),
                    ..Opts::default()
                },
            )
            .await
        }),
    ));

    checks.push((
        "typed update_expr",
        check(async {
            let label = tag("seed-t-expr");
            let id = seed_corrupt(&label).await;
            let res = Typed::objects()
                .filter(typed::ID.eq(id))
                .update_expr("n", F::col("n").add(1))
                .await;
            expect_refused(
                "typed update_expr",
                res,
                TYPED,
                id,
                &label,
                Opts {
                    junk_n: true,
                    ..Opts::default()
                },
            )
            .await
        }),
    ));

    checks.push((
        "typed delete",
        check(async {
            let label = tag("seed-t-del");
            let id = seed(GHOST, &label).await;
            let res = Ghost::objects().filter(ghost::ID.eq(id)).delete().await;
            expect_refused(
                "typed delete",
                res,
                GHOST,
                id,
                &label,
                Opts {
                    cause: Some("ghost"),
                    ..Opts::default()
                },
            )
            .await
        }),
    ));

    checks.push((
        "typed soft delete",
        check(async {
            let label = tag("seed-t-soft");
            let id = seed(SOFT, &label).await;
            let res = GhostSoft::objects()
                .filter(ghost_soft::ID.eq(id))
                .delete()
                .await;
            expect_refused(
                "typed soft delete",
                res,
                SOFT,
                id,
                &label,
                Opts {
                    cause: Some("ghost"),
                    soft: true,
                    ..Opts::default()
                },
            )
            .await
        }),
    ));

    checks.push((
        "typed bulk_update",
        check(async {
            let label = tag("seed-t-bulk");
            let id = seed_corrupt(&label).await;
            let res = Typed::objects()
                .bulk_update(vec![Typed {
                    id,
                    label: tag("new"),
                    n: 7,
                }])
                .await;
            expect_refused(
                "typed bulk_update",
                res,
                TYPED,
                id,
                &label,
                Opts {
                    junk_n: true,
                    ..Opts::default()
                },
            )
            .await
        }),
    ));

    // `save` already read its pre-image with `?`; kept here so it stays closed.
    checks.push((
        "typed save (update)",
        check(async {
            let label = tag("seed-t-save");
            let id = seed_corrupt(&label).await;
            let res = Typed::objects()
                .save(Typed {
                    id,
                    label: tag("new"),
                    n: 7,
                })
                .await;
            expect_refused(
                "typed save (update)",
                res,
                TYPED,
                id,
                &label,
                Opts {
                    junk_n: true,
                    ..Opts::default()
                },
            )
            .await
        }),
    ));

    checks.push((
        "typed upsert (existing row)",
        check(async {
            let label = tag("seed-t-ups");
            let id = seed_corrupt(&label).await;
            let res = Typed::objects()
                .upsert(Typed {
                    id,
                    label: tag("new"),
                    n: 7,
                })
                .await;
            expect_refused(
                "typed upsert (existing row)",
                res,
                TYPED,
                id,
                &label,
                Opts {
                    junk_n: true,
                    ..Opts::default()
                },
            )
            .await
        }),
    ));

    // ── typed, inside a transaction ──────────────────────────────────────────

    checks.push((
        "typed on_tx update_values",
        check(async {
            let label = tag("seed-t-tx-upd");
            let id = seed(GHOST, &label).await;
            let crumb = tag("crumb");
            let (c, new) = (crumb.clone(), tag("new"));
            let res = umbral::db::transaction::<_, (), WriteError>(move |tx| {
                Box::pin(async move {
                    Breadcrumb::objects()
                        .on_tx(tx)
                        .create(Breadcrumb { id: 0, tag: c })
                        .await?;
                    Ghost::objects()
                        .filter(ghost::ID.eq(id))
                        .on_tx(tx)
                        .update_values(map(&[("label", json!(new))]))
                        .await?;
                    Ok(())
                })
            })
            .await;
            expect_refused(
                "typed on_tx update_values",
                res,
                GHOST,
                id,
                &label,
                Opts {
                    cause: Some("ghost"),
                    crumb: Some(&crumb),
                    ..Opts::default()
                },
            )
            .await
        }),
    ));

    checks.push((
        "typed on_tx delete",
        check(async {
            let label = tag("seed-t-tx-del");
            let id = seed(GHOST, &label).await;
            let crumb = tag("crumb");
            let c = crumb.clone();
            let res = umbral::db::transaction::<_, (), WriteError>(move |tx| {
                Box::pin(async move {
                    Breadcrumb::objects()
                        .on_tx(tx)
                        .create(Breadcrumb { id: 0, tag: c })
                        .await?;
                    Ghost::objects()
                        .filter(ghost::ID.eq(id))
                        .on_tx(tx)
                        .delete()
                        .await?;
                    Ok(())
                })
            })
            .await;
            expect_refused(
                "typed on_tx delete",
                res,
                GHOST,
                id,
                &label,
                Opts {
                    cause: Some("ghost"),
                    crumb: Some(&crumb),
                    ..Opts::default()
                },
            )
            .await
        }),
    ));

    checks.push((
        "typed on_tx soft delete",
        check(async {
            let label = tag("seed-t-tx-soft");
            let id = seed(SOFT, &label).await;
            let crumb = tag("crumb");
            let c = crumb.clone();
            let res = umbral::db::transaction::<_, (), WriteError>(move |tx| {
                Box::pin(async move {
                    Breadcrumb::objects()
                        .on_tx(tx)
                        .create(Breadcrumb { id: 0, tag: c })
                        .await?;
                    GhostSoft::objects()
                        .filter(ghost_soft::ID.eq(id))
                        .on_tx(tx)
                        .delete()
                        .await?;
                    Ok(())
                })
            })
            .await;
            expect_refused(
                "typed on_tx soft delete",
                res,
                SOFT,
                id,
                &label,
                Opts {
                    cause: Some("ghost"),
                    soft: true,
                    crumb: Some(&crumb),
                    ..Opts::default()
                },
            )
            .await
        }),
    ));

    // ── dynamic, on the pool (what REST and the admin run on) ────────────────

    checks.push((
        "dynamic update_one (admin inline cell edit)",
        check(async {
            let label = tag("seed-d-one");
            let id = seed(GHOST, &label).await;
            let meta = ModelMeta::for_::<Ghost>();
            let res = DynQuerySet::for_meta(&meta)
                .filter_pk_eq(&json!(id))
                .update_one("label", &tag("new"))
                .await;
            expect_refused(
                "dynamic update_one",
                res,
                GHOST,
                id,
                &label,
                Opts {
                    cause: Some("ghost"),
                    ..Opts::default()
                },
            )
            .await
        }),
    ));

    checks.push((
        "dynamic update_server_column (admin password change)",
        check(async {
            let label = tag("seed-d-srv");
            let id = seed(GHOST, &label).await;
            let meta = ModelMeta::for_::<Ghost>();
            let res = DynQuerySet::for_meta(&meta)
                .filter_pk_eq(&json!(id))
                .update_server_column("label", &tag("new"))
                .await;
            expect_refused(
                "dynamic update_server_column",
                res,
                GHOST,
                id,
                &label,
                Opts {
                    cause: Some("ghost"),
                    ..Opts::default()
                },
            )
            .await
        }),
    ));

    checks.push((
        "dynamic update_form",
        check(async {
            let label = tag("seed-d-form");
            let id = seed(GHOST, &label).await;
            let meta = ModelMeta::for_::<Ghost>();
            let new = tag("new");
            let res = DynQuerySet::for_meta(&meta)
                .filter_pk_eq(&json!(id))
                .update_form(&form(&[("label", new.as_str())]), &[])
                .await;
            expect_refused(
                "dynamic update_form",
                res,
                GHOST,
                id,
                &label,
                Opts {
                    cause: Some("ghost"),
                    ..Opts::default()
                },
            )
            .await
        }),
    ));

    checks.push((
        "dynamic update_json",
        check(async {
            let label = tag("seed-d-json");
            let id = seed(GHOST, &label).await;
            let meta = ModelMeta::for_::<Ghost>();
            let res = DynQuerySet::for_meta(&meta)
                .filter_pk_eq(&json!(id))
                .update_json(&map(&[("label", json!(tag("new")))]))
                .await;
            expect_refused(
                "dynamic update_json",
                res,
                GHOST,
                id,
                &label,
                Opts {
                    cause: Some("ghost"),
                    ..Opts::default()
                },
            )
            .await
        }),
    ));

    checks.push((
        "dynamic delete",
        check(async {
            let label = tag("seed-d-del");
            let id = seed(GHOST, &label).await;
            let meta = ModelMeta::for_::<Ghost>();
            let res = DynQuerySet::for_meta(&meta)
                .filter_pk_eq(&json!(id))
                .delete()
                .await;
            expect_refused(
                "dynamic delete",
                res,
                GHOST,
                id,
                &label,
                Opts {
                    cause: Some("ghost"),
                    ..Opts::default()
                },
            )
            .await
        }),
    ));

    checks.push((
        "dynamic soft delete",
        check(async {
            let label = tag("seed-d-soft");
            let id = seed(SOFT, &label).await;
            let meta = ModelMeta::for_::<GhostSoft>();
            let res = DynQuerySet::for_meta(&meta)
                .filter_pk_eq(&json!(id))
                .delete()
                .await;
            expect_refused(
                "dynamic soft delete",
                res,
                SOFT,
                id,
                &label,
                Opts {
                    cause: Some("ghost"),
                    soft: true,
                    ..Opts::default()
                },
            )
            .await
        }),
    ));

    // ── dynamic, inside a transaction (REST bulk writes, admin forms) ────────

    checks.push((
        "dynamic update_form_in_tx",
        check(async {
            let label = tag("seed-d-form-tx");
            let id = seed(GHOST, &label).await;
            let crumb = tag("crumb");
            let (c, new) = (crumb.clone(), tag("new"));
            let res = umbral::db::transaction::<_, (), WriteError>(move |tx| {
                Box::pin(async move {
                    Breadcrumb::objects()
                        .on_tx(tx)
                        .create(Breadcrumb { id: 0, tag: c })
                        .await?;
                    let m = ModelMeta::for_::<Ghost>();
                    DynQuerySet::for_meta(&m)
                        .filter_pk_eq(&json!(id))
                        .update_form_in_tx(tx, &form(&[("label", new.as_str())]), &[])
                        .await
                        .map_err(dyn_to_write)?;
                    Ok(())
                })
            })
            .await;
            expect_refused(
                "dynamic update_form_in_tx",
                res,
                GHOST,
                id,
                &label,
                Opts {
                    cause: Some("ghost"),
                    crumb: Some(&crumb),
                    ..Opts::default()
                },
            )
            .await
        }),
    ));

    checks.push((
        "dynamic update_json_in_tx (REST bulk update)",
        check(async {
            let label = tag("seed-d-json-tx");
            let id = seed(GHOST, &label).await;
            let crumb = tag("crumb");
            let (c, new) = (crumb.clone(), tag("new"));
            let res = umbral::db::transaction::<_, (), WriteError>(move |tx| {
                Box::pin(async move {
                    Breadcrumb::objects()
                        .on_tx(tx)
                        .create(Breadcrumb { id: 0, tag: c })
                        .await?;
                    let m = ModelMeta::for_::<Ghost>();
                    DynQuerySet::for_meta(&m)
                        .filter_pk_eq(&json!(id))
                        .update_json_in_tx(&map(&[("label", json!(new))]), tx)
                        .await?;
                    Ok(())
                })
            })
            .await;
            expect_refused(
                "dynamic update_json_in_tx",
                res,
                GHOST,
                id,
                &label,
                Opts {
                    cause: Some("ghost"),
                    crumb: Some(&crumb),
                    ..Opts::default()
                },
            )
            .await
        }),
    ));

    checks.push((
        "dynamic delete_in_tx (REST bulk delete, admin inline delete)",
        check(async {
            let label = tag("seed-d-del-tx");
            let id = seed(GHOST, &label).await;
            let crumb = tag("crumb");
            let c = crumb.clone();
            let res = umbral::db::transaction::<_, (), WriteError>(move |tx| {
                Box::pin(async move {
                    Breadcrumb::objects()
                        .on_tx(tx)
                        .create(Breadcrumb { id: 0, tag: c })
                        .await?;
                    let m = ModelMeta::for_::<Ghost>();
                    DynQuerySet::for_meta(&m)
                        .filter_pk_eq(&json!(id))
                        .delete_in_tx(tx)
                        .await
                        .map_err(dyn_to_write)?;
                    Ok(())
                })
            })
            .await;
            expect_refused(
                "dynamic delete_in_tx",
                res,
                GHOST,
                id,
                &label,
                Opts {
                    cause: Some("ghost"),
                    crumb: Some(&crumb),
                    ..Opts::default()
                },
            )
            .await
        }),
    ));

    checks.push((
        "dynamic soft delete_in_tx",
        check(async {
            let label = tag("seed-d-soft-tx");
            let id = seed(SOFT, &label).await;
            let crumb = tag("crumb");
            let c = crumb.clone();
            let res = umbral::db::transaction::<_, (), WriteError>(move |tx| {
                Box::pin(async move {
                    Breadcrumb::objects()
                        .on_tx(tx)
                        .create(Breadcrumb { id: 0, tag: c })
                        .await?;
                    let m = ModelMeta::for_::<GhostSoft>();
                    DynQuerySet::for_meta(&m)
                        .filter_pk_eq(&json!(id))
                        .delete_in_tx(tx)
                        .await
                        .map_err(dyn_to_write)?;
                    Ok(())
                })
            })
            .await;
            expect_refused(
                "dynamic soft delete_in_tx",
                res,
                SOFT,
                id,
                &label,
                Opts {
                    cause: Some("ghost"),
                    soft: true,
                    crumb: Some(&crumb),
                    ..Opts::default()
                },
            )
            .await
        }),
    ));

    // ── controls: a model that is NOT audited never reads a before-image ──────

    checks.push((
        "control: a non-audited model still writes (typed update_values)",
        check(async {
            let label = tag("seed-c-typed");
            let id = seed(PLAIN, &label).await;
            let new = tag("new");
            PlainGhost::objects()
                .filter(plain_ghost::ID.eq(id))
                .update_values(map(&[("label", json!(new))]))
                .await
                .map_err(|e| e.to_string())?;
            match label_of(PLAIN, id).await {
                Some(l) if l == new => Ok(()),
                other => Err(format!("the non-audited write did not land: {other:?}")),
            }
        }),
    ));

    checks.push((
        "control: a non-audited model still writes (dynamic update_one)",
        check(async {
            let label = tag("seed-c-dyn");
            let id = seed(PLAIN, &label).await;
            let new = tag("new");
            let meta = ModelMeta::for_::<PlainGhost>();
            DynQuerySet::for_meta(&meta)
                .filter_pk_eq(&json!(id))
                .update_one("label", &new)
                .await
                .map_err(|e| e.to_string())?;
            match label_of(PLAIN, id).await {
                Some(l) if l == new => Ok(()),
                other => Err(format!("the non-audited write did not land: {other:?}")),
            }
        }),
    ));

    // ── the AFTER image cannot be read: record the write, say so ─────────────

    checks.push((
        "after-image unavailable: typed update_values",
        check(async {
            let label = tag("seed-a-typed");
            let id = seed_trig(&label).await;
            let new = tag("upd-new");
            Trig::objects()
                .filter(trig::ID.eq(id))
                .update_values(map(&[("label", json!(new))]))
                .await
                .map_err(|e| e.to_string())?;
            expect_unavailable(
                "typed update_values",
                TRIG,
                id,
                "update",
                "label",
                Some(&label),
                &new,
            )
            .await
        }),
    ));

    checks.push((
        "after-image unavailable: typed on_tx update_values",
        check(async {
            let label = tag("seed-a-typed-tx");
            let id = seed_trig(&label).await;
            let new = tag("upd-new");
            let n = new.clone();
            umbral::db::transaction::<_, (), WriteError>(move |tx| {
                Box::pin(async move {
                    Trig::objects()
                        .filter(trig::ID.eq(id))
                        .on_tx(tx)
                        .update_values(map(&[("label", json!(n))]))
                        .await?;
                    Ok(())
                })
            })
            .await
            .map_err(|e| e.to_string())?;
            expect_unavailable(
                "typed on_tx update_values",
                TRIG,
                id,
                "update",
                "label",
                Some(&label),
                &new,
            )
            .await
        }),
    ));

    checks.push((
        "after-image unavailable: dynamic update_one",
        check(async {
            let label = tag("seed-a-one");
            let id = seed_trig(&label).await;
            let new = tag("upd-new");
            let meta = ModelMeta::for_::<Trig>();
            DynQuerySet::for_meta(&meta)
                .filter_pk_eq(&json!(id))
                .update_one("label", &new)
                .await
                .map_err(|e| e.to_string())?;
            expect_unavailable(
                "dynamic update_one",
                TRIG,
                id,
                "update",
                "label",
                Some(&label),
                &new,
            )
            .await
        }),
    ));

    checks.push((
        "after-image unavailable: dynamic update_form",
        check(async {
            let label = tag("seed-a-form");
            let id = seed_trig(&label).await;
            let new = tag("upd-new");
            let meta = ModelMeta::for_::<Trig>();
            DynQuerySet::for_meta(&meta)
                .filter_pk_eq(&json!(id))
                .update_form(&form(&[("label", new.as_str())]), &[])
                .await
                .map_err(|e| e.to_string())?;
            expect_unavailable(
                "dynamic update_form",
                TRIG,
                id,
                "update",
                "label",
                Some(&label),
                &new,
            )
            .await
        }),
    ));

    checks.push((
        "after-image unavailable: dynamic update_json",
        check(async {
            let label = tag("seed-a-json");
            let id = seed_trig(&label).await;
            let new = tag("upd-new");
            let meta = ModelMeta::for_::<Trig>();
            DynQuerySet::for_meta(&meta)
                .filter_pk_eq(&json!(id))
                .update_json(&map(&[("label", json!(new))]))
                .await
                .map_err(|e| e.to_string())?;
            expect_unavailable(
                "dynamic update_json",
                TRIG,
                id,
                "update",
                "label",
                Some(&label),
                &new,
            )
            .await
        }),
    ));

    checks.push((
        "after-image unavailable: dynamic update_json_in_tx",
        check(async {
            let label = tag("seed-a-json-tx");
            let id = seed_trig(&label).await;
            let new = tag("upd-new");
            let n = new.clone();
            umbral::db::transaction::<_, (), WriteError>(move |tx| {
                Box::pin(async move {
                    let m = ModelMeta::for_::<Trig>();
                    DynQuerySet::for_meta(&m)
                        .filter_pk_eq(&json!(id))
                        .update_json_in_tx(&map(&[("label", json!(n))]), tx)
                        .await?;
                    Ok(())
                })
            })
            .await
            .map_err(|e| e.to_string())?;
            expect_unavailable(
                "dynamic update_json_in_tx",
                TRIG,
                id,
                "update",
                "label",
                Some(&label),
                &new,
            )
            .await
        }),
    ));

    checks.push((
        "after-image unavailable: dynamic insert_form",
        check(async {
            let label = tag("ins-form");
            let meta = ModelMeta::for_::<Trig>();
            DynQuerySet::for_meta(&meta)
                .insert_form(&form(&[("label", label.as_str()), ("n", "5")]), &[])
                .await
                .map_err(|e| e.to_string())?;
            let id = id_of(TRIG, &label).await;
            expect_unavailable(
                "dynamic insert_form",
                TRIG,
                id,
                "create",
                "label",
                None,
                &label,
            )
            .await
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
        "audited writes that were not refused, or not recorded, as gaps8 #74 requires:\n{}",
        failures.join("\n")
    );
}
