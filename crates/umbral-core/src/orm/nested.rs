//! Reusable nested-tree writer (gaps4 #77).
//!
//! umbral-rest has long owned the "one nested JSON document ↔ one object
//! graph" write: a parent row plus every declared reverse-FK child subtree,
//! written on ONE transaction with each child's FK auto-filled from its
//! parent's just-inserted (still-uncommitted) primary key, depth- and
//! node-bounded, and rolled back whole on any error. That orchestration was
//! private to the REST plugin and coupled to `RestPlugin`/an HTTP request, so
//! a non-REST caller — a CLI seeder, an AI-agent object-graph seeder — had to
//! hand-walk the tree (per-model `.create()` calls plus a manual M2M `.set()`
//! and a delete-first idempotency dance), re-implementing the same write less
//! safely (no single transaction).
//!
//! This module lifts the tree walk down to the ORM layer so ANY caller can
//! hand one nested document to one call. The walk itself is pure ORM
//! (`DynQuerySet::insert_json_in_tx` per node); the REST-only security gating
//! (hidden-field stripping, per-child create permission, object-scope) is a
//! pluggable [`NestedWriteGate`] hook rather than baked in. umbral-rest wires a
//! gate that enforces its checks; a direct caller uses [`NoGate`] and gets the
//! same atomic tree write with no gating.
//!
//! **M2M comes for free.** Each node is inserted via `insert_json_in_tx`, which
//! already mirrors any declared M2M relation fields left in the body into their
//! junction tables on the same transaction. So a nested document that carries
//! `{"tags": [1, 2]}` on a node writes those junction rows as part of the same
//! atomic tree — no separate `.set()` needed.
//!
//! See `arch.md` and `plugins/umbral-rest/src/lib.rs` (the REST wrappers).

use sea_query::ExprTrait;
use std::collections::HashMap;

use serde_json::{Map, Value};

use crate::db::Transaction;
use crate::migrate::{Column, ModelMeta};
use crate::orm::dynamic::{DynError, DynQuerySet};
use crate::orm::write::WriteError;

/// Max writable-nesting depth. A cyclic `.nested()` declaration (A→B→A) or a
/// self-referential one would otherwise recurse without bound; hitting this
/// fails with [`NestedError::MaxDepth`] rather than blowing the stack.
pub const MAX_NEST_DEPTH: usize = 16;

/// Default ceiling on the total child rows one nested write may create across
/// the whole tree, so a payload can never expand to an unbounded number of
/// statements on one transaction. A gate can lower this via
/// [`NestedWriteGate::max_nodes`]; depth is bounded separately by
/// [`MAX_NEST_DEPTH`].
pub const DEFAULT_MAX_NEST_NODES: usize = 1000;

/// A declared natural-key lookup map: for each target table, the columns that
/// uniquely identify an existing row for idempotent get-or-create when that
/// table is referenced as a nested object (forward FK object or M2M object item).
/// Multiple columns on one table form a single composite key (ANDed together).
pub type LookupSpec = HashMap<String, Vec<String>>;

/// Read-side scope predicate applied when looking up an existing row by natural
/// key, so a caller cannot probe or attach rows outside their object scope.
pub enum LookupScope {
    /// No extra predicate beyond the declared natural key.
    Unconstrained,
    /// Refuse every lookup (behaves as no match; never leaks or attaches rows).
    DenyAll,
    /// AND this predicate into the lookup `SELECT`.
    Filter(sea_query::Condition),
}

/// True when `body` carries at least one forward-FK nested object or an M2M
/// array containing an object item (i.e. requires natural-key resolution).
pub fn has_object_relations(meta: &ModelMeta, body: &Map<String, Value>) -> bool {
    let has_fk_obj = meta
        .fields
        .iter()
        .any(|c| c.fk_target.is_some() && matches!(body.get(&c.name), Some(Value::Object(_))));
    if has_fk_obj {
        return true;
    }
    meta.m2m_relations.iter().any(|r| {
        matches!(
            body.get(&r.field_name),
            Some(Value::Array(items)) if items.iter().any(Value::is_object)
        )
    })
}

/// A declared nested spec: for each parent table, the ordered list of
/// `(json_field, child_table)` pairs whose arrays in the body are written as
/// reverse-FK children. Grandchildren are discovered by looking up the child's
/// OWN table in the same map, so one entry declares exactly one level — no
/// magic. This mirrors `RestPlugin::nested`, but is a plain data structure any
/// caller can build.
pub type NestedSpec = HashMap<String, Vec<(String, String)>>;

/// Errors the tree walk itself raises (independent of any gate). A gate's
/// associated error must be `From<NestedError>` so these lift into the caller's
/// error type — for [`NoGate`] that is `NestedError` itself.
#[derive(Debug)]
pub enum NestedError {
    /// The document was malformed for the walk (a declared nested field was
    /// not an array, an item was not an object, a child table is unknown or has
    /// no/ambiguous FK to its parent, a row lacked a PK after insert, …).
    BadInput(String),
    /// An UPDATE (upsert) targeted a row that does not exist, or that exists
    /// but does not belong to the parent named in the tree — the cross-parent
    /// ownership guard. Kept distinct from [`BadInput`](NestedError::BadInput)
    /// so a gate (REST) can map it to a 404 rather than a 400.
    NotFound(String),
    /// The tree exceeded the node budget ([`DEFAULT_MAX_NEST_NODES`] or the
    /// gate's override).
    MaxNodes(usize),
    /// The tree exceeded [`MAX_NEST_DEPTH`].
    MaxDepth(usize),
    /// A per-row insert failed. Carries the underlying [`WriteError`] so a
    /// caller can surface field-level validation detail.
    Write(WriteError),
}

impl std::fmt::Display for NestedError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            NestedError::BadInput(m) => write!(f, "{m}"),
            NestedError::NotFound(m) => write!(f, "{m}"),
            NestedError::MaxNodes(n) => {
                write!(f, "nested write exceeds the maximum of {n} child rows")
            }
            NestedError::MaxDepth(n) => {
                write!(f, "nested write exceeds the maximum depth of {n}")
            }
            NestedError::Write(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for NestedError {}

impl From<WriteError> for NestedError {
    fn from(e: WriteError) -> Self {
        NestedError::Write(e)
    }
}

impl From<DynError> for NestedError {
    /// Preserve the structured [`WriteError`] so a gate (REST) keeps its
    /// per-field validation map all the way to the response — a raw
    /// `sqlx::Error` lifts into `WriteError::Sqlx` (a 500 on the REST side),
    /// matching how `DynError` itself routes.
    fn from(e: DynError) -> Self {
        match e {
            DynError::Write(w) => NestedError::Write(w),
            DynError::Sqlx(s) => NestedError::Write(WriteError::from(s)),
        }
    }
}

/// Per-child security gating for the nested write, passed in by the caller
/// rather than baked into the walk. umbral-rest supplies a gate that strips
/// hidden fields, checks each child's own create permission, and enforces
/// object-scope; a direct (CLI/agent) caller uses [`NoGate`], which does none
/// of that.
///
/// The associated [`Error`](NestedWriteGate::Error) is the type the whole write
/// returns. It must absorb both the walk's own [`NestedError`] and per-row
/// [`WriteError`]s so `?` flows through the recursion into the caller's error.
#[async_trait::async_trait]
pub trait NestedWriteGate: Send + Sync {
    /// The error type this write surfaces. REST sets this to its `ApiError`
    /// (preserving structured validation errors); [`NoGate`] uses
    /// [`NestedError`].
    type Error: From<NestedError> + From<WriteError> + Send;

    /// Cap on total child rows across the tree. Defaults to
    /// [`DEFAULT_MAX_NEST_NODES`].
    fn max_nodes(&self) -> usize {
        DEFAULT_MAX_NEST_NODES
    }

    /// Veto a child table before it is resolved/written. REST uses this to
    /// enforce that a nested child clears the same exposure/block-list its own
    /// endpoint would. Default: allow every declared child.
    fn allow_table(&self, table: &str) -> bool {
        let _ = table;
        true
    }

    /// Strip fields the caller may not write on this child (hidden/denied
    /// columns) before the insert. Runs BEFORE the FK is injected so the FK
    /// survives. Default: no-op.
    fn strip_hidden(&self, table: &str, body: &mut Map<String, Value>) {
        let _ = (table, body);
    }

    /// Enforce this child's OWN create permission. Default: allow.
    fn check_create(&self, table: &str) -> Result<(), Self::Error> {
        let _ = table;
        Ok(())
    }

    /// Enforce this child's OWN update permission — the upsert path's UPDATE
    /// branch (an item that carries its primary key). Runs before the
    /// ownership read. Default: allow.
    fn check_update(&self, table: &str) -> Result<(), Self::Error> {
        let _ = table;
        Ok(())
    }

    /// Object-scope check for creating this child, run AFTER the FK is injected
    /// so the parent link participates. Default: allow.
    async fn scope_create(
        &self,
        table: &str,
        body: &Map<String, Value>,
    ) -> Result<(), Self::Error> {
        let _ = (table, body);
        Ok(())
    }

    /// Optional row-level scope predicate for updating an existing child on the
    /// upsert path. When `Ok(Some(cond))` is returned, `cond` is ANDed into
    /// both the ownership check `SELECT` and the `UPDATE` WHERE clause in
    /// `upsert_child` so nested child updates cannot bypass the child's own
    /// `owned_by` scope. Default: `Ok(None)`.
    async fn scope_update(&self, table: &str) -> Result<Option<sea_query::Condition>, Self::Error> {
        let _ = table;
        Ok(None)
    }

    /// Apply response-shaping overrides to a written row before it is returned.
    /// Default: no-op.
    fn apply_overrides(&self, table: &str, row: &mut Map<String, Value>) {
        let _ = (table, row);
    }

    /// Natural-key columns declared for idempotent get-or-create on `table`
    /// when referenced as a nested object (forward FK or M2M object item).
    /// An empty slice disables get-or-create for `table`.
    fn lookup_keys(&self, table: &str) -> &[String] {
        let _ = table;
        &[]
    }

    /// Inject any server-owned column (e.g. `owner_field`) onto a nested object
    /// before natural-key lookup or insert. Default: no-op.
    fn inject_owner(&self, table: &str, body: &mut Map<String, Value>) -> Result<(), Self::Error> {
        let _ = (table, body);
        Ok(())
    }

    /// Read-side scope predicate applied to natural-key lookup `SELECT`s so
    /// a caller cannot probe or attach another tenant's/owner's row. Default:
    /// unconstrained (for trusted direct ORM callers).
    async fn lookup_scope(&self, table: &str) -> LookupScope {
        let _ = table;
        LookupScope::Unconstrained
    }
}

/// The no-op gate for non-REST callers (CLI seeders, AI-agent object-graph
/// seeders). No hidden-field stripping, no permission checks, no scope — the
/// caller is trusted. Its error type is [`NestedError`].
pub struct NoGate;

#[async_trait::async_trait]
impl NestedWriteGate for NoGate {
    type Error = NestedError;
}

/// Gate for direct (non-REST) ORM callers that want natural-key get-or-create
/// without HTTP permission/scope checks.
pub struct LookupGate {
    lookups: LookupSpec,
}

impl LookupGate {
    pub fn new(lookups: LookupSpec) -> Self {
        Self { lookups }
    }
}

#[async_trait::async_trait]
impl NestedWriteGate for LookupGate {
    type Error = NestedError;

    fn lookup_keys(&self, table: &str) -> &[String] {
        self.lookups.get(table).map(Vec::as_slice).unwrap_or(&[])
    }
}

/// Write a parent row plus every declared reverse-FK child subtree on the open
/// transaction `tx`, with NO security gating — the direct-caller entry point.
///
/// This is the public unlock behind gaps4 #77: a CLI seeder or agent hands ONE
/// nested JSON document to ONE call and gets the parent + children (+ any M2M
/// junctions carried in each node's body) written atomically. The caller owns
/// the transaction: on success `tx` is left open for the caller to
/// `commit()`; on any error the caller drops `tx` and the DB rolls the whole
/// tree back (no row becomes durable).
///
/// `spec` maps each table to its `(json_field, child_table)` children; `meta`
/// is the parent model; `body` is the nested document (mutated in place as
/// declared child arrays are split out). Returns the parent object with each
/// child array hydrated with the rows just written.
///
/// # Example
///
/// ```ignore
/// let mut tx = umbral::db::begin().await?;
/// let mut spec = NestedSpec::new();
/// spec.insert("author".into(), vec![("posts".into(), "post".into())]);
/// let mut body = /* { "name": "Ada", "posts": [ { "title": "…" } ] } */;
/// let author = write_nested_tree(&spec, &author_meta, &mut body, &mut tx).await?;
/// tx.commit().await?; // nothing is durable until here
/// ```
pub async fn write_nested_tree(
    spec: &NestedSpec,
    meta: &ModelMeta,
    body: &mut Map<String, Value>,
    tx: &mut Transaction,
) -> Result<Map<String, Value>, NestedError> {
    write_nested_tree_gated(&NoGate, spec, meta, body, tx).await
}

/// Direct-caller variant of [`write_nested_tree`] with explicit natural-key
/// lookup specs for idempotent forward-FK and M2M object resolution.
pub async fn write_nested_tree_with_lookups(
    spec: &NestedSpec,
    lookups: LookupSpec,
    meta: &ModelMeta,
    body: &mut Map<String, Value>,
    tx: &mut Transaction,
) -> Result<Map<String, Value>, NestedError> {
    write_nested_tree_gated(&LookupGate::new(lookups), spec, meta, body, tx).await
}

/// Gated variant of [`write_nested_tree`]: the same atomic tree walk, but every
/// child row passes through `gate` (hidden-strip, own create-permission,
/// object-scope, overrides) and the returned error type is the gate's. This is
/// the seam umbral-rest wraps to keep its REST security intact while the walk
/// itself lives here.
pub async fn write_nested_tree_gated<G: NestedWriteGate>(
    gate: &G,
    spec: &NestedSpec,
    meta: &ModelMeta,
    body: &mut Map<String, Value>,
    tx: &mut Transaction,
) -> Result<Map<String, Value>, G::Error> {
    let mut nodes: usize = 0;
    write_nested_tree_gated_with_budget(gate, spec, meta, body, tx, &mut nodes).await
}

/// Same as [`write_nested_tree_gated`] but threads a caller-owned `nodes`
/// counter across multiple trees (e.g. REST `bulk_create` enforcing one
/// batch-wide node budget on a shared transaction).
pub async fn write_nested_tree_gated_with_budget<G: NestedWriteGate>(
    gate: &G,
    spec: &NestedSpec,
    meta: &ModelMeta,
    body: &mut Map<String, Value>,
    tx: &mut Transaction,
    nodes: &mut usize,
) -> Result<Map<String, Value>, G::Error> {
    // Pass 1 (TaskFlow #436): validate the WHOLE tree first — every node's
    // pre-DB field errors, path-keyed, collected together — and refuse before
    // writing a single row if any field is invalid. This is what lets a bad
    // top-level field and a bad nested field surface in ONE response, keyed
    // `contact` and `posts[0].slug`, instead of the parent insert masking the
    // children.
    let mut master: Vec<WriteError> = Vec::new();
    let mut vnodes: usize = *nodes;
    collect_create_tree_errors(
        gate,
        spec,
        meta,
        body,
        "",
        None,
        0,
        &mut vnodes,
        &mut master,
    )
    .await?;
    if !master.is_empty() {
        return Err(NestedError::Write(WriteError::Multiple { errors: master }).into());
    }
    // Pass 2: execute on the tx. Genuine DB-INSERT-level failures (a UNIQUE
    // clash, a coercion) stay fail-fast here and roll the tx back — still
    // path-keyed, because `insert_tree` wraps each node's error with the path.
    write_nested_subtree(gate, spec, meta, body, tx, 0, nodes).await
}

/// Low-level entry that exposes the recursion's `depth` and a shared `nodes`
/// counter, so a caller weaving several subtrees into one larger write (e.g. an
/// UPDATE upserting a mix of existing and new children) can thread ONE
/// tree-wide node budget and the real depth through repeated calls. Most
/// callers want [`write_nested_tree`] / [`write_nested_tree_gated`] instead.
///
/// The subtree ROOT is not charged against `nodes` here (only its descendants
/// are), matching the convention where a caller that already counted the root
/// passes the running total in.
pub async fn write_nested_subtree<G: NestedWriteGate>(
    gate: &G,
    spec: &NestedSpec,
    meta: &ModelMeta,
    body: &mut Map<String, Value>,
    tx: &mut Transaction,
    depth: usize,
    nodes: &mut usize,
) -> Result<Map<String, Value>, G::Error> {
    insert_tree(gate, spec, meta, body, tx, depth, nodes, "").await
}

// =========================================================================
// Pass 1 — tree-wide validation collection (TaskFlow #436).
//
// The execute walk (`insert_tree` / `upsert_child`) writes the parent first
// and then each child on the same tx, `?`-bailing on the FIRST failure. That
// means (a) a bad top-level field masks every nested error (the parent insert
// fails before any child is validated) and (b) sibling children after the
// first bad one are never reported. The response also keyed a child's error
// by its BARE column name (`slug`), so a client couldn't tell WHICH nested
// item failed.
//
// This pass walks the whole tree WITHOUT writing anything, runs the pure /
// pre-DB field validators on every node, and path-prefixes each node's error
// keys (`posts[0].slug`, `posts[0].comments[1].body`). All errors merge into
// one `WriteError::Multiple`, returned before any SQL runs. Only if the tree
// is clean does the execute pass run. DB-INSERT-level failures the pre-DB
// pass cannot see (a UNIQUE clash, a type coercion) stay fail-fast inside the
// execute pass and roll the whole tx back — still path-keyed, because the
// execute pass wraps its per-node error with `WriteError::into_prefixed`.
// =========================================================================

/// The pre-DB field errors for one CREATE node: required / blank / choices /
/// FK-existence / M2M-shape (`validate_on_create`) plus numeric bounds and
/// text-format (the TaskFlow #436 collecting passes). `fk_to_skip` is the
/// child→parent FK the framework injects at write time; the caller never
/// supplies it, so its "required" / bad-value errors here are false positives
/// and are dropped.
/// Strip object-valued forward FKs and object items in M2M arrays from a
/// validation-only clone so Pass 1 does not falsely reject get-or-create
/// objects before Pass 2 resolves them to scalar PKs.
fn body_without_object_relations(
    meta: &ModelMeta,
    body: &Map<String, Value>,
) -> Option<Map<String, Value>> {
    if !has_object_relations(meta, body) {
        return None;
    }
    let mut cloned = body.clone();
    for col in &meta.fields {
        if col.fk_target.is_some() && matches!(cloned.get(&col.name), Some(Value::Object(_))) {
            cloned.remove(&col.name);
        }
    }
    for rel in &meta.m2m_relations {
        if let Some(Value::Array(items)) = cloned.get_mut(&rel.field_name) {
            items.retain(|v| !v.is_object());
        }
    }
    Some(cloned)
}

async fn node_create_errors(
    meta: &ModelMeta,
    body: &Map<String, Value>,
    fk_to_skip: Option<&str>,
) -> Vec<WriteError> {
    let owned = body_without_object_relations(meta, body);
    let check_body = owned.as_ref().unwrap_or(body);
    let mut errs = crate::orm::validation::validate_on_create(meta, check_body).await;
    errs.extend(crate::orm::validation::validate_numeric_bounds(
        meta, check_body,
    ));
    errs.extend(crate::orm::validation::validate_text_format(
        meta, check_body,
    ));
    // Drop required/blank false positives on object-valued forward FKs that
    // Pass 2 will resolve via get-or-create.
    if owned.is_some() {
        let obj_fks: std::collections::HashSet<&str> = meta
            .fields
            .iter()
            .filter(|c| {
                c.fk_target.is_some() && matches!(body.get(&c.name), Some(Value::Object(_)))
            })
            .map(|c| c.name.as_str())
            .collect();
        errs.retain(|e| !obj_fks.iter().any(|fk| error_solely_targets(e, fk)));
    }
    if let Some(fk) = fk_to_skip {
        errs.retain(|e| !error_solely_targets(e, fk));
    }
    errs
}

/// The pre-DB field errors for one UPDATE (upsert) node. Update semantics:
/// `validate_on_update` only flags fields the body EXPLICITLY sent blank
/// (partial-update contract), plus numeric bounds / text-format on whatever
/// the body carries. Ownership / cross-parent (a `NotFound`) stays fail-fast
/// in the execute pass.
async fn node_update_errors(meta: &ModelMeta, body: &Map<String, Value>) -> Vec<WriteError> {
    let owned = body_without_object_relations(meta, body);
    let check_body = owned.as_ref().unwrap_or(body);
    let mut errs = crate::orm::validation::validate_on_update(meta, check_body).await;
    errs.extend(crate::orm::validation::validate_numeric_bounds(
        meta, check_body,
    ));
    errs.extend(crate::orm::validation::validate_text_format(
        meta, check_body,
    ));
    errs
}

/// True when `e` is a single-field validation error keyed solely to `field` —
/// used to drop the framework-injected FK column's false-positive
/// required/blank/FK errors from a child node's validation.
fn error_solely_targets(e: &WriteError, field: &str) -> bool {
    let map = e.field_errors();
    map.len() == 1 && map.contains_key(field)
}

/// Merge one node's raw errors into the tree-wide `master` list, path-keyed.
/// Wrapping through `WriteError::into_prefixed` reuses the flattening +
/// prefixing logic (and preserves any non-field message).
fn push_node_errors(node_errs: Vec<WriteError>, path: &str, master: &mut Vec<WriteError>) {
    if node_errs.is_empty() {
        return;
    }
    if let WriteError::Multiple { errors } =
        (WriteError::Multiple { errors: node_errs }).into_prefixed(path)
    {
        master.extend(errors);
    }
}

/// The path a child array element occupies, e.g. `posts[0]` at the root or
/// `posts[0].comments[1]` deeper — the drill-down key prefix.
fn child_path(parent_path: &str, field: &str, index: usize) -> String {
    if parent_path.is_empty() {
        format!("{field}[{index}]")
    } else {
        format!("{parent_path}.{field}[{index}]")
    }
}

/// Pass 1 for a CREATE tree: collect every node's pre-DB field errors,
/// path-keyed, into `master`. Structural problems (a nested field that isn't
/// an array, a non-object item, an unknown/blocked child table, an ambiguous
/// FK, exceeding depth / the node budget) stay fail-fast as `NestedError` —
/// they are not per-field validation and there is only ever one.
#[allow(clippy::too_many_arguments)]
async fn collect_create_tree_errors<G: NestedWriteGate>(
    gate: &G,
    spec: &NestedSpec,
    meta: &ModelMeta,
    body: &Map<String, Value>,
    path: &str,
    fk_to_skip: Option<&str>,
    depth: usize,
    nodes: &mut usize,
    master: &mut Vec<WriteError>,
) -> Result<(), NestedError> {
    if depth > MAX_NEST_DEPTH {
        return Err(NestedError::MaxDepth(MAX_NEST_DEPTH));
    }
    push_node_errors(
        node_create_errors(meta, body, fk_to_skip).await,
        path,
        master,
    );
    collect_child_errors(gate, spec, meta, body, path, depth, nodes, master, false).await
}

/// Pass 1 for an UPDATE (upsert) tree: the root and every pk-bearing item are
/// validated with update semantics; a pk-less item is a create-subtree and is
/// validated as a CREATE (with the child→parent FK skipped).
#[allow(clippy::too_many_arguments)]
async fn collect_update_tree_errors<G: NestedWriteGate>(
    gate: &G,
    spec: &NestedSpec,
    meta: &ModelMeta,
    body: &Map<String, Value>,
    path: &str,
    depth: usize,
    nodes: &mut usize,
    master: &mut Vec<WriteError>,
) -> Result<(), NestedError> {
    if depth > MAX_NEST_DEPTH {
        return Err(NestedError::MaxDepth(MAX_NEST_DEPTH));
    }
    push_node_errors(node_update_errors(meta, body).await, path, master);
    collect_child_errors(gate, spec, meta, body, path, depth, nodes, master, true).await
}

/// Shape of a declared reverse-FK nested field in a JSON payload.
///
/// - [`Many`](Self::Many): 1:N list (`"blogs": [{ ... }, { ... }]`)
/// - [`One`](Self::One): 1:1 / single reverse-FK object (`"account": { ... }`)
enum NestedShape {
    Many(Vec<Value>),
    One(Box<Value>),
}

impl NestedShape {
    fn is_single(&self) -> bool {
        matches!(self, Self::One(_))
    }

    fn into_vec(self) -> Vec<Value> {
        match self {
            Self::Many(items) => items,
            Self::One(item) => vec![*item],
        }
    }
}

/// Split a declared reverse-FK nested field value out of a body, accepting
/// either a JSON array (1:N) or a single JSON object (1:1).
fn split_nested_value(val: Option<Value>, field: &str) -> Result<Option<NestedShape>, NestedError> {
    match val {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Array(a)) if a.is_empty() => Ok(None),
        Some(Value::Array(a)) => Ok(Some(NestedShape::Many(a))),
        Some(obj @ Value::Object(_)) => Ok(Some(NestedShape::One(Box::new(obj)))),
        Some(_) => Err(NestedError::BadInput(format!(
            "nested field `{field}` must be an object or array"
        ))),
    }
}

fn nested_item_path(parent_path: &str, field: &str, is_single: bool, index: usize) -> String {
    if is_single {
        field_path(parent_path, field)
    } else {
        child_path(parent_path, field, index)
    }
}

/// Shared child-array recursion for both collect passes. Walks each declared
/// nested array; when `is_update` an item carrying its primary key recurses as
/// an update node, otherwise (and always under `is_update == false`) as a
/// create subtree.
#[allow(clippy::too_many_arguments)]
async fn collect_child_errors<G: NestedWriteGate>(
    gate: &G,
    spec: &NestedSpec,
    meta: &ModelMeta,
    body: &Map<String, Value>,
    path: &str,
    depth: usize,
    nodes: &mut usize,
    master: &mut Vec<WriteError>,
    is_update: bool,
) -> Result<(), NestedError> {
    let specs = spec.get(&meta.table).cloned().unwrap_or_default();
    for (field, child_table) in &specs {
        let Some(shape) = split_nested_value(body.get(field).cloned(), field)? else {
            continue;
        };
        let is_single = shape.is_single();
        let items = shape.into_vec();
        let child = resolve_child_meta(gate, child_table)?;
        let fk = child_fk_to(&child, &meta.table)?.to_string();
        let child_pk = pk_column(&child)?.name.clone();
        for (i, item) in items.iter().enumerate() {
            let Value::Object(child_body) = item else {
                return Err(NestedError::BadInput(format!(
                    "items in nested `{field}` must be objects"
                )));
            };
            *nodes += 1;
            if *nodes > gate.max_nodes() {
                return Err(NestedError::MaxNodes(gate.max_nodes()));
            }
            let cpath = nested_item_path(path, field, is_single, i);
            let has_pk = child_body.get(&child_pk).is_some_and(|v| !v.is_null());
            if is_update && has_pk {
                Box::pin(collect_update_tree_errors(
                    gate,
                    spec,
                    &child,
                    child_body,
                    &cpath,
                    depth + 1,
                    nodes,
                    master,
                ))
                .await?;
            } else {
                Box::pin(collect_create_tree_errors(
                    gate,
                    spec,
                    &child,
                    child_body,
                    &cpath,
                    Some(&fk),
                    depth + 1,
                    nodes,
                    master,
                ))
                .await?;
            }
        }
    }
    Ok(())
}

/// Recursively insert a row and every declared child subtree on the open `tx`.
///
/// `path` is this node's drill-down prefix (`""` at the root, `posts[0]` for a
/// child, …). Pass 1 has already caught every pre-DB field error, so the only
/// failures reachable here are DB-INSERT-level (UNIQUE clash, coercion) or
/// infra; a per-node write error is re-keyed under `path` via
/// [`WriteError::into_prefixed`] so a nested UNIQUE clash surfaces as
/// `posts[0].slug`, not a bare `slug`, while the tx rolls back whole.
#[allow(clippy::too_many_arguments)]
async fn insert_tree<G: NestedWriteGate>(
    gate: &G,
    spec: &NestedSpec,
    meta: &ModelMeta,
    body: &mut Map<String, Value>,
    tx: &mut Transaction,
    depth: usize,
    nodes: &mut usize,
    path: &str,
) -> Result<Map<String, Value>, G::Error> {
    if depth > MAX_NEST_DEPTH {
        return Err(NestedError::MaxDepth(MAX_NEST_DEPTH).into());
    }

    // Split THIS table's declared nested arrays/objects out of the body BEFORE
    // the insert, so they're never handed to the row insert as unknown columns.
    let specs = spec.get(&meta.table).cloned().unwrap_or_default();
    let mut pending: Vec<(String, ModelMeta, String, bool, Vec<Value>)> = Vec::new();
    for (field, child_table) in &specs {
        let Some(shape) = split_nested_value(body.remove(field), field)? else {
            continue;
        };
        let is_single = shape.is_single();
        let items = shape.into_vec();
        let child = resolve_child_meta(gate, child_table)?;
        let fk = child_fk_to(&child, &meta.table)?.to_string();
        pending.push((field.clone(), child, fk, is_single, items));
    }

    // Anything array-shaped still in `body` is an undeclared nested relation.
    // Reject it loudly rather than letting the insert silently drop it (the
    // level-2+ silent-data-loss footgun). A scalar array *column* (ArrayField)
    // or an M2M write-through list stays allowed — it maps to a real relation.
    reject_undeclared_nested(meta, body)?;

    // Resolve any forward-FK objects and M2M object items via natural-key
    // get-or-create on the same transaction, attaching the resolved PKs back
    // onto `body` before the row insert runs.
    resolve_object_relations(gate, spec, meta, body, tx, depth, nodes, path).await?;

    // Insert this row on the tx. `insert_json_in_tx` also mirrors any declared
    // M2M relation fields still in `body` into their junction tables on the
    // same tx, so M2M links ride along atomically.
    let mut row = DynQuerySet::for_meta(meta)
        .insert_json_in_tx(body, tx)
        .await
        .map_err(|w| NestedError::from(w.into_prefixed(path)))?;
    let pk_name = pk_column(meta)?.name.clone();
    let pk_value = row.get(&pk_name).cloned().ok_or_else(|| {
        NestedError::BadInput("nested: row has no primary key after insert".into())
    })?;
    gate.apply_overrides(&meta.table, &mut row);

    // Recurse into each declared child array/object.
    for (field, child, fk, is_single, items) in pending {
        let mut created = Vec::with_capacity(items.len());
        for (i, item) in items.into_iter().enumerate() {
            let Value::Object(mut child_body) = item else {
                return Err(NestedError::BadInput(format!(
                    "items in nested `{field}` must be objects"
                ))
                .into());
            };
            // Count this child against the whole-tree budget.
            *nodes += 1;
            if *nodes > gate.max_nodes() {
                return Err(NestedError::MaxNodes(gate.max_nodes()).into());
            }
            // Per-child gating: strip denied fields (BEFORE the FK injection so
            // the FK survives), enforce the child's own create permission,
            // inject the FK from the parent's PK, then object-scope the create.
            gate.strip_hidden(&child.table, &mut child_body);
            gate.check_create(&child.table)?;
            child_body.insert(fk.clone(), pk_value.clone());
            gate.scope_create(&child.table, &child_body).await?;
            // `Box::pin` breaks the otherwise-infinitely-sized async recursion.
            let crow = Box::pin(insert_tree(
                gate,
                spec,
                &child,
                &mut child_body,
                tx,
                depth + 1,
                nodes,
                &nested_item_path(path, &field, is_single, i),
            ))
            .await?;
            created.push(Value::Object(crow));
        }
        if is_single {
            if let Some(one) = created.into_iter().next() {
                row.insert(field, one);
            }
        } else {
            row.insert(field, Value::Array(created));
        }
    }
    Ok(row)
}

/// Resolve a child model's [`ModelMeta`] by table name, scanning every
/// registered plugin's models. A gate may veto the table first (REST enforces
/// exposure/block-list parity here).
fn resolve_child_meta<G: NestedWriteGate>(gate: &G, table: &str) -> Result<ModelMeta, NestedError> {
    if !gate.allow_table(table) {
        return Err(NestedError::BadInput(format!(
            "nested: child table `{table}` is not writable here"
        )));
    }
    for plugin in crate::migrate::registered_plugins() {
        for m in crate::migrate::models_for_plugin(&plugin) {
            if m.table == table {
                return Ok(m);
            }
        }
    }
    Err(NestedError::BadInput(format!(
        "nested: unknown child table `{table}`"
    )))
}

/// The child column whose foreign key targets `parent_table`. Errors when there
/// are zero or multiple such columns (the latter is ambiguous).
pub fn child_fk_to<'a>(child: &'a ModelMeta, parent_table: &str) -> Result<&'a str, NestedError> {
    let mut found: Option<&str> = None;
    for c in &child.fields {
        if c.fk_target.as_deref() == Some(parent_table) {
            if found.is_some() {
                return Err(NestedError::BadInput(format!(
                    "nested: `{}` has multiple FKs to `{}` — ambiguous",
                    child.table, parent_table
                )));
            }
            found = Some(c.name.as_str());
        }
    }
    found.ok_or_else(|| {
        NestedError::BadInput(format!(
            "nested: `{}` has no foreign key to `{}`",
            child.table, parent_table
        ))
    })
}

/// Reject an array-of-values under a key that is neither a column, an M2M
/// relation, nor a declared writable nested relation on this table. Called
/// AFTER the declared nested arrays have been split out of `body`, so anything
/// array-shaped left over is an undeclared nesting attempt that the row insert
/// would otherwise silently drop.
fn reject_undeclared_nested(
    meta: &ModelMeta,
    body: &Map<String, Value>,
) -> Result<(), NestedError> {
    for (key, val) in body {
        if !matches!(val, Value::Array(_)) {
            continue;
        }
        let is_column = meta.fields.iter().any(|c| c.name == *key);
        let is_m2m = meta.m2m_relations.iter().any(|r| r.field_name == *key);
        if !is_column && !is_m2m {
            return Err(NestedError::BadInput(format!(
                "`{key}` on `{}` is not a column, an M2M relation, or a declared writable \
                 nested relation — declare it in the nested spec or remove it from the payload",
                meta.table
            )));
        }
    }
    Ok(())
}

/// The single primary-key column of `meta`, or a [`NestedError`] if none.
fn pk_column(meta: &ModelMeta) -> Result<&Column, NestedError> {
    meta.pk_column().ok_or_else(|| {
        NestedError::BadInput(format!(
            "nested: `{}` has no primary key column",
            meta.table
        ))
    })
}

// ── UPDATE (reconciliation) — gaps4 #91 ────────────────────────────────────
//
// The sibling of the CREATE walk above: update a parent row, then upsert every
// declared nested subtree on the SAME transaction. Lifted out of umbral-rest
// (the update half of #77) so a non-REST caller gets the same atomic
// reconciliation. REST re-supplies its per-child security via the same
// `NestedWriteGate` (now with `check_update`).
//
// **Reconciliation policy — upsert, no implicit deletes.** At every level, a
// nested item carrying the row's primary key UPDATES that row, scoped to its
// parent via the FK so one parent's payload can never mutate another parent's
// child (a cross-parent id is a [`NestedError::NotFound`]). An item WITHOUT the
// pk is CREATED (its whole subtree inserted, via [`insert_tree`]) with its FK
// set to the parent. Rows absent from the payload are left untouched.

/// The parent anchor threaded down one nesting level during an update.
struct NestAnchor<'a> {
    /// Column on the child that FKs back to this parent.
    fk_col: &'a str,
    /// Parent pk as a typed `Value` — set as the child's FK on a CREATE.
    pk_value: &'a Value,
    /// Parent pk as a `String` — scopes an UPDATE's ownership check.
    pk_str: &'a str,
}

/// Update a parent row plus every declared reverse-FK child subtree (upsert) on
/// the open transaction `tx`, with NO security gating — the direct-caller entry
/// point, symmetric with [`write_nested_tree`].
///
/// `pk_name`/`id` identify the parent row to update; `body` is the nested
/// document (mutated in place as declared child arrays are split out). The
/// caller owns the transaction (see [`write_nested_tree`] for the commit/rollback
/// contract). Returns the parent object with each child array hydrated with the
/// rows just upserted.
pub async fn update_nested_tree(
    spec: &NestedSpec,
    meta: &ModelMeta,
    pk_name: &str,
    id: &str,
    body: &mut Map<String, Value>,
    tx: &mut Transaction,
) -> Result<Map<String, Value>, NestedError> {
    update_nested_tree_gated(&NoGate, spec, meta, pk_name, id, body, tx).await
}

/// Direct-caller variant of [`update_nested_tree`] with explicit natural-key
/// lookup specs for idempotent forward-FK and M2M object resolution.
pub async fn update_nested_tree_with_lookups(
    spec: &NestedSpec,
    lookups: LookupSpec,
    meta: &ModelMeta,
    pk_name: &str,
    id: &str,
    body: &mut Map<String, Value>,
    tx: &mut Transaction,
) -> Result<Map<String, Value>, NestedError> {
    update_nested_tree_gated(&LookupGate::new(lookups), spec, meta, pk_name, id, body, tx).await
}

/// Gated variant of [`update_nested_tree`]: the same atomic upsert walk, but
/// every child passes through `gate` (create/update permission, hidden-strip,
/// object-scope on newly-created subtrees, overrides) and the returned error
/// type is the gate's. This is the seam umbral-rest wraps to keep its REST
/// security intact while the reconciliation lives here.
pub async fn update_nested_tree_gated<G: NestedWriteGate>(
    gate: &G,
    spec: &NestedSpec,
    meta: &ModelMeta,
    pk_name: &str,
    id: &str,
    body: &mut Map<String, Value>,
    tx: &mut Transaction,
) -> Result<Map<String, Value>, G::Error> {
    // Pass 1 (TaskFlow #436): validate the whole upsert tree first — path-keyed,
    // collected — and refuse before any write if a field is invalid. Runs on the
    // intact body, BEFORE the nested arrays are split out below.
    let mut master: Vec<WriteError> = Vec::new();
    let mut vnodes: usize = 0;
    collect_update_tree_errors(gate, spec, meta, body, "", 0, &mut vnodes, &mut master).await?;
    if !master.is_empty() {
        return Err(NestedError::Write(WriteError::Multiple { errors: master }).into());
    }

    // Split the parent's declared nested arrays/objects out of the body.
    let specs = spec.get(&meta.table).cloned().unwrap_or_default();
    let mut pending: Vec<(String, ModelMeta, String, bool, Vec<Value>)> = Vec::new();
    for (field, child_table) in &specs {
        let Some(shape) = split_nested_value(body.remove(field), field)? else {
            continue;
        };
        let is_single = shape.is_single();
        let items = shape.into_vec();
        let child = resolve_child_meta(gate, child_table)?;
        let fk = child_fk_to(&child, &meta.table)?.to_string();
        pending.push((field.clone(), child, fk, is_single, items));
    }

    // Anything array-shaped left in `body` is an undeclared nested relation.
    reject_undeclared_nested(meta, body)?;

    let mut nodes: usize = 0;
    // Resolve any forward-FK objects and M2M object items on the parent before
    // running the update.
    resolve_object_relations(gate, spec, meta, body, tx, 0, &mut nodes, "").await?;

    // Update the parent's own columns on the tx. A body with only nested arrays
    // (no scalar columns) is a safe no-op — `update_json_in_tx` returns 0
    // rather than emitting an UPDATE with no SET clause.
    DynQuerySet::for_meta(meta)
        .filter_eq_string(pk_name, id)
        .update_json_in_tx(body, tx)
        .await
        .map_err(|w| NestedError::from(w.into_prefixed("")))?;

    // The parent's typed pk value, read on the tx — used as the FK when
    // CREATING a child (so an i64 FK gets a number, not the stringified id).
    let pk_value = {
        let parent = fetch_one_in_tx(meta, pk_name, id, tx).await?;
        parent
            .get(pk_name)
            .cloned()
            .ok_or_else(|| NestedError::BadInput("nested: parent row has no primary key".into()))?
    };

    // Upsert each child subtree on the same tx, threading ONE tree-wide node
    // budget across every child (H3 spans the whole update, not one subtree).
    let ctx = Upsert { gate, spec };
    let mut results: Vec<(String, bool, Vec<Value>)> = Vec::new();
    for (field, child, fk, is_single, items) in pending {
        let mut upserted = Vec::with_capacity(items.len());
        for (i, item) in items.into_iter().enumerate() {
            let Value::Object(child_body) = item else {
                return Err(NestedError::BadInput(format!(
                    "items in nested `{field}` must be objects"
                ))
                .into());
            };
            let crow = upsert_child(
                &ctx,
                &child,
                child_body,
                &NestAnchor {
                    fk_col: &fk,
                    pk_value: &pk_value,
                    pk_str: id,
                },
                tx,
                1,
                &mut nodes,
                &nested_item_path("", &field, is_single, i),
            )
            .await?;
            upserted.push(Value::Object(crow));
        }
        results.push((field, is_single, upserted));
    }

    // Read the parent back and attach the upserted children (the same shape
    // `write_nested_tree` returns: only the children in the payload, hydrated).
    let mut parent = fetch_one_in_tx(meta, pk_name, id, tx).await?;
    gate.apply_overrides(&meta.table, &mut parent);
    for (field, is_single, children) in results {
        if is_single {
            if let Some(one) = children.into_iter().next() {
                parent.insert(field, one);
            }
        } else {
            parent.insert(field, Value::Array(children));
        }
    }
    Ok(parent)
}

/// Recursively upsert one nested item (and its own subtree) during an update.
///
/// The `anchor` carries the FK column plus the parent pk in both typed form
/// (set as the child's FK on a CREATE) and string form (scopes the ownership
/// check on an UPDATE). An item WITH its primary key UPDATES that row — but only
/// if it belongs to this parent (`FK == parent pk`), else [`NestedError::NotFound`]
/// — then recurses into its own declared nested arrays (upserting grandchildren).
/// An item WITHOUT a pk CREATEs the whole subtree via [`insert_tree`].
/// The invariants threaded unchanged through the upsert recursion (the gate and
/// the full nested spec don't vary level to level) — bundled so the recursive
/// [`upsert_child`] stays within the argument-count budget, mirroring how the
/// REST wrapper bundled the same into its `NestCtx`.
struct Upsert<'a, G: NestedWriteGate> {
    gate: &'a G,
    spec: &'a NestedSpec,
}

#[allow(clippy::too_many_arguments)]
async fn upsert_child<G: NestedWriteGate>(
    ctx: &Upsert<'_, G>,
    meta: &ModelMeta,
    mut body: Map<String, Value>,
    anchor: &NestAnchor<'_>,
    tx: &mut Transaction,
    depth: usize,
    nodes: &mut usize,
    path: &str,
) -> Result<Map<String, Value>, G::Error> {
    let gate = ctx.gate;
    let spec = ctx.spec;
    if depth > MAX_NEST_DEPTH {
        return Err(NestedError::MaxDepth(MAX_NEST_DEPTH).into());
    }
    // Count this child row against the whole-tree cap.
    *nodes += 1;
    if *nodes > gate.max_nodes() {
        return Err(NestedError::MaxNodes(gate.max_nodes()).into());
    }

    let pk_col = pk_column(meta)?.name.clone();
    let supplied_pk = body.get(&pk_col).filter(|v| !v.is_null()).cloned();

    let Some(pk_json) = supplied_pk else {
        // CREATE — strip denied fields + own create permission, set the FK,
        // then insert the whole subtree. `insert_tree` gates the descendants
        // (strip/create/scope) as it recurses; the root gating is here so the
        // create branch matches the top-level create walk.
        gate.strip_hidden(&meta.table, &mut body);
        gate.check_create(&meta.table)?;
        body.insert(anchor.fk_col.to_string(), anchor.pk_value.clone());
        return Box::pin(insert_tree(
            gate, spec, meta, &mut body, tx, depth, nodes, path,
        ))
        .await;
    };

    // UPDATE — enforce this child's own update permission before any read.
    let pk_str = json_pk_to_string(&pk_json).ok_or_else(|| {
        NestedError::BadInput(format!("nested `{}`: invalid primary key", meta.table))
    })?;
    gate.check_update(&meta.table)?;
    let update_scope = gate.scope_update(&meta.table).await?;

    // Ownership gate: the row must exist AND belong to THIS parent (and satisfy
    // the child's own update scope predicate, if any). Checked as an explicit
    // read (not via the update's affected count) so the not-found can name the
    // cross-parent case, and so a body with no scalar columns still verifies
    // ownership before recursing into grandchildren.
    let mut owned_qs = DynQuerySet::for_meta(meta)
        .filter_eq_string(&pk_col, &pk_str)
        .filter_eq_string(anchor.fk_col, anchor.pk_str);
    if let Some(ref cond) = update_scope {
        owned_qs = owned_qs.filter_condition(cond.clone());
    }
    let owned = owned_qs
        .fetch_one_json_in_tx(tx)
        .await
        .map_err(NestedError::from)?;
    if owned.is_none() {
        return Err(NestedError::NotFound(format!(
            "nested `{}`: no row with {} = {} belonging to this parent",
            meta.table, pk_col, pk_str
        ))
        .into());
    }

    // Split this row's own nested arrays/objects out before the scalar update.
    let specs = spec.get(&meta.table).cloned().unwrap_or_default();
    let mut pending: Vec<(String, ModelMeta, String, bool, Vec<Value>)> = Vec::new();
    for (field, gc_table) in &specs {
        let Some(shape) = split_nested_value(body.remove(field), field)? else {
            continue;
        };
        let is_single = shape.is_single();
        let items = shape.into_vec();
        let gc = resolve_child_meta(gate, gc_table)?;
        let gc_fk = child_fk_to(&gc, &meta.table)?.to_string();
        pending.push((field.clone(), gc, gc_fk, is_single, items));
    }

    // The pk is the WHERE key; the FK anchors ownership — never let the payload
    // rewrite either via the SET clause. Then strip the child's hidden/denied
    // fields so a nested UPDATE can't set them either.
    body.remove(&pk_col);
    body.remove(anchor.fk_col);
    gate.strip_hidden(&meta.table, &mut body);
    // Anything array-shaped still here is an undeclared nested relation.
    reject_undeclared_nested(meta, &body)?;
    resolve_object_relations(gate, spec, meta, &mut body, tx, depth, nodes, path).await?;
    let mut update_qs = DynQuerySet::for_meta(meta)
        .filter_eq_string(&pk_col, &pk_str)
        .filter_eq_string(anchor.fk_col, anchor.pk_str);
    if let Some(cond) = update_scope {
        update_qs = update_qs.filter_condition(cond);
    }
    update_qs
        .update_json_in_tx(&body, tx)
        .await
        .map_err(|w| NestedError::from(w.into_prefixed(path)))?;
    let mut row = fetch_one_in_tx(meta, &pk_col, &pk_str, tx).await?;
    let this_pk_value = row
        .get(&pk_col)
        .cloned()
        .ok_or_else(|| NestedError::BadInput("nested: row has no primary key".into()))?;
    gate.apply_overrides(&meta.table, &mut row);

    // Recurse into grandchildren (upsert), scoped to this row.
    for (field, gc, gc_fk, is_single, items) in pending {
        let mut out = Vec::with_capacity(items.len());
        for (i, item) in items.into_iter().enumerate() {
            let Value::Object(gc_body) = item else {
                return Err(NestedError::BadInput(format!(
                    "items in nested `{field}` must be objects"
                ))
                .into());
            };
            let grow = Box::pin(upsert_child(
                ctx,
                &gc,
                gc_body,
                &NestAnchor {
                    fk_col: &gc_fk,
                    pk_value: &this_pk_value,
                    pk_str: &pk_str,
                },
                tx,
                depth + 1,
                nodes,
                &nested_item_path(path, &field, is_single, i),
            ))
            .await?;
            out.push(Value::Object(grow));
        }
        if is_single {
            if let Some(one) = out.into_iter().next() {
                row.insert(field, one);
            }
        } else {
            row.insert(field, Value::Array(out));
        }
    }
    Ok(row)
}

/// Read one row back on the open transaction (so an upsert's response reflects
/// its own uncommitted writes), erroring if it vanished.
async fn fetch_one_in_tx(
    meta: &ModelMeta,
    pk: &str,
    pk_str: &str,
    tx: &mut Transaction,
) -> Result<Map<String, Value>, NestedError> {
    DynQuerySet::for_meta(meta)
        .filter_eq_string(pk, pk_str)
        .fetch_one_json_in_tx(tx)
        .await?
        .ok_or_else(|| {
            NestedError::BadInput("nested: row updated but disappeared on read-back".into())
        })
}

/// Stringify a JSON primary-key value (number or string) for a
/// `filter_eq_string` lookup. Any other JSON shape is not a valid pk.
fn json_pk_to_string(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

// ── Natural-key object resolution (gaps8 #24) ──────────────────────────────

/// Join a field name onto a drill-down path (`""` + `"category"` -> `"category"`,
/// `"posts[0]"` + `"category"` -> `"posts[0].category"`).
fn field_path(parent: &str, field: &str) -> String {
    if parent.is_empty() {
        field.to_string()
    } else {
        format!("{parent}.{field}")
    }
}

/// Resolve any forward-FK object values (`category: { "name": "Meals" }`) and
/// M2M object items (`categories: [1, { "name": "Meals" }]`) in `body` via
/// idempotent natural-key get-or-create on `tx`, replacing them with their
/// resolved scalar primary keys (deduplicating M2M IDs).
#[allow(clippy::too_many_arguments)]
async fn resolve_object_relations<G: NestedWriteGate>(
    gate: &G,
    spec: &NestedSpec,
    meta: &ModelMeta,
    body: &mut Map<String, Value>,
    tx: &mut Transaction,
    depth: usize,
    nodes: &mut usize,
    path: &str,
) -> Result<(), G::Error> {
    // 1. Forward FK columns carrying nested objects.
    let fk_fields: Vec<(String, String)> = meta
        .fields
        .iter()
        .filter_map(|c| {
            let target = c.fk_target.as_ref()?;
            if matches!(body.get(&c.name), Some(Value::Object(_))) {
                Some((c.name.clone(), target.clone()))
            } else {
                None
            }
        })
        .collect();
    for (col_name, target_table) in fk_fields {
        let Some(Value::Object(mut obj)) = body.remove(&col_name) else {
            continue;
        };
        let target = resolve_child_meta(gate, &target_table)?;
        let fpath = field_path(path, &col_name);
        let pk_val = Box::pin(get_or_create_object_in_tx(
            gate,
            spec,
            &target,
            &mut obj,
            tx,
            depth + 1,
            nodes,
            &fpath,
        ))
        .await?;
        body.insert(col_name, pk_val);
    }

    // 2. M2M relations whose array carries at least one object item.
    let m2m_fields: Vec<(String, String)> = meta
        .m2m_relations
        .iter()
        .filter_map(|r| {
            let has_obj = matches!(
                body.get(&r.field_name),
                Some(Value::Array(items)) if items.iter().any(Value::is_object)
            );
            has_obj.then(|| (r.field_name.clone(), r.target_table.clone()))
        })
        .collect();
    for (field_name, target_table) in m2m_fields {
        let Some(Value::Array(items)) = body.remove(&field_name) else {
            continue;
        };
        let target = resolve_child_meta(gate, &target_table)?;
        let mut resolved: Vec<Value> = Vec::with_capacity(items.len());
        let mut seen = std::collections::HashSet::<String>::new();
        for (i, item) in items.into_iter().enumerate() {
            let pk_val = match item {
                Value::Null => continue,
                Value::Object(mut obj) => {
                    let ipath = child_path(path, &field_name, i);
                    Box::pin(get_or_create_object_in_tx(
                        gate,
                        spec,
                        &target,
                        &mut obj,
                        tx,
                        depth + 1,
                        nodes,
                        &ipath,
                    ))
                    .await?
                }
                scalar => scalar,
            };
            let dedup_key = json_pk_to_string(&pk_val)
                .unwrap_or_else(|| serde_json::to_string(&pk_val).unwrap_or_default());
            if seen.insert(dedup_key) {
                resolved.push(pk_val);
            }
        }
        body.insert(field_name, Value::Array(resolved));
    }

    Ok(())
}

/// Look up `target` by its gate-declared natural key (inside `tx`, respecting
/// `lookup_scope`), reusing its PK on hit or inserting it atomically on miss
/// (with a savepoint retry on concurrent `UniqueViolation`).
#[allow(clippy::too_many_arguments)]
async fn get_or_create_object_in_tx<G: NestedWriteGate>(
    gate: &G,
    spec: &NestedSpec,
    target: &ModelMeta,
    obj: &mut Map<String, Value>,
    tx: &mut Transaction,
    depth: usize,
    nodes: &mut usize,
    path: &str,
) -> Result<Value, G::Error> {
    if depth > MAX_NEST_DEPTH {
        return Err(NestedError::MaxDepth(MAX_NEST_DEPTH).into());
    }
    *nodes += 1;
    if *nodes > gate.max_nodes() {
        return Err(NestedError::MaxNodes(gate.max_nodes()).into());
    }

    let lookup_cols = gate.lookup_keys(&target.table).to_vec();
    if lookup_cols.is_empty() {
        return Err(NestedError::BadInput(format!(
            "nested `{}`: object get-or-create requires declared lookup_by keys — \
             pass a primary key id or opt in with `ResourceConfig::for_::<...>().lookup_by(...)`",
            target.table
        ))
        .into());
    }
    for col_name in &lookup_cols {
        if crate::orm::secrets::is_hard_denied_field(col_name) {
            return Err(NestedError::BadInput(format!(
                "nested `{}`: lookup column `{col_name}` is not allowed",
                target.table
            ))
            .into());
        }
        let Some(col) = target.fields.iter().find(|c| c.name == *col_name) else {
            return Err(NestedError::BadInput(format!(
                "nested `{}`: unknown lookup column `{col_name}`",
                target.table
            ))
            .into());
        };
        if crate::orm::secrets::is_secret_column(col) {
            return Err(NestedError::BadInput(format!(
                "nested `{}`: secret column `{col_name}` cannot be a lookup key",
                target.table
            ))
            .into());
        }
    }

    // Security hygiene before lookup or insert: strip hidden/denied fields,
    // inject server-owned columns, and derive `slug_from` so `{ "name": "Meals" }`
    // matches an existing `slug = "meals"` row.
    gate.strip_hidden(&target.table, obj);
    gate.inject_owner(&target.table, obj)?;
    crate::orm::write::apply_slug_from(&target.fields, obj, false);

    // Split declared reverse-FK child arrays/objects out BEFORE checking/inserting the
    // target row (so a lookup hit never tries to pass them as unknown columns,
    // and a lookup miss writes them atomically beneath the new row).
    let child_specs = spec.get(&target.table).cloned().unwrap_or_default();
    let mut pending_children: Vec<(String, ModelMeta, String, bool, Vec<Value>)> = Vec::new();
    for (field, child_table) in &child_specs {
        let Some(shape) = split_nested_value(obj.remove(field), field)? else {
            continue;
        };
        let is_single = shape.is_single();
        let items = shape.into_vec();
        let child = resolve_child_meta(gate, child_table)?;
        let fk = child_fk_to(&child, &target.table)?.to_string();
        pending_children.push((field.clone(), child, fk, is_single, items));
    }

    reject_undeclared_nested(target, obj)?;

    // Resolve any forward-FK / M2M objects nested INSIDE this target object
    // before building the lookup predicate (supports composite keys containing FKs
    // as well as deeply nested object graphs).
    resolve_object_relations(gate, spec, target, obj, tx, depth, nodes, path).await?;

    // Extract typed lookup values after slug_from + owner injection + nested FK resolution.
    let mut criteria: Vec<(&Column, Value)> = Vec::with_capacity(lookup_cols.len());
    for col_name in &lookup_cols {
        let col = target
            .fields
            .iter()
            .find(|c| c.name == *col_name)
            .expect("validated above");
        let Some(val) = obj.get(col_name).filter(|v| !v.is_null()) else {
            return Err(NestedError::BadInput(format!(
                "nested `{}`: missing required lookup key `{col_name}`",
                target.table
            ))
            .into());
        };
        criteria.push((col, val.clone()));
    }

    // 1. Scoped lookup inside the open transaction.
    let scope = gate.lookup_scope(&target.table).await;
    if let Some(existing_pk) = query_lookup_pk_in_tx(target, &criteria, &scope, tx).await? {
        return Ok(existing_pk);
    }

    // 2. Miss: enforce target table's create permission and create object-scope,
    //    then insert guarded by a savepoint so a concurrent UniqueViolation can
    //    roll back just the INSERT and re-read inside the same scope.
    gate.check_create(&target.table)?;
    gate.scope_create(&target.table, obj).await?;

    const SAVEPOINT: &str = "umbral_nested_goc";
    exec_tx_sql(tx, format!("SAVEPOINT {SAVEPOINT}")).await?;
    let insert_res = DynQuerySet::for_meta(target)
        .insert_json_in_tx(obj, tx)
        .await;
    let created_row = match insert_res {
        Ok(row) => {
            exec_tx_sql(tx, format!("RELEASE SAVEPOINT {SAVEPOINT}")).await?;
            row
        }
        Err(w) => {
            let is_unique = matches!(&w, WriteError::UniqueViolation { .. });
            exec_tx_sql(tx, format!("ROLLBACK TO SAVEPOINT {SAVEPOINT}")).await?;
            exec_tx_sql(tx, format!("RELEASE SAVEPOINT {SAVEPOINT}")).await?;
            if is_unique {
                // Concurrent race winner — re-read under the SAME scope. If the
                // conflicting row belongs to another tenant, lookup returns None
                // and we surface the UniqueViolation rather than attaching it.
                if let Some(winner_pk) =
                    query_lookup_pk_in_tx(target, &criteria, &scope, tx).await?
                {
                    return Ok(winner_pk);
                }
            }
            return Err(NestedError::from(w.into_prefixed(path)).into());
        }
    };

    let pk_col_name = pk_column(target)?.name.clone();
    let new_pk = created_row.get(&pk_col_name).cloned().ok_or_else(|| {
        NestedError::BadInput(format!(
            "nested `{}`: row has no primary key after insert",
            target.table
        ))
    })?;

    // Write any reverse-FK child arrays/objects that accompanied this newly created row.
    // When the child table itself opts into `lookup_by`, route through
    // `get_or_create_object_in_tx` so pre-existing child rows (e.g. self-ref
    // categories like "Budgeting") are reused instead of colliding on UNIQUE.
    for (field, child, fk, is_single, items) in pending_children {
        for (i, item) in items.into_iter().enumerate() {
            let Value::Object(mut child_body) = item else {
                return Err(NestedError::BadInput(format!(
                    "items in nested `{field}` must be objects"
                ))
                .into());
            };
            let ipath = nested_item_path(path, &field, is_single, i);
            child_body.insert(fk.clone(), new_pk.clone());
            if !gate.lookup_keys(&child.table).is_empty() {
                let _ = Box::pin(get_or_create_object_in_tx(
                    gate,
                    spec,
                    &child,
                    &mut child_body,
                    tx,
                    depth + 1,
                    nodes,
                    &ipath,
                ))
                .await?;
            } else {
                *nodes += 1;
                if *nodes > gate.max_nodes() {
                    return Err(NestedError::MaxNodes(gate.max_nodes()).into());
                }
                gate.strip_hidden(&child.table, &mut child_body);
                gate.check_create(&child.table)?;
                gate.scope_create(&child.table, &child_body).await?;
                let _ = Box::pin(insert_tree(
                    gate,
                    spec,
                    &child,
                    &mut child_body,
                    tx,
                    depth + 1,
                    nodes,
                    &ipath,
                ))
                .await?;
            }
        }
    }

    Ok(new_pk)
}

/// Run a plain control statement (SAVEPOINT / RELEASE / ROLLBACK TO) on `tx`.
async fn exec_tx_sql(tx: &mut Transaction, sql: String) -> Result<(), NestedError> {
    match tx.backend_name() {
        "sqlite" => {
            let inner = tx.as_sqlite_mut().expect("sqlite backend_name");
            sqlx::query(sqlx::AssertSqlSafe(sql))
                .execute(&mut **inner)
                .await
                .map_err(|e| NestedError::Write(WriteError::Sqlx(e)))?;
        }
        _ => {
            let inner = tx.as_pg_mut().expect("postgres backend_name");
            sqlx::query(sqlx::AssertSqlSafe(sql))
                .execute(&mut **inner)
                .await
                .map_err(|e| NestedError::Write(WriteError::Sqlx(e)))?;
        }
    }
    Ok(())
}

/// Query `target`'s primary key matching `criteria` AND `scope` on `tx`.
async fn query_lookup_pk_in_tx(
    target: &ModelMeta,
    criteria: &[(&Column, Value)],
    scope: &LookupScope,
    tx: &mut Transaction,
) -> Result<Option<Value>, NestedError> {
    use sea_query::{Alias, Expr, PostgresQueryBuilder, Query, SqliteQueryBuilder};
    use sea_query_sqlx::SqlxBinder;

    if matches!(scope, LookupScope::DenyAll) {
        return Ok(None);
    }
    let pk = pk_column(target)?;
    let mut q = Query::select();
    q.from(crate::db::router::schema_qualified_table(&target.table))
        .column(Alias::new(&pk.name))
        .limit(1);
    for (col, val) in criteria {
        let sea_val = crate::orm::write::json_to_sea_value(col.ty, val, false, &col.name, None)
            .map_err(NestedError::Write)?;
        q.and_where(Expr::col(Alias::new(&col.name)).eq(sea_val));
    }
    if let LookupScope::Filter(cond) = scope {
        q.cond_where(cond.clone());
    }

    match tx.backend_name() {
        "sqlite" => {
            let inner = tx.as_sqlite_mut().expect("sqlite backend_name");
            let (sql, vals) = q.build_sqlx(SqliteQueryBuilder);
            let row = sqlx::query_with(sqlx::AssertSqlSafe(sql.as_str()), vals)
                .fetch_optional(&mut **inner)
                .await
                .map_err(|e| NestedError::Write(WriteError::Sqlx(e)))?;
            Ok(row.map(|r| decode_pk_value_sqlite(&r, pk)))
        }
        _ => {
            let inner = tx.as_pg_mut().expect("postgres backend_name");
            let (sql, vals) = q.build_sqlx(PostgresQueryBuilder);
            let row = sqlx::query_with(sqlx::AssertSqlSafe(sql), vals)
                .fetch_optional(&mut **inner)
                .await
                .map_err(|e| NestedError::Write(WriteError::Sqlx(e)))?;
            Ok(row.map(|r| decode_pk_value_pg(&r, pk)))
        }
    }
}

fn decode_pk_value_sqlite(row: &sqlx::sqlite::SqliteRow, pk: &Column) -> Value {
    use crate::orm::model::SqlType;
    use sqlx::Row;
    match pk.ty {
        SqlType::Integer | SqlType::BigInt | SqlType::SmallInt => row
            .try_get::<i64, _>(0)
            .map(|n| Value::Number(n.into()))
            .unwrap_or(Value::Null),
        _ => row
            .try_get::<String, _>(0)
            .map(Value::String)
            .unwrap_or(Value::Null),
    }
}

fn decode_pk_value_pg(row: &sqlx::postgres::PgRow, pk: &Column) -> Value {
    use crate::orm::model::SqlType;
    use sqlx::Row;
    match pk.ty {
        SqlType::BigInt => row
            .try_get::<i64, _>(0)
            .map(|n| Value::Number(n.into()))
            .unwrap_or(Value::Null),
        SqlType::Integer => row
            .try_get::<i32, _>(0)
            .map(|n| Value::Number(n.into()))
            .unwrap_or(Value::Null),
        SqlType::SmallInt => row
            .try_get::<i16, _>(0)
            .map(|n| Value::Number(n.into()))
            .unwrap_or(Value::Null),
        _ => row
            .try_get::<String, _>(0)
            .map(Value::String)
            .unwrap_or(Value::Null),
    }
}
