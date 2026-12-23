//! Model-level audit trail — `#[umbral(audited)]` (gaps3 #54).
//!
//! Every write to an audited model records a row in `umbral_audit`: **who**
//! changed **which row**, **when**, and **which fields changed, from what to
//! what**.
//!
//! # Not to be confused with `AdminAuditLog`
//!
//! `umbral-admin` has an `AdminAuditLog` that looks like this and is not. That
//! one is Django's `LogEntry`: it records only writes made *through the admin
//! UI*, stores a free-text summary rather than a field-level diff, and produces
//! **no row at all** for a write from REST, a background task, or
//! `Model::objects().save()`. This module is the real thing — it hooks the ORM,
//! so every write path is covered no matter who initiated it.
//!
//! # Why it hooks the write paths and not the signals
//!
//! The obvious implementation is a signal subscriber. It does not work. The
//! typed path's `post_save` carries the full serialized row, but the **dynamic**
//! path's carries only `{ids, created}` — no row data — and admin and REST run
//! entirely on `DynQuerySet`. An audit trail built on signals would hold rich
//! history for code-driven writes and PK-only stubs for the writes humans
//! actually make. A log that *looks* complete and isn't is worse than no log,
//! because it is the one you would testify from.
//!
//! # The cost, paid only by audited models
//!
//! An UPDATE or DELETE records what the row looked like *before*, and the ORM
//! keeps no pre-image. So an audited update/delete reads the affected rows first
//! — one extra SELECT. Models without `#[umbral(audited)]` pay nothing.

use std::future::Future;
use std::sync::{Mutex, OnceLock};

use serde_json::{Map, Value, json};

use crate::migrate::{Column, ModelMeta};
use crate::orm::SqlType;

/// The table every audit row lands in.
pub const AUDIT_TABLE: &str = "umbral_audit";

/// What happened to the row.
pub const CREATE: &str = "create";
pub const UPDATE: &str = "update";
pub const DELETE: &str = "delete";

tokio::task_local! {
    static AUDIT_SCOPE: String;
    static AUDIT_SOURCE: String;
}

static AUDIT_SCOPE_SESSION_VAR: OnceLock<Mutex<Option<String>>> = OnceLock::new();

fn scope_var_slot() -> &'static Mutex<Option<String>> {
    AUDIT_SCOPE_SESSION_VAR.get_or_init(|| Mutex::new(None))
}

/// Configure a Postgres/request session-variable name (set via
/// `RouteContext::with_session_var(name, value)`) to populate
/// `umbral_audit.scope` automatically when neither `#[umbral(audited(scope = "..."))]`
/// nor [`with_audit_scope`] overrides it (gaps8 #18).
pub fn set_audit_scope_session_var(var_name: Option<impl Into<String>>) {
    let mut slot = scope_var_slot().lock().unwrap_or_else(|e| e.into_inner());
    *slot = var_name.map(Into::into);
}

/// Current configured session-variable name for `umbral_audit.scope`.
pub fn audit_scope_session_var() -> Option<String> {
    scope_var_slot()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
}

/// Run `fut` with an explicit tenant/scope identifier recorded into
/// `umbral_audit.scope` for every audited write inside `fut` (gaps8 #18).
pub async fn with_audit_scope<F: Future>(scope: impl Into<String>, fut: F) -> F::Output {
    AUDIT_SCOPE.scope(scope.into(), fut).await
}

/// Current explicit audit scope from [`with_audit_scope`], if set.
pub fn current_audit_scope() -> Option<String> {
    AUDIT_SCOPE.try_with(Clone::clone).ok()
}

/// Run `fut` with an explicit change-origin tag (e.g. `"web"`, `"api"`,
/// `"job"`, `"cli"`, `"bot"`) recorded into `umbral_audit.source` (gaps8 #20).
pub async fn with_audit_source<F: Future>(source: impl Into<String>, fut: F) -> F::Output {
    AUDIT_SOURCE.scope(source.into(), fut).await
}

/// Current audit source tag from [`with_audit_source`], if set.
pub fn current_audit_source() -> Option<String> {
    AUDIT_SOURCE.try_with(Clone::clone).ok()
}

/// The audit table's schema, as a `ModelMeta`.
///
/// Hand-built rather than `#[derive(Model)]` because the derive emits `::umbral::`
/// paths, which don't resolve inside `umbral-core` (the same reason
/// `orm/post.rs` hand-writes its impl). A `ModelMeta` is all that's needed: the
/// migration engine creates the table from it, and `DynQuerySet::for_meta` writes
/// rows through it. No typed model required.
///
/// `row_pk` and `actor` are TEXT on purpose. The audited model may be keyed by
/// i64, String or Uuid, and the user model independently so — the audit table
/// must not care about either.
pub fn audit_meta() -> ModelMeta {
    let col = |name: &str, ty: SqlType, nullable: bool| Column {
        name: name.to_string(),
        ty,
        nullable,
        ..Column::default()
    };
    ModelMeta {
        view: None,
        materialized: false,
        name: "UmbralAudit".to_string(),
        table: AUDIT_TABLE.to_string(),
        fields: vec![
            Column {
                name: "id".to_string(),
                ty: SqlType::BigInt,
                primary_key: true,
                ..Column::default()
            },
            col("table_name", SqlType::Text, false),
            col("row_pk", SqlType::Text, false),
            col("action", SqlType::Text, false),
            // NULL for a background job, the CLI, a migration, an anonymous
            // request. We record "nobody was authenticated", never a guess.
            col("actor", SqlType::Text, true),
            // gaps8 #18: optional tenant/organisation scope so multi-tenant
            // apps can filter and RLS-protect `umbral_audit` directly in SQL.
            col("scope", SqlType::Text, true),
            // gaps8 #20: optional origin tag ("web", "api", "job", "cli", ...).
            col("source", SqlType::Text, true),
            col("at", SqlType::Timestamptz, false),
            // JSON: {"field": {"from": <old>, "to": <new>}, ...}
            col("changes", SqlType::Text, false),
        ],
        // gaps8 #17 / C2 + #18: index history-of-record lookups
        // `(table_name, row_pk)`, time-range queries on `at`, and multi-tenant
        // queries on `scope` so audit reads don't full-scan.
        indexes: vec![
            vec!["table_name".to_string(), "row_pk".to_string()],
            vec!["at".to_string()],
            vec!["scope".to_string()],
        ],
        ordering: vec![("id".to_string(), true)],
        // gaps8 #31: the audit trail holds field-level before/after values of
        // every audited model, so it must never be on a generic data API's
        // default surface. An operator who wants it served says so with
        // `RestPlugin::expose(["umbral_audit"])` (and a permission class).
        internal: true,
        ..ModelMeta::default()
    }
}

/// The fields that actually changed, respecting per-field privacy policies
/// (`#[umbral(audit = "skip" | "redact")]`, gaps8 #19):
/// - normal fields: `{"from": <old>, "to": <new>}`
/// - `"redact"` fields: `"changed"` (records the mutation without values)
/// - `"skip"` fields: omitted completely
fn diff(
    meta: &ModelMeta,
    before: Option<&Map<String, Value>>,
    after: Option<&Map<String, Value>>,
) -> Value {
    let is_skip = |k: &str| meta.audit_skip_fields.iter().any(|f| f == k);
    // gaps8 #31: a column that is secret everywhere else must not be copied into
    // the audit trail either. `#[umbral(secret)]`, a `Masked<T>` (secret by
    // construction) and the hard-denied `password_hash` name are recorded as
    // `"changed"` with no old or new value, exactly like an explicit
    // `audit = "redact"`. Requiring the second annotation next to `secret` is how
    // the first one ends up leaking: nobody remembers to write both.
    let is_redact = |k: &str| {
        meta.audit_redact_fields.iter().any(|f| f == k)
            || meta
                .fields
                .iter()
                .any(|c| c.name == k && crate::orm::secrets::is_secret_column(c))
    };
    let mut out = Map::new();
    match (before, after) {
        (None, Some(a)) => {
            for (k, v) in a {
                if is_skip(k) {
                    continue;
                }
                if is_redact(k) {
                    if !v.is_null() {
                        out.insert(k.clone(), json!("changed"));
                    }
                } else {
                    out.insert(k.clone(), json!({ "from": Value::Null, "to": v }));
                }
            }
        }
        (Some(b), None) => {
            for (k, v) in b {
                if is_skip(k) {
                    continue;
                }
                if is_redact(k) {
                    if !v.is_null() {
                        out.insert(k.clone(), json!("changed"));
                    }
                } else {
                    out.insert(k.clone(), json!({ "from": v, "to": Value::Null }));
                }
            }
        }
        (Some(b), Some(a)) => {
            for (k, new) in a {
                if is_skip(k) {
                    continue;
                }
                let old = b.get(k).unwrap_or(&Value::Null);
                if old != new {
                    if is_redact(k) {
                        out.insert(k.clone(), json!("changed"));
                    } else {
                        out.insert(k.clone(), json!({ "from": old, "to": new }));
                    }
                }
            }
        }
        (None, None) => {}
    }
    Value::Object(out)
}

fn value_to_scope_string(v: &Value) -> Option<String> {
    match v {
        Value::Null => None,
        Value::String(s) if !s.is_empty() => Some(s.clone()),
        Value::String(_) => None,
        other => Some(other.to_string()),
    }
}

/// Resolve the `umbral_audit.scope` value for one audited write (gaps8 #18):
/// 1. `#[umbral(audited(scope = "<col>"))]` value from the row (`after`, else `before`),
/// 2. explicit `with_audit_scope(...)` task-local,
/// 3. configured session variable (`set_audit_scope_session_var`) from `RouteContext`,
/// 4. ambient `RouteContext::tenant()`.
fn resolve_scope(
    meta: &ModelMeta,
    before: Option<&Map<String, Value>>,
    after: Option<&Map<String, Value>>,
) -> Option<String> {
    if let Some(col) = meta.audit_scope_field.as_deref() {
        let from_row = after
            .and_then(|m| m.get(col))
            .and_then(value_to_scope_string)
            .or_else(|| {
                before
                    .and_then(|m| m.get(col))
                    .and_then(value_to_scope_string)
            });
        if from_row.is_some() {
            return from_row;
        }
    }
    if let Some(explicit) = current_audit_scope() {
        return Some(explicit);
    }
    let ctx = crate::db::route_context::current();
    if let Some(var_name) = audit_scope_session_var()
        && let Some((_, val)) = ctx
            .session_vars()
            .iter()
            .rev()
            .find(|(k, _)| k == &var_name)
        && !val.is_empty()
    {
        return Some(val.clone());
    }
    ctx.tenant().map(|t| t.as_str().to_string())
}

/// Record one write against one row. A no-op unless the model is `audited`.
///
/// `before` / `after` are the row's full column maps; the entry stores only the
/// difference. The actor comes from the ambient request context — `None` when
/// nobody is authenticated, which is the honest answer for a job or the CLI.
///
/// Deliberately best-effort: an audit failure logs loudly but does not fail the
/// user's write. Losing the log entry is bad; rolling back a legitimate business
/// write because the log table was full is worse, and this is not a
/// compliance-grade WORM store.
pub async fn record(
    meta: &ModelMeta,
    row_pk: &str,
    action: &str,
    before: Option<&Map<String, Value>>,
    after: Option<&Map<String, Value>>,
) {
    record_marked(meta, row_pk, action, before, after, &[]).await;
}

/// [`record`] for a write whose before/after images cannot carry the secret
/// columns it touched (the dynamic and bulk paths read their images through the
/// client-facing field policy, which strips them). `marked` names the secret
/// columns the write SET; each is recorded as `"changed"` with no value, the same
/// shape the typed single-row path produces. See [`secret_columns_written`].
pub(crate) async fn record_marked(
    meta: &ModelMeta,
    row_pk: &str,
    action: &str,
    before: Option<&Map<String, Value>>,
    after: Option<&Map<String, Value>>,
    marked: &[String],
) {
    let Some(body) = audit_body(meta, row_pk, action, before, after, marked) else {
        return;
    };
    let audit = audit_meta();
    if let Err(e) = crate::orm::dynamic::DynQuerySet::for_meta(&audit)
        .insert_json(&body)
        .await
    {
        tracing::error!(
            table = %meta.table,
            row_pk = %row_pk,
            action = %action,
            "umbral: failed to write audit row: {e:?}",
        );
    }
}

/// Transaction-bound sibling of [`record`], for a write made inside `on_tx()`
/// (gaps6 #16). The audit row is inserted through the SAME open transaction —
/// so it commits or rolls back atomically with the business write, and (on
/// SQLite, where only one writer holds the database) it doesn't deadlock
/// against the still-open write tx that an ambient-pool insert would.
pub async fn record_in_tx(
    meta: &ModelMeta,
    row_pk: &str,
    action: &str,
    before: Option<&Map<String, Value>>,
    after: Option<&Map<String, Value>>,
    tx: &mut crate::db::Transaction,
) {
    record_in_tx_marked(meta, row_pk, action, before, after, &[], tx).await;
}

/// Transaction-bound sibling of [`record_marked`].
pub(crate) async fn record_in_tx_marked(
    meta: &ModelMeta,
    row_pk: &str,
    action: &str,
    before: Option<&Map<String, Value>>,
    after: Option<&Map<String, Value>>,
    marked: &[String],
    tx: &mut crate::db::Transaction,
) {
    let Some(body) = audit_body(meta, row_pk, action, before, after, marked) else {
        return;
    };
    let audit = audit_meta();

    // gaps6 #18: isolate the audit insert in a savepoint. On Postgres a failed
    // statement aborts the whole transaction (25P02), so an audit insert that
    // errored would take the caller's business write down with it — the exact
    // opposite of the "don't fail the business write for a lost audit row"
    // posture. The savepoint scopes the failure to the audit statement so the
    // business write survives. (SQLite tolerates a failed statement mid-tx, so
    // the savepoint is a no-op safety belt there; the fix is for Postgres.) The
    // savepoint name is a trusted literal, never caller data.
    const SP: &str = "SAVEPOINT umbral_audit_sp";
    const RELEASE: &str = "RELEASE SAVEPOINT umbral_audit_sp";
    const ROLLBACK: &str = "ROLLBACK TO SAVEPOINT umbral_audit_sp";

    if tx.exec_control(SP).await.is_err() {
        // Couldn't even open the savepoint — skip auditing rather than risk
        // leaving the caller's transaction in an unknown state.
        return;
    }
    match crate::orm::dynamic::DynQuerySet::for_meta(&audit)
        .insert_json_in_tx(&body, tx)
        .await
    {
        Ok(_) => {
            let _ = tx.exec_control(RELEASE).await;
        }
        Err(e) => {
            // Undo only the failed audit statement; the business write in the
            // same transaction stays intact and committable.
            let _ = tx.exec_control(ROLLBACK).await;
            let _ = tx.exec_control(RELEASE).await;
            tracing::error!(
                table = %meta.table,
                row_pk = %row_pk,
                action = %action,
                "umbral: failed to write audit row (in tx); rolled back to savepoint: {e:?}",
            );
        }
    }
}

/// Build the `umbral_audit` row body for one write, or `None` when nothing
/// should be recorded (the model is not audited, or an UPDATE changed no
/// column). Shared by [`record`] and [`record_in_tx`] so the ambient and
/// transactional paths can't drift on what an audit row looks like.
fn audit_body(
    meta: &ModelMeta,
    row_pk: &str,
    action: &str,
    before: Option<&Map<String, Value>>,
    after: Option<&Map<String, Value>>,
    marked: &[String],
) -> Option<Map<String, Value>> {
    if !meta.audited {
        return None;
    }
    let mut changes = diff(meta, before, after);
    // gaps8 #31: a write path that reads its images through the client-facing
    // field policy never sees the secret columns it wrote, so `diff` cannot
    // detect them. It passes the secret columns the write SET instead, and each
    // is recorded as `"changed"` with no value, the shape `diff` produces for a
    // secret column on the typed single-row path. An entry `diff` already made is
    // left alone.
    if let Some(obj) = changes.as_object_mut() {
        for name in marked {
            obj.entry(name.clone()).or_insert_with(|| json!("changed"));
        }
    }
    // An update that changed nothing (or only touched `audit = "skip"` fields)
    // is not an event worth a row.
    if action == UPDATE && changes.as_object().is_some_and(Map::is_empty) {
        return None;
    }

    let mut body = Map::new();
    body.insert("table_name".into(), json!(meta.table));
    body.insert("row_pk".into(), json!(row_pk));
    body.insert("action".into(), json!(action));
    body.insert(
        "actor".into(),
        match crate::db::route_context::current_user_id() {
            Some(u) => json!(u),
            None => Value::Null,
        },
    );
    body.insert(
        "scope".into(),
        match resolve_scope(meta, before, after) {
            Some(s) => json!(s),
            None => Value::Null,
        },
    );
    body.insert(
        "source".into(),
        match current_audit_source() {
            Some(s) => json!(s),
            None => Value::Null,
        },
    );
    body.insert("at".into(), json!(chrono::Utc::now()));
    body.insert("changes".into(), json!(changes.to_string()));
    Some(body)
}

/// Record one entry per affected row, for a write that matched several.
#[allow(clippy::type_complexity)]
pub async fn record_many(
    meta: &ModelMeta,
    action: &str,
    rows: Vec<(
        String,
        Option<Map<String, Value>>,
        Option<Map<String, Value>>,
    )>,
) {
    record_many_marked(meta, action, rows, &[]).await;
}

/// [`record_many`] where every matched row also gets the `marked` secret-column
/// entries (see [`record_marked`]). A bulk write sets the same columns on every
/// row it matches, so one list serves them all.
#[allow(clippy::type_complexity)]
pub(crate) async fn record_many_marked(
    meta: &ModelMeta,
    action: &str,
    rows: Vec<(
        String,
        Option<Map<String, Value>>,
        Option<Map<String, Value>>,
    )>,
    marked: &[String],
) {
    if !meta.audited {
        return;
    }
    for (pk, before, after) in rows {
        record_marked(meta, &pk, action, before.as_ref(), after.as_ref(), marked).await;
    }
}

/// Transaction-bound sibling of [`record_many`] (gaps6 #16): one audit row per
/// affected row, all inserted through the caller's open transaction so they
/// commit or roll back with the write they describe.
#[allow(clippy::type_complexity)]
pub async fn record_many_in_tx(
    meta: &ModelMeta,
    action: &str,
    rows: Vec<(
        String,
        Option<Map<String, Value>>,
        Option<Map<String, Value>>,
    )>,
    tx: &mut crate::db::Transaction,
) {
    record_many_in_tx_marked(meta, action, rows, &[], tx).await;
}

/// Transaction-bound sibling of [`record_many_marked`].
#[allow(clippy::type_complexity)]
pub(crate) async fn record_many_in_tx_marked(
    meta: &ModelMeta,
    action: &str,
    rows: Vec<(
        String,
        Option<Map<String, Value>>,
        Option<Map<String, Value>>,
    )>,
    marked: &[String],
    tx: &mut crate::db::Transaction,
) {
    if !meta.audited {
        return;
    }
    for (pk, before, after) in rows {
        record_in_tx_marked(
            meta,
            &pk,
            action,
            before.as_ref(),
            after.as_ref(),
            marked,
            tx,
        )
        .await;
    }
}

/// The secret columns a write SETS, for [`record_marked`] and friends.
///
/// `written` is the set of column names the write targets: the body of a dynamic
/// create or update, or the map handed to a typed bulk `update_values`. A column
/// counts when [`is_secret_column`](crate::orm::secrets::is_secret_column) holds
/// for it (`#[umbral(secret)]`, any `Masked<T>`, or the hard-denied name), so the
/// audit trail learns THAT a secret was written without the write path ever reading
/// a secret value back through the client-facing field policy.
///
/// The marker means "this secret was written": writing the same value again still
/// records `"changed"`, which is the honest answer for an audit trail.
pub(crate) fn secret_columns_written<'a>(
    meta: &ModelMeta,
    written: impl IntoIterator<Item = &'a str>,
) -> Vec<String> {
    let written: Vec<&str> = written.into_iter().collect();
    meta.fields
        .iter()
        .filter(|c| crate::orm::secrets::is_secret_column(c))
        .filter(|c| written.contains(&c.name.as_str()))
        .map(|c| c.name.clone())
        .collect()
}

/// `pk IN (…)` for the rows an audited write touched.
///
/// The after-image is re-read **by primary key**, not by re-running the caller's
/// filter: an update that changes a column the filter matched on (`SET title='b'
/// WHERE title='a'`) would find nothing the second time, and the audit row would
/// claim the update deleted the data.
pub fn pk_in_condition(meta: &ModelMeta, pks: &[Value]) -> Option<sea_query::Condition> {
    use sea_query::{Alias, Expr};
    let pk = meta.pk_column()?;
    if pks.is_empty() {
        return None;
    }
    let vals: Vec<sea_query::Value> = pks
        .iter()
        .filter_map(|v| crate::orm::write::json_to_sea_value(pk.ty, v, false, &pk.name, None).ok())
        .collect();
    if vals.is_empty() {
        return None;
    }
    Some(sea_query::Condition::all().add(Expr::col(Alias::new(&pk.name)).is_in(vals)))
}

/// The value of `row`'s primary key, stringified — the audit table's `row_pk`.
pub fn pk_of(meta: &ModelMeta, row: &Map<String, Value>) -> String {
    meta.pk_column()
        .and_then(|pk| row.get(&pk.name))
        .map(|v| match v {
            Value::String(s) => s.clone(),
            other => other.to_string(),
        })
        .unwrap_or_default()
}

/// Sentinel stored in `umbral_audit.changes` after [`erase_record_values`]
/// wipes a record's historical field values for privacy / GDPR erasure
/// (gaps8 #19).
pub const ERASED_CHANGES_JSON: &str = "{\"_erased\":true}";

/// Erase all historical field values recorded in `umbral_audit` for one
/// `(table_name, row_pk)` record (gaps8 #19, privacy / GDPR right-to-erasure).
///
/// Replaces `changes` with [`ERASED_CHANGES_JSON`] while preserving the
/// structural audit timeline (`table_name`, `row_pk`, `action`, `actor`,
/// `scope`, `source`, `at`). Returns the number of audit rows scrubbed.
pub async fn erase_record_values(table_name: &str, row_pk: &str) -> Result<u64, sqlx::Error> {
    use sea_query::{Alias, Expr, PostgresQueryBuilder, Query, SqliteQueryBuilder};
    use sea_query_binder::SqlxBinder;

    let mut stmt = Query::update();
    stmt.table(crate::db::router::schema_qualified_table(AUDIT_TABLE))
        .value(Alias::new("changes"), ERASED_CHANGES_JSON)
        .and_where(Expr::col(Alias::new("table_name")).eq(table_name))
        .and_where(Expr::col(Alias::new("row_pk")).eq(row_pk));

    let res = match crate::db::pool_dispatched() {
        crate::db::DbPool::Sqlite(pool) => {
            let (sql, values) = stmt.build_sqlx(SqliteQueryBuilder);
            sqlx::query_with::<sqlx::Sqlite, _>(&sql, values)
                .execute(pool)
                .await?
                .rows_affected()
        }
        crate::db::DbPool::Postgres(pool) => {
            let (sql, values) = stmt.build_sqlx(PostgresQueryBuilder);
            sqlx::query_with::<sqlx::Postgres, _>(&sql, values)
                .execute(pool)
                .await?
                .rows_affected()
        }
    };
    Ok(res)
}

/// Transaction-bound sibling of [`erase_record_values`] so an app can erase a
/// person's audit values atomically alongside deleting their account row.
pub async fn erase_record_values_in_tx(
    table_name: &str,
    row_pk: &str,
    tx: &mut crate::db::Transaction,
) -> Result<u64, sqlx::Error> {
    use sea_query::{Alias, Expr, PostgresQueryBuilder, Query, SqliteQueryBuilder};
    use sea_query_binder::SqlxBinder;

    let mut stmt = Query::update();
    stmt.table(crate::db::router::schema_qualified_table(AUDIT_TABLE))
        .value(Alias::new("changes"), ERASED_CHANGES_JSON)
        .and_where(Expr::col(Alias::new("table_name")).eq(table_name))
        .and_where(Expr::col(Alias::new("row_pk")).eq(row_pk));

    if let Some(inner) = tx.as_sqlite_mut() {
        let (sql, values) = stmt.build_sqlx(SqliteQueryBuilder);
        Ok(sqlx::query_with::<sqlx::Sqlite, _>(&sql, values)
            .execute(&mut **inner)
            .await?
            .rows_affected())
    } else if let Some(inner) = tx.as_pg_mut() {
        let (sql, values) = stmt.build_sqlx(PostgresQueryBuilder);
        Ok(sqlx::query_with::<sqlx::Postgres, _>(&sql, values)
            .execute(&mut **inner)
            .await?
            .rows_affected())
    } else {
        Ok(0)
    }
}
