//! Data transfer engine: a resumable, PK-preserving, streaming row copy between
//! two umbral databases (env1 -> env2). See
//! `docs/decisions/2026-08-16-data-transfer-engine.md`.
//!
//! Both ends share the app's registered schema. Rows are copied verbatim —
//! primary keys and foreign keys preserved — so the object graph is identical
//! on the target. Tables are copied in FK-topological order (parents first),
//! each streamed in keyset-paginated batches. Every batch commits its inserts
//! AND its resume checkpoint in one target transaction, so an interrupted run
//! resumes exactly where it stopped with no duplicate rows.

use std::collections::{HashMap, HashSet};

use sea_query::{Alias, Expr, ExprTrait};
use sqlx::Row;

use crate::backup::quoted_ident;
use crate::db::DbPool;
use crate::migrate::ModelMeta;
use crate::orm::SqlType;
use crate::orm::dynamic::DynQuerySet;

/// Tooling-owned resume table on the target. Same pattern as the migrations
/// ledger: created via the schema-DDL exception, never modelled.
const STATE_TABLE: &str = "umbral_transfer_state";

/// How to translate a *foreign-shaped* source's column names to the umbral
/// target's. The source and target tables share a name (inspectdb targets the
/// same table); only FK / junction columns differ by the source framework's
/// naming convention.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum TransferMap {
    /// Source and target share the umbral schema — no translation (env1->env2).
    #[default]
    None,
    /// Django: FK column `<field>_id`, M2M junction columns `<model>_id`.
    /// Mirrors `inspectdb --framework django` in reverse.
    Django,
    /// Rails / ActiveRecord: FK column `<field>_id`, join-table columns
    /// `<model>_id` — the same snake-case `_id` convention as Django.
    Rails,
    /// Laravel / Eloquent: FK column `<field>_id`, pivot columns `<model>_id`
    /// — the same snake-case `_id` convention as Django.
    Laravel,
    /// Prisma / TypeORM (and camelCase JS ORMs generally): FK column
    /// `<field>Id` (e.g. `authorId`), junction columns `<model>Id`.
    Prisma,
    /// A user-supplied column-rename map loaded from a JSON file — for a source
    /// whose naming doesn't fit any single framework preset (e.g. a Prisma DB
    /// that `@map`'d most columns to snake_case but left a few camelCase).
    Custom(CustomMap),
}

/// A custom `--map` file: which SOURCE column each umbral field reads from.
///
/// Loaded from a JSON file passed as `--map <path.json>`. Every key is an umbral
/// **field** name and every value is the **source column** it reads from. A
/// per-table entry under `tables` wins over the same key in the global
/// `columns` map, so a mixed-case source (most tables `created_at`, a few
/// `createdAt`) is expressed exactly.
///
/// ```json
/// {
///   "columns": { "some_field": "someSourceColumn" },
///   "tables": {
///     "verification_attempt": { "created_at": "createdAt" },
///     "witness":              { "witness_merkle_root": "Witness_merkle_root" }
///   }
/// }
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CustomMap {
    /// Global umbral-field -> source-column renames, applied to every table.
    #[serde(default)]
    pub columns: std::collections::BTreeMap<String, String>,
    /// Per-table umbral-field -> source-column renames. Keyed by SQL table name;
    /// an entry here wins over the same field in `columns`.
    #[serde(default)]
    pub tables: std::collections::BTreeMap<String, std::collections::BTreeMap<String, String>>,
}

impl TransferMap {
    /// Parse a built-in framework preset name. `None` for anything else (a
    /// custom-map file path is resolved by [`TransferMap::from_cli_arg`]).
    pub fn parse(s: &str) -> Option<TransferMap> {
        match s.to_ascii_lowercase().as_str() {
            "django" => Some(TransferMap::Django),
            "rails" | "activerecord" => Some(TransferMap::Rails),
            "laravel" | "eloquent" => Some(TransferMap::Laravel),
            "prisma" | "typeorm" => Some(TransferMap::Prisma),
            "none" | "" => Some(TransferMap::None),
            _ => None,
        }
    }

    /// Resolve a `--map` argument to a [`TransferMap`]: a built-in framework
    /// name (`django` / `rails` / `laravel` / `prisma`), or a path to a JSON
    /// file describing a custom column-rename map ([`CustomMap`]).
    pub fn from_cli_arg(s: &str) -> Result<TransferMap, String> {
        if let Some(preset) = Self::parse(s) {
            return Ok(preset);
        }
        // Not a framework name — treat it as a path to a JSON mapping file.
        let path = std::path::Path::new(s);
        if !path.is_file() {
            return Err(format!(
                "unknown --map `{s}`: not a framework (django / rails / laravel / prisma) \
                 and not a readable JSON file"
            ));
        }
        let text =
            std::fs::read_to_string(path).map_err(|e| format!("--map: cannot read `{s}`: {e}"))?;
        let custom: CustomMap = serde_json::from_str(&text)
            .map_err(|e| format!("--map: `{s}` is not a valid mapping file: {e}"))?;
        Ok(TransferMap::Custom(custom))
    }

    /// The source column an umbral field on `table` reads from, or `None` when
    /// the umbral name already matches the source (no rename). The umbral field
    /// is snake_case. A snake-`_id` framework (Django/Rails/Laravel) only
    /// renames FK columns (`author` -> `author_id`); a camelCase framework
    /// (Prisma) renames EVERY column (`first_name` -> `firstName`), and a FK
    /// additionally gets `Id`. A [`CustomMap`] looks the field up in the table's
    /// own map, then the global one.
    fn source_column(&self, table: &str, field: &str, is_fk: bool) -> Option<String> {
        match self {
            TransferMap::None => None,
            TransferMap::Django | TransferMap::Rails | TransferMap::Laravel => {
                if is_fk && !field.ends_with("_id") {
                    Some(format!("{field}_id"))
                } else {
                    None
                }
            }
            TransferMap::Prisma => {
                let base = to_lower_camel(field);
                let col = if is_fk { format!("{base}Id") } else { base };
                (col != field).then_some(col)
            }
            TransferMap::Custom(m) => m
                .tables
                .get(table)
                .and_then(|t| t.get(field))
                .or_else(|| m.columns.get(field))
                .cloned(),
        }
    }
}

/// `blog_category` / `BlogCategory` -> `blogCategory`. Normalizes any casing to
/// snake first, then lower-camel-cases it. Used for camelCase source columns.
fn to_lower_camel(s: &str) -> String {
    let snake = umbral_casing::to_snake_case(s);
    let mut out = String::new();
    for (i, part) in snake.split('_').filter(|p| !p.is_empty()).enumerate() {
        if i == 0 {
            out.push_str(part);
        } else {
            let mut chars = part.chars();
            if let Some(first) = chars.next() {
                out.extend(first.to_uppercase());
                out.push_str(chars.as_str());
            }
        }
    }
    out
}

/// Knobs for a transfer run.
#[derive(Debug, Clone)]
pub struct TransferOptions {
    /// Rows per keyset page / per target transaction.
    pub batch_size: u64,
    /// Limit the copy to these tables (FK order still respected among them).
    /// `None` copies every registered model.
    pub only: Option<Vec<String>>,
    /// Report the copy order + source row counts without writing anything.
    pub dry_run: bool,
    /// Translate a foreign-shaped source's column names (see [`TransferMap`]).
    pub map: TransferMap,
    /// Copy independent tables concurrently, up to this many at once (per FK
    /// level). `1` is fully sequential.
    pub workers: usize,
}

impl Default for TransferOptions {
    fn default() -> Self {
        Self {
            batch_size: 1000,
            only: None,
            dry_run: false,
            map: TransferMap::None,
            workers: 1,
        }
    }
}

/// Per-run summary.
#[derive(Debug, Default)]
pub struct TransferReport {
    /// `(table, rows_copied)` in the order tables were processed.
    pub per_table: Vec<(String, u64)>,
    /// Total rows copied across all tables.
    pub rows: u64,
}

/// Errors a transfer can raise.
#[derive(Debug)]
pub enum TransferError {
    Db(sqlx::Error),
    Write(String),
    Read(String),
    /// A model has no primary key, so it can't be keyset-paginated.
    NoPrimaryKey(String),
}

impl std::fmt::Display for TransferError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            TransferError::Db(e) => write!(f, "database error: {e}"),
            TransferError::Write(e) => write!(f, "write error: {e}"),
            TransferError::Read(e) => write!(f, "read error: {e}"),
            TransferError::NoPrimaryKey(t) => {
                write!(f, "table `{t}` has no primary key; cannot stream it")
            }
        }
    }
}
impl std::error::Error for TransferError {}
impl From<sqlx::Error> for TransferError {
    fn from(e: sqlx::Error) -> Self {
        TransferError::Db(e)
    }
}

/// Order models so every table's FK parents come before it (Kahn's algorithm
/// over `fk_target`; self-FKs ignored). A stable input order + name tiebreak
/// keeps the output deterministic. A cycle (mutually-referential tables) can't
/// be fully ordered — the remaining nodes are appended in name order (the
/// transfer copies them under FK deferral, see [`copy_cyclic_group`]).
pub fn fk_topo_order(models: Vec<ModelMeta>) -> Vec<ModelMeta> {
    fk_topo_levels(models).into_iter().flatten().collect()
}

/// Like [`fk_topo_order`], but grouped into dependency LEVELS: every table in a
/// level depends only on tables in earlier levels, so a level's tables are
/// mutually independent and safe to copy concurrently. Parents-before-children
/// holds across levels. A cycle's leftover tables form a final level.
pub fn fk_topo_levels(models: Vec<ModelMeta>) -> Vec<Vec<ModelMeta>> {
    let (mut levels, cyclic) = fk_topo_plan(models);
    if !cyclic.is_empty() {
        levels.push(cyclic);
    }
    levels
}

/// The scheduling plan: `(orderable_levels, cyclic_leftover)`. The levels are
/// FK-topologically ordered (parents before children); `cyclic_leftover` holds
/// the mutually-referential tables that couldn't be ordered at all — they need
/// the deferred single-transaction copy. Self-referential tables stay in their
/// natural level (their self-FK is ignored for ordering) but are copied with
/// deferral individually.
pub fn fk_topo_plan(models: Vec<ModelMeta>) -> (Vec<Vec<ModelMeta>>, Vec<ModelMeta>) {
    let tables: HashSet<String> = models.iter().map(|m| m.table.clone()).collect();
    let mut deps: HashMap<String, HashSet<String>> = HashMap::new();
    for m in &models {
        let mut d = HashSet::new();
        for col in &m.fields {
            if let Some(target) = &col.fk_target
                && target != &m.table
                && tables.contains(target)
            {
                d.insert(target.clone());
            }
        }
        deps.insert(m.table.clone(), d);
    }
    let mut by_table: HashMap<String, ModelMeta> =
        models.into_iter().map(|m| (m.table.clone(), m)).collect();

    let mut levels: Vec<Vec<ModelMeta>> = Vec::new();
    let mut placed: HashSet<String> = HashSet::new();
    loop {
        let mut ready: Vec<String> = by_table
            .keys()
            .filter(|t| !placed.contains(*t))
            .filter(|t| deps[*t].iter().all(|d| placed.contains(d)))
            .cloned()
            .collect();
        if ready.is_empty() {
            break;
        }
        ready.sort();
        let level: Vec<ModelMeta> = ready.iter().map(|t| by_table.remove(t).unwrap()).collect();
        for t in ready {
            placed.insert(t);
        }
        levels.push(level);
    }
    // Whatever's left is in a cycle (mutually-referential), name-ordered.
    let mut cyclic: Vec<ModelMeta> = by_table.into_values().collect();
    cyclic.sort_by(|a, b| a.table.cmp(&b.table));
    (levels, cyclic)
}

/// One many-to-many junction table to copy — an umbral-auto-generated
/// `<parent_table>_<field>` with `(parent_id, child_id)` and a composite PK.
/// Not a registered model, so it's copied by raw SQL (the junction exception,
/// same as its DDL) after both endpoint tables.
#[derive(Debug, Clone)]
struct Junction {
    /// The umbral junction name (`<owner_table>_<field>`) — the WRITE target.
    table: String,
    /// The junction name on the SOURCE. Equals `table` for Django/Rails/Laravel;
    /// Prisma names it `_<ModelA>To<ModelB>`.
    source_table: String,
    /// The tables the two FK columns reference — used to identify, at runtime,
    /// which source column is the parent side and which the child. The source's
    /// junction column NAMES vary by framework (Django `<model>_id`, Rails
    /// `<singular>_id` from a plural table, Prisma `A`/`B`), so they're read
    /// from the DB rather than guessed.
    owner_table: String,
    child_table: String,
    parent_ty: SqlType,
    child_ty: SqlType,
}

/// Enumerate every M2M junction the registered models declare. `parent_ty` is
/// the owner's PK type; `child_ty` the target's (resolved from the model set,
/// defaulting to `BigInt` when the target isn't registered here). `map` fixes
/// the SOURCE junction table name: it equals the umbral one for Django/Rails/
/// Laravel, but Prisma names it `_<ModelA>To<ModelB>` (alphabetical).
fn collect_junctions(models: &[ModelMeta], map: &TransferMap) -> Vec<Junction> {
    let pk_ty = |table: &str| -> SqlType {
        models
            .iter()
            .find(|m| m.table == table)
            .and_then(|m| m.pk_column())
            .map(|c| c.ty)
            .unwrap_or(SqlType::BigInt)
    };
    let mut out = Vec::new();
    for m in models {
        let parent_ty = m.pk_column().map(|c| c.ty).unwrap_or(SqlType::BigInt);
        for rel in &m.m2m_relations {
            let table = format!("{}_{}", m.table, rel.field_name);
            let source_table = match map {
                TransferMap::Prisma => {
                    // `_<A>To<B>` with the two MODEL (struct) names sorted.
                    let mut ends = [m.name.as_str(), rel.target_name.as_str()];
                    ends.sort_unstable();
                    format!("_{}To{}", ends[0], ends[1])
                }
                _ => table.clone(),
            };
            out.push(Junction {
                table,
                source_table,
                owner_table: m.table.clone(),
                child_table: rel.target_table.clone(),
                parent_ty,
                child_ty: pk_ty(&rel.target_table),
            });
        }
    }
    out
}

/// Read the junction's two FK columns from the SOURCE and decide which is the
/// parent side and which the child by matching each FK's referenced table.
/// Framework-agnostic: whatever the source names them (`community_id`,
/// `author_id`, `A`/`B`), the mapping is by referenced table, not by name.
/// A self-M2M (owner == child) falls back to the two FK columns in declaration
/// order (first = parent).
async fn resolve_junction_columns(
    source: &DbPool,
    jn: &Junction,
) -> Result<(String, String), TransferError> {
    // (from_column, referenced_table) for every FK on the junction.
    let fks: Vec<(String, String)> = match source {
        DbPool::Sqlite(pool) => {
            let jt = jn.source_table.replace('"', "\"\"");
            let rows = sqlx::query(sqlx::AssertSqlSafe(format!(
                "PRAGMA foreign_key_list(\"{jt}\")"
            )))
            .fetch_all(pool)
            .await?;
            rows.iter()
                .map(|r| {
                    Ok::<_, TransferError>((
                        r.try_get::<String, _>("from")?,
                        r.try_get::<String, _>("table")?,
                    ))
                })
                .collect::<Result<_, _>>()?
        }
        DbPool::Postgres(pool) => {
            sqlx::query_as(
                "SELECT kcu.column_name, ccu.table_name \
             FROM information_schema.table_constraints tc \
             JOIN information_schema.key_column_usage kcu \
               ON tc.constraint_name = kcu.constraint_name AND tc.table_schema = kcu.table_schema \
             JOIN information_schema.constraint_column_usage ccu \
               ON ccu.constraint_name = tc.constraint_name AND ccu.table_schema = tc.table_schema \
             WHERE tc.constraint_type = 'FOREIGN KEY' AND tc.table_schema = 'public' \
               AND tc.table_name = $1 ORDER BY kcu.ordinal_position",
            )
            .bind(&jn.source_table)
            .fetch_all(pool)
            .await?
        }
    };

    if jn.owner_table == jn.child_table {
        // Self-M2M: both FKs point at the same table; keep declaration order.
        let mut cols = fks.into_iter().map(|(c, _)| c);
        return Ok((
            cols.next().unwrap_or_else(|| "parent_id".to_string()),
            cols.next().unwrap_or_else(|| "child_id".to_string()),
        ));
    }
    let parent = fks
        .iter()
        .find(|(_, t)| *t == jn.owner_table)
        .map(|(c, _)| c.clone())
        .unwrap_or_else(|| "parent_id".to_string());
    let child = fks
        .iter()
        .find(|(_, t)| *t == jn.child_table)
        .map(|(c, _)| c.clone())
        .unwrap_or_else(|| "child_id".to_string());
    Ok((parent, child))
}

/// Copy one junction's `(parent_id, child_id)` rows, keyset-paginated on the
/// composite key, translating source column names to the umbral `parent_id` /
/// `child_id` on write. Self-contained (own per-batch checkpoint + done marker)
/// so junctions can run concurrently.
async fn copy_one_junction(
    source: &DbPool,
    target: &DbPool,
    jn: &Junction,
    start_last: Option<(serde_json::Value, serde_json::Value)>,
    batch: u64,
) -> Result<u64, TransferError> {
    // Which source column is parent vs child — read from the DB, not guessed.
    let (pcol, ccol) = resolve_junction_columns(source, jn).await?;
    let mut last = start_last;
    let mut copied: u64 = 0;
    loop {
        let rows = read_junction_batch(source, jn, &pcol, &ccol, last.as_ref(), batch).await?;
        if rows.is_empty() {
            break;
        }
        let batch_len = rows.len();
        let new_last = rows.last().cloned();

        let mut tx = begin_on(target).await?;
        for (p, c) in &rows {
            insert_junction_in_tx(&mut tx, jn, p, c).await?;
        }
        let checkpoint = new_last
            .as_ref()
            .map(|(p, c)| serde_json::Value::Array(vec![p.clone(), c.clone()]));
        upsert_state_in_tx(&mut tx, &jn.table, checkpoint.as_ref(), false).await?;
        tx.commit().await?;

        copied += batch_len as u64;
        last = new_last;
        if batch_len < batch as usize {
            break;
        }
    }

    let checkpoint = last
        .as_ref()
        .map(|(p, c)| serde_json::Value::Array(vec![p.clone(), c.clone()]));
    let mut tx = begin_on(target).await?;
    upsert_state_in_tx(&mut tx, &jn.table, checkpoint.as_ref(), true).await?;
    tx.commit().await?;
    Ok(copied)
}

/// How a junction id column reads and binds. Junction ids are only ever PK
/// types, so integer, UUID, or a string (slug) PK.
#[derive(Clone, Copy, PartialEq)]
enum IdKind {
    Int,
    Uuid,
    Text,
}

fn id_kind(ty: SqlType) -> IdKind {
    match ty {
        SqlType::Integer | SqlType::BigInt | SqlType::SmallInt => IdKind::Int,
        SqlType::Uuid => IdKind::Uuid,
        _ => IdKind::Text,
    }
}

/// Read one junction id column from a SQLite row into JSON. SQLite stores a UUID
/// as TEXT, but decoding through `uuid::Uuid` normalises it either way.
fn read_id_sqlite(
    row: &sqlx::sqlite::SqliteRow,
    idx: usize,
    ty: SqlType,
) -> Result<serde_json::Value, TransferError> {
    Ok(match id_kind(ty) {
        IdKind::Int => serde_json::Value::from(row.try_get::<i64, _>(idx)?),
        IdKind::Uuid => serde_json::Value::from(row.try_get::<uuid::Uuid, _>(idx)?.to_string()),
        IdKind::Text => serde_json::Value::from(row.try_get::<String, _>(idx)?),
    })
}

/// Read one junction id column from a Postgres row into JSON. A UUID is a native
/// pg type, so it decodes through `uuid::Uuid` (a `String` read would fail).
fn read_id_pg(
    row: &sqlx::postgres::PgRow,
    idx: usize,
    ty: SqlType,
) -> Result<serde_json::Value, TransferError> {
    Ok(match id_kind(ty) {
        IdKind::Int => serde_json::Value::from(row.try_get::<i64, _>(idx)?),
        IdKind::Uuid => serde_json::Value::from(row.try_get::<uuid::Uuid, _>(idx)?.to_string()),
        IdKind::Text => serde_json::Value::from(row.try_get::<String, _>(idx)?),
    })
}

/// A `pk > last` keyset condition. Handles integer and string/uuid PKs (the
/// value comes straight from the last row's JSON).
fn pk_gt_condition(pk_col: &str, last: &serde_json::Value) -> sea_query::SimpleExpr {
    let col = Expr::col(Alias::new(pk_col));
    match last {
        serde_json::Value::Number(n) if n.is_i64() => col.gt(n.as_i64().unwrap()),
        serde_json::Value::Number(n) if n.is_u64() => col.gt(n.as_u64().unwrap() as i64),
        serde_json::Value::String(s) => col.gt(s.clone()),
        _ => col.gt(last.to_string()),
    }
}

/// Build the SOURCE-shaped meta (field names swapped to the source's column
/// names under a map) plus the `source_col -> target_field` rename that undoes
/// it after reading. Under [`TransferMap::None`] this is the meta unchanged and
/// an empty rename.
fn source_meta_for(meta: &ModelMeta, map: &TransferMap) -> (ModelMeta, HashMap<String, String>) {
    let mut rename = HashMap::new();
    if matches!(map, TransferMap::None) {
        return (meta.clone(), rename);
    }
    // Each field reads from the source column its framework names — a snake
    // framework only reshapes FK columns (`author` -> `author_id`); a camelCase
    // framework reshapes every column (`first_name` -> `firstName`, FK
    // `author` -> `authorId`); a custom map reshapes exactly what its file says.
    let mut src = meta.clone();
    for col in &mut src.fields {
        if let Some(source_col) = map.source_column(&meta.table, &col.name, col.fk_target.is_some())
        {
            rename.insert(source_col.clone(), col.name.clone());
            col.name = source_col;
        }
    }
    (src, rename)
}

/// Rename a row's keys from source columns to target fields (identity when the
/// map is empty).
fn apply_key_rename(
    row: &serde_json::Map<String, serde_json::Value>,
    rename: &HashMap<String, String>,
) -> serde_json::Map<String, serde_json::Value> {
    if rename.is_empty() {
        return row.clone();
    }
    row.iter()
        .map(|(k, v)| {
            (
                rename.get(k).cloned().unwrap_or_else(|| k.clone()),
                v.clone(),
            )
        })
        .collect()
}

/// Copy one model's rows, keyset-paginated, translating source columns to target
/// fields per `key_rename`. Each batch's inserts + its checkpoint commit in one
/// target transaction; on completion the table is marked done and its sequence
/// reset. Self-contained so it can run concurrently with sibling tables.
#[allow(clippy::too_many_arguments)]
async fn copy_one_model(
    source: &DbPool,
    target: &DbPool,
    read_meta: &ModelMeta,
    write_meta: &ModelMeta,
    key_rename: &HashMap<String, String>,
    pk_col: &str,
    start_last: Option<serde_json::Value>,
    batch: u64,
) -> Result<u64, TransferError> {
    let mut last = start_last;
    let mut copied: u64 = 0;
    loop {
        let mut qs = DynQuerySet::for_meta(read_meta).unredacted_for_backup();
        if let Some(l) = &last {
            qs = qs.filter_condition(sea_query::Condition::all().add(pk_gt_condition(pk_col, l)));
        }
        let rows = qs
            .order_by_col(pk_col, false)
            .limit(batch)
            .fetch_as_json_on(source)
            .await
            .map_err(|e| TransferError::Read(e.to_string()))?;
        if rows.is_empty() {
            break;
        }
        let batch_len = rows.len();
        let new_last = rows.last().and_then(|r| r.get(pk_col)).cloned();

        let mut tx = begin_on(target).await?;
        for row in &rows {
            let mapped = apply_key_rename(row, key_rename);
            DynQuerySet::for_meta(write_meta)
                .presealed()
                .trusted()
                .insert_json_in_tx(&mapped, &mut tx)
                .await
                .map_err(|e| TransferError::Write(e.to_string()))?;
        }
        upsert_state_in_tx(&mut tx, &write_meta.table, new_last.as_ref(), false).await?;
        tx.commit().await?;

        copied += batch_len as u64;
        last = new_last;
        if batch_len < batch as usize {
            break;
        }
    }

    let mut tx = begin_on(target).await?;
    upsert_state_in_tx(&mut tx, &write_meta.table, last.as_ref(), true).await?;
    tx.commit().await?;
    reset_sequence(target, &write_meta.table, pk_col).await?;
    Ok(copied)
}

/// Whether a model FK-references itself — its rows can hold a forward reference
/// (child id < parent id) that a per-row FK check would reject on insert, so it
/// needs the deferred single-transaction copy.
fn has_self_fk(meta: &ModelMeta) -> bool {
    meta.fields
        .iter()
        .any(|c| c.fk_target.as_deref() == Some(meta.table.as_str()))
}

/// Defer foreign-key enforcement to the end of the current transaction, so a
/// cyclic / forward reference resolves once every row in the group is present.
async fn defer_fk_in_tx(tx: &mut crate::db::Transaction) -> Result<(), TransferError> {
    match tx.backend_name() {
        "sqlite" => {
            let inner = tx.as_sqlite_mut().expect("sqlite backend");
            sqlx::query("PRAGMA defer_foreign_keys = ON")
                .execute(&mut **inner)
                .await?;
        }
        _ => {
            // Works when the FK constraints are DEFERRABLE; a no-op otherwise.
            let inner = tx.as_pg_mut().expect("postgres backend");
            sqlx::query("SET CONSTRAINTS ALL DEFERRED")
                .execute(&mut **inner)
                .await?;
        }
    }
    Ok(())
}

/// Copy a set of mutually- or self-referential tables inside ONE transaction
/// with FK enforcement deferred, so their cross-references resolve at commit
/// (when every row exists). Trades the per-batch checkpoint for correctness on
/// a cycle — these tables are all-or-nothing within the run, which is fine for
/// the small tables cycles usually involve (a category tree, an org/user pair).
async fn copy_cyclic_group(
    source: &DbPool,
    target: &DbPool,
    group: &[&ModelMeta],
    map: &TransferMap,
    batch: u64,
) -> Result<Vec<(String, u64)>, TransferError> {
    let mut tx = begin_on(target).await?;
    defer_fk_in_tx(&mut tx).await?;
    let mut results = Vec::new();
    for meta in group {
        let pk_col = meta
            .pk_column()
            .ok_or_else(|| TransferError::NoPrimaryKey(meta.table.clone()))?
            .name
            .clone();
        let (read_meta, key_rename) = source_meta_for(meta, map);
        let mut last: Option<serde_json::Value> = None;
        let mut copied: u64 = 0;
        loop {
            let mut qs = DynQuerySet::for_meta(&read_meta).unredacted_for_backup();
            if let Some(l) = &last {
                qs = qs
                    .filter_condition(sea_query::Condition::all().add(pk_gt_condition(&pk_col, l)));
            }
            let rows = qs
                .order_by_col(&pk_col, false)
                .limit(batch)
                .fetch_as_json_on(source)
                .await
                .map_err(|e| TransferError::Read(e.to_string()))?;
            if rows.is_empty() {
                break;
            }
            let batch_len = rows.len();
            last = rows.last().and_then(|r| r.get(&pk_col)).cloned();
            for row in &rows {
                let mapped = apply_key_rename(row, &key_rename);
                DynQuerySet::for_meta(meta)
                    .presealed()
                    .trusted()
                    .insert_json_in_tx(&mapped, &mut tx)
                    .await
                    .map_err(|e| TransferError::Write(e.to_string()))?;
            }
            copied += batch_len as u64;
            if batch_len < batch as usize {
                break;
            }
        }
        upsert_state_in_tx(&mut tx, &meta.table, last.as_ref(), true).await?;
        results.push((meta.table.clone(), copied));
    }
    // The single deferred FK check happens HERE — every row is present.
    tx.commit().await?;
    for meta in group {
        if let Some(pk) = meta.pk_column() {
            reset_sequence(target, &meta.table, &pk.name).await?;
        }
    }
    Ok(results)
}

/// Copy every (selected) registered model from `source` to `target`, resumably.
pub async fn transfer(
    source: &DbPool,
    target: &DbPool,
    models: Vec<ModelMeta>,
    opts: &TransferOptions,
) -> Result<TransferReport, TransferError> {
    use futures_util::stream::{StreamExt, TryStreamExt};

    let (levels, cyclic) = fk_topo_plan(models);
    let flat: Vec<ModelMeta> = levels
        .iter()
        .flatten()
        .chain(cyclic.iter())
        .cloned()
        .collect();
    let only: Option<HashSet<String>> = opts.only.as_ref().map(|v| v.iter().cloned().collect());
    let excluded = |t: &str| only.as_ref().is_some_and(|s| !s.contains(t));
    let workers = opts.workers.max(1);
    let mut report = TransferReport::default();

    // Dry run: count rows in dependency order, no writes, no state table.
    if opts.dry_run {
        for meta in &flat {
            if excluded(&meta.table) {
                continue;
            }
            let n = count_rows(source, &meta.table).await?;
            report.per_table.push((meta.table.clone(), n));
            report.rows += n;
        }
        for jn in collect_junctions(&flat, &opts.map) {
            if excluded(&jn.table) {
                continue;
            }
            let n = count_rows(source, &jn.source_table).await?;
            report.per_table.push((jn.table.clone(), n));
            report.rows += n;
        }
        return Ok(report);
    }

    ensure_state_table(target).await?;
    let state = read_state(target).await?;
    let done = |t: &str| state.get(t).is_some_and(|(_, d)| *d);

    // Models, one FK level at a time; the tables WITHIN a level are mutually
    // independent, so up to `workers` of them copy concurrently. Each
    // `copy_one_model` owns its transactions + checkpoint, so parallel tables
    // never share mutable state.
    let state_ref = &state;
    for level in &levels {
        let tasks = level
            .iter()
            .filter(|m| !excluded(&m.table) && !done(&m.table))
            .map(|meta| {
                // Owned clone per task so each concurrent future carries its own
                // map (cheap: a preset is an enum tag, a custom map is per-table).
                let map = opts.map.clone();
                let batch = opts.batch_size;
                async move {
                    // A self-referential table can hold a forward reference, so
                    // it takes the deferred single-transaction copy on its own.
                    if has_self_fk(meta) {
                        return copy_cyclic_group(source, target, &[meta], &map, batch).await;
                    }
                    let pk_col = meta
                        .pk_column()
                        .ok_or_else(|| TransferError::NoPrimaryKey(meta.table.clone()))?
                        .name
                        .clone();
                    let (read_meta, key_rename) = source_meta_for(meta, &map);
                    let start_last = state_ref.get(&meta.table).and_then(|(pk, _)| pk.clone());
                    let copied = copy_one_model(
                        source,
                        target,
                        &read_meta,
                        meta,
                        &key_rename,
                        &pk_col,
                        start_last,
                        batch,
                    )
                    .await?;
                    Ok::<_, TransferError>(vec![(meta.table.clone(), copied)])
                }
            });
        let results: Vec<Vec<(String, u64)>> = futures_util::stream::iter(tasks)
            .buffer_unordered(workers)
            .try_collect()
            .await?;
        for (t, c) in results.into_iter().flatten() {
            report.per_table.push((t, c));
            report.rows += c;
        }
    }

    // Mutually-referential tables that couldn't be ordered at all: copy the
    // whole group in ONE transaction with FK enforcement deferred, so each
    // side's reference to the other resolves at commit.
    let cyclic_group: Vec<&ModelMeta> = cyclic
        .iter()
        .filter(|m| !excluded(&m.table) && !done(&m.table))
        .collect();
    if !cyclic_group.is_empty() {
        let results =
            copy_cyclic_group(source, target, &cyclic_group, &opts.map, opts.batch_size).await?;
        for (t, c) in results {
            report.per_table.push((t, c));
            report.rows += c;
        }
    }

    // Junctions after every model (both endpoints now exist on the target) —
    // all independent of each other, so they run concurrently too.
    let junctions = collect_junctions(&flat, &opts.map);
    let jtasks = junctions
        .iter()
        .filter(|jn| !excluded(&jn.table) && !done(&jn.table))
        .map(|jn| {
            let start = state
                .get(&jn.table)
                .and_then(|(pk, _)| pk.clone())
                .and_then(decode_pair);
            async move {
                let copied = copy_one_junction(source, target, jn, start, opts.batch_size).await?;
                Ok::<_, TransferError>((jn.table.clone(), copied))
            }
        });
    let jresults: Vec<(String, u64)> = futures_util::stream::iter(jtasks)
        .buffer_unordered(workers)
        .try_collect()
        .await?;
    for (t, c) in jresults {
        report.per_table.push((t, c));
        report.rows += c;
    }

    Ok(report)
}

/// Begin a transaction on an explicit pool (not the ambient one).
async fn begin_on(pool: &DbPool) -> Result<crate::db::Transaction, TransferError> {
    Ok(match pool {
        DbPool::Sqlite(p) => crate::db::begin_sqlite(p).await?,
        DbPool::Postgres(p) => crate::db::begin_pg(p).await?,
    })
}

async fn count_rows(pool: &DbPool, table: &str) -> Result<u64, TransferError> {
    let sql = format!("SELECT COUNT(*) FROM \"{}\"", table.replace('"', "\"\""));
    let n: i64 = match pool {
        DbPool::Sqlite(p) => {
            sqlx::query_scalar(sqlx::AssertSqlSafe(sql))
                .fetch_one(p)
                .await?
        }
        DbPool::Postgres(p) => {
            sqlx::query_scalar(sqlx::AssertSqlSafe(sql))
                .fetch_one(p)
                .await?
        }
    };
    // `std::cmp::max`, not `.max(..)`: `ExprTrait` is in scope here and also has a `max`.
    Ok(std::cmp::max(n, 0) as u64)
}

async fn ensure_state_table(target: &DbPool) -> Result<(), TransferError> {
    let sql = format!(
        "CREATE TABLE IF NOT EXISTS {STATE_TABLE} \
         (table_name TEXT PRIMARY KEY, last_pk TEXT, done INTEGER NOT NULL DEFAULT 0)"
    );
    match target {
        DbPool::Sqlite(p) => {
            sqlx::query(sqlx::AssertSqlSafe(sql.as_str()))
                .execute(p)
                .await?;
        }
        DbPool::Postgres(p) => {
            sqlx::query(sqlx::AssertSqlSafe(sql)).execute(p).await?;
        }
    }
    Ok(())
}

/// Read the resume table: `table -> (last_pk_json, done)`.
async fn read_state(
    target: &DbPool,
) -> Result<HashMap<String, (Option<serde_json::Value>, bool)>, TransferError> {
    let sql = format!("SELECT table_name, last_pk, done FROM {STATE_TABLE}");
    let mut out = HashMap::new();
    // gaps7 #6 / CORE-5: `done` is declared `INTEGER` (`INT4` on Postgres),
    // and sqlx PG decode requires strict OID equality — decode as `i32` on
    // Postgres and `i64` on SQLite so `transferdata` resume works on both.
    let rows: Vec<(String, Option<String>, i64)> = match target {
        DbPool::Sqlite(p) => {
            sqlx::query_as(sqlx::AssertSqlSafe(sql))
                .fetch_all(p)
                .await?
        }
        DbPool::Postgres(p) => {
            let pg_rows: Vec<(String, Option<String>, i32)> =
                sqlx::query_as(sqlx::AssertSqlSafe(sql))
                    .fetch_all(p)
                    .await?;
            pg_rows
                .into_iter()
                .map(|(t, l, d)| (t, l, i64::from(d)))
                .collect()
        }
    };
    for (table, last, done) in rows {
        let pk = last.and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok());
        out.insert(table, (pk, done != 0));
    }
    Ok(out)
}

/// Upsert one resume row inside the batch's transaction (atomic with the data).
async fn upsert_state_in_tx(
    tx: &mut crate::db::Transaction,
    table: &str,
    last_pk: Option<&serde_json::Value>,
    done: bool,
) -> Result<(), TransferError> {
    let last_str = last_pk.map(|v| v.to_string());
    let done_int = i64::from(done);
    match tx.backend_name() {
        "sqlite" => {
            let sql = format!(
                "INSERT INTO {STATE_TABLE} (table_name, last_pk, done) VALUES (?, ?, ?) \
                 ON CONFLICT(table_name) DO UPDATE SET last_pk = excluded.last_pk, done = excluded.done"
            );
            let inner = tx.as_sqlite_mut().expect("sqlite backend");
            sqlx::query(sqlx::AssertSqlSafe(sql.as_str()))
                .bind(table)
                .bind(last_str)
                .bind(done_int)
                .execute(&mut **inner)
                .await?;
        }
        _ => {
            let sql = format!(
                "INSERT INTO {STATE_TABLE} (table_name, last_pk, done) VALUES ($1, $2, $3) \
                 ON CONFLICT(table_name) DO UPDATE SET last_pk = excluded.last_pk, done = excluded.done"
            );
            let inner = tx.as_pg_mut().expect("postgres backend");
            sqlx::query(sqlx::AssertSqlSafe(sql))
                .bind(table)
                .bind(last_str)
                .bind(done_int)
                .execute(&mut **inner)
                .await?;
        }
    }
    Ok(())
}

/// Clear the autoincrement cursor past the copied ids so the app's next insert
/// doesn't collide. Postgres bumps the serial sequence; SQLite rowid tables
/// auto-track max(rowid), so an explicit reset is only needed for Postgres.
async fn reset_sequence(target: &DbPool, table: &str, pk_col: &str) -> Result<(), TransferError> {
    if let DbPool::Postgres(p) = target {
        let sql = reset_sequence_sql(table, pk_col);
        // A non-integer PK has no serial sequence; the WHERE guard makes this a
        // no-op, so any error here is genuine and must propagate (gaps7 #97).
        sqlx::query(sqlx::AssertSqlSafe(sql)).execute(p).await?;
    }
    Ok(())
}

/// The Postgres statement behind [`reset_sequence`] (gaps8 #105).
///
/// Both names are identifiers, so both go through the crate's one escaper, [`quoted_ident`]
/// (which doubles a `"`), in the `MAX(..)` / `FROM ..` part and in the text handed to
/// `pg_get_serial_sequence`. That function parses its FIRST argument as a possibly
/// schema-qualified identifier and lower-cases it unless it is quoted, so the table goes in as a
/// quoted identifier inside a string literal (`'"ta""ble"'`); its second argument is a column
/// name taken literally. Only the string-literal layer needs a `'` doubled.
fn reset_sequence_sql(table: &str, pk_col: &str) -> String {
    let literal = |s: &str| format!("'{}'", s.replace('\'', "''"));
    let table_ident = quoted_ident(table);
    let table_arg = literal(&table_ident);
    let col_arg = literal(pk_col);
    format!(
        "SELECT setval(pg_get_serial_sequence({table_arg}, {col_arg}), \
         COALESCE((SELECT MAX({col}) FROM {table_ident}), 1)) \
         WHERE pg_get_serial_sequence({table_arg}, {col_arg}) IS NOT NULL",
        col = quoted_ident(pk_col),
    )
}

/// Decode a checkpoint `[parent_id, child_id]` JSON array back into a pair.
fn decode_pair(v: serde_json::Value) -> Option<(serde_json::Value, serde_json::Value)> {
    match v {
        serde_json::Value::Array(a) if a.len() == 2 => Some((a[0].clone(), a[1].clone())),
        _ => None,
    }
}

/// Read one keyset page of `(parent_id, child_id)` rows from a source junction,
/// after `last` in composite order. Backend + id-kind aware, so a UUID junction
/// id decodes natively on either end.
async fn read_junction_batch(
    source: &DbPool,
    jn: &Junction,
    parent_col: &str,
    child_col: &str,
    last: Option<&(serde_json::Value, serde_json::Value)>,
    limit: u64,
) -> Result<Vec<(serde_json::Value, serde_json::Value)>, TransferError> {
    let jt = jn.source_table.replace('"', "\"\"");
    // Source-side column names resolved from the DB (see
    // `resolve_junction_columns`). The read is by position, so the output is
    // always `(parent, child)` regardless of the source names.
    let pcol = parent_col.replace('"', "\"\"");
    let ccol = child_col.replace('"', "\"\"");
    let mut out = Vec::new();
    match source {
        DbPool::Sqlite(pool) => {
            let where_sql = if last.is_some() {
                format!("WHERE (\"{pcol}\", \"{ccol}\") > (?, ?)")
            } else {
                String::new()
            };
            let sql = format!(
                "SELECT \"{pcol}\", \"{ccol}\" FROM \"{jt}\" {where_sql} \
                 ORDER BY \"{pcol}\", \"{ccol}\" LIMIT {limit}"
            );
            let mut q = sqlx::query(sqlx::AssertSqlSafe(sql.as_str()));
            if let Some((p, c)) = last {
                q = bind_id_sqlite(q, p, jn.parent_ty);
                q = bind_id_sqlite(q, c, jn.child_ty);
            }
            for row in q.fetch_all(pool).await? {
                out.push((
                    read_id_sqlite(&row, 0, jn.parent_ty)?,
                    read_id_sqlite(&row, 1, jn.child_ty)?,
                ));
            }
        }
        DbPool::Postgres(pool) => {
            let where_sql = if last.is_some() {
                format!("WHERE (\"{pcol}\", \"{ccol}\") > ($1, $2)")
            } else {
                String::new()
            };
            let sql = format!(
                "SELECT \"{pcol}\", \"{ccol}\" FROM \"{jt}\" {where_sql} \
                 ORDER BY \"{pcol}\", \"{ccol}\" LIMIT {limit}"
            );
            let mut q = sqlx::query(sqlx::AssertSqlSafe(sql));
            if let Some((p, c)) = last {
                q = bind_id_pg(q, p, jn.parent_ty);
                q = bind_id_pg(q, c, jn.child_ty);
            }
            for row in q.fetch_all(pool).await? {
                out.push((
                    read_id_pg(&row, 0, jn.parent_ty)?,
                    read_id_pg(&row, 1, jn.child_ty)?,
                ));
            }
        }
    }
    Ok(out)
}

/// Bind a junction id into a SQLite query per its kind (UUID + slug both bind as
/// TEXT on SQLite).
fn bind_id_sqlite<'q>(
    q: sqlx::query::Query<'q, sqlx::Sqlite, sqlx::sqlite::SqliteArguments>,
    v: &serde_json::Value,
    ty: SqlType,
) -> sqlx::query::Query<'q, sqlx::Sqlite, sqlx::sqlite::SqliteArguments> {
    match id_kind(ty) {
        IdKind::Int => q.bind(v.as_i64()),
        _ => q.bind(v.as_str().map(str::to_string)),
    }
}

/// Bind a junction id into a Postgres query per its kind — a UUID binds as the
/// native `uuid::Uuid` (a `String` bind would be rejected by the pg type).
fn bind_id_pg<'q>(
    q: sqlx::query::Query<'q, sqlx::Postgres, sqlx::postgres::PgArguments>,
    v: &serde_json::Value,
    ty: SqlType,
) -> sqlx::query::Query<'q, sqlx::Postgres, sqlx::postgres::PgArguments> {
    match id_kind(ty) {
        IdKind::Int => q.bind(v.as_i64()),
        IdKind::Uuid => q.bind(v.as_str().and_then(|s| uuid::Uuid::parse_str(s).ok())),
        IdKind::Text => q.bind(v.as_str().map(str::to_string)),
    }
}

/// Insert one junction row into the target inside the batch transaction. The
/// composite PK makes `ON CONFLICT DO NOTHING` an exact idempotent no-op on a
/// row already copied (resume safety, belt-and-suspenders with the checkpoint).
async fn insert_junction_in_tx(
    tx: &mut crate::db::Transaction,
    jn: &Junction,
    p: &serde_json::Value,
    c: &serde_json::Value,
) -> Result<(), TransferError> {
    let jt = jn.table.replace('"', "\"\"");
    match tx.backend_name() {
        "sqlite" => {
            let sql = format!(
                "INSERT INTO \"{jt}\" (parent_id, child_id) VALUES (?, ?) \
                 ON CONFLICT (parent_id, child_id) DO NOTHING"
            );
            let inner = tx.as_sqlite_mut().expect("sqlite backend");
            let mut q = sqlx::query(sqlx::AssertSqlSafe(sql.as_str()));
            q = bind_id_sqlite(q, p, jn.parent_ty);
            q = bind_id_sqlite(q, c, jn.child_ty);
            q.execute(&mut **inner).await?;
        }
        _ => {
            let sql = format!(
                "INSERT INTO \"{jt}\" (parent_id, child_id) VALUES ($1, $2) \
                 ON CONFLICT (parent_id, child_id) DO NOTHING"
            );
            let inner = tx.as_pg_mut().expect("postgres backend");
            let mut q = sqlx::query(sqlx::AssertSqlSafe(sql));
            q = bind_id_pg(q, p, jn.parent_ty);
            q = bind_id_pg(q, c, jn.child_ty);
            q.execute(&mut **inner).await?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// gaps8 #105, the text half. The behaviour is pinned by the Postgres round trips below; this
    /// one needs no database and pins the layering: identifiers are quoted (a `"` doubled), the
    /// table is a QUOTED identifier inside the string literal `pg_get_serial_sequence` parses, and
    /// only that literal layer doubles a `'`.
    #[test]
    fn reset_sequence_sql_quotes_every_identifier_and_the_literal_layer() {
        assert_eq!(
            reset_sequence_sql("ta\"ble", "id"),
            "SELECT setval(pg_get_serial_sequence('\"ta\"\"ble\"', 'id'), \
             COALESCE((SELECT MAX(\"id\") FROM \"ta\"\"ble\"), 1)) \
             WHERE pg_get_serial_sequence('\"ta\"\"ble\"', 'id') IS NOT NULL"
        );
        // A mixed-case table keeps its case: an unquoted argument would be lower-cased.
        assert!(reset_sequence_sql("MixedCase", "id").contains("'\"MixedCase\"'"));
        // A `'` is doubled in the literal layer, and left alone inside a quoted identifier.
        let sql = reset_sequence_sql("o'brien", "i'd");
        assert!(sql.contains("'\"o''brien\"'"), "{sql}");
        assert!(sql.contains(", 'i''d')"), "{sql}");
        assert!(sql.contains("MAX(\"i'd\") FROM \"o'brien\""), "{sql}");
    }

    /// gaps8 #105, the behaviour half. Fill `table` with explicit ids the way a transfer writes
    /// them (so its serial never moved), reset the sequence, then insert without an id and return
    /// the id Postgres hands out. Postgres only: `UMBRAL_TEST_POSTGRES_URL`, run with `--ignored`.
    async fn next_id_after_reset(table: &str) -> i32 {
        let url = std::env::var("UMBRAL_TEST_POSTGRES_URL").expect("UMBRAL_TEST_POSTGRES_URL");
        let pool = sqlx::PgPool::connect(&url).await.expect("connect");
        let ident = quoted_ident(table);
        sqlx::query(sqlx::AssertSqlSafe(format!("DROP TABLE IF EXISTS {ident}")))
            .execute(&pool)
            .await
            .expect("drop");
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "CREATE TABLE {ident} (id SERIAL PRIMARY KEY, note TEXT)"
        )))
        .execute(&pool)
        .await
        .expect("create");
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "INSERT INTO {ident} (id, note) VALUES (1, 'a'), (2, 'b'), (5, 'c')"
        )))
        .execute(&pool)
        .await
        .expect("insert with explicit ids");
        reset_sequence(&DbPool::Postgres(pool.clone()), table, "id")
            .await
            .unwrap_or_else(|e| panic!("{table}: reset_sequence failed: {e}"));
        let next: i32 = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
            "INSERT INTO {ident} (note) VALUES ('d') RETURNING id"
        )))
        .fetch_one(&pool)
        .await
        .expect("insert without an id");
        sqlx::query(sqlx::AssertSqlSafe(format!("DROP TABLE {ident}")))
            .execute(&pool)
            .await
            .expect("cleanup");
        next
    }

    #[tokio::test]
    #[ignore = "needs UMBRAL_TEST_POSTGRES_URL"]
    async fn reset_sequence_works_for_a_table_whose_name_has_a_double_quote() {
        assert_eq!(next_id_after_reset("ta\"ble").await, 6);
    }

    #[tokio::test]
    #[ignore = "needs UMBRAL_TEST_POSTGRES_URL"]
    async fn reset_sequence_works_for_a_mixed_case_table() {
        assert_eq!(next_id_after_reset("MixedCase").await, 6);
    }

    #[test]
    fn custom_map_prefers_table_over_global_and_falls_back() {
        let mut columns = std::collections::BTreeMap::new();
        columns.insert("created_at".to_string(), "createdAt".to_string());
        let mut users = std::collections::BTreeMap::new();
        users.insert("created_at".to_string(), "user_created".to_string());
        let mut tables = std::collections::BTreeMap::new();
        tables.insert("users".to_string(), users);
        let map = TransferMap::Custom(CustomMap { columns, tables });

        // Per-table entry wins over the global one.
        assert_eq!(
            map.source_column("users", "created_at", false).as_deref(),
            Some("user_created")
        );
        // A table with no per-table entry falls back to the global map.
        assert_eq!(
            map.source_column("posts", "created_at", false).as_deref(),
            Some("createdAt")
        );
        // A field named in neither map is left unchanged (no rename).
        assert_eq!(map.source_column("users", "email", false), None);
    }

    #[test]
    fn from_cli_arg_loads_a_json_map_and_rejects_garbage() {
        // A framework preset still resolves.
        assert_eq!(
            TransferMap::from_cli_arg("prisma").unwrap(),
            TransferMap::Prisma
        );

        // A JSON file resolves to a Custom map with the declared renames.
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("map.json");
        std::fs::write(
            &path,
            r#"{ "tables": { "witness": { "witness_merkle_root": "Witness_merkle_root" } } }"#,
        )
        .unwrap();
        let map = TransferMap::from_cli_arg(path.to_str().unwrap()).unwrap();
        assert_eq!(
            map.source_column("witness", "witness_merkle_root", false)
                .as_deref(),
            Some("Witness_merkle_root")
        );

        // A name that's neither a framework nor a file is a clear error.
        let err = TransferMap::from_cli_arg("not_a_framework_or_file").unwrap_err();
        assert!(err.contains("unknown --map"), "got: {err}");

        // A malformed JSON file errors, not panics.
        let bad = dir.path().join("bad.json");
        std::fs::write(&bad, "{ not json").unwrap();
        assert!(TransferMap::from_cli_arg(bad.to_str().unwrap()).is_err());
    }
}
