//! `QuerySet<T>` and `Manager<T>`: chainable lazy SQL builder + entry
//! point.
//!
//! `T::objects()` returns a `Manager<T>`; chaining `.filter` / `.order_by`
//! / `.limit` / etc. on it (or on a `QuerySet<T>` directly) yields a new
//! `QuerySet<T>`. Terminals (`.fetch`, `.first`, `.count`, `.exists`)
//! await an async DB roundtrip via the ambient or explicit pool.
//!
//! At M1 the surface is intentionally narrow per
//! `docs/specs/03-orm-querysets.md`: filter / order_by / limit / offset
//! for chaining, and fetch / first / count / exists for terminals. No
//! exclude / distinct / values / annotate / aggregate / update / delete
//! yet — those land as later milestones surface real need.
//!
//! M2 lifted the terminals and the `Manager` delegation onto a generic
//! `T: Model` bound. The table name comes from `T::TABLE`, the SELECT
//! column list from `T::FIELDS`, and row materialisation from the
//! `FromRow` bound the terminals carry. M3 generates the `Model` impl
//! from `#[derive(Model)]`.
//!
//! ## Phase 2.5 — backend-agnostic terminals
//!
//! Through Phase 2 the QuerySet stored a `SqlitePool` and built every
//! query with sea-query's `SqliteQueryBuilder`. Phase 2.5 widens that:
//! the explicit-pool slot is `Option<DbPool>`, `.on(&SqlitePool)` keeps
//! working unchanged, and a new `.on_pg(&PgPool)` registers a Postgres
//! pool. The terminal methods dispatch on the resolved pool variant —
//! SQLite path uses `SqliteQueryBuilder` + a `SqlitePool` executor;
//! Postgres path uses `PostgresQueryBuilder` + a `PgPool` executor.
//!
//! The row-materialization bound on each terminal is the conjunction
//! of both backends' `FromRow` impls. `#[derive(sqlx::FromRow)]` emits
//! a generic-over-`R` impl, so a user struct with standard field
//! types satisfies both bounds without any per-backend ceremony.

mod aggregate_path;
mod backend_pg;
mod backend_sqlite;
mod errors;
pub(crate) mod hydration;
mod prefetch_map;
pub(crate) mod relation_filter;
pub(crate) mod relation_resolve;
mod tx;
mod write_helpers;

pub use errors::{GetError, TryForEachError};
use hydration::{hydrate_prefetch_related, hydrate_select_related};
pub use prefetch_map::{PrefetchMapQuery, Prefetched};
pub use tx::QuerySetTx;
use write_helpers::{
    build_insert_many_for, build_insert_one_for, fk_pk_hint, pk_field, serialize_to_map,
};

use std::collections::HashMap;
use std::marker::PhantomData;

use sea_query::{
    Alias, Expr, ExprTrait, Func, Order, PostgresQueryBuilder, Query, SqliteQueryBuilder,
};
use sea_query_sqlx::SqlxBinder;
use serde_json::Value as JsonValue;

use crate::db::DbPool;
use crate::orm::{FExpr, HydrateRelated, Model, OrderExpr, Predicate};
use umbral_casing::to_snake_case;

/// Entry point for queries on a model.
///
/// `Manager<T>` wraps a freshly-constructed `QuerySet<T>` and exposes
/// the same chainable surface. The user never constructs one directly;
/// `Post::objects()` is the only door.
pub struct Manager<T> {
    _phantom: PhantomData<T>,
    /// Per-Manager override for the `atomic_transactions` builder
    /// default. `None` = inherit the global default; `Some(true)` =
    /// wrap subsequent writes in a transaction; `Some(false)` =
    /// explicitly opt out. Propagates into the QuerySet `queryset()`
    /// constructs.
    atomic: Option<bool>,
}

impl<T> Manager<T> {
    pub(crate) fn new() -> Self {
        Self {
            _phantom: PhantomData,
            atomic: None,
        }
    }

    /// Wrap every write terminal that hangs off this Manager in a
    /// transaction. Equivalent to calling `.atomic()` on each
    /// QuerySet derived from it. Per-call `.non_atomic()` overrides.
    pub fn atomic(mut self) -> Self {
        self.atomic = Some(true);
        self
    }

    /// Opt this Manager (and every QuerySet derived from it) out of
    /// the global `App::builder().atomic_transactions(true)` default.
    pub fn non_atomic(mut self) -> Self {
        self.atomic = Some(false);
        self
    }
}

impl<T> Default for Manager<T> {
    fn default() -> Self {
        Self::new()
    }
}

/// SQL join flavor recorded per `join_related` hop. `None` in a
/// `JoinReq` means "infer from FK nullability" (gap 4c); an explicit
/// `left_/inner_/right_join_related` records `Some(..)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JoinKind {
    Inner,
    Left,
    Right,
}

/// One requested eager-join: a dotted relation path (`"plugin__author"`)
/// plus the join type to apply to the LAST hop. `kind: None` means
/// auto-infer per-hop from FK nullability (INNER for NOT NULL, LEFT for
/// nullable), the default. The explicit methods pin `Some(..)`.
#[derive(Debug, Clone)]
pub(crate) struct JoinReq {
    pub(crate) path: String,
    pub(crate) kind: Option<JoinKind>,
}

/// An explicit model-to-model JOIN installed via [`QuerySet::join_model`]
/// (gaps6 #28). Applied inside `build_query_for` so `filter`, `aggregate`,
/// `annotate`, `group_count_by`, `group_count_where_by`, and `to_sql` all
/// share the same joined statement.
#[derive(Clone)]
pub(crate) struct ModelJoin {
    pub(crate) kind: JoinKind,
    pub(crate) base_table: &'static str,
    pub(crate) target_table: &'static str,
    pub(crate) local_col: String,
    pub(crate) foreign_col: String,
    pub(crate) extra_on: Option<sea_query::SimpleExpr>,
    pub(crate) extra_on_sqlite: Option<sea_query::SimpleExpr>,
}

/// A lazy, chainable SQL query.
///
/// Carries a sea-query `SelectStatement` plus pool-resolution state.
/// Nothing is sent to the database until a terminal method is awaited.
/// Cloning is cheap (the `SelectStatement` clones in O(query size)).
pub struct QuerySet<T> {
    /// The base SelectStatement — FROM, columns, joins, group-by,
    /// order-by, limit, offset. Filters are NOT applied here; they
    /// accumulate on [`Self::predicates`] and get woven in at
    /// terminal time, so per-backend predicate variants (Phase
    /// 4.2.2) can pick the right SimpleExpr based on the resolved
    /// pool.
    pub(crate) query: sea_query::SelectStatement,
    /// Accumulated filter predicates. Each one renders to either its
    /// default `cond` (for Postgres) or its `cond_sqlite` override
    /// (for SQLite, if set) at terminal time.
    pub(crate) predicates: Vec<Predicate<T>>,
    pub(crate) explicit_pool: Option<DbPool>,
    /// FK field names requested for eager loading via `select_related`.
    /// After the main query returns rows, a batch `IN (...)` query
    /// fetches the related rows for each named field and calls
    /// `HydrateRelated::hydrate_fk` to populate `ForeignKey.resolved`.
    pub(crate) select_related: Vec<String>,
    /// M2M field names requested for eager loading via
    /// `prefetch_related`. After the main query, one batched JOIN
    /// against the junction + child table fetches every related row
    /// for every parent in a single round-trip; each parent's
    /// `M2M.resolved` slot is populated via
    /// `HydrateRelated::set_m2m_resolved_json`. Gap #19.
    pub(crate) prefetch_related: Vec<String>,
    /// BUG-8: `#[umbral(ordering = [...])]` lowers to a default ORDER
    /// BY applied at terminal time when the caller didn't supply an
    /// explicit `.order_by(...)`. The semantics: explicit calls REPLACE
    /// the default rather than appending to it.
    pub(crate) default_ordering: Vec<(&'static str, bool)>,
    /// Set to `true` the first time `.order_by(...)` is called; when
    /// `false`, `build_query_for` applies `default_ordering`.
    pub(crate) explicit_order: bool,
    /// Heavy-relations epic Task 3 review (merge-gating fix) — the SAME
    /// `(column, desc)` pairs `.order_by(...)` already bakes eagerly into
    /// `self.query` (so ordinary reads are unaffected), retained here TOO
    /// so `build_query_for`'s `filter_annotation` wrap can re-apply them to
    /// the OUTER (post-filter) statement. Without this, an explicit
    /// `.order_by(...)` combined with `filter_annotation` would be trapped
    /// inside the derived table — a subquery's `ORDER BY` is not
    /// guaranteed by Postgres to be honored by the enclosing query, so the
    /// final result could come back in the wrong order (or, combined with
    /// an outer `LIMIT`, the wrong ROWS entirely).
    pub(crate) explicit_orders: Vec<OrderExpr<T>>,
    /// Per-QuerySet override for the `atomic_transactions` builder
    /// default. `None` = inherit the global default via
    /// [`crate::db::atomic_default`]; `Some(true)` = wrap this
    /// QuerySet's write terminal in a transaction; `Some(false)` =
    /// explicitly opt out.
    pub(crate) atomic: Option<bool>,
    /// Feature #72 — soft-delete state. Snapshotted from
    /// `T::SOFT_DELETE` when the QuerySet is constructed from a
    /// Manager (the no-bounds `QuerySet::new` constructor leaves
    /// this `false` so hand-built QuerySets stay opt-out by
    /// default).
    pub(crate) soft_delete_active: bool,
    /// True when the caller opted back into soft-deleted rows via
    /// `.with_deleted()`. Skips the auto `WHERE deleted_at IS NULL`
    /// injection.
    pub(crate) with_deleted: bool,
    /// True when the caller wants ONLY soft-deleted rows via
    /// `.only_deleted()`. Inverts the auto-filter to
    /// `WHERE deleted_at IS NOT NULL`.
    pub(crate) only_deleted: bool,
    /// True when the caller asked for a real DELETE via
    /// `.hard_delete()` — bypasses the soft-delete rewrite that
    /// would normally turn `delete()` into an UPDATE.
    pub(crate) hard_delete: bool,
    /// Gap #111 — column projection set by [`Self::only`]. When
    /// `Some`, [`Self::to_sql`] / [`Self::to_sql_pg`] swap the
    /// SELECT list for just these columns, and the typed terminals
    /// (`fetch` / `first` / `get`) refuse to run with a clear error
    /// pointing the caller at [`Self::values`] (FromRow can't
    /// hydrate `T` from a partial-column row). `None` keeps the
    /// pre-#111 behaviour (full SELECT).
    pub(crate) only_cols: Option<Vec<String>>,
    /// FK field names requested for JOIN-based prefetch via
    /// [`Self::join_related`]. Distinct from `select_related`:
    /// `join_related` weaves `LEFT JOIN <related_table>` into the
    /// main SELECT (with aliased columns `<field>__<col>`) so one
    /// round-trip pulls parent + related rows together. The existing
    /// `select_related` path keeps its "batched-IN-followup-query"
    /// shape — both are valid; this one wins when round-trip count
    /// matters more than the per-row column overhead.
    pub(crate) join_related: Vec<JoinReq>,
    /// Explicit model-to-model JOINs added via [`Self::join_model`] (gaps6 #28).
    pub(crate) extra_joins: Vec<ModelJoin>,
    /// Related-aggregate annotations added via
    /// [`Self::annotate_related`] / [`Self::annotate_count`]. Applied
    /// inside `build_query_for`, so EVERY terminal and introspection
    /// path — `fetch_annotated`, `explain`, `to_sql`, `to_sql_pg` —
    /// sees the same correlated subqueries. That's the
    /// `annotate()` contract: an annotation is query-builder state,
    /// not a side query.
    pub(crate) annotations: Vec<RelatedAnnotation>,
    /// gaps3 #29 — `ORDER BY <annotation alias>`. Kept separate from
    /// `order_by`, which is typed against the model's own columns and so cannot
    /// name a computed alias.
    pub(crate) annotation_order: Vec<(String, bool)>,
    /// Heavy-relations epic Task 3 — `filter_annotation(alias, op, value)`: a
    /// portable HAVING stand-in over an annotation alias (an annotation is a
    /// SELECT-list expression, not a real column, so it can't go in a plain
    /// `WHERE`). Applied by wrapping the whole built statement as a derived
    /// table ONCE, at the end of `build_query_for` — never re-emitted per
    /// row. Multiple calls AND together, mirroring `.filter()`'s semantics.
    pub(crate) annotation_filters: Vec<(String, crate::orm::Cmp, sea_query::Value)>,
    /// audit_2 plugin-storage-tasks #6 — when `true`, a read terminal appends
    /// `FOR UPDATE SKIP LOCKED` (Postgres only). Lets N contending workers each
    /// claim a DIFFERENT row instead of all piling onto the same head row and
    /// serializing on its lock. A no-op on SQLite (no such clause; its
    /// single-writer model needs none). Set via [`Self::for_update_skip_locked`].
    pub(crate) for_update_skip_locked: bool,
    /// gaps4 #27: the caller-supplied `.limit(n)`, tracked separately from the
    /// sea-query statement (which doesn't expose reading its own LIMIT back).
    /// `try_for_each` needs it: without it, chunked iteration overwrote the
    /// statement's LIMIT with its own paging value and silently walked the
    /// whole table for a caller who had bounded the scan.
    pub(crate) user_limit: Option<u64>,
    /// A caller-supplied `.offset(n)`, tracked separately from `self.query`
    /// because sea-query won't hand its OFFSET back — `try_for_each` needs it
    /// to start paging from the requested row instead of 0.
    pub(crate) user_offset: Option<u64>,
    /// A general-purpose poison: a `QuerySet` built in a shape a builder
    /// couldn't reject at construction time (the builder is infallible so
    /// chains stay ergonomic), recorded here so every fallible terminal —
    /// `fetch`/`count`/`explain`/`fetch_annotated`/`values`/`aggregate`/
    /// `delete`/`update_expr`/`update_values`/`try_for_each`, and the
    /// `first`/`get`/`exists`/`earliest`/`latest`/`in_bulk` siblings that
    /// delegate to `fetch` — reports it loudly instead of silently running
    /// a wrong or nonsensical query. Review round 2: a poisoned QuerySet
    /// (e.g. `to_many_hop`'s deep-chain branch, which carries NO scoping
    /// predicate) reaching an unchecked write terminal would otherwise
    /// mass-delete or mass-update the whole table — every terminal that
    /// runs its own query must gate on this, not just the read ones.
    /// Mirrors the same "poison now, fail at the terminal" shape
    /// `RelatedAnnotation::resolved` already uses for unknown
    /// `annotate_related` relation names — this is the QuerySet-wide
    /// sibling for shapes that aren't annotation-specific.
    /// `check_annotations` (despite the name, predating this field)
    /// is where both poisons are surfaced.
    pub(crate) poison: Option<String>,
    /// Phase 1 Task 4 — leaf-DISTINCT state for a QuerySet produced by a
    /// deep to-many relation chain (`resolve_leaf_queryset`). `Some((table,
    /// pk_col))` means the traversal JOINs multiply the leaf rows, so the
    /// terminal must dedupe by the leaf PK: `build_query_for` applies
    /// `SELECT DISTINCT`, and `count()` uses `COUNT(DISTINCT <table>.<pk>)`.
    /// `.with_duplicates()` clears it to expose the raw JOIN multiplicity.
    /// `None` for every ordinary QuerySet (no crossing-to-many traversal).
    pub(crate) leaf_distinct: Option<(String, String)>,
    /// Phase 1 Task 4 — the in-memory relation path this QuerySet was built
    /// from, when it came out of a to-many relation accessor
    /// (`to_many_hop`). Carrying it lets a SECOND relation hop extend the
    /// chain (`to_many_hop`/`to_one_hop` accept a `QuerySet` as a
    /// `RelationSource`), which is how a deep to-many chain
    /// (`dev.software_groups().software()`) is composed before the Task-5
    /// derive lands. `None` for an ordinary `T::objects()` QuerySet.
    pub(crate) rel_path: Option<crate::orm::relation::RelPath>,
    /// Heavy-relations epic, Task 2b — the prefetched, UNFILTERED row set a
    /// to-many relation accessor (`blog.categories()` / `post.comment_set()`)
    /// attaches via [`Self::__with_prefetched`] when the backing
    /// `M2M`/`ReverseSet` field's `.prefetch_related(...)` cache was
    /// populated. `Some(rows)` means the read terminals (`fetch`/`count`/
    /// `first`/`exists`) serve `rows` directly with zero further queries;
    /// `None` (the default for every OTHER QuerySet, including every
    /// `T::objects()`-rooted one) means the normal query path runs.
    ///
    /// **Invariant every builder method must uphold**: this slot holds
    /// EXACTLY what a fresh, unfiltered query would return — same rows,
    /// same order. Any method that could narrow, reorder, or otherwise
    /// change the row set (`filter`/`exclude`/`order_by`/`limit`/`offset`/
    /// `distinct`/`only`/`with_deleted`/`only_deleted`/`select_related`/
    /// `join_related`/`prefetch_related`/`annotate_related` and siblings/
    /// `union`/`intersect`/`except`, and the pool overrides `on`/`on_pg`)
    /// clears this slot back to `None` so the next terminal re-queries
    /// instead of serving a stale or wrongly-scoped cache. Fail-safe design:
    /// clearing too eagerly costs an extra query; clearing too rarely would
    /// return wrong data, so every builder that isn't OBVIOUSLY inert on the
    /// read shape (`atomic`/`non_atomic`/`on_tx`/`poisoned`) clears it.
    ///
    /// Deliberately dropped (not cloned) by `Clone` below — see that impl's
    /// comment — and read via move (`Option::take`) rather than `.clone()` in
    /// the terminals, so this field imposes NO `T: Clone` bound anywhere on
    /// `QuerySet<T>` itself. Only the codegen call site that BUILDS the Vec
    /// (`__resolved_many()` → `.to_vec()` on the relation's target model)
    /// needs `Target: Clone` — already the project-wide convention for every
    /// `#[derive(Model)]` struct that participates in a relation.
    pub(crate) prefetched: Option<Vec<T>>,
    _phantom: PhantomData<T>,
}

// Manual `Clone` — NOT `#[derive(Clone)]`, because the derive would force a
// spurious `T: Clone` bound (every field is `T`-independent or carries its
// own `T`-free `Clone`: `Predicate<T>` has a manual `impl<T> Clone`, and
// `PhantomData<T>` clones for any `T`). The doc comment above already
// promised cheap cloning; this is what makes `Paginator` (and any
// requery-without-consume caller) slice the same query per page.
//
// `prefetched` (Task 2b) is deliberately DROPPED on clone rather than
// cloned: propagating it would force a `T: Clone` bound onto this impl,
// which — unlike `Relation<T>`'s equivalent bound (confined to FK target
// types) — would ripple across every `QuerySet<T>` in the codebase,
// including the ~120+ existing `#[derive(Model)]` fixtures that don't
// derive `Clone`. Dropping it is also the SAFE direction per the field's
// own fail-safe contract: a clone without the cache just re-queries on its
// next terminal instead of risking a stale read — never wrong data, only a
// forgone optimization on an uncommon path (nothing in this codebase clones
// a relation-accessor's `QuerySet` before its first terminal).
impl<T> Clone for QuerySet<T> {
    fn clone(&self) -> Self {
        Self {
            query: self.query.clone(),
            predicates: self.predicates.clone(),
            explicit_pool: self.explicit_pool.clone(),
            select_related: self.select_related.clone(),
            prefetch_related: self.prefetch_related.clone(),
            default_ordering: self.default_ordering.clone(),
            explicit_order: self.explicit_order,
            explicit_orders: self.explicit_orders.clone(),
            atomic: self.atomic,
            soft_delete_active: self.soft_delete_active,
            with_deleted: self.with_deleted,
            only_deleted: self.only_deleted,
            hard_delete: self.hard_delete,
            only_cols: self.only_cols.clone(),
            join_related: self.join_related.clone(),
            extra_joins: self.extra_joins.clone(),
            annotations: self.annotations.clone(),
            annotation_order: self.annotation_order.clone(),
            annotation_filters: self.annotation_filters.clone(),
            user_limit: self.user_limit,
            user_offset: self.user_offset,
            for_update_skip_locked: self.for_update_skip_locked,
            poison: self.poison.clone(),
            leaf_distinct: self.leaf_distinct.clone(),
            rel_path: self.rel_path.clone(),
            prefetched: None,
            _phantom: PhantomData,
        }
    }
}

// Manual `Debug` for the same `T: Debug`-free reason; `Predicate<T>`'s own
// `Debug` is likewise `T`-free. `prefetched` reports a length, not the rows
// themselves, so this impl stays unbounded on `T` too.
impl<T> std::fmt::Debug for QuerySet<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // `Predicate<T>` is intentionally not `Debug` (its `SimpleExpr`
        // carries no `T`), so report the predicate count rather than the
        // opaque expressions.
        f.debug_struct("QuerySet")
            .field("query", &self.query)
            .field(
                "predicates",
                &format_args!("[{} predicate(s)]", self.predicates.len()),
            )
            .field("explicit_pool", &self.explicit_pool)
            .field("select_related", &self.select_related)
            .field("prefetch_related", &self.prefetch_related)
            .field("default_ordering", &self.default_ordering)
            .field("explicit_order", &self.explicit_order)
            .field("atomic", &self.atomic)
            .field("soft_delete_active", &self.soft_delete_active)
            .field("with_deleted", &self.with_deleted)
            .field("only_deleted", &self.only_deleted)
            .field("hard_delete", &self.hard_delete)
            .field("only_cols", &self.only_cols)
            .field("join_related", &self.join_related)
            .field("annotations", &self.annotations)
            .field("poison", &self.poison)
            .field("leaf_distinct", &self.leaf_distinct)
            .field(
                "prefetched",
                &format_args!("{:?}", self.prefetched.as_ref().map(|v| v.len())),
            )
            .finish()
    }
}

/// One related-aggregate annotation on a [`QuerySet`] —
/// `(alias, relation, aggregate)` resolved against the model's
/// `REVERSE_FK_RELATIONS` at builder time. A name that fails to
/// resolve is stored poisoned (`resolved: Err`) so the infallible
/// builder stays chainable while every fallible consumer
/// (`fetch_annotated`, `explain`) reports it loudly.
#[derive(Debug, Clone)]
pub(crate) struct RelatedAnnotation {
    pub(crate) alias: String,
    pub(crate) agg: crate::orm::Aggregate,
    /// `Ok((child_table, fk_column, parent_table, parent_pk))` or the
    /// loud error message for an unknown relation.
    pub(crate) resolved: Result<(String, String, String, String), String>,
    /// Child model is `#[umbral(soft_delete)]` — fold
    /// `AND <child>.deleted_at IS NULL` into the correlated subquery so
    /// a trashed child stops inflating the parent's count.
    pub(crate) child_soft_delete: bool,
    /// Optional child-side predicate (a filtered count),
    /// pre-rendered to a backend-default `SimpleExpr`. ANDed into the
    /// subquery WHERE. From `annotate_count_where`.
    pub(crate) child_filter: Option<sea_query::SimpleExpr>,
    /// `Some(junction_table)` when this annotation counts M2M junction
    /// rows instead of child rows (`annotate_count` over an `M2M<T>`).
    pub(crate) m2m_junction: Option<String>,
    /// Heavy-relations epic Plan B Task 3 — a deep (`__`-separated)
    /// relation-PATH aggregate's already fully-built correlated subquery
    /// (from [`aggregate_path::build_aggregate_subquery`], which walks the
    /// path via [`relation_resolve::walk_joins`]). `Some(_)` short-circuits
    /// `build_query_for`'s legacy single-hop subquery construction below —
    /// `resolved`/`agg` stay populated too (`resolved`'s `Ok((leaf_table,
    /// ..))` is what lets `fetch_annotated`'s existing per-column `SqlType`
    /// lookup work unmodified; a resolve failure sets `resolved = Err(..)`
    /// so it surfaces through the pre-existing `check_annotations` gate,
    /// same as an unresolved single-hop relation name does). `None` for
    /// every annotation added via the original single-hop
    /// `annotate_related` / `annotate_count` path.
    pub(crate) deep_subquery: Option<sea_query::SelectStatement>,
}

/// Outcome of auto-discovering a reverse-FK relation (gaps2 #45) when
/// the parent declares no matching `ReverseSet` field. The resolver
/// scans the registry for children whose FK targets the parent table
/// and matches `relation` against their conventional name forms.
pub(crate) enum AutoDiscovery {
    /// Exactly one (child, fk_column) candidate matched.
    Resolved {
        child_table: String,
        fk_column: String,
        soft_delete: bool,
    },
    /// Two or more candidates matched — the caller must declare a
    /// `#[umbral(reverse_fk = "...")]` field to disambiguate. Carries
    /// the candidate `child.fk` labels for the error message.
    Ambiguous(Vec<String>),
    /// No candidate matched. Carries the list of auto-discoverable
    /// child names so the error can teach the available relations.
    NotFound(Vec<String>),
}

// `snake_case` replaced by `umbral_casing::to_snake_case` (imported above)
// in the gaps2 #77 consolidation refactor.

/// Scan the model registry for children whose FK targets `T::TABLE`,
/// and match `relation` against each candidate's conventional name
/// forms: the child's table name, the child's struct name in
/// snake_case and bare-lowercase, and any of those with a `_set`
/// suffix (the `<model>_set` form). Declared `REVERSE_FK_RELATIONS` /
/// `M2M_RELATIONS` are resolved by the caller BEFORE this runs, so
/// they always take precedence.
fn discover_reverse_relation<T: crate::orm::Model>(relation: &str) -> AutoDiscovery {
    discover_reverse_relation_by_table(T::TABLE, relation)
}

/// The table-name-keyed core of [`discover_reverse_relation`], shared with
/// [`crate::orm::relation::RelPath::from_path`] (orm-heavy-relations epic,
/// Plan A Task 2) for a hop whose parent is an INTERMEDIATE table reached
/// mid-path, where there is no `T: Model` type parameter to hang a
/// `T::TABLE` const off — the string resolver only has the table name
/// carried in the migrate registry.
pub(crate) fn discover_reverse_relation_by_table(
    parent_table: &str,
    relation: &str,
) -> AutoDiscovery {
    if !crate::migrate::is_initialised() {
        return AutoDiscovery::NotFound(Vec::new());
    }
    // Each candidate: (child_table, fk_column, child_soft_delete).
    let mut candidates: Vec<(String, String, bool)> = Vec::new();
    let mut discoverable: Vec<String> = Vec::new();
    for meta in crate::migrate::registered_models() {
        for col in &meta.fields {
            if col.fk_target.as_deref() != Some(parent_table) {
                continue;
            }
            // Conventional name forms this (child, fk_column) answers to.
            let snake = to_snake_case(&meta.name);
            let lower = meta.name.to_ascii_lowercase();
            let mut forms = vec![
                meta.table.clone(),
                snake.clone(),
                lower.clone(),
                format!("{}_set", meta.table),
                format!("{snake}_set"),
                format!("{lower}_set"),
            ];
            forms.sort();
            forms.dedup();
            // Surface a friendly name for "available children" errors.
            discoverable.push(format!("{}_set", meta.table));
            if forms.iter().any(|f| f == relation) {
                candidates.push((meta.table.clone(), col.name.clone(), meta.soft_delete));
            }
        }
    }
    match candidates.len() {
        1 => {
            let (child_table, fk_column, soft_delete) = candidates.pop().unwrap();
            AutoDiscovery::Resolved {
                child_table,
                fk_column,
                soft_delete,
            }
        }
        0 => {
            discoverable.sort();
            discoverable.dedup();
            AutoDiscovery::NotFound(discoverable)
        }
        _ => {
            let labels = candidates
                .into_iter()
                .map(|(child, fk, _)| format!("{child}.{fk}"))
                .collect();
            AutoDiscovery::Ambiguous(labels)
        }
    }
}

/// Lowercase method-name fragment for an [`crate::orm::AggregateKind`] —
/// used only to name the offending method in `annotate_path_agg`'s
/// missing-`__`-column error (`annotate_sum(...)`, `annotate_avg(...)`, …).
fn agg_kind_name(kind: crate::orm::AggregateKind) -> &'static str {
    use crate::orm::AggregateKind::*;
    match kind {
        Count => "count",
        Sum => "sum",
        Avg => "avg",
        Min => "min",
        Max => "max",
    }
}

impl<T> QuerySet<T> {
    pub(crate) fn new(query: sea_query::SelectStatement) -> Self {
        Self {
            query,
            default_ordering: Vec::new(),
            explicit_order: false,
            explicit_orders: Vec::new(),
            predicates: Vec::new(),
            explicit_pool: None,
            select_related: Vec::new(),
            prefetch_related: Vec::new(),
            atomic: None,
            soft_delete_active: false,
            with_deleted: false,
            only_deleted: false,
            hard_delete: false,
            only_cols: None,
            join_related: Vec::new(),
            extra_joins: Vec::new(),
            annotations: Vec::new(),
            annotation_order: Vec::new(),
            annotation_filters: Vec::new(),
            for_update_skip_locked: false,
            user_limit: None,
            user_offset: None,
            poison: None,
            leaf_distinct: None,
            rel_path: None,
            prefetched: None,
            _phantom: PhantomData,
        }
    }

    /// Poison this `QuerySet` with a message every fallible terminal —
    /// reads (`fetch`/`count`/`explain`/`fetch_annotated`/`values`/
    /// `aggregate`, and their `first`/`get`/`exists`/`earliest`/`latest`/
    /// `in_bulk` siblings) AND writes (`delete`/`update_expr`/
    /// `update_values`/`try_for_each`) alike — surfaces as
    /// `Err(sqlx::Error::Protocol(msg))` (or that error wrapped into the
    /// terminal's own error type, e.g. `WriteError::Sqlx` /
    /// `TryForEachError::Sqlx`). For an infallible builder function that
    /// was handed a shape it can't (yet) resolve — see
    /// [`crate::orm::relation::to_many_hop`]'s deep-to-many-chain case —
    /// so misuse fails loudly at the query boundary instead of panicking
    /// the caller's process OR, worse, running unscoped against every row.
    pub(crate) fn poisoned(mut self, msg: impl Into<String>) -> Self {
        self.poison = Some(msg.into());
        self
    }

    /// Feature #72 — include soft-deleted rows in this query. Skips
    /// the auto `WHERE deleted_at IS NULL` injection. No-op on
    /// models that aren't tagged `#[umbral(soft_delete)]`.
    pub fn with_deleted(mut self) -> Self {
        self.with_deleted = true;
        self.prefetched = None;
        self
    }

    /// Feature #72 — only soft-deleted rows. Useful for admin
    /// trash views and undelete workflows. No-op on models that
    /// aren't tagged `#[umbral(soft_delete)]`.
    pub fn only_deleted(mut self) -> Self {
        self.only_deleted = true;
        self.prefetched = None;
        self
    }

    /// Feature #72 — force a real DELETE for the next `.delete()`
    /// terminal call. Soft-delete models normally rewrite delete()
    /// as `UPDATE ... SET deleted_at = NOW()`; `.hard_delete()`
    /// bypasses that for GDPR purges, test cleanup, or any other
    /// case where the row truly should be gone. No-op on models
    /// that aren't tagged `#[umbral(soft_delete)]` (their delete()
    /// is already a hard DELETE).
    pub fn hard_delete(mut self) -> Self {
        self.hard_delete = true;
        self.prefetched = None;
        self
    }

    /// Gap #111 — restrict the SELECT to the named columns.
    ///
    /// Affects [`Self::to_sql`] / [`Self::to_sql_pg`] (the SELECT list
    /// shrinks to just these columns) and propagates into
    /// [`Self::values`] when that terminal is called without its own
    /// explicit column slice.
    ///
    /// **The typed terminals (`fetch` / `first` / `get`) refuse to
    /// run with `.only()` set** because a partial-column row can't
    /// satisfy `T`'s `FromRow` impl. The error message points at
    /// `.values(...)` (returns `Vec<serde_json::Value>`) as the
    /// execution path. Use `.only()` for `.to_sql()` inspection and
    /// `.values()` for actual reads.
    ///
    /// ```rust,ignore
    /// // Inspect: "SELECT \"id\", \"name\" FROM \"brand\" WHERE \"id\" = ?"
    /// let sql = Brand::objects()
    ///     .filter(brand::ID.eq(1))
    ///     .only(&["id", "name"])
    ///     .to_sql();
    ///
    /// // Execute (returns JSON rows):
    /// let rows = Brand::objects()
    ///     .filter(brand::ID.eq(1))
    ///     .values(&["id", "name"])
    ///     .await?;
    /// ```
    ///
    /// Unknown column names are not validated here — they surface at
    /// terminal time the same way `.values()` reports them (the
    /// rendered SQL contains the bad identifier and SQLite/Postgres
    /// raises). This keeps the chainable surface return-type-stable.
    pub fn only(mut self, cols: &[&str]) -> Self {
        self.only_cols = Some(cols.iter().map(|s| s.to_string()).collect());
        self.prefetched = None;
        self
    }

    /// Wrap this QuerySet's write terminal in a transaction. Reads are
    /// unaffected (read terminals are single statements and the DB
    /// gives them a consistent snapshot). Mutually exclusive with
    /// [`Self::on_tx`] — if both are set, `on_tx` wins (you're
    /// already inside a transaction, so wrapping again would deadlock
    /// or fail on backends without nested transactions).
    pub fn atomic(mut self) -> Self {
        self.atomic = Some(true);
        self
    }

    /// Opt this QuerySet's write terminal out of the global
    /// `App::builder().atomic_transactions(true)` default. Useful in
    /// hot-path batches where the caller already owns the outer
    /// transaction.
    pub fn non_atomic(mut self) -> Self {
        self.atomic = Some(false);
        self
    }

    /// Resolve whether this QuerySet should auto-wrap its write
    /// terminal in a transaction. Per-call override > builder global.
    pub(crate) fn should_atomic_wrap(&self) -> bool {
        self.atomic.unwrap_or_else(crate::db::atomic_default)
    }

    /// Snapshot the rows this queryset selects — the pre-image an audited write
    /// records (gaps3 #54). Empty (and free) unless the model is `audited`.
    ///
    /// **Fails closed (gaps8 #74):** when the pre-image cannot be read the error is returned and
    /// the caller returns it before any statement runs, because a write that cannot be recorded
    /// is not made.
    async fn audit_pre(
        &self,
        backend: &str,
    ) -> Result<Vec<serde_json::Map<String, JsonValue>>, sqlx::Error>
    where
        T: crate::orm::Model,
    {
        let meta = crate::migrate::ModelMeta::for_::<T>();
        if !meta.audited {
            return Ok(Vec::new());
        }
        let mut conds: Vec<sea_query::Condition> = Vec::new();
        for p in &self.predicates {
            conds.push(sea_query::Condition::all().add(p.cond_for(backend)));
        }
        for e in self.implicit_predicates() {
            conds.push(sea_query::Condition::all().add(e));
        }
        crate::orm::dynamic::audit_before_image(&meta, &conds).await
    }

    /// Record an audited write against the rows `ids` names.
    ///
    /// `written` is the set of columns the write SET (the keys of the map given to
    /// `update_values`, the column of an `update_expr`; empty for a delete or a
    /// create). The before/after images come through the client-facing field
    /// policy, which strips secret columns, so a secret column the write set is
    /// recorded from this list as `"changed"`, with no value (gaps8 #31).
    async fn audit_post(
        before: Vec<serde_json::Map<String, JsonValue>>,
        ids: &[JsonValue],
        action: &str,
        written: &[&str],
    ) where
        T: crate::orm::Model,
    {
        let meta = crate::migrate::ModelMeta::for_::<T>();
        if !meta.audited {
            return;
        }
        if action == crate::orm::audit::DELETE {
            // DELETE has no after-image: the pre-image IS the record.
            let pairs = crate::orm::dynamic::audit_pairs(&meta, before, Vec::new());
            let marked = crate::orm::audit::secret_columns_written(&meta, written.iter().copied());
            crate::orm::audit::record_many_marked(&meta, action, pairs, &marked).await;
            return;
        }
        // CREATE/UPDATE: re-read BY PK — re-running the caller's filter would miss a row
        // whose filtered column just changed. gaps8 #74: if the after-image cannot be read
        // the write still happened, so the helper records "after-image unavailable".
        let written: Vec<String> = written.iter().map(|w| w.to_string()).collect();
        crate::orm::dynamic::audit_record_after(&meta, action, before, ids, &written).await;
    }

    /// Predicates the ORM adds on its own, independent of what the caller
    /// filtered on — today the soft-delete visibility guard.
    ///
    /// **This is the single seam for implicit filtering, and it exists so a
    /// write path cannot silently diverge from the read path.** Both
    /// [`Self::build_query_for`] (SELECT) and [`Self::build_update_for`]
    /// (UPDATE) call it, so a row hidden from reads cannot be updated through a
    /// predicate that forgot the same guard. It was duplicated in both before;
    /// two copies of a security-relevant filter is a drift bug waiting to
    /// happen, and the next filter to land here — the row-level tenant scope —
    /// must reach *every* builder or it is a cross-tenant leak
    /// (`docs/specs/row-level-tenancy.md`).
    ///
    /// Note `build_delete_for` deliberately does NOT call this: a hard delete
    /// may legitimately target already-trashed rows. A tenant predicate, by
    /// contrast, will have to apply there too.
    fn implicit_predicates(&self) -> Vec<sea_query::SimpleExpr> {
        let mut out = Vec::new();
        if self.soft_delete_active {
            use sea_query::Expr;
            if self.only_deleted {
                out.push(Expr::col(Alias::new("deleted_at")).is_not_null());
            } else if !self.with_deleted {
                out.push(Expr::col(Alias::new("deleted_at")).is_null());
            }
        }
        out
    }

    /// Clone the base query and weave in the accumulated predicates (plus the
    /// [`implicit_predicates`](Self::implicit_predicates)), picking the
    /// dialect-appropriate `SimpleExpr` for each one. The `backend_name` is
    /// `"sqlite"` or `"postgres"`; any other value behaves like Postgres (the
    /// default).
    /// Owning fast path for [`build_query_for`](Self::build_query_for): moves
    /// `self.query` and drains `self.predicates` when no `extra_joins`,
    /// `annotations`, `annotation_filters`, `for_update_skip_locked`, or
    /// `leaf_distinct` are present, avoiding a full `SelectStatement` deep clone
    /// on the common single-table read path.
    pub(crate) fn take_query_for(&mut self, backend_name: &str) -> sea_query::SelectStatement {
        if !self.extra_joins.is_empty()
            || !self.annotations.is_empty()
            || !self.annotation_filters.is_empty()
            || self.for_update_skip_locked
            || self.leaf_distinct.is_some()
        {
            return self.build_query_for(backend_name);
        }
        let mut q = std::mem::replace(&mut self.query, sea_query::Query::select().take());
        for p in self.predicates.drain(..) {
            q.and_where(p.into_cond_for(backend_name));
        }
        for implicit in self.implicit_predicates() {
            q.and_where(implicit);
        }
        for (alias, desc) in &self.annotation_order {
            let order = if *desc { Order::Desc } else { Order::Asc };
            q.order_by(Alias::new(alias.as_str()), order);
        }
        if self.explicit_order {
            for ord in &self.explicit_orders {
                let order = if ord.descending {
                    Order::Desc
                } else {
                    Order::Asc
                };
                if ord.hops.is_empty() {
                    q.order_by(Alias::new(ord.column), order);
                } else {
                    q.order_by_expr(ord.to_sea_expr(None), order);
                }
            }
        } else {
            for (col, desc) in &self.default_ordering {
                let order = if *desc { Order::Desc } else { Order::Asc };
                q.order_by(Alias::new(*col), order);
            }
        }
        q
    }

    pub(crate) fn build_query_for(&self, backend_name: &str) -> sea_query::SelectStatement {
        let mut q = self.query.clone();
        let qualify_base = self.extra_joins.first().map(|j| j.base_table);
        for join in &self.extra_joins {
            let join_type = match join.kind {
                JoinKind::Inner => sea_query::JoinType::InnerJoin,
                JoinKind::Left => sea_query::JoinType::LeftJoin,
                JoinKind::Right => sea_query::JoinType::RightJoin,
            };
            let eq_on = sea_query::Expr::col((
                Alias::new(join.base_table),
                Alias::new(join.local_col.as_str()),
            ))
            .equals((
                Alias::new(join.target_table),
                Alias::new(join.foreign_col.as_str()),
            ));
            let on_cond = if let Some(extra) = if backend_name == "sqlite" {
                join.extra_on_sqlite.as_ref().or(join.extra_on.as_ref())
            } else {
                join.extra_on.as_ref()
            } {
                let qualified_extra =
                    crate::orm::expr::qualify_unqualified_columns(extra.clone(), join.target_table);
                sea_query::Condition::all().add(eq_on).add(qualified_extra)
            } else {
                sea_query::Condition::all().add(eq_on)
            };
            q.join(
                join_type,
                crate::db::router::schema_qualified_table(join.target_table),
                on_cond,
            );
        }
        for p in &self.predicates {
            let cond = p.cond_for(backend_name);
            let cond = match qualify_base {
                Some(tbl) => crate::orm::expr::qualify_unqualified_columns(cond, tbl),
                None => cond,
            };
            q.and_where(cond);
        }
        // Feature #72 — soft-delete auto-filter. When the model
        // opted in via `#[umbral(soft_delete)]` AND the caller
        // didn't switch the visibility via `.with_deleted()` /
        // `.only_deleted()`, inject `WHERE deleted_at IS NULL`.
        // `.with_deleted()` shows everything; `.only_deleted()`
        // shows just the soft-deleted rows.
        for implicit in self.implicit_predicates() {
            let implicit = match qualify_base {
                Some(tbl) => crate::orm::expr::qualify_unqualified_columns(implicit, tbl),
                None => implicit,
            };
            q.and_where(implicit);
        }
        // Related-aggregate annotations: one correlated scalar
        // subquery per entry, aliased onto the SELECT list. Living
        // HERE is what makes `.annotate_*` compose with everything —
        // explain(), to_sql(), fetch_annotated() all see the same
        // query. Poisoned entries (unknown relation) are skipped in
        // this infallible path; the fallible consumers call
        // `check_annotations()` first and fail loudly instead.
        for ann in &self.annotations {
            // Heavy-relations epic Task 3 — a deep relation-PATH aggregate
            // (`annotate_count("posts__comments")`, `annotate_sum(alias,
            // "posts__price")`) already carries its complete, self-contained
            // correlated subquery (built via `aggregate_path`, which walks
            // the path through `walk_joins`). Emit it as-is and skip the
            // legacy single-hop construction below entirely.
            if let Some(sub) = &ann.deep_subquery {
                q.expr_as(
                    sea_query::SimpleExpr::SubQuery(
                        None,
                        Box::new(sea_query::SubQueryStatement::SelectStatement(sub.clone())),
                    ),
                    Alias::new(ann.alias.as_str()),
                );
                continue;
            }
            // M2M-junction annotations count rows of the junction table
            // (`<parent>_<field>`, columns parent_id / child_id),
            // correlated on parent_id = <parent>.<pk>.
            if let Some(junction) = &ann.m2m_junction {
                if let Ok((_child_table, _fk_col, parent_table, parent_pk)) = &ann.resolved {
                    let mut sub = sea_query::Query::select();
                    sub.expr(ann.agg.to_simple_expr())
                        .from(crate::db::router::schema_qualified_table(junction.as_str()))
                        .and_where(
                            sea_query::Expr::col((
                                Alias::new(junction.as_str()),
                                Alias::new("parent_id"),
                            ))
                            .equals((
                                Alias::new(parent_table.as_str()),
                                Alias::new(parent_pk.as_str()),
                            )),
                        );
                    q.expr_as(
                        sea_query::SimpleExpr::SubQuery(
                            None,
                            Box::new(sea_query::SubQueryStatement::SelectStatement(
                                sub.to_owned(),
                            )),
                        ),
                        Alias::new(ann.alias.as_str()),
                    );
                }
                continue;
            }
            if let Ok((child_table, fk_col, parent_table, parent_pk)) = &ann.resolved {
                let mut sub = sea_query::Query::select();
                sub.expr(ann.agg.to_simple_expr())
                    .from(crate::db::router::schema_qualified_table(
                        child_table.as_str(),
                    ))
                    .and_where(
                        sea_query::Expr::col((
                            Alias::new(child_table.as_str()),
                            Alias::new(fk_col.as_str()),
                        ))
                        .equals((
                            Alias::new(parent_table.as_str()),
                            Alias::new(parent_pk.as_str()),
                        )),
                    );
                // Auto-exclude soft-deleted children from the count when
                // the child model is `#[umbral(soft_delete)]`.
                if ann.child_soft_delete {
                    sub.and_where(
                        sea_query::Expr::col((
                            Alias::new(child_table.as_str()),
                            Alias::new("deleted_at"),
                        ))
                        .is_null(),
                    );
                }
                // Child-side predicate (annotate_count_where).
                if let Some(filter) = &ann.child_filter {
                    sub.and_where(filter.clone());
                }
                q.expr_as(
                    sea_query::SimpleExpr::SubQuery(
                        None,
                        Box::new(sea_query::SubQueryStatement::SelectStatement(
                            sub.to_owned(),
                        )),
                    ),
                    Alias::new(ann.alias.as_str()),
                );
            }
        }
        // Heavy-relations epic Task 3 review (merge-gating fix): a
        // `filter_annotation` wrap traps whatever ORDER BY sits on the
        // INNER statement inside a derived table — Postgres does NOT
        // guarantee a subquery's `ORDER BY` survives into the enclosing
        // query (SQLite happens to preserve it, which is why this needs a
        // Postgres-first test, not just a SQLite one). So when a wrap is
        // coming, ordering is applied to the OUTER statement instead,
        // further down, and skipped here.
        let will_wrap_for_filter_annotation = !self.annotation_filters.is_empty();
        if !will_wrap_for_filter_annotation {
            // gaps3 #29: ORDER BY an annotation alias — "top scorers by goal
            // count". Both backends allow ordering by a SELECT-list alias,
            // which is what the annotation is. Applied before the
            // model-default ordering so an explicit annotation sort wins,
            // exactly like `order_by` does.
            for (alias, desc) in &self.annotation_order {
                let order = if *desc { Order::Desc } else { Order::Asc };
                q.order_by(Alias::new(alias.as_str()), order);
            }
            // BUG-8 / gaps8 #16: explicit `.order_by(...)` directives (own
            // column OR related-model `.to(col.asc())` scalar subqueries)
            // replace the model's `#[umbral(ordering = [...])]` default.
            if self.explicit_order {
                for ord in &self.explicit_orders {
                    let order = if ord.descending {
                        Order::Desc
                    } else {
                        Order::Asc
                    };
                    if ord.hops.is_empty() {
                        if let Some(tbl) = qualify_base {
                            q.order_by((Alias::new(tbl), Alias::new(ord.column)), order);
                        } else {
                            q.order_by(Alias::new(ord.column), order);
                        }
                    } else {
                        q.order_by_expr(ord.to_sea_expr(None), order);
                    }
                }
            } else {
                for (col, desc) in &self.default_ordering {
                    let order = if *desc { Order::Desc } else { Order::Asc };
                    if let Some(tbl) = qualify_base {
                        q.order_by((Alias::new(tbl), Alias::new(*col)), order);
                    } else {
                        q.order_by(Alias::new(*col), order);
                    }
                }
            }
        }
        // audit_2 plugin-storage-tasks #6 — `FOR UPDATE SKIP LOCKED`, Postgres
        // ONLY. It lets concurrent claimers skip rows another txn already locked
        // (each grabs a different row) instead of all blocking on the head row's
        // lock. SQLite has no such clause and its single-writer model makes it
        // unnecessary, so it's a no-op there (never appended).
        if self.for_update_skip_locked && backend_name != "sqlite" {
            q.lock_with_behavior(
                sea_query::LockType::Update,
                sea_query::LockBehavior::SkipLocked,
            );
        }
        // Phase 1 Task 4 — a deep to-many chain JOINs through junction tables,
        // so a leaf reachable via multiple paths appears once per path. Dedupe
        // by the leaf PK with `SELECT DISTINCT` (the projection is the leaf's
        // own columns, so a full-row DISTINCT is exactly a distinct-by-PK).
        // `.with_duplicates()` clears `leaf_distinct`, restoring raw
        // multiplicity. `count()` mirrors this with `COUNT(DISTINCT pk)`.
        if self.leaf_distinct.is_some() {
            q.distinct();
        }
        // Heavy-relations epic Task 3 — `filter_annotation`: a portable
        // HAVING stand-in. An annotation alias is a SELECT-list expression,
        // not a real column, so neither backend accepts it directly in a
        // WHERE; wrapping the whole built statement as a derived table and
        // filtering ITS alias column works identically on SQLite and
        // Postgres. Applied ONCE, here, as the LAST step — every fallible
        // reader (`fetch`/`fetch_annotated`/`values`/`explain`/`to_sql`)
        // shares this one `build_query_for`, so the wrap can never be
        // re-emitted per row or per terminal.
        //
        // CRITICAL: LIMIT/OFFSET must apply AFTER the filter, not before.
        // `.limit(n)`/`.offset(n)` mutate `self.query` eagerly at call time
        // (see those methods below), so by the time we get here `q` already
        // carries them — if left on `q`, the INNER select would truncate
        // the UNFILTERED row set and the outer WHERE would then filter that
        // truncated (and possibly wrong) set, silently returning fewer (or
        // the wrong) rows. Strip them off `q` and re-apply to the OUTER
        // query instead, using `user_limit`/`user_offset` (tracked
        // separately from `self.query` for exactly this kind of
        // reconstruction — see that field's doc comment).
        if will_wrap_for_filter_annotation {
            q.reset_limit();
            q.reset_offset();
            // Strip whatever `.order_by(...)` eagerly baked into `self.query`
            // (cloned into `q` at the top of this function) — it would
            // otherwise sit uselessly (and, on Postgres, unreliably) on the
            // now-inner subquery. The SAME ordering is re-applied to `outer`
            // below from the retained data (`annotation_order`,
            // `explicit_order_cols`/`default_ordering`), never from `q`
            // itself.
            q.clear_order_by();
            let mut outer = Query::select();
            outer
                .column(sea_query::Asterisk)
                .from_subquery(q, Alias::new("__anno"));
            for (alias, cmp, value) in &self.annotation_filters {
                outer.and_where(cmp.apply(Expr::col(Alias::new(alias.as_str())), value.clone()));
            }
            // The fix: re-apply the FULL ordering to the OUTER (post-filter)
            // statement — every order column is a plain SELECT-list alias
            // of the derived table, so `SELECT * FROM (...) __anno ORDER BY
            // ...` always resolves regardless of backend.
            for (alias, desc) in &self.annotation_order {
                let order = if *desc { Order::Desc } else { Order::Asc };
                outer.order_by(Alias::new(alias.as_str()), order);
            }
            if self.explicit_order {
                for ord in &self.explicit_orders {
                    let order = if ord.descending {
                        Order::Desc
                    } else {
                        Order::Asc
                    };
                    if ord.hops.is_empty() {
                        outer.order_by(Alias::new(ord.column), order);
                    } else {
                        outer.order_by_expr(ord.to_sea_expr(Some("__anno")), order);
                    }
                }
            } else {
                for (col, desc) in &self.default_ordering {
                    let order = if *desc { Order::Desc } else { Order::Asc };
                    outer.order_by(Alias::new(*col), order);
                }
            }
            if let Some(n) = self.user_limit {
                outer.limit(n);
            }
            if let Some(n) = self.user_offset {
                outer.offset(n);
            }
            return outer;
        }
        q
    }
}

/// Chainable methods on every `QuerySet<T>`.
///
/// These are model-agnostic: they only touch the sea-query
/// `SelectStatement` and the pool-resolution slot, neither of which
/// depends on `T`. Terminals (which need row mapping) live in the
/// `impl<T: Model> QuerySet<T>` block below.
impl<T> QuerySet<T> {
    /// Add a WHERE condition. Multiple `.filter` calls AND together
    /// (sea-query's `and_where` semantics — applied at terminal time
    /// once the resolved pool's backend is known).
    pub fn filter(mut self, p: Predicate<T>) -> Self {
        self.predicates.push(p);
        self.prefetched = None;
        self
    }

    /// Add a negated WHERE condition. The negated predicate ANDs into
    /// the chain alongside any `filter()` calls, so
    /// `.filter(A).exclude(B).filter(C)` renders as `WHERE A AND NOT B
    /// AND C`. Sugar for `filter(Q::not(p))`.
    ///
    /// The negated-filter terminal.
    pub fn exclude(self, p: Predicate<T>) -> Self {
        self.filter(crate::orm::Q::not(p))
    }

    /// Add an ORDER BY clause. Multiple `.order_by` calls append.
    /// The first explicit call also opts out of the model's
    /// `#[umbral(ordering = [...])]` default (BUG-8): explicit ordering
    /// replaces the default rather than stacking on top of it.
    pub fn order_by(mut self, o: OrderExpr<T>) -> Self {
        // Retained as structured `OrderExpr<T>` and applied inside
        // `build_query_for` where `T::TABLE` is known, so BOTH own-column and
        // related-model `.to(col.asc())` orders (gaps8 #16) work cleanly on
        // direct queries and `filter_annotation` derived-table wraps alike.
        self.explicit_orders.push(o);
        self.explicit_order = true;
        self.prefetched = None;
        self
    }

    /// Set LIMIT.
    pub fn limit(mut self, n: u64) -> Self {
        self.query.limit(n);
        self.user_limit = Some(n);
        self.prefetched = None;
        self
    }

    /// Set OFFSET.
    pub fn offset(mut self, n: u64) -> Self {
        self.query.offset(n);
        self.user_offset = Some(n);
        self.prefetched = None;
        self
    }

    /// Append `FOR UPDATE SKIP LOCKED` to a read terminal — **Postgres only**
    /// (a no-op on SQLite). Rows another transaction has already locked are
    /// skipped rather than blocked on, so N concurrent workers running the same
    /// `SELECT ... LIMIT k` each claim DIFFERENT rows instead of all contending
    /// for the same head row. The canonical use is a task/job queue's claim
    /// query (audit_2 plugin-storage-tasks #6): pair it with a conditional
    /// `UPDATE ... WHERE status = 'pending'` inside the same transaction.
    ///
    /// Must be used inside a transaction (`.on_tx(&mut tx)`) — the row locks a
    /// bare `SELECT` takes are released immediately, defeating the point.
    pub fn for_update_skip_locked(mut self) -> Self {
        self.for_update_skip_locked = true;
        self.prefetched = None;
        self
    }

    /// Override the pool resolved at terminal time with a SQLite pool.
    ///
    /// Wins over the ambient default. Used by tests that drive the ORM
    /// without going through `App::build()`. For a Postgres override
    /// use [`Self::on_pg`].
    pub fn on(mut self, pool: &sqlx::SqlitePool) -> Self {
        self.explicit_pool = Some(DbPool::Sqlite(pool.clone()));
        self.prefetched = None;
        self
    }

    /// Override the pool resolved at terminal time with a Postgres pool.
    ///
    /// The Postgres counterpart of [`Self::on`]. Tests that want to
    /// exercise the Postgres branch (or that drive against a real
    /// Postgres instance) reach for this directly.
    pub fn on_pg(mut self, pool: &sqlx::PgPool) -> Self {
        self.explicit_pool = Some(DbPool::Postgres(pool.clone()));
        self.prefetched = None;
        self
    }

    /// Attach this `QuerySet` to an open transaction.
    ///
    /// Returns a [`QuerySetTx`] that holds both the query and a mutable
    /// reference to the transaction. Every terminal on `QuerySetTx`
    /// (`fetch`, `first`, `count`, `exists`, `get`, `delete`,
    /// `update_values`) executes inside the open transaction so all
    /// operations in the same closure commit or roll back as a unit.
    ///
    /// ```rust,ignore
    /// umbral::db::transaction(|tx| async move {
    ///     let order = Order::objects().on_tx(tx).create(new_order).await?;
    ///     Stock::objects()
    ///         .on_tx(tx)
    ///         .filter(stock::SKU.eq(sku))
    ///         .update_values(delta)
    ///         .await?;
    ///     Ok::<_, MyError>(order)
    /// }).await?;
    /// ```
    pub fn on_tx(self, tx: &mut crate::db::Transaction) -> QuerySetTx<'_, T> {
        QuerySetTx { qs: self, tx }
    }

    /// Eagerly load a single FK field by name.
    ///
    /// After the main SELECT returns rows, a batch `SELECT ... FROM <related_table>
    /// WHERE id IN (...)` fetches all referenced rows in one round-trip. Each
    /// returned row is deserialised as the target model and stored in
    /// `ForeignKey<U>.resolved` so template rendering (`{{ post.author.username }}`)
    /// and `serde_json::to_value(&post)["author"]["username"]` both work without
    /// additional queries.
    ///
    /// Calling `select_related` multiple times accumulates the names:
    /// `.select_related("author").select_related("editor")` works the same as
    /// `.select_related_many(&["author", "editor"])`.
    ///
    /// ## Nested traversal (post-#42)
    ///
    /// `.select_related("author__manager")` walks the FK chain through
    /// the `__` separator. One batched `IN (...)` query per hop —
    /// `1 + len(hops)` round-trips regardless of parent count. No
    /// N+1. Each hop's related row is embedded into the prior level's
    /// JSON, and recursive `ForeignKey<T>::Deserialize` unpacks the
    /// chain into `resolved()` slots at every depth. Bonus: a
    /// select_related'd model now round-trips through
    /// `serde_json::to_value(&t)` / `from_value` without losing the
    /// resolved relation.
    ///
    /// ## Companion shapes
    ///
    /// - **`join_related(name)`** — same goal (load related rows) via
    ///   a true `LEFT JOIN` in the main SELECT. One round-trip total
    ///   vs. `select_related`'s `1 + N` batched-IN approach. Wider
    ///   per-row payload; better when round-trip count dominates.
    /// - **`prefetch_related(name)`** — M2M batched loading (one
    ///   query per declared field), and reverse-FK collections via a
    ///   declared `ReverseSet<C>` field (gap #44,
    ///   `prefetch_related("comment_set")`-style). For a reverse-FK
    ///   batch load with NO declared field, see
    ///   [`Self::prefetch_map`] (gap #75).
    ///
    /// ## Loud errors
    ///
    /// Unknown field names (typos, M2M names accidentally passed
    /// here, fields without `fk_target`) return a clear
    /// `sqlx::Error::Protocol` from the terminal naming the bad hop
    /// and the table it was looked up against. Pre-#42 these
    /// silently no-op'd.
    pub fn select_related(mut self, field_name: impl Into<String>) -> Self {
        self.select_related.push(field_name.into());
        self.prefetched = None;
        self
    }

    /// Eagerly load multiple FK fields in one call.
    ///
    /// Sugar for chained `.select_related(name)` calls.
    pub fn select_related_many(mut self, field_names: &[&str]) -> Self {
        for name in field_names {
            self.select_related.push(name.to_string());
        }
        self.prefetched = None;
        self
    }

    /// JOIN-based eager FK loading — emits `LEFT JOIN <related> ON ...`
    /// in the main SELECT (with aliased child columns `<field>__<col>`)
    /// so one round-trip pulls the parent + related rows together.
    ///
    /// Trade-off vs. [`Self::select_related`]:
    ///   - `select_related` runs ONE extra batched query after the
    ///     main fetch (`SELECT * FROM related WHERE id IN (...)`).
    ///     Two round-trips total; rows stay narrow.
    ///   - `join_related` runs the main query AS the join — one
    ///     round-trip total — at the cost of a wider per-row payload
    ///     (every related column rides along even for duplicated
    ///     parents).
    ///
    /// Both populate `ForeignKey<U>.resolved` the same way so
    /// downstream code (templates, serde) doesn't care which path
    /// was used. Pick `join_related` when round-trip count dominates
    /// (hot listing pages, small related tables) and `select_related`
    /// when the related row is wide or only loaded for a subset of
    /// the parent rows.
    ///
    /// Composes with `.select_related(other_fk)` and
    /// `.prefetch_related(m2m)` — different fields can take different
    /// paths in the same query.
    ///
    /// Multi-hop FK chains are supported: a `"__"`-separated path like
    /// `"author__manager"` resolves one JOIN per hop in a single query.
    ///
    /// **Constraints**: FK fields must live in `model.fields` (M2M links
    /// route through `prefetch_related`), and every related model along the
    /// chain must be registered with the framework
    /// (`App::builder().model::<U>()` or contributed by a plugin) so we can
    /// resolve its column layout for the aliased SELECT.
    pub fn join_related(mut self, field_name: impl Into<String>) -> Self {
        self.join_related.push(JoinReq {
            path: field_name.into(),
            kind: None,
        });
        self.prefetched = None;
        self
    }

    /// Sugar for chained [`Self::join_related`] calls.
    pub fn join_related_many(mut self, field_names: &[&str]) -> Self {
        for name in field_names {
            self.join_related.push(JoinReq {
                path: (*name).to_string(),
                kind: None,
            });
        }
        self.prefetched = None;
        self
    }

    /// `LEFT JOIN` the related path — keeps parent rows whose relation
    /// is absent (the relation hydrates as unresolved/None). Accepts a
    /// nested path (`"plugin__author"`); the join type applies to the
    /// deepest hop.
    pub fn left_join_related(mut self, path: impl Into<String>) -> Self {
        self.join_related.push(JoinReq {
            path: path.into(),
            kind: Some(JoinKind::Left),
        });
        self.prefetched = None;
        self
    }

    /// `INNER JOIN` the related path — drops parent rows whose relation
    /// is absent. The default for a NOT NULL FK.
    pub fn inner_join_related(mut self, path: impl Into<String>) -> Self {
        self.join_related.push(JoinReq {
            path: path.into(),
            kind: Some(JoinKind::Inner),
        });
        self.prefetched = None;
        self
    }

    /// `RIGHT JOIN` the related path. Postgres-unconditional; SQLite
    /// needs >= 3.39 — a runtime warning fires on older SQLite (see the
    /// boot/runtime note in the joins docs). The precise version gate
    /// lives at execute time (the SQLite driver's own error); the warn
    /// is the early nudge.
    pub fn right_join_related(mut self, path: impl Into<String>) -> Self {
        self.join_related.push(JoinReq {
            path: path.into(),
            kind: Some(JoinKind::Right),
        });
        self.prefetched = None;
        self
    }

    /// Eagerly load an M2M relation via a single batched join.
    ///
    /// After the main SELECT returns rows, one query of the shape
    /// `SELECT j.parent_id, child.* FROM <child_table> child INNER
    /// JOIN <junction> j ON child.<pk> = j.child_id WHERE
    /// j.parent_id IN (...)` fetches every related child for every
    /// parent in one round-trip. Each parent's `M2M.resolved` slot
    /// is populated with its matching children.
    ///
    /// The M2M counterpart of [`Self::select_related`] for FKs —
    /// same goal of killing N+1: a batch-loaded `prefetch_related('tags')`.
    ///
    /// ## Reverse-FK collections (post-#44)
    ///
    /// `prefetch_related` also loads `ReverseSet<C>` fields — the
    /// "for each Post, give me every Comment that points at it"
    /// shape. Declare the field on the parent with
    /// `#[sqlx(skip)] #[serde(skip)]
    /// #[umbral(reverse_fk = "<fk_col>")] pub <name>: ReverseSet<C>`
    /// where `<fk_col>` names the FK column on `C` pointing back.
    /// One `SELECT * FROM <child> WHERE <fk_col> IN (parent_pks)`
    /// regardless of parent count — no N+1.
    ///
    /// ## Scope (v1)
    ///
    /// - **M2M + reverse-FK only.** FK fields go through
    ///   [`Self::select_related`] (batched IN) or
    ///   [`Self::join_related`] (LEFT JOIN).
    /// - **i64 parent PK only.** Same constraint as the rest of the
    ///   M2M plumbing; models with non-i64 PKs surface a clean
    ///   compile error.
    /// - **Unknown field name → loud error** (post-#42). If the
    ///   name matches neither an M2M nor a `ReverseSet` field,
    ///   fetch returns a clear `sqlx::Error::Protocol` pointing at
    ///   the right method.
    pub fn prefetch_related(mut self, field_name: impl Into<String>) -> Self {
        self.prefetch_related.push(field_name.into());
        self.prefetched = None;
        self
    }

    /// Eagerly load multiple M2M relations. Sugar for chained
    /// `.prefetch_related(name)` calls.
    pub fn prefetch_related_many(mut self, field_names: &[&str]) -> Self {
        for name in field_names {
            self.prefetch_related.push(name.to_string());
        }
        self.prefetched = None;
        self
    }

    /// Gap #75 — batch-load a reverse-FK relation to `C` with **no**
    /// declared `ReverseSet<C>` field on `T`.
    ///
    /// `.prefetch_related("comment_set")` needs a `ReverseSet<Comment>`
    /// field on the parent because it writes its result INTO that
    /// field; `prefetch_map::<C>()` names the child type at the call
    /// site instead (same FK-discovery metadata
    /// [`ReverseRelations::reverse`](crate::orm::ReverseRelations::reverse)
    /// uses, batched instead of per-row) and hands the batched children
    /// back explicitly via [`PrefetchMapQuery::fetch`] — no field on
    /// `T` required, no hidden per-instance cache.
    ///
    /// ```rust,ignore
    /// let prefetched = Developer::objects().prefetch_map::<Achievement>().fetch().await?;
    /// for dev in &prefetched.parents {
    ///     for ach in prefetched.children_of(dev) { /* ... */ }
    /// }
    /// ```
    ///
    /// Use [`PrefetchMapQuery::via`] to name the FK column explicitly
    /// when `C` has more than one FK to `T`. See [`Prefetched`] and
    /// [`PrefetchMapQuery`] for the query-budget and scope notes.
    pub fn prefetch_map<C>(self) -> PrefetchMapQuery<T, C> {
        PrefetchMapQuery {
            qs: self,
            fk_col: None,
            _c: PhantomData,
        }
    }

    /// Convert this QuerySet into a [`Subquery`] suitable for use in
    /// an `IN (SELECT ...)` predicate. Projects only the named
    /// column; the accumulated WHERE / ORDER BY survive.
    ///
    /// `Post::objects().filter(...).into_subquery("author_id")` →
    /// `Subquery` you can hand to `user::ID.in_subquery(...)`.
    pub fn into_subquery(self, col_name: &str) -> crate::orm::Subquery {
        // Resolve the real backend so per-backend predicates (e.g. a JSON
        // path's `json_extract(...)` vs `col ->> 'k'`) render for the pool
        // that will run the OUTER query — hardcoding "sqlite" baked the
        // SQLite variant into subqueries later executed on Postgres.
        let backend = subquery_backend(&self.explicit_pool);
        let mut q = self.build_query_for(backend);
        q.clear_selects();
        q.column(Alias::new(col_name));
        crate::orm::Subquery::from_select(q)
    }

    /// Combine this QuerySet with `other` via SQL `UNION` (gap #28).
    /// Both QuerySets must produce the same column shape — which
    /// they always do here because both are typed `QuerySet<T>`.
    /// Duplicates are removed (the de-duplicating UNION, not UNION
    /// ALL).
    pub fn union(self, other: QuerySet<T>) -> Self {
        self.combine(other, sea_query::UnionType::Distinct)
    }

    /// Combine this QuerySet with `other` via SQL `INTERSECT`
    /// (gap #28). Returns rows present in BOTH inputs.
    pub fn intersect(self, other: QuerySet<T>) -> Self {
        self.combine(other, sea_query::UnionType::Intersect)
    }

    /// Combine this QuerySet with `other` via SQL `EXCEPT`
    /// (gap #28). Returns rows present in `self` but not in `other`.
    pub fn except(self, other: QuerySet<T>) -> Self {
        self.combine(other, sea_query::UnionType::Except)
    }

    /// Internal: attach `other`'s SelectStatement to `self`'s
    /// SelectStatement with the given UnionType. Both sides apply
    /// their accumulated predicates / ORDER BY before the union.
    fn combine(mut self, other: QuerySet<T>, ty: sea_query::UnionType) -> Self {
        // Resolve the real backend (not a hardcoded "sqlite") so a JSON-path
        // predicate on either arm renders for the pool that runs the
        // combined query — see `into_subquery`.
        let backend = subquery_backend(&self.explicit_pool);
        let other_select = other.build_query_for(backend);
        // Fold our own predicates into the base query so the union
        // sees them; further `.filter()` calls on the returned
        // QuerySet would still apply to the OUTER (combined) query.
        let mut base = self.build_query_for(backend);
        self.predicates.clear();
        base.union(ty, other_select);
        self.query = base;
        self.prefetched = None;
        self
    }

    /// Emit `SELECT DISTINCT ...` for this query (gap #17). Most
    /// useful when combined with [`Self::values`] to dedupe a
    /// column-projected list (`distinct().values(&["tag"])`); the
    /// full-row DISTINCT is rarely what you want.
    ///
    /// Postgres-specific `DISTINCT ON (cols)` is deferred until a
    /// real consumer surfaces the need — the standard `DISTINCT`
    /// covers most use cases.
    pub fn distinct(mut self) -> Self {
        self.query.distinct();
        self.prefetched = None;
        self
    }

    /// Opt out of the leaf-PK DISTINCT that a deep to-many relation chain
    /// applies by default (Phase 1 Task 4, spec decision 5).
    ///
    /// A chain crossing a to-many hop (`dev.software_groups().software()`)
    /// resolves to a `QuerySet<Leaf>` whose base query JOINs through the
    /// junction/child tables, so a leaf reachable via multiple paths would
    /// appear once per path. By default the terminal dedupes by the leaf PK
    /// (`SELECT DISTINCT` / `COUNT(DISTINCT pk)`); `.with_duplicates()`
    /// clears that flag and returns the raw JOIN multiplicity — one leaf row
    /// per traversal path.
    ///
    /// A no-op on an ordinary `QuerySet` (one never carried the leaf-DISTINCT
    /// flag), so calling it there changes nothing.
    pub fn with_duplicates(mut self) -> Self {
        self.leaf_distinct = None;
        self.prefetched = None;
        self
    }

    /// Codegen-facing prefetch-cache attachment (heavy-relations epic,
    /// Task 2b). `#[derive(Model)]`'s to-many relation accessors
    /// (`blog.categories()` / `post.comment_set()`) call THIS to attach a
    /// `.prefetch_related(...)`-loaded row set onto the `QuerySet` they'd
    /// otherwise return unattached — the read terminals then serve `rows`
    /// with zero further queries until a builder call clears the slot (see
    /// the `prefetched` field's own doc comment for the full invalidation
    /// list). `pub` (not `pub(crate)`) because the generated call site lives in the
    /// CONSUMER crate, same reason `to_many_hop` and `__resolved`/
    /// `__resolved_many` are `pub`; `#[doc(hidden)]` keeps it out of
    /// autocomplete and docs since it is not part of the ergonomic surface.
    #[doc(hidden)]
    pub fn __with_prefetched(mut self, rows: Vec<T>) -> Self {
        self.prefetched = Some(rows);
        self
    }
}

/// Resolve the pool to run a terminal against.
///
/// Precedence: explicit `.on(&pool)` / `.on_pg(&pool)` override wins;
/// then the per-model database alias the Plugin contract published
/// via `Plugin::database()` (FEATURES.md #6); then the `"default"`
/// pool. Tests that skip the App builder pass an explicit pool and
/// bypass the alias lookup entirely.
/// Validate that every name passed to `.join_related(...)` resolves
/// to a foreign-key field on `T`. Loud-error path that replaces the
/// pre-#42 silent no-op (where an unknown field, an M2M field, or a
/// non-FK column produced an empty JOIN list and a confusing
/// "ForeignKey::resolved() returned None" downstream).
fn validate_join_related_fields<T: Model>(fields: &[String]) -> Result<(), sqlx::Error> {
    for field_name in fields {
        // Nested path (`"plugin__author"` / `"tags__category"`):
        // validate via the hop resolver. A leading M2M segment is a
        // valid chain entry even though it isn't an FK on `T`, so
        // accept it and let `apply_join_related` route it.
        if field_name.contains("__") {
            let first = field_name.split("__").next().unwrap_or(field_name);
            let leads_m2m = T::M2M_RELATIONS.iter().any(|r| r.field_name == first);
            if leads_m2m || fk_path_is_resolvable::<T>(field_name) {
                continue;
            }
            return Err(sqlx::Error::Protocol(format!(
                "umbral::orm::join_related: nested path `{field_name}` on `{}` has an \
                 unresolvable hop (each segment must be a FK or M2M to a registered model)",
                T::NAME
            )));
        }
        // Try as a regular column first.
        let col = T::FIELDS.iter().find(|f| f.name == field_name.as_str());
        if let Some(col) = col {
            if col.fk_target.is_some() {
                continue; // FK column — OK.
            }
            return Err(sqlx::Error::Protocol(format!(
                "umbral::orm::join_related: field `{field_name}` on `{}` is not a foreign \
                 key (it has no fk_target)",
                T::NAME
            )));
        }
        // M2M field name? Post-#113 these go through the double
        // LEFT JOIN path: apply_join_related emits
        // `LEFT JOIN <junction> LEFT JOIN <child>` with aliased
        // child cols, and fetch()'s dedup-aware path collects M2M
        // children per parent. Trade-off documented at the join_related
        // docstring — M2M JOINs multiply parent rows by avg
        // cardinality, so prefetch_related stays the default for
        // any list page where M2M cardinality isn't tiny.
        if T::M2M_RELATIONS
            .iter()
            .any(|r| r.field_name == field_name.as_str())
        {
            continue;
        }
        return Err(sqlx::Error::Protocol(format!(
            "umbral::orm::join_related: unknown field `{field_name}` on model `{}`",
            T::NAME
        )));
    }
    Ok(())
}

/// True when a dotted FK path (`"plugin__author"`) resolves to a chain of
/// forward-FK hops off `T` — the loud-error gate `validate_join_related_fields`
/// falls back to for a `join_related` path that doesn't lead with an M2M
/// field. Hop 0 reads `T::FIELDS`; deeper hops read the migrate registry's
/// `Column`s for the prior hop's target table.
///
/// FK-only: a path whose FIRST segment is an M2M field is NOT handled here
/// (the caller already special-cases that before falling back to this).
///
/// gaps6 #4: this used to return the resolved hop tables too (as
/// `Vec<JoinHop>`), shared with `backend_sqlite`/`backend_pg`'s post-fetch
/// decoders. Those now read hop tables straight off `RelPath::from_path` —
/// the SAME resolver `apply_join_related` already used to build the JOIN
/// SQL and its `<dotted-path>__<col>` aliases — so this function shrank
/// back to the boolean resolvability check its one remaining caller needs.
fn fk_path_is_resolvable<T: Model>(path: &str) -> bool {
    let registered = crate::migrate::registered_models();
    let segs: Vec<&str> = path.split("__").filter(|s| !s.is_empty()).collect();
    let Some(first) = segs.first() else {
        return false;
    };
    let Some(f0) = T::FIELDS.iter().find(|f| f.name == *first) else {
        return false;
    };
    let Some(t0) = f0.fk_target else {
        return false;
    };
    let Some(m0) = registered.iter().find(|m| m.table == t0) else {
        return false;
    };
    if m0.fields.iter().find(|c| c.primary_key).is_none() {
        return false;
    }
    let mut current = t0;
    for seg in &segs[1..] {
        let Some(meta) = registered.iter().find(|m| m.table == current) else {
            return false;
        };
        let Some(col) = meta.fields.iter().find(|c| c.name == *seg) else {
            return false;
        };
        let Some(tgt) = col.fk_target.as_deref() else {
            return false;
        };
        let Some(tmeta) = registered.iter().find(|m| m.table == tgt) else {
            return false;
        };
        if tmeta.fields.iter().find(|c| c.primary_key).is_none() {
            return false;
        }
        current = tgt;
    }
    true
}

/// Gap #111 — error returned when a typed terminal (`fetch` / `first`
/// / `get`) runs against a QuerySet that has `.only(...)` set. A
/// partial-column row can't satisfy `T`'s `FromRow` impl, so the
/// caller has to either drop the `.only(...)` (full SELECT, typed
/// rows back) or terminate via `.values(&[...])` (JSON rows with
/// just the requested columns). The message names the offending
/// terminal so the fix is one rename away.
pub(super) fn only_with_typed_terminal_error(terminal: &'static str) -> sqlx::Error {
    sqlx::Error::Protocol(format!(
        "umbral::orm::{terminal}: cannot run a typed terminal on a QuerySet \
         with `.only(...)` set — a partial-column row can't hydrate `T` via \
         FromRow. Either drop `.only(...)` to fetch full typed rows, or \
         terminate via `.values(&[...])` to get JSON rows with just the \
         projected columns."
    ))
}

/// gaps4 #24: the `_pg` explicit-pool terminals are LOW-LEVEL — they build and
/// run the base query and nothing else. Unlike the generic `fetch` / `first` /
/// `get`, they do NOT apply `select_related` / `prefetch_related` /
/// `join_related` hydration, `.only()` validation, or M2M parent-id seeding.
///
/// Silently ignoring a chained `.select_related(...)` and handing back
/// un-hydrated rows is the worst outcome — the caller debugs the wrong thing.
/// So a `_pg` terminal REFUSES when one of those features is set, naming it and
/// pointing at the generic terminal (which routes to the right backend via the
/// ambient pool / `DatabaseRouter` anyway).
fn guard_pg_terminal_unsupported(
    terminal: &'static str,
    select_related: &[String],
    prefetch_related: &[String],
    join_related: &[JoinReq],
    only_cols: &Option<Vec<String>>,
) -> Result<(), sqlx::Error> {
    let feature = if only_cols.is_some() {
        // `.only()` already has its own dedicated error on the generic path;
        // reuse it so the two terminals give the same message.
        return Err(only_with_typed_terminal_error(terminal));
    } else if !select_related.is_empty() {
        "select_related"
    } else if !prefetch_related.is_empty() {
        "prefetch_related"
    } else if !join_related.is_empty() {
        "join_related"
    } else {
        return Ok(());
    };
    Err(sqlx::Error::Protocol(format!(
        "umbral::orm::{terminal}: `.{feature}(...)` is not applied by the low-level \
         `_pg` terminals — they run the base query only, with no relation hydration. \
         Silently returning un-hydrated rows would be worse, so this is refused. Use \
         the generic `.{}(...)` terminal instead (it routes to Postgres through the \
         ambient pool / DatabaseRouter and DOES hydrate), or drop `.{feature}(...)`.",
        terminal.trim_end_matches("_pg"),
    )))
}

/// Resolve the backend name for a pure query-BUILDING context (subquery /
/// union composition), where there is no executor yet. Prefer the
/// QuerySet's explicit pool, else the ambient default pool; fall back to
/// `"sqlite"` when no app is booted (a to_sql-style call in a test) so the
/// builder never panics.
fn subquery_backend(explicit: &Option<DbPool>) -> &'static str {
    if let Some(p) = explicit {
        return p.backend_name();
    }
    crate::db::try_pool_dispatched()
        .map(|p| p.backend_name())
        .unwrap_or("sqlite")
}

fn resolve_pool<T: Model>(explicit: Option<DbPool>, op: crate::db::RouteOp) -> DbPool {
    if let Some(pool) = explicit {
        return pool;
    }
    // Route through the swappable router when the registry is up.
    if let Some(meta) = crate::migrate::model_meta_ref(T::NAME) {
        let ctx = crate::db::route_context::current();
        let r = crate::db::router::router();
        let alias = match op {
            crate::db::RouteOp::Read => r.db_for_read(meta, &ctx),
            crate::db::RouteOp::Write => r.db_for_write(meta, &ctx),
        };
        return crate::db::pool_for_dispatched(alias.as_str()).clone();
    }
    // Registry-less fallback (low-level tests): today's static behavior.
    if let Some(alias) = crate::migrate::model_alias(T::NAME) {
        return crate::db::pool_for_dispatched(&alias).clone();
    }
    crate::db::pool_dispatched().clone()
}

/// Pin a QuerySet to an explicit pool, dispatching SQLite vs Postgres. Used by
/// the upsert paths (`get_or_create` / `update_or_create`) so their
/// existence-check reads run on the WRITE database — read-your-writes, so a
/// read/write-split router never probes a lagging replica and inserts a
/// duplicate (or reads a stale row back after the update).
fn pin_to_pool<T: Model>(qs: QuerySet<T>, pool: &DbPool) -> QuerySet<T> {
    match pool {
        DbPool::Sqlite(p) => qs.on(p),
        DbPool::Postgres(p) => qs.on_pg(p),
    }
}

// GetError / TryForEachError moved to `errors`; re-exported above.

/// Emit a one-shot advisory when a `right_join_related` is applied
/// against a SQLite pool.
///
/// RIGHT/FULL JOIN landed in SQLite 3.39 (June 2022); Postgres has
/// always supported it. The boot system check (`check.rs`) can't surface
/// this — it's synchronous, has no live pool, and whether a RIGHT join
/// is *reachable* is a runtime QuerySet fact rather than static model
/// metadata. So the spec's "boot warning" is realized here: the first
/// time a RIGHT join is built against a SQLite pool, we `tracing::warn!`
/// once per process. We do NOT probe the library version (that needs an
/// async round-trip the SQL builder doesn't have) — the precise gate is
/// the SQLite driver's own error at execute time on an engine < 3.39;
/// this warn is the early nudge, consistent with `check.rs`'s
/// `Severity::Warning` posture.
///
/// Postgres pools and the no-pool case (a pure `to_sql` build with no
/// app booted) are silent.
fn warn_right_join_on_sqlite() {
    use std::sync::Once;
    static ONCE: Once = Once::new();
    if matches!(
        crate::db::try_pool_dispatched(),
        Some(crate::db::DbPool::Sqlite(_))
    ) {
        ONCE.call_once(|| {
            tracing::warn!(
                "umbral::orm::right_join_related: RIGHT JOIN requires SQLite >= 3.39. \
                 If your SQLite is older the query will error at execute time; \
                 Postgres is unaffected. Prefer left_/inner_join_related on SQLite \
                 unless you've confirmed the engine version."
            );
        });
    }
}

/// Render a predicate's WHERE fragment as a human-readable string, used only on
/// the cold `get_or_create` / `update_or_create` error paths to NAME the
/// predicate's columns in a diagnostic (gap69). Values are inlined by
/// sea-query's `to_string`, which is fine here — this never touches the DB and
/// only feeds an error message. Falls back to a generic phrase if the render
/// produces no WHERE clause (an empty predicate).
fn describe_predicate<T>(predicate: &Predicate<T>) -> String {
    let mut q = Query::select();
    q.expr(Expr::val(1i32));
    q.and_where(predicate.cond_for("sqlite"));
    let sql = q.to_string(SqliteQueryBuilder);
    sql.split_once(" WHERE ")
        .map(|(_, w)| w.trim().to_string())
        .filter(|w| !w.is_empty())
        .unwrap_or_else(|| "your predicate".to_string())
}

/// Add one column to a typed-read `SELECT` list (gaps8 #45).
///
/// `xml`, `ltree` and `bit varying` columns are Rust `String`s, but sqlx's `String` decode accepts only
/// text-like Postgres types, so a bare `SELECT "body"` fails on every typed read with
/// `String (as SQL type TEXT) is not compatible with SQL type xml`. They are read as
/// `CAST("body" AS text) AS "body"`, the same projection `backup.rs` already uses when dumping these
/// columns. Every other column is selected as-is.
pub(crate) fn push_typed_column(
    sel: &mut sea_query::SelectStatement,
    name: &str,
    ty: crate::orm::SqlType,
) {
    use crate::orm::SqlType;
    if matches!(ty, SqlType::Xml | SqlType::Ltree | SqlType::Bit) {
        sel.expr_as(
            Expr::col(Alias::new(name)).cast_as(Alias::new("text")),
            Alias::new(name),
        );
    } else {
        sel.column(Alias::new(name));
    }
}

/// [`push_typed_column`] for a select list that builds its own column expression, such as a
/// column qualified by a JOIN alias (gaps8 #45): the expression, wrapped in
/// `CAST(.. AS text)` for an `xml`, `ltree` or `bit varying` column and returned unchanged
/// for every other type. The caller aliases it back to the column's name, so the decoder
/// that reads it by name still finds it.
pub(crate) fn typed_column_expr(col: Expr, ty: crate::orm::SqlType) -> sea_query::SimpleExpr {
    if crate::orm::write::is_text_backed_pg_type(ty) {
        col.cast_as(Alias::new("text"))
    } else {
        col
    }
}

/// Terminal methods for every `QuerySet<T>` where `T: Model`.
///
/// Each terminal that materializes `T` carries a FromRow bound on the
/// method (not the impl block) — the conjunction of both backends'
/// FromRow impls. `#[derive(sqlx::FromRow)]` emits a generic-over-`R`
/// impl, so any user struct with standard field types satisfies both
/// bounds automatically.
/// Refuse writes against read-only database views (`T::VIEW.is_some()`).
/// Shared across every typed write terminal (gaps7 #39).
pub(super) fn reject_view_write<T: Model>() -> Result<(), crate::orm::write::WriteError> {
    if T::VIEW.is_some() {
        return Err(crate::orm::write::WriteError::ReadOnlyView {
            table: T::TABLE.to_string(),
        });
    }
    Ok(())
}

/// Shared typed-create pre-write validation (choices + FK + M2M existence,
/// gaps7 #39).
pub(super) async fn validate_typed_create_map<T: Model>(
    map: &serde_json::Map<String, serde_json::Value>,
) -> Result<(), crate::orm::write::WriteError> {
    let meta = crate::migrate::ModelMeta::for_::<T>();
    let errors = crate::orm::validation::validate_on_typed_create(&meta, map).await;
    if !errors.is_empty() {
        return Err(crate::orm::write::WriteError::Multiple { errors });
    }
    Ok(())
}

/// The write rules for the file and image columns of a typed UPDATE (`save` on an
/// existing row, `bulk_update`), gaps8 #116.
///
/// `FileField`'s `Deserialize` reads any stored string, so it no longer refuses a bad
/// value on the way in: a typed instance built from a client's JSON meets
/// [`FileField::value_problem`] here, where it is written, as it does on a create. A
/// value the rules refuse is taken only when the row already holds exactly it (a row
/// read back with a value written before the rules and saved with the rest of it), and
/// the stored row is read only then, so an update whose file values are all usable
/// costs nothing extra.
pub(super) async fn validate_typed_update_files<T: Model>(
    map: &serde_json::Map<String, serde_json::Value>,
) -> Result<(), crate::orm::write::WriteError> {
    use crate::orm::dynamic::{DynError, DynQuerySet};
    let meta = crate::migrate::ModelMeta::for_::<T>();
    if !crate::orm::validation::file_values_need_stored_rows(&meta, map) {
        return Ok(());
    }
    let Some(pk) = pk_field::<T>() else {
        return Ok(());
    };
    let pk_value = match map.get(pk.name) {
        Some(serde_json::Value::String(s)) => s.clone(),
        Some(serde_json::Value::Number(n)) => n.to_string(),
        _ => String::new(),
    };
    let stored = if pk_value.is_empty() {
        Vec::new()
    } else {
        DynQuerySet::for_meta(&meta)
            .filter_eq_string(pk.name, &pk_value)
            .fetch_as_json()
            .await
            .map_err(|e| match e {
                DynError::Write(w) => w,
                DynError::Sqlx(e) => crate::orm::write::WriteError::Sqlx(e),
            })?
    };
    let errors = crate::orm::validation::validate_file_values(&meta, map, Some(&stored));
    if errors.is_empty() {
        Ok(())
    } else {
        Err(crate::orm::write::WriteError::Multiple { errors })
    }
}

/// Transaction-aware sibling of [`validate_typed_create_map`] (gaps7 #39).
pub(super) async fn validate_typed_create_map_in_tx<T: Model>(
    map: &serde_json::Map<String, serde_json::Value>,
    tx: &mut crate::db::Transaction,
) -> Result<(), crate::orm::write::WriteError> {
    let meta = crate::migrate::ModelMeta::for_::<T>();
    let errors = crate::orm::validation::validate_on_typed_create_in_tx(&meta, map, tx).await;
    if !errors.is_empty() {
        return Err(crate::orm::write::WriteError::Multiple { errors });
    }
    Ok(())
}

/// Single source of truth for preparing one column's UPDATE cell value across
/// `QuerySet::build_update_for`, `Manager::save` (UPDATE), and
/// `Manager::bulk_update` (gaps7 #40).
///
/// Returns `Ok(None)` for columns that must never be written from caller input
/// on UPDATE (`primary_key`, `auto_now_add`, `auto_user_add`), `Ok(Some(val))`
/// with refreshed `auto_now`/`auto_user` stamps, or normalized (and optionally
/// sealed) caller values converted to `sea_query::Value`.
fn prepare_update_field_value(
    table: &str,
    field: &crate::orm::FieldSpec,
    val: &serde_json::Value,
    seal_masked: bool,
) -> Result<Option<sea_query::SimpleExpr>, crate::orm::write::WriteError> {
    use crate::orm::write::{WriteError, json_to_sea_value, now_for_column, user_for_column};
    if field.primary_key || field.auto_now_add || field.auto_user_add {
        return Ok(None);
    }
    if field.auto_now {
        return Ok(Some(now_for_column(field.ty).into()));
    }
    if field.auto_user {
        return Ok(Some(user_for_column(field.ty).into()));
    }
    let normalized = crate::orm::write::normalize_json(field.trim, field.lowercase, val);
    let val = normalized.as_ref().unwrap_or(val);
    // gaps6 #23: run app-registered field cleaners on the typed update path too
    // (same post-normalization seam as typed create, bulk_create, and dynamic writes).
    let cleaned = crate::orm::cleaners::apply(table, field.name, val)?;
    let val = cleaned.as_ref().unwrap_or(val);
    // gaps6 #22: enforce declared `max_length` pre-DB on the post-normalized,
    // pre-sealed string so typed `update_values` / `bulk_update` / `save` reject
    // over-long values with a structured Validator error instead of a Postgres 500.
    if field.max_length > 0
        && field.ty == crate::orm::SqlType::Text
        && let Some(s) = val.as_str()
    {
        let len = s.chars().count();
        if len > field.max_length as usize {
            return Err(WriteError::Validator {
                field: field.name.to_string(),
                message: format!(
                    "Must be at most {} characters (got {len}).",
                    field.max_length
                ),
            });
        }
    }
    let sealed = if seal_masked
        && field.ty == crate::orm::SqlType::Text
        && field.widget == Some("masked")
        && !val.is_null()
    {
        let plain = val.as_str().ok_or_else(|| WriteError::Validator {
            field: field.name.to_string(),
            message: "expected string for masked field".to_string(),
        })?;
        Some(serde_json::Value::String(
            crate::orm::masked::ambient_seal(plain).map_err(|e| WriteError::Validator {
                field: field.name.to_string(),
                message: format!("could not seal masked field: {e}"),
            })?,
        ))
    } else {
        None
    };
    let val = sealed.as_ref().unwrap_or(val);
    let sea_value =
        json_to_sea_value(field.ty, val, field.nullable, field.name, fk_pk_hint(field))?;
    // gaps8 #45: xml / ltree / bit varying are bound through `CAST(.. AS <type>)`.
    Ok(Some(crate::orm::write::bound_value_expr(
        field.ty, sea_value,
    )))
}

impl<T: Model> QuerySet<T> {
    /// Render the SQL the QuerySet would execute, without running it.
    ///
    /// Returns the prepared statement with `?` placeholders for the
    /// bound values, exactly the string sqlx would send. Useful for
    /// `eprintln!`-style debugging and for tests that want to pin
    /// the rendered query without round-tripping through a pool.
    ///
    /// The bound values are intentionally not surfaced (sqlx's binder
    /// types aren't part of umbral's public surface); a `(sql, values)`
    /// accessor lands when EXPLAIN-style integration needs it.
    ///
    /// The rendered placeholder dialect is SQLite's (`?`). When the
    /// dispatched pool is Postgres the actual at-execute rendering
    /// uses `$1`-style placeholders; the `to_sql` debug surface
    /// continues to emit SQLite-style for stability across calls
    /// regardless of which pool is registered.
    pub fn to_sql(&self) -> String {
        let mut q = self.build_query_for("sqlite");
        self.apply_join_related(&mut q);
        self.apply_only_projection(&mut q);
        let (sql, _values) = q.build_sqlx(SqliteQueryBuilder);
        sql
    }

    /// Render the QuerySet's SQL against the **Postgres** dialect,
    /// without running it. Companion to [`Self::to_sql`].
    ///
    /// The two render slightly different placeholder syntax (`?` for
    /// SQLite, `$1..$N` for Postgres) and any Postgres-specific
    /// operators like the array `@>` / `<@` / `&&` family only render
    /// correctly through this entry point — `to_sql`'s SQLite path
    /// leaves `$N` tokens in the template untouched. Use this when
    /// debugging a Postgres query or asserting on the rendered shape
    /// in tests.
    pub fn to_sql_pg(&self) -> String {
        let mut q = self.build_query_for("postgres");
        self.apply_join_related(&mut q);
        self.apply_only_projection(&mut q);
        let (sql, _values) = q.build_sqlx(PostgresQueryBuilder);
        sql
    }

    /// Internal helper — when `.only(...)` was set, swap the SELECT
    /// list for just those columns. Shared by `to_sql` / `to_sql_pg`
    /// so the inspection surface stays in sync with what `values()`
    /// would emit. No-op when `only_cols` is `None`.
    fn apply_only_projection(&self, q: &mut sea_query::SelectStatement) {
        if let Some(cols) = &self.only_cols {
            q.clear_selects();
            for c in cols {
                // A joined alias (`category__name`) is not one of T's own fields: select it plain.
                match T::FIELDS.iter().find(|f| f.name == c.as_str()) {
                    Some(f) => push_typed_column(q, f.name, f.ty),
                    None => {
                        q.column(Alias::new(c.as_str()));
                    }
                }
            }
        }
    }

    /// Internal helper — when `.join_related(name)` was set, wrap the
    /// current query as a subquery and build an outer SELECT that
    /// LEFT JOINs every requested related table (with child columns
    /// aliased as `<field>__<col>`). The subquery wrapper is the
    /// load-bearing trick: WHERE / ORDER BY / LIMIT predicates inside
    /// the inner query reference parent columns only — there's no
    /// JOIN in scope, so bare names like `id` resolve unambiguously
    /// to the parent. Without this wrapper SQLite raises
    /// "ambiguous column name: id" on any predicate sharing a column
    /// name with a JOIN'd table.
    ///
    /// No-op when `join_related` is empty. Unknown field names /
    /// unregistered related models / FK columns missing `fk_target`
    /// are silently skipped — the SQL just won't carry the JOIN and
    /// the caller notices when `ForeignKey::resolved()` stays empty.
    fn apply_join_related(&self, q: &mut sea_query::SelectStatement) {
        if self.join_related.is_empty() {
            return;
        }
        use sea_query::{Expr, Query};
        let registered = crate::migrate::registered_models();

        // Inner-subquery column trim. When `.only(...)` is also set,
        // the outer SELECT only references a subset of parent
        // columns (plus the JOIN'd child columns it gets through
        // its alias). The inner subquery only needs to expose:
        //   - parent columns named in `.only(...)` (intersected
        //     with T::FIELDS so the JOIN aliases like
        //     `category__name` don't leak in here — those live on
        //     the JOIN'd table, not on the parent),
        //   - PLUS the FK columns each `.join_related(name)` needs
        //     for its `ON __p.<name> = <child>.<pk>` clause.
        // WHERE / ORDER BY inside the inner subquery can still
        // reference any parent column (SQL doesn't require an
        // ORDER BY column to be in the SELECT list), so we don't
        // need to promote those. Postgres often skips this prune
        // through subquery boundaries; SQLite usually doesn't —
        // either way trimming here is a measurable win on wide
        // tables (think 30-column Product on a busy hot path).
        if let Some(only) = &self.only_cols {
            let parent_field_names: std::collections::HashSet<&str> =
                T::FIELDS.iter().map(|f| f.name).collect();
            let mut needed: std::collections::HashSet<String> = only
                .iter()
                .filter(|c| parent_field_names.contains(c.as_str()))
                .cloned()
                .collect();
            for jr in &self.join_related {
                // Nested paths only need the FIRST hop's FK column at
                // the parent level; deeper hops join off the prior
                // level's alias, not the parent subquery.
                let join_field = jr.path.split("__").next().unwrap_or(jr.path.as_str());
                if parent_field_names.contains(join_field) {
                    needed.insert(join_field.to_string());
                }
            }
            if !needed.is_empty() {
                q.clear_selects();
                // Stable ordering so the SQL is deterministic
                // across runs (HashSet iteration is not).
                let mut ordered: Vec<String> = needed.into_iter().collect();
                ordered.sort();
                for col in &ordered {
                    match T::FIELDS.iter().find(|f| f.name == col.as_str()) {
                        Some(f) => push_typed_column(q, f.name, f.ty),
                        None => {
                            q.column(Alias::new(col.as_str()));
                        }
                    }
                }
            }
        }

        // Take ownership of the (possibly-trimmed) inner query and
        // re-mount it as the FROM clause of the new outer SELECT.
        let inner = std::mem::replace(q, Query::select().take());
        let parent_alias = Alias::new("__p");
        let mut outer = Query::select();
        outer.from_subquery(inner, parent_alias.clone());
        // Re-project the parent's full column set so the outer SELECT
        // exposes them unaliased — FromRow on `T` reads parent
        // columns by their bare names (`id`, `name`, ...). When
        // `.only(...)` later clears this list in
        // `apply_only_projection`, the inner-subquery trim above
        // means we still didn't pay for columns we ended up
        // dropping anyway.
        for f in T::FIELDS {
            outer.expr(Expr::col((parent_alias.clone(), Alias::new(f.name))));
        }
        // Set when any emitted hop is a RIGHT JOIN — drives the
        // once-per-process old-SQLite advisory after the emit loop.
        let mut emitted_right = false;

        // Heavy-relations epic Task 445: every `join_related` path — a
        // forward-FK chain, an M2M-first chain with an onward FK tail, or a
        // reverse-FK hop — now resolves through the SAME
        // `RelPath::from_path` + `walk_joins` machinery `select_related` /
        // traversal / the aggregate path use, instead of this helper
        // hand-rolling its own FK-chain branch and M2M branch. ONE JOIN
        // builder for every hop kind; only the JOIN EMISSION changed here —
        // the per-hop column projection (`<dotted-path>__<col>` aliases,
        // built below) is byte-identical to what shipped before, because
        // `backend_sqlite`/`backend_pg`'s `hydrate_joined_rels` and
        // `extract_m2m_child_json` decode purely off THOSE output column
        // aliases, never off the internal join-table alias `walk_joins`
        // picks for its own `ON` clauses (which is why that internal
        // alias is free to change here without touching hydration).
        for jr in &self.join_related {
            let field_name = &jr.path;
            let segs: Vec<&str> = field_name.split("__").collect();

            // Resolve the whole path in one shot. An unresolvable path
            // (typo, unregistered model, or a shape `from_path` doesn't
            // support — e.g. an M2M hop deeper than the root) is silently
            // skipped: the same forgiving posture this helper has always
            // had. `validate_join_related_fields` already gates the typed
            // `fetch()` terminal with a loud error before this ever runs;
            // `to_sql`/`to_sql_pg` call this directly with no upfront
            // validation and expect a missing JOIN, not a panic, on a bad
            // field name.
            let Ok(path) = crate::orm::relation::RelPath::from_path::<T>(field_name) else {
                continue;
            };
            if path.hops.is_empty() {
                continue;
            }

            // Which hop does an explicit `jr.kind` (an
            // inner_/left_/right_join_related override) pin? Mirrors the
            // pre-refactor rule exactly: for a plain FK chain it's the
            // DEEPEST hop (`"plugin__author"` pins `author`); for an
            // M2M-first chain it's the M2M hop ITSELF, never its onward FK
            // tail (`"tags__category"`'s `inner_join_related` pins the
            // JOIN to `tags`, not to `category` — the onward chain always
            // auto-infers from its own nullability, same as an
            // untouched intermediate FK hop).
            let last = path.hops.len() - 1;
            let explicit_target_idx = if path.hops[0].kind == crate::orm::relation::HopKind::M2M {
                0
            } else {
                last
            };

            let mut prev_alias = parent_alias.clone();
            for (idx, hop) in path.hops.iter().enumerate() {
                let explicit = if idx == explicit_target_idx {
                    jr.kind
                } else {
                    None
                };
                let mut hop_for_walk = *hop;
                let policy = if explicit == Some(JoinKind::Right) {
                    emitted_right = true;
                    crate::orm::relation::NullJoinPolicy::Right
                } else {
                    // Encode the desired LEFT/INNER choice through
                    // `HopSpec::required` — `walk_joins`'
                    // `LeftForNullable` policy LEFT-joins exactly when
                    // `!hop.required`, so pinning `required` here (rather
                    // than trusting the hop's OWN nullability) is what
                    // lets an explicit `left_`/`inner_join_related`
                    // override the auto-inferred choice on the target hop.
                    let want_left = match explicit {
                        Some(JoinKind::Left) => true,
                        Some(JoinKind::Inner) => false,
                        Some(JoinKind::Right) => unreachable!("handled above"),
                        None => !hop.required,
                    };
                    hop_for_walk.required = !want_left;
                    crate::orm::relation::NullJoinPolicy::LeftForNullable
                };
                // A prefix unique per (field, hop) so several
                // `.join_related(...)` calls in one query — or a nested
                // chain's several hops — never collide on an internal
                // join-table alias. That alias is load-bearing ONLY for
                // this hop's own `ON` clause; every consumer of the
                // rendered SQL (hydration, tests) reads the OUTPUT column
                // aliases projected below instead.
                let prefix = format!("__j_{field_name}_h{idx}_");
                let far_alias = match relation_resolve::walk_joins(
                    &mut outer,
                    prev_alias.clone(),
                    std::slice::from_ref(&hop_for_walk),
                    policy,
                    &prefix,
                    &registered,
                    None,
                ) {
                    Ok(alias) => alias,
                    // Same forgiving posture as the unresolved-path case
                    // above: stop emitting further hops for this field
                    // rather than risk a wrong query.
                    Err(_) => break,
                };
                // Project this hop's own columns aliased by the
                // cumulative dotted path so hydration can rebuild the
                // nested object bottom-up — unchanged from before this
                // refactor. Hop 0 of `plugin__author` is `plugin`, hop 1
                // is `plugin__author`; the M2M hop of `tags__category` is
                // `tags`, its onward hop is `tags__category`.
                if let Some(meta) = registered.iter().find(|m| m.table == hop.to_table) {
                    let col_prefix = segs[..=idx].join("__");
                    for col in &meta.fields {
                        let alias = format!("{col_prefix}__{}", col.name);
                        // gaps8 #45: the joined row's xml / ltree / bit varying columns are
                        // read as text, like every other typed select list.
                        outer.expr_as(
                            typed_column_expr(
                                Expr::col((far_alias.clone(), Alias::new(col.name.as_str()))),
                                col.ty,
                            ),
                            Alias::new(alias),
                        );
                    }
                }
                prev_alias = far_alias;
            }
        }
        // A RIGHT JOIN against SQLite needs >= 3.39; warn once per
        // process. Postgres / no-pool builds stay silent.
        if emitted_right {
            warn_right_join_on_sqlite();
        }
        *q = outer;
    }

    /// Run the SELECT and return every matching row.
    ///
    /// If `.select_related(name)` was called, a follow-up batch query
    /// populates `ForeignKey<U>.resolved` for each named field before
    /// the rows are returned.
    ///
    /// # Reading at scale
    ///
    /// Calling `.fetch()` on an unfiltered, un-limited queryset loads the
    /// entire table into memory. For list views, dashboards, or tables
    /// that grow over time, prefer:
    /// - [`crate::pagination::Paginator`] or `.limit(n).offset(m)` for paged lists,
    /// - [`Self::count`] / [`Self::aggregate`] when you only need totals or sums,
    /// - [`Self::try_for_each`] for bounded-memory batch processing, and
    /// - `ID.in_(page_ids)` batch hydration instead of loading related tables whole.
    ///
    /// In `Environment::Dev`, an unbounded `.fetch()` (no `WHERE` and no `LIMIT`)
    /// that returns more than [`unbounded_fetch_warn_threshold`] rows (default
    /// `1000`) emits a `tracing::warn!` naming the model, table, and call site.
    #[track_caller]
    pub fn fetch(self) -> impl std::future::Future<Output = Result<Vec<T>, sqlx::Error>>
    where
        T: for<'r> sqlx::FromRow<'r, sqlx::sqlite::SqliteRow>
            + for<'r> sqlx::FromRow<'r, sqlx::postgres::PgRow>
            + HydrateRelated,
    {
        let caller = std::panic::Location::caller();
        self.fetch_with_caller(caller)
    }

    async fn fetch_with_caller(
        mut self,
        caller: &'static std::panic::Location<'static>,
    ) -> Result<Vec<T>, sqlx::Error>
    where
        T: for<'r> sqlx::FromRow<'r, sqlx::sqlite::SqliteRow>
            + for<'r> sqlx::FromRow<'r, sqlx::postgres::PgRow>
            + HydrateRelated,
    {
        let is_unbounded =
            self.predicates.is_empty() && self.user_limit.is_none() && self.user_offset.is_none();
        // Heavy-relations epic, Task 2b: a to-many relation accessor whose
        // backing `M2M`/`ReverseSet` field was `.prefetch_related(...)`-
        // loaded attaches the row set here (see the `prefetched` field's doc
        // comment). Every builder method that could make this cache stale
        // clears the slot back to `None`, so by the time we reach this
        // terminal a `Some` here is always safe to serve directly — zero
        // further queries. `.take()` moves the rows out (no `T: Clone`
        // needed) since `self` is owned here.
        if let Some(rows) = self.prefetched.take() {
            return Ok(rows);
        }
        if self.only_cols.is_some() {
            return Err(only_with_typed_terminal_error("fetch"));
        }
        self.check_annotations()?;
        // Fast path: no relations requested — avoid cloning relation Vecs or
        // deep-cloning the SelectStatement AST, and decode rows positionally
        // via `from_*_row_indexed` (avoids per-column HashMap name lookups).
        if self.select_related.is_empty()
            && self.prefetch_related.is_empty()
            && self.join_related.is_empty()
        {
            let mut rows =
                match resolve_pool::<T>(self.explicit_pool.clone(), crate::db::RouteOp::Read) {
                    DbPool::Sqlite(pool) => {
                        let q = self.take_query_for("sqlite");
                        let (sql, values) = q.build_sqlx(SqliteQueryBuilder);
                        let raw_rows = sqlx::query_with::<sqlx::Sqlite, _>(
                            sqlx::AssertSqlSafe(sql.as_str()),
                            values,
                        )
                        .fetch_all(&pool)
                        .await?;
                        let mut out = Vec::with_capacity(raw_rows.len());
                        for row in &raw_rows {
                            out.push(T::from_sqlite_row_indexed(row)?);
                        }
                        out
                    }
                    DbPool::Postgres(pool) => {
                        let q = self.take_query_for("postgres");
                        let (sql, values) = q.build_sqlx(PostgresQueryBuilder);
                        let raw_rows = sqlx::query_with::<sqlx::Postgres, _>(
                            sqlx::AssertSqlSafe(sql.as_str()),
                            values,
                        )
                        .fetch_all(&pool)
                        .await?;
                        let mut out = Vec::with_capacity(raw_rows.len());
                        for row in &raw_rows {
                            out.push(T::from_pg_row_indexed(row)?);
                        }
                        out
                    }
                };
            if !T::M2M_RELATIONS.is_empty() {
                for r in &mut rows {
                    r.set_m2m_parent_ids();
                }
            }
            if is_unbounded {
                maybe_warn_unbounded_fetch::<T>(rows.len(), caller);
            }
            return Ok(rows);
        }
        let sr_fields = self.select_related.clone();
        let prefetch_fields = self.prefetch_related.clone();
        let join_reqs = self.join_related.clone();
        let join_fields: Vec<String> = join_reqs.iter().map(|j| j.path.clone()).collect();
        // Validate join_related field names up front so a typo or an
        // M2M field name doesn't silently no-op (it used to render a
        // SELECT with no JOIN). Pre-#42 the failure mode was
        // `ForeignKey::resolved()` stays None and the caller debugs
        // the wrong thing. Now they get a typed error.
        validate_join_related_fields::<T>(&join_fields)?;
        // The turbofish on `query_as_with::<DB, _, _>` is load-bearing:
        // with both `sqlx-sqlite` and `sqlx-postgres` features on
        // sea-query-binder, `SqlxValues` implements `IntoArguments` for
        // both backends, so the compiler can't infer DB from the values
        // alone. Naming DB explicitly pins which `FromRow` bound is
        // checked.
        // Split join_fields into FK vs M2M groups up front. The
        // M2M branch needs parent dedup (one parent row per JOIN
        // combo would surface duplicate Ts to the caller); the FK
        // branch is one-to-one with rows.
        // A path whose FIRST segment is an M2M field routes to the M2M
        // group even when it continues with an onward FK chain
        // (`"tags__category"`): the junction double-join + parent dedup
        // live on the M2M side, and the onward FK nests into each child.
        let (m2m_join_fields, fk_join_fields): (Vec<String>, Vec<String>) =
            join_fields.iter().cloned().partition(|f| {
                let first = f.split("__").next().unwrap_or(f.as_str());
                T::M2M_RELATIONS.iter().any(|r| r.field_name == first)
            });
        let has_m2m_join = !m2m_join_fields.is_empty();

        let resolved_pool = resolve_pool::<T>(self.explicit_pool.clone(), crate::db::RouteOp::Read);
        let mut rows = match resolved_pool {
            DbPool::Sqlite(ref pool) => {
                let mut q = self.build_query_for("sqlite");
                self.apply_join_related(&mut q);
                let (sql, values) = q.build_sqlx(SqliteQueryBuilder);
                if join_fields.is_empty() {
                    let raw_rows = sqlx::query_with::<sqlx::Sqlite, _>(
                        sqlx::AssertSqlSafe(sql.as_str()),
                        values,
                    )
                    .fetch_all(pool)
                    .await?;
                    let mut typed = Vec::with_capacity(raw_rows.len());
                    for row in &raw_rows {
                        typed.push(T::from_sqlite_row_indexed(row)?);
                    }
                    typed
                } else if !has_m2m_join {
                    // FK-only JOIN path: one row in → one T out.
                    let raw_rows = sqlx::query_with::<sqlx::Sqlite, _>(
                        sqlx::AssertSqlSafe(sql.as_str()),
                        values,
                    )
                    .fetch_all(pool)
                    .await?;
                    let join_plan = backend_sqlite::JoinPlan::build::<T>(&fk_join_fields);
                    let mut typed = Vec::with_capacity(raw_rows.len());
                    for row in &raw_rows {
                        let mut t = T::from_sqlite_row_indexed(row)?;
                        backend_sqlite::hydrate_joined_rels_with_plan::<T>(
                            &mut t, row, &join_plan,
                        )?;
                        typed.push(t);
                    }
                    typed
                } else {
                    // Mixed (FK + M2M) or pure M2M JOIN path:
                    // dedup parents, collect M2M children per
                    // (parent_pk, field).
                    let raw_rows = sqlx::query_with::<sqlx::Sqlite, _>(
                        sqlx::AssertSqlSafe(sql.as_str()),
                        values,
                    )
                    .fetch_all(pool)
                    .await?;
                    dedup_decode_sqlite::<T>(&raw_rows, &fk_join_fields, &m2m_join_fields)?
                }
            }
            DbPool::Postgres(ref pool) => {
                let mut q = self.build_query_for("postgres");
                self.apply_join_related(&mut q);
                let (sql, values) = q.build_sqlx(PostgresQueryBuilder);
                if join_fields.is_empty() {
                    let raw_rows = sqlx::query_with::<sqlx::Postgres, _>(
                        sqlx::AssertSqlSafe(sql.as_str()),
                        values,
                    )
                    .fetch_all(pool)
                    .await?;
                    let mut typed = Vec::with_capacity(raw_rows.len());
                    for row in &raw_rows {
                        typed.push(T::from_pg_row_indexed(row)?);
                    }
                    typed
                } else if !has_m2m_join {
                    let raw_rows = sqlx::query_with::<sqlx::Postgres, _>(
                        sqlx::AssertSqlSafe(sql.as_str()),
                        values,
                    )
                    .fetch_all(pool)
                    .await?;
                    let join_plan = backend_sqlite::JoinPlan::build::<T>(&fk_join_fields);
                    let mut typed = Vec::with_capacity(raw_rows.len());
                    for row in &raw_rows {
                        let mut t = T::from_pg_row_indexed(row)?;
                        backend_pg::hydrate_joined_rels_with_plan::<T>(&mut t, row, &join_plan)?;
                        typed.push(t);
                    }
                    typed
                } else {
                    let raw_rows = sqlx::query_with::<sqlx::Postgres, _>(
                        sqlx::AssertSqlSafe(sql.as_str()),
                        values,
                    )
                    .fetch_all(pool)
                    .await?;
                    dedup_decode_pg::<T>(&raw_rows, &fk_join_fields, &m2m_join_fields)?
                }
            }
        };
        // BUG-16 step 2: wire each row's PK into its `M2M<U>` slots so
        // `add`/`remove`/`clear` know which parent they belong to.
        // No-op for models with no M2M fields.
        if !T::M2M_RELATIONS.is_empty() {
            for r in &mut rows {
                r.set_m2m_parent_ids();
            }
        }
        if !sr_fields.is_empty() {
            hydrate_select_related::<T>(&mut rows, &sr_fields, &resolved_pool).await?;
        }
        if !prefetch_fields.is_empty() {
            hydrate_prefetch_related::<T>(&mut rows, &prefetch_fields, &resolved_pool).await?;
        }
        if is_unbounded {
            maybe_warn_unbounded_fetch::<T>(rows.len(), caller);
        }
        Ok(rows)
    }

    /// Feature 29 Phase 1 — chunked streaming via a callback.
    ///
    /// Runs the SELECT in pages of `chunk_size` rows and invokes
    /// `callback` once per row. Memory bound = `chunk_size *
    /// sizeof::<T>` instead of the full row count `fetch()` would
    /// buffer, so this is the right shape for million-row exports,
    /// migrations, and batch transforms.
    ///
    /// Deliberately NOT named `iterator()` — that name suggests a
    /// `Stream`-shaped return value, which would force a
    /// `futures-util` dep. The callback shape is idiomatic Rust,
    /// requires no new crates, and ships the same memory bound. A
    /// future `iterator()` returning `BoxStream<T>` can land later
    /// once `futures-util` is in the workspace for some other reason
    /// (likely SSE / WebSockets).
    ///
    /// Error contract: the callback may return any error type `E`.
    /// SQL failures become `TryForEachError::Sqlx`; callback errors
    /// become `TryForEachError::Callback(e)`. The first error stops
    /// the walk — subsequent rows are not fetched.
    ///
    /// Caveats: pages are stable only if the result set isn't being
    /// mutated concurrently. For consistent-snapshot iteration over
    /// a live table, wrap the call in a serialised-or-repeatable-read
    /// transaction. `select_related`, `prefetch_related`, `join_related`,
    /// and `.only()` are NOT applied by `try_for_each` — chaining any of
    /// them returns an error rather than silently dropping them (gaps7 #92).
    /// Each yielded row has its `M2M` parent ids wired (`set_m2m_parent_ids`).
    pub async fn try_for_each<F, E>(
        self,
        chunk_size: usize,
        mut callback: F,
    ) -> Result<(), TryForEachError<E>>
    where
        T: for<'r> sqlx::FromRow<'r, sqlx::sqlite::SqliteRow>
            + for<'r> sqlx::FromRow<'r, sqlx::postgres::PgRow>
            + HydrateRelated,
        F: FnMut(T) -> Result<(), E>,
    {
        self.check_annotations().map_err(TryForEachError::Sqlx)?;
        guard_pg_terminal_unsupported(
            "try_for_each",
            &self.select_related,
            &self.prefetch_related,
            &self.join_related,
            &self.only_cols,
        )
        .map_err(TryForEachError::Sqlx)?;
        let chunk_size = chunk_size.max(1);
        let pool = resolve_pool::<T>(self.explicit_pool.clone(), crate::db::RouteOp::Read);
        // gaps4 #27: honor a caller `.limit(n)` as a TOTAL cap across the whole
        // scan. `try_for_each` manages its own LIMIT/OFFSET paging, and it used
        // to overwrite the statement's LIMIT unconditionally — so a caller who
        // wrote `.limit(100).try_for_each(...)` silently walked the entire
        // table. Tracked separately because sea-query won't hand its LIMIT back.
        let total_cap = self.user_limit;
        let mut seen: u64 = 0;
        // Start paging from a caller-supplied `.offset(n)` (tracked via
        // `user_offset`) rather than 0, so rows the caller asked to skip stay
        // skipped — the OFFSET twin of the `user_limit` cap above.
        let mut offset: u64 = self.user_offset.unwrap_or(0);
        loop {
            // Never fetch more than the remaining cap allows.
            let this_chunk = match total_cap {
                // `std::cmp::min`, not `.min(..)`: `ExprTrait` is in scope here and also has a `min`.
                Some(cap) => std::cmp::min(chunk_size as u64, cap.saturating_sub(seen)),
                None => chunk_size as u64,
            };
            if this_chunk == 0 {
                break;
            }
            let mut rows: Vec<T> = match &pool {
                DbPool::Sqlite(pg) => {
                    let mut q = self.build_query_for("sqlite");
                    q.limit(this_chunk).offset(offset);
                    let (sql, values) = q.build_sqlx(SqliteQueryBuilder);
                    sqlx::query_as_with::<sqlx::Sqlite, T, _>(
                        sqlx::AssertSqlSafe(sql.as_str()),
                        values,
                    )
                    .fetch_all(pg)
                    .await
                    .map_err(TryForEachError::Sqlx)?
                }
                DbPool::Postgres(pg) => {
                    let mut q = self.build_query_for("postgres");
                    q.limit(this_chunk).offset(offset);
                    let (sql, values) = q.build_sqlx(PostgresQueryBuilder);
                    sqlx::query_as_with::<sqlx::Postgres, T, _>(sqlx::AssertSqlSafe(sql), values)
                        .fetch_all(pg)
                        .await
                        .map_err(TryForEachError::Sqlx)?
                }
            };
            let fetched = rows.len();
            if fetched == 0 {
                break;
            }
            for mut row in rows.drain(..) {
                row.set_m2m_parent_ids();
                callback(row).map_err(TryForEachError::Callback)?;
            }
            seen += fetched as u64;
            // A short read (fewer than we asked for) means the source is
            // exhausted; and once we've hit the cap there's nothing more to do.
            if (fetched as u64) < this_chunk {
                break;
            }
            offset += fetched as u64;
        }
        Ok(())
    }

    /// Run the SELECT with LIMIT 1 and return the first row, if any.
    pub async fn first(mut self) -> Result<Option<T>, sqlx::Error>
    where
        T: for<'r> sqlx::FromRow<'r, sqlx::sqlite::SqliteRow>
            + for<'r> sqlx::FromRow<'r, sqlx::postgres::PgRow>
            + HydrateRelated,
    {
        if self.only_cols.is_some() {
            return Err(only_with_typed_terminal_error("first"));
        }
        // Review #2: delegate to `fetch()` with LIMIT 1 so select_related,
        // prefetch_related, AND join_related are all hydrated. `first()`
        // used to build a plain query and hydrate only select_related, so
        // `.prefetch_related("tags").first()` returned an unprefetched row
        // and `.join_related("author").first()` an unresolved join — both
        // silently. (For a to-many `join_related`, LIMIT 1 truncates the
        // joined children the same way `fetch()` does with `.limit(1)`;
        // prefer `prefetch_related` there.)
        self.query.limit(1);
        self.user_limit = Some(1);
        // Fast path: single-row read without relations or annotations uses
        // `fetch_optional` directly and skips `fetch_all` + Vec allocation.
        if self.prefetched.is_none()
            && self.select_related.is_empty()
            && self.prefetch_related.is_empty()
            && self.join_related.is_empty()
            && self.annotations.is_empty()
        {
            let mut row =
                match resolve_pool::<T>(self.explicit_pool.clone(), crate::db::RouteOp::Read) {
                    DbPool::Sqlite(pool) => {
                        let q = self.take_query_for("sqlite");
                        let (sql, values) = q.build_sqlx(SqliteQueryBuilder);
                        sqlx::query_with::<sqlx::Sqlite, _>(
                            sqlx::AssertSqlSafe(sql.as_str()),
                            values,
                        )
                        .fetch_optional(&pool)
                        .await?
                        .as_ref()
                        .map(T::from_sqlite_row_indexed)
                        .transpose()?
                    }
                    DbPool::Postgres(pool) => {
                        let q = self.take_query_for("postgres");
                        let (sql, values) = q.build_sqlx(PostgresQueryBuilder);
                        sqlx::query_with::<sqlx::Postgres, _>(
                            sqlx::AssertSqlSafe(sql.as_str()),
                            values,
                        )
                        .fetch_optional(&pool)
                        .await?
                        .as_ref()
                        .map(T::from_pg_row_indexed)
                        .transpose()?
                    }
                };
            if let Some(ref mut r) = row
                && !T::M2M_RELATIONS.is_empty()
            {
                r.set_m2m_parent_ids();
            }
            return Ok(row);
        }
        let rows = self.fetch().await?;
        Ok(rows.into_iter().next())
    }

    /// Return the row with the smallest value in `col_name`. Sugar
    /// for `order_by(col.asc()).first()`. The `earliest('created_at')`
    /// terminal.
    ///
    /// Takes a `&'static str` column name (same shape as
    /// `select_related`) so the call site stays terse:
    /// `.earliest("created_at")` reads naturally without spelling out
    /// `.asc()`.
    pub async fn earliest(self, col_name: &'static str) -> Result<Option<T>, sqlx::Error>
    where
        T: for<'r> sqlx::FromRow<'r, sqlx::sqlite::SqliteRow>
            + for<'r> sqlx::FromRow<'r, sqlx::postgres::PgRow>
            + HydrateRelated,
    {
        self.order_by(OrderExpr::new(col_name, false)).first().await
    }

    /// Return the row with the largest value in `col_name`. Sugar
    /// for `order_by(col.desc()).first()`. The `latest('created_at')`
    /// terminal.
    pub async fn latest(self, col_name: &'static str) -> Result<Option<T>, sqlx::Error>
    where
        T: for<'r> sqlx::FromRow<'r, sqlx::sqlite::SqliteRow>
            + for<'r> sqlx::FromRow<'r, sqlx::postgres::PgRow>
            + HydrateRelated,
    {
        self.order_by(OrderExpr::new(col_name, true)).first().await
    }

    /// Fetch many rows by their primary keys and return a
    /// `HashMap<T::PrimaryKey, T>` keyed by PK. The everyday companion to
    /// a cached list of ids — `User::objects().in_bulk(user_ids)` gives
    /// you direct lookup access without a second `.iter().find(...)` pass
    /// per id.
    ///
    /// Missing ids are silently absent from the map; callers that
    /// need the existence check can compare `map.len()` to
    /// `pks.len()`. Empty input is a no-op (returns the empty map).
    ///
    /// PK-agnostic (PK lift — was `Vec<i64>` / `HashMap<i64, T>`): the key
    /// is the model's `PrimaryKey` type, so i64-, String/slug-, and
    /// Uuid-keyed models all work. The map key requires `Hash + Eq`,
    /// which every standard PK type (integers, `String`, `Uuid`) satisfies.
    pub async fn in_bulk(
        self,
        pks: Vec<T::PrimaryKey>,
    ) -> Result<HashMap<T::PrimaryKey, T>, sqlx::Error>
    where
        T: for<'r> sqlx::FromRow<'r, sqlx::sqlite::SqliteRow>
            + for<'r> sqlx::FromRow<'r, sqlx::postgres::PgRow>
            + HydrateRelated,
        T::PrimaryKey: std::hash::Hash + Eq,
    {
        if pks.is_empty() {
            return Ok(HashMap::new());
        }
        let pk_name = pk_field::<T>().map(|f| f.name).unwrap_or("id");
        // Each PK converts to a `sea_query::Value` (the `PrimaryKey` trait
        // bounds `Into<sea_query::Value>`); wrap as a `SimpleExpr` for the
        // IN-list so any PK shape binds correctly.
        let pk_pred: Predicate<T> = Predicate::new(
            Expr::col(Alias::new(pk_name)).is_in(
                pks.into_iter()
                    .map(|p| sea_query::SimpleExpr::Value(p.into())),
            ),
        );
        let rows = self.filter(pk_pred).fetch().await?;
        let mut out: HashMap<T::PrimaryKey, T> = HashMap::with_capacity(rows.len());
        for row in rows {
            out.insert(row.primary_key(), row);
        }
        Ok(out)
    }

    /// Return the database's execution plan for this query as a
    /// plain-text string. Doesn't run the underlying query — just
    /// asks the DB how it would be executed.
    ///
    /// Backend dispatch:
    ///
    /// - SQLite: `EXPLAIN QUERY PLAN <sql>` — returns the planner's
    ///   nested loop hierarchy, one row per access step.
    /// - Postgres: `EXPLAIN <sql>` — returns the default text plan.
    ///   For machine-readable output use raw sqlx with
    ///   `EXPLAIN (FORMAT JSON)`; the framework defaults to text
    ///   because most callers want eyeball-able output.
    ///
    /// Lines are joined with newlines. The returned string is what a
    /// developer would paste into a debugger or a perf-review issue.
    pub async fn explain(self) -> Result<String, sqlx::Error> {
        // Annotations are part of the built query (they render inside
        // build_query_for), so the plan below includes them — but a
        // poisoned annotation (unknown relation) must fail loudly
        // here, not silently vanish from the plan.
        self.check_annotations()?;
        let pool = resolve_pool::<T>(self.explicit_pool.clone(), crate::db::RouteOp::Read);
        let backend = pool.backend_name();
        let q = self.build_query_for(backend);
        match pool {
            DbPool::Sqlite(pool) => {
                let (sql, vals) = q.build_sqlx(SqliteQueryBuilder);
                let explain_sql = format!("EXPLAIN QUERY PLAN {sql}");
                let rows = sqlx::query_with::<sqlx::Sqlite, _>(
                    sqlx::AssertSqlSafe(explain_sql.as_str()),
                    vals,
                )
                .fetch_all(&pool)
                .await?;
                let mut out = String::new();
                for row in &rows {
                    use sqlx::Row;
                    // SQLite returns: id, parent, notused, detail.
                    // The `detail` column is the human-readable step.
                    let detail: String = row.try_get("detail")?;
                    if !out.is_empty() {
                        out.push('\n');
                    }
                    out.push_str(&detail);
                }
                Ok(out)
            }
            DbPool::Postgres(pool) => {
                let (sql, vals) = q.build_sqlx(PostgresQueryBuilder);
                let explain_sql = format!("EXPLAIN {sql}");
                let rows =
                    sqlx::query_with::<sqlx::Postgres, _>(sqlx::AssertSqlSafe(explain_sql), vals)
                        .fetch_all(&pool)
                        .await?;
                let mut out = String::new();
                for row in &rows {
                    use sqlx::Row;
                    // Postgres EXPLAIN returns one column named
                    // "QUERY PLAN", one row per line of the plan.
                    let line: String = row.try_get("QUERY PLAN")?;
                    if !out.is_empty() {
                        out.push('\n');
                    }
                    out.push_str(&line);
                }
                Ok(out)
            }
        }
    }

    /// Run `SELECT COUNT(*)` against the same FROM + WHERE.
    ///
    /// Reshapes the query rather than wrapping the existing SELECT: the
    /// projection becomes `COUNT(*)` and LIMIT/OFFSET drop away. ORDER
    /// BY is harmless on a scalar aggregate and is left in place. The
    /// row type is `(i64,)` so the FromRow constraint comes from sqlx's
    /// tuple impl rather than the user struct — count() doesn't need
    /// T's FromRow bounds.
    pub async fn count(self) -> Result<i64, sqlx::Error> {
        // Heavy-relations epic, Task 2b — see `fetch()`'s matching check and
        // the `prefetched` field's doc comment.
        if let Some(rows) = &self.prefetched {
            return Ok(rows.len() as i64);
        }
        self.check_annotations()?;
        let pool = resolve_pool::<T>(self.explicit_pool.clone(), crate::db::RouteOp::Read);
        let backend = pool.backend_name();
        // Build the dialect-appropriate filtered query first, then
        // rebuild as COUNT. Doing it in this order keeps the predicate
        // walk pluggable per backend without duplicating the COUNT
        // rewrite logic across branches.
        let mut rebuilt = self.build_query_for(backend);
        rebuilt.clear_selects();
        // Phase 1 Task 4 — a leaf-DISTINCT QuerySet (deep to-many chain) must
        // count DISTINCT leaf rows, not the JOIN-multiplied row count. A plain
        // `COUNT(*)` under the traversal JOINs would over-count a leaf reachable
        // via multiple paths; `COUNT(DISTINCT <leaf>.<pk>)` collapses those.
        // (`build_query_for` also stamped `SELECT DISTINCT`, which is a harmless
        // no-op wrapping a single aggregate row.) `.with_duplicates()` clears
        // `leaf_distinct`, so the raw-multiplicity `COUNT(*)` applies instead.
        if let Some((table, pk_col)) = &self.leaf_distinct {
            rebuilt.expr(Func::count_distinct(Expr::col((
                Alias::new(table.as_str()),
                Alias::new(pk_col.as_str()),
            ))));
        } else {
            // Postgres rejects `"*"` as a quoted identifier (SQLite tolerates
            // it); use sea_query's Asterisk token which renders bare `*`
            // on both backends.
            rebuilt.expr(Func::count(Expr::col(sea_query::Asterisk)));
        }
        rebuilt.clear_order_by();
        rebuilt.reset_limit();
        rebuilt.reset_offset();

        match pool {
            DbPool::Sqlite(pool) => {
                let (sql, values) = rebuilt.build_sqlx(SqliteQueryBuilder);
                let (n,): (i64,) = sqlx::query_as_with::<sqlx::Sqlite, (i64,), _>(
                    sqlx::AssertSqlSafe(sql.as_str()),
                    values,
                )
                .fetch_one(&pool)
                .await?;
                Ok(n)
            }
            DbPool::Postgres(pool) => {
                let (sql, values) = rebuilt.build_sqlx(PostgresQueryBuilder);
                let (n,): (i64,) = sqlx::query_as_with::<sqlx::Postgres, (i64,), _>(
                    sqlx::AssertSqlSafe(sql.as_str()),
                    values,
                )
                .fetch_one(&pool)
                .await?;
                Ok(n)
            }
        }
    }

    /// Return whether any row matches.
    ///
    /// M1 keeps the simple form: add LIMIT 1, fetch, check non-empty.
    /// A later milestone may swap the projection for `SELECT 1` to
    /// skip column materialisation.
    pub async fn exists(mut self) -> Result<bool, sqlx::Error>
    where
        T: for<'r> sqlx::FromRow<'r, sqlx::sqlite::SqliteRow>
            + for<'r> sqlx::FromRow<'r, sqlx::postgres::PgRow>
            + HydrateRelated,
    {
        // Heavy-relations epic, Task 2b: check the cache BEFORE modifying
        // the query — otherwise `exists()` would defeat its own cache hit.
        if let Some(rows) = &self.prefetched {
            return Ok(!rows.is_empty());
        }
        self.check_annotations()?;
        let pool = resolve_pool::<T>(self.explicit_pool.clone(), crate::db::RouteOp::Read);
        self.query.limit(1);
        match pool {
            DbPool::Sqlite(pool) => {
                let mut q = self.take_query_for("sqlite");
                q.clear_selects().expr(sea_query::Expr::val(1i32));
                let (sql, values) = q.build_sqlx(SqliteQueryBuilder);
                let found: Option<(i32,)> = sqlx::query_as_with::<sqlx::Sqlite, _, _>(
                    sqlx::AssertSqlSafe(sql.as_str()),
                    values,
                )
                .fetch_optional(&pool)
                .await?;
                Ok(found.is_some())
            }
            DbPool::Postgres(pool) => {
                let mut q = self.take_query_for("postgres");
                q.clear_selects().expr(sea_query::Expr::val(1i32));
                let (sql, values) = q.build_sqlx(PostgresQueryBuilder);
                let found: Option<(i32,)> = sqlx::query_as_with::<sqlx::Postgres, _, _>(
                    sqlx::AssertSqlSafe(sql.as_str()),
                    values,
                )
                .fetch_optional(&pool)
                .await?;
                Ok(found.is_some())
            }
        }
    }

    /// `.get()` — the exactly-one terminal.
    ///
    /// Returns `Ok(row)` when the filter chain matches exactly one
    /// row. The two not-exactly-one cases each get their own
    /// `GetError` variant so the caller can branch deliberately:
    ///
    /// - [`GetError::NotFound`] — zero rows matched. The right
    ///   choice for "fetch the row this user just clicked on; 404
    ///   if it's gone."
    /// - [`GetError::MultipleObjectsReturned`] — more than one row
    ///   matched. The right choice for filters that should be
    ///   uniquely-keyed (e.g. `.filter(user::EMAIL.eq("..."))`
    ///   when email has a UNIQUE constraint); a result of 2+ is a
    ///   data-integrity bug worth crashing on.
    /// - The underlying sqlx error wraps as [`GetError::Sqlx`].
    ///
    /// Internally this issues `SELECT ... LIMIT 2` — the cheapest
    /// way to distinguish "one row" from "many." The second row, if
    /// it exists, isn't materialised beyond the bare FromRow call.
    ///
    /// ```ignore
    /// match Post::objects().filter(post::ID.eq(42)).get().await {
    ///     Ok(p)                                            => /* render */,
    ///     Err(GetError::NotFound)                          => /* 404 */,
    ///     Err(GetError::MultipleObjectsReturned)           => unreachable!("ID is unique"),
    ///     Err(GetError::Sqlx(e))                           => /* 500 */,
    /// }
    /// ```
    pub async fn get(self) -> Result<T, GetError>
    where
        T: for<'r> sqlx::FromRow<'r, sqlx::sqlite::SqliteRow>
            + for<'r> sqlx::FromRow<'r, sqlx::postgres::PgRow>
            + HydrateRelated,
    {
        let mut rows = self.limit(2).fetch().await.map_err(GetError::Sqlx)?;
        match rows.len() {
            0 => Err(GetError::NotFound),
            1 => Ok(rows.pop().unwrap()),
            _ => Err(GetError::MultipleObjectsReturned),
        }
    }

    // =====================================================================
    // Postgres-only terminals (Phase 4.1).
    //
    // Models with Postgres-only field types (`Vec<T>` arrays, the future
    // Hstore / CIDR / FullTextSearch types) can't satisfy the dual
    // FromRow bound on `fetch` / `first` / `count` / `exists`. These
    // `_pg` variants bound on `FromRow<PgRow>` alone, take the pool as
    // an argument, and skip the dispatch — the call site explicitly
    // says "this model is Postgres-only."
    //
    // For models with portable fields, the existing `fetch` etc. stay
    // the recommended call: they pick up the ambient pool and route
    // through `.on(&pool)` / `.on_pg(&pool)` overrides exactly as
    // Phase 2.5 documented.
    // =====================================================================

    // =====================================================================
    // Write terminals — DELETE and UPDATE.
    //
    // Both apply the accumulated filter predicates as the WHERE clause,
    // dispatch to the resolved pool's backend, and return the affected-
    // rows count from sqlx. No row materialisation — DELETE is keyless,
    // and UPDATE doesn't do a RETURNING read-back at v1 (use
    // `.filter(...).fetch()` after a write if you need the updated
    // rows back).
    //
    // **Without a `.filter(...)`, both terminals affect every row in
    // the table.** That mirrors raw SQL semantics; the type system
    // can't distinguish "I forgot the filter" from "I really meant to
    // truncate." Users protecting against accidental full-table writes
    // wrap their callers or assert a row count via `.count()` first.
    // =====================================================================

    /// Project the query to only the named columns, returning a
    /// vector of `serde_json::Value::Object` rows instead of typed
    /// `T` instances. The columns-projection terminal: `values('id', 'title')`.
    ///
    /// Use when a list view only needs a few fields — skipping the
    /// 50KB body BLOB on every Post saves both memory and the
    /// FromRow hydration overhead. Each returned `Value` is an
    /// object keyed by the requested column names, with values
    /// typed per the column's declared SqlType (integers stay
    /// integers, booleans stay booleans, dates render as ISO
    /// strings).
    ///
    /// Unknown column names fail loudly with
    /// `sqlx::Error::Protocol` naming the offending column.
    /// Composes with `filter`, `exclude`, `order_by`, `limit`,
    /// `offset` exactly the way the typed terminals do.
    ///
    /// ```rust,ignore
    /// let rows = Post::objects()
    ///     .filter(post::PUBLISHED.eq(true))
    ///     .order_by(post::ID.desc())
    ///     .values(&["id", "title"])
    ///     .await?;
    /// // [ { "id": 3, "title": "c" }, ... ]
    /// ```
    pub async fn values(self, columns: &[&str]) -> Result<Vec<JsonValue>, sqlx::Error> {
        self.check_annotations()?;
        // Gap #46 follow-up: if any name uses `__` traversal
        // (`author__id`), route to the JOIN-aware path that builds
        // nested per-relation JSON objects. The unbranched path
        // below stays byte-for-byte identical for the common
        // parent-cols-only case.
        if columns.iter().any(|c| c.contains("__")) {
            return self.values_with_traversal(columns).await;
        }
        let meta = crate::migrate::ModelMeta::for_::<T>();
        // Resolve every requested name against the model's metadata
        // up front so an unknown column errors before any SQL runs.
        let mut chosen: Vec<&crate::migrate::Column> = Vec::with_capacity(columns.len());
        for name in columns {
            let col = meta
                .fields
                .iter()
                .find(|c| c.name == *name)
                .ok_or_else(|| {
                    sqlx::Error::Protocol(format!(
                        "umbral::orm::values: unknown column `{}` on model `{}`",
                        name,
                        T::NAME
                    ))
                })?;
            chosen.push(col);
        }
        let pool = resolve_pool::<T>(self.explicit_pool.clone(), crate::db::RouteOp::Read);
        let backend = pool.backend_name();
        // Build the base query (predicates + ORDER BY) then swap its
        // SELECT list for only the requested columns.
        let mut q = self.build_query_for(backend);
        q.clear_selects();
        for col in &chosen {
            // gaps8 #71: xml / ltree / bit varying are read as `CAST(.. AS text)`; every
            // other column is selected exactly as before.
            push_typed_column(&mut q, col.name.as_str(), col.ty);
        }
        match pool {
            DbPool::Sqlite(pool) => {
                let (sql, vals) = q.build_sqlx(SqliteQueryBuilder);
                let rows =
                    sqlx::query_with::<sqlx::Sqlite, _>(sqlx::AssertSqlSafe(sql.as_str()), vals)
                        .fetch_all(&pool)
                        .await?;
                let mut out: Vec<JsonValue> = Vec::with_capacity(rows.len());
                for row in &rows {
                    let mut obj = serde_json::Map::with_capacity(chosen.len());
                    for col in &chosen {
                        let v = crate::orm::dynamic::decode_to_json(row, col)?;
                        obj.insert(col.name.clone(), v);
                    }
                    out.push(JsonValue::Object(obj));
                }
                Ok(out)
            }
            DbPool::Postgres(pool) => {
                let (sql, vals) = q.build_sqlx(PostgresQueryBuilder);
                let rows = sqlx::query_with::<sqlx::Postgres, _>(sqlx::AssertSqlSafe(sql), vals)
                    .fetch_all(&pool)
                    .await?;
                let mut out: Vec<JsonValue> = Vec::with_capacity(rows.len());
                for row in &rows {
                    let mut obj = serde_json::Map::with_capacity(chosen.len());
                    for col in &chosen {
                        let v = crate::orm::dynamic::decode_pg_to_json(row, col)?;
                        obj.insert(col.name.clone(), v);
                    }
                    out.push(JsonValue::Object(obj));
                }
                Ok(out)
            }
        }
    }

    /// `.values("author__name")`-style traversal. One-hop only at
    /// v1 (`a__b`, not `a__b__c` — that fails loudly so the user
    /// doesn't get a silent partial result). Emits one LEFT JOIN
    /// per distinct relation referenced, aliases child columns as
    /// `<rel>__<col>`, and returns each row as a nested JSON
    /// object: `{id, title, author: {id, name}, editor: {id}}`.
    ///
    /// A LEFT JOIN miss (nullable FK pointing at nothing) maps the
    /// whole relation key to `Value::Null` rather than a nested
    /// object full of nulls — caller code that branches on
    /// `obj["author"].is_null()` works naturally.
    ///
    /// Validates every name up front so a typo errors before any
    /// SQL runs. Unknown parent col / non-FK relation name /
    /// unknown child col / deeper-than-one-hop path all surface
    /// distinct messages.
    async fn values_with_traversal(self, columns: &[&str]) -> Result<Vec<JsonValue>, sqlx::Error> {
        use sea_query::{Expr, Query};
        let meta = crate::migrate::ModelMeta::for_::<T>();
        let registered = crate::migrate::registered_models();

        // Split each column name into (relation, child_col) or
        // (None, parent_col). Reject paths with more than one `__`
        // hop — nested traversal across two relation layers is a
        // separate piece of work (it'd need to chain JOINs and
        // build doubly-nested JSON).
        let mut parent_cols: Vec<String> = Vec::new();
        let mut per_rel: std::collections::BTreeMap<String, Vec<String>> =
            std::collections::BTreeMap::new();
        for raw in columns {
            let mut parts = raw.splitn(3, "__");
            let first = parts.next().unwrap_or("");
            let second = parts.next();
            let third = parts.next();
            if third.is_some() {
                return Err(sqlx::Error::Protocol(format!(
                    "umbral::orm::values: nested `{raw}` is not supported in v1 \
                     (one-hop only — `a__b`, not `a__b__c`)"
                )));
            }
            match second {
                Some(child) => {
                    per_rel
                        .entry(first.to_string())
                        .or_default()
                        .push(child.to_string());
                }
                None => parent_cols.push(first.to_string()),
            }
        }

        // Validate every parent name against T::FIELDS.
        for name in &parent_cols {
            if !meta.fields.iter().any(|c| c.name == *name) {
                return Err(sqlx::Error::Protocol(format!(
                    "umbral::orm::values: unknown column `{name}` on model `{}`",
                    T::NAME
                )));
            }
        }

        // Validate every relation + child trio. Build a struct per
        // relation that the SQL/decoder loops below need.
        struct RelInfo<'a> {
            rel_name: String,
            related_table: &'a str,
            related_pk: &'a crate::migrate::Column,
            child_cols: Vec<&'a crate::migrate::Column>,
        }
        let mut rel_infos: Vec<RelInfo<'_>> = Vec::with_capacity(per_rel.len());
        for (rel_name, child_names) in &per_rel {
            let fk_field = meta.fields.iter().find(|c| c.name == *rel_name);
            let Some(fk_field) = fk_field else {
                return Err(sqlx::Error::Protocol(format!(
                    "umbral::orm::values: unknown relation `{rel_name}` on model `{}` \
                     (used in `{rel_name}__...`)",
                    T::NAME
                )));
            };
            let Some(related_table) = fk_field.fk_target.as_deref() else {
                return Err(sqlx::Error::Protocol(format!(
                    "umbral::orm::values: field `{rel_name}` on `{}` is not a foreign \
                     key — `__` traversal only works through FK fields",
                    T::NAME
                )));
            };
            let Some(related_meta) = registered.iter().find(|m| m.table == related_table) else {
                return Err(sqlx::Error::Protocol(format!(
                    "umbral::orm::values: related model for table `{related_table}` \
                     is not registered"
                )));
            };
            let Some(related_pk) = related_meta.fields.iter().find(|c| c.primary_key) else {
                return Err(sqlx::Error::Protocol(format!(
                    "umbral::orm::values: related model `{related_table}` has no \
                     primary key column"
                )));
            };
            let mut child_cols: Vec<&crate::migrate::Column> =
                Vec::with_capacity(child_names.len());
            for name in child_names {
                let col = related_meta
                    .fields
                    .iter()
                    .find(|c| c.name == *name)
                    .ok_or_else(|| {
                        sqlx::Error::Protocol(format!(
                            "umbral::orm::values: unknown child column `{name}` on \
                             related model `{related_table}` (full path `{rel_name}__{name}`)"
                        ))
                    })?;
                child_cols.push(col);
            }
            rel_infos.push(RelInfo {
                rel_name: rel_name.clone(),
                related_table,
                related_pk,
                child_cols,
            });
        }

        // Build the SQL. Subquery-wrap the parent (WHERE / ORDER
        // BY / LIMIT all stay scoped to it) so JOIN'd tables can't
        // shadow bare-column predicates — same trick
        // apply_join_related uses.
        let pool = resolve_pool::<T>(self.explicit_pool.clone(), crate::db::RouteOp::Read);
        let backend = pool.backend_name();
        let inner = self.build_query_for(backend);
        let parent_alias = Alias::new("__p");
        let mut outer = Query::select();
        outer.from_subquery(inner, parent_alias.clone());
        // Outer SELECT: parent cols (bare), aliased child cols.
        for name in &parent_cols {
            outer.expr_as(
                Expr::col((parent_alias.clone(), Alias::new(name.as_str()))),
                Alias::new(name.as_str()),
            );
        }
        for info in &rel_infos {
            let join_alias = Alias::new(format!("__j_{}", info.rel_name));
            outer.join_as(
                sea_query::JoinType::LeftJoin,
                crate::db::router::schema_qualified_table(info.related_table),
                join_alias.clone(),
                Expr::col((parent_alias.clone(), Alias::new(info.rel_name.as_str()))).equals((
                    join_alias.clone(),
                    Alias::new(info.related_pk.name.as_str()),
                )),
            );
            // Always include the related PK alias so the decoder
            // can detect a LEFT JOIN miss → emit Value::Null for
            // the whole relation. Plus every requested child col.
            let pk_alias = format!("{}__{}", info.rel_name, info.related_pk.name);
            outer.expr_as(
                Expr::col((
                    join_alias.clone(),
                    Alias::new(info.related_pk.name.as_str()),
                )),
                Alias::new(pk_alias),
            );
            for col in &info.child_cols {
                let alias = format!("{}__{}", info.rel_name, col.name);
                let child_col = Expr::col((join_alias.clone(), Alias::new(col.name.as_str())));
                // gaps8 #71: xml / ltree / bit varying are read as `CAST(.. AS text)`.
                if matches!(
                    col.ty,
                    crate::orm::SqlType::Xml
                        | crate::orm::SqlType::Ltree
                        | crate::orm::SqlType::Bit
                ) {
                    outer.expr_as(child_col.cast_as(Alias::new("text")), Alias::new(alias));
                } else {
                    outer.expr_as(child_col, Alias::new(alias));
                }
            }
        }

        // Execute + decode. Per-backend dispatch.
        match pool {
            DbPool::Sqlite(pool) => {
                let (sql, vals) = outer.build_sqlx(SqliteQueryBuilder);
                let rows =
                    sqlx::query_with::<sqlx::Sqlite, _>(sqlx::AssertSqlSafe(sql.as_str()), vals)
                        .fetch_all(&pool)
                        .await?;
                let mut out: Vec<JsonValue> = Vec::with_capacity(rows.len());
                for row in &rows {
                    let mut obj = serde_json::Map::new();
                    // Parent cols decode by their bare alias name.
                    for name in &parent_cols {
                        if let Some(col) = meta.fields.iter().find(|c| c.name == *name) {
                            let v = crate::orm::dynamic::decode_to_json_aliased(row, col, name)?;
                            obj.insert(name.clone(), v);
                        }
                    }
                    // Per-relation nested object — `null` on LEFT JOIN miss.
                    for info in &rel_infos {
                        let pk_alias = format!("{}__{}", info.rel_name, info.related_pk.name);
                        let pk_is_null =
                            backend_sqlite::joined_pk_is_null(row, info.related_pk, &pk_alias);
                        if pk_is_null {
                            obj.insert(info.rel_name.clone(), JsonValue::Null);
                            continue;
                        }
                        let mut nested = serde_json::Map::with_capacity(info.child_cols.len());
                        for col in &info.child_cols {
                            let alias = format!("{}__{}", info.rel_name, col.name);
                            let v = crate::orm::dynamic::decode_to_json_aliased(row, col, &alias)?;
                            nested.insert(col.name.clone(), v);
                        }
                        obj.insert(info.rel_name.clone(), JsonValue::Object(nested));
                    }
                    out.push(JsonValue::Object(obj));
                }
                Ok(out)
            }
            DbPool::Postgres(pool) => {
                let (sql, vals) = outer.build_sqlx(PostgresQueryBuilder);
                let rows = sqlx::query_with::<sqlx::Postgres, _>(sqlx::AssertSqlSafe(sql), vals)
                    .fetch_all(&pool)
                    .await?;
                let mut out: Vec<JsonValue> = Vec::with_capacity(rows.len());
                for row in &rows {
                    let mut obj = serde_json::Map::new();
                    for name in &parent_cols {
                        if let Some(col) = meta.fields.iter().find(|c| c.name == *name) {
                            let v = crate::orm::dynamic::decode_pg_to_json_aliased(row, col, name)?;
                            obj.insert(name.clone(), v);
                        }
                    }
                    for info in &rel_infos {
                        let pk_alias = format!("{}__{}", info.rel_name, info.related_pk.name);
                        let pk_is_null =
                            backend_pg::joined_pk_is_null(row, info.related_pk, &pk_alias);
                        if pk_is_null {
                            obj.insert(info.rel_name.clone(), JsonValue::Null);
                            continue;
                        }
                        let mut nested = serde_json::Map::with_capacity(info.child_cols.len());
                        for col in &info.child_cols {
                            let alias = format!("{}__{}", info.rel_name, col.name);
                            let v =
                                crate::orm::dynamic::decode_pg_to_json_aliased(row, col, &alias)?;
                            nested.insert(col.name.clone(), v);
                        }
                        obj.insert(info.rel_name.clone(), JsonValue::Object(nested));
                    }
                    out.push(JsonValue::Object(obj));
                }
                Ok(out)
            }
        }
    }

    /// Single-row aggregate. Runs `SELECT AGG(col) AS name, ...` with
    /// the QuerySet's accumulated WHERE clause (ORDER BY / LIMIT /
    /// OFFSET are dropped — they make no sense over an aggregate
    /// without GROUP BY).
    ///
    /// Returns a `serde_json::Value::Object` keyed by the supplied
    /// names. COUNT comes back as an integer; AVG as a float; SUM /
    /// MAX / MIN inherit the source column's declared type.
    ///
    /// ```rust,ignore
    /// use umbral::orm::Aggregate;
    /// let summary = Post::objects()
    ///     .filter(post::PUBLISHED.eq(true))
    ///     .aggregate(&[
    ///         ("count", Aggregate::count()),
    ///         ("total", Aggregate::sum("view_count")),
    ///     ])
    ///     .await?;
    /// // { "count": 42, "total": 9999 }
    /// ```
    pub async fn aggregate(
        self,
        aggs: &[(&str, crate::orm::Aggregate)],
    ) -> Result<JsonValue, sqlx::Error> {
        self.check_annotations()?;
        let meta = crate::migrate::ModelMeta::for_::<T>();
        // Validate every aggregate's source column exists.
        for (name, agg) in aggs {
            if let Some(col) = agg.source_column()
                && !meta.fields.iter().any(|c| c.name == col)
            {
                return Err(sqlx::Error::Protocol(format!(
                    "umbral::orm::aggregate: unknown column `{}` on model `{}` for aggregate `{}`",
                    col,
                    T::NAME,
                    name
                )));
            }
        }
        let pool = resolve_pool::<T>(self.explicit_pool.clone(), crate::db::RouteOp::Read);
        let backend = pool.backend_name();
        let qualify_base = self.extra_joins.first().map(|j| j.base_table);
        let mut q = self.build_query_for(backend);
        q.clear_selects();
        q.reset_limit();
        q.reset_offset();
        for (name, agg) in aggs {
            q.expr_as(
                agg.to_simple_expr_for(backend, qualify_base),
                Alias::new(*name),
            );
        }
        match pool {
            DbPool::Sqlite(pool) => {
                let (sql, vals) = q.build_sqlx(SqliteQueryBuilder);
                let row =
                    sqlx::query_with::<sqlx::Sqlite, _>(sqlx::AssertSqlSafe(sql.as_str()), vals)
                        .fetch_one(&pool)
                        .await?;
                let mut obj = serde_json::Map::with_capacity(aggs.len());
                for (name, agg) in aggs {
                    let source_ty = agg
                        .source_column()
                        .and_then(|c| meta.fields.iter().find(|f| f.name == c).map(|f| f.ty));
                    obj.insert(
                        name.to_string(),
                        backend_sqlite::decode_agg(&row, name, agg, source_ty)?,
                    );
                }
                Ok(JsonValue::Object(obj))
            }
            DbPool::Postgres(pool) => {
                let (sql, vals) = q.build_sqlx(PostgresQueryBuilder);
                let row = sqlx::query_with::<sqlx::Postgres, _>(sqlx::AssertSqlSafe(sql), vals)
                    .fetch_one(&pool)
                    .await?;
                let mut obj = serde_json::Map::with_capacity(aggs.len());
                for (name, agg) in aggs {
                    let source_ty = agg
                        .source_column()
                        .and_then(|c| meta.fields.iter().find(|f| f.name == c).map(|f| f.ty));
                    obj.insert(
                        name.to_string(),
                        backend_pg::decode_agg(&row, name, agg, source_ty)?,
                    );
                }
                Ok(JsonValue::Object(obj))
            }
        }
    }

    /// Grouped aggregate. Runs `SELECT <group_cols>, AGG(col) AS name,
    /// ... GROUP BY <group_cols>` with the accumulated WHERE clause.
    ///
    /// Returns one `Value::Object` per group, with both the group
    /// columns and each named aggregate as fields. Group columns are
    /// decoded per their declared SqlType (so an integer
    /// `author_id` stays a JSON number).
    ///
    /// ```rust,ignore
    /// let by_author = Post::objects()
    ///     .annotate(&["author_id"], &[("count", Aggregate::count())])
    ///     .await?;
    /// // [ { "author_id": 1, "count": 3 }, { "author_id": 2, "count": 2 } ]
    /// ```
    /// [`Self::annotate`], deserialized into a struct of your own (gaps3 #29).
    ///
    /// `annotate` returns `Vec<serde_json::Value>` — a GROUP BY rollup you then
    /// hand-decode. This gives you the rows typed:
    ///
    /// ```ignore
    /// #[derive(Deserialize)]
    /// struct ByAuthor { author_id: i64, posts: i64 }
    ///
    /// let rows: Vec<ByAuthor> = Post::objects()
    ///     .annotate_as::<ByAuthor>(&["author_id"], &[("posts", Aggregate::count())])
    ///     .await?;
    /// ```
    pub async fn annotate_as<R>(
        self,
        group_cols: &[&str],
        aggs: &[(&str, crate::orm::Aggregate)],
    ) -> Result<Vec<R>, sqlx::Error>
    where
        R: serde::de::DeserializeOwned,
    {
        let rows = self.annotate(group_cols, aggs).await?;
        rows.into_iter()
            .map(|v| {
                serde_json::from_value::<R>(v)
                    .map_err(|e| sqlx::Error::Protocol(format!("annotate_as: {e}")))
            })
            .collect()
    }

    /// Join another model `J` onto this `QuerySet` on `T.<local_col> = J.<foreign_col>`
    /// with an optional extra `ON` predicate scoped to `J` (gaps6 #28).
    ///
    /// Designed for grouped conditional counts and per-group threshold queries
    /// where each group compares against a column on a joined table (e.g.
    /// `message.id > COALESCE(read_cursor.last_read_message, 0)`):
    ///
    /// ```rust,ignore
    /// use umbral::orm::{F, FColExt, JoinKind};
    ///
    /// let unread: Vec<(i64, i64)> = Message::objects()
    ///     .join_model::<ReadCursor>(
    ///         JoinKind::Left,
    ///         "channel_id",
    ///         "channel_id",
    ///         Some(read_cursor::USER_ID.eq(alice_id)),
    ///     )
    ///     .group_count_where_by(
    ///         "channel_id",
    ///         message::ID.gt_f(F::outer("read_cursor.last_read_message").coalesce(0i64)),
    ///     )
    ///     .await?;
    /// ```
    ///
    /// Unknown `local_col` or `foreign_col` names poison the `QuerySet` so
    /// every fallible terminal reports a clear error before executing any SQL.
    pub fn join_model<J: Model>(
        mut self,
        kind: JoinKind,
        local_col: &str,
        foreign_col: &str,
        on_extra: Option<Predicate<J>>,
    ) -> Self {
        if !T::FIELDS.iter().any(|f| f.name == local_col) {
            return self.poisoned(format!(
                "umbral::orm::join_model: unknown local column `{local_col}` on model `{}`",
                T::NAME
            ));
        }
        if !J::FIELDS.iter().any(|f| f.name == foreign_col) {
            return self.poisoned(format!(
                "umbral::orm::join_model: unknown foreign column `{foreign_col}` on model `{}`",
                J::NAME
            ));
        }
        let (extra_on, extra_on_sqlite) = match on_extra {
            Some(p) => (Some(p.cond), p.cond_sqlite),
            None => (None, None),
        };
        self.extra_joins.push(ModelJoin {
            kind,
            base_table: T::TABLE,
            target_table: J::TABLE,
            local_col: local_col.to_string(),
            foreign_col: foreign_col.to_string(),
            extra_on,
            extra_on_sqlite,
        });
        self.prefetched = None;
        self
    }

    /// Grouped count on a single column: runs `SELECT <group_col>, COUNT(*)
    /// ... GROUP BY <group_col>` and returns typed `(key, count)` pairs
    /// (gaps6 #28). Combine with `.filter(...)`, `.join_model(...)`, and
    /// `F::outer(...)` / `F::subquery(...)` for per-group threshold queries.
    pub async fn group_count_by<K>(self, group_col: &str) -> Result<Vec<(K, i64)>, sqlx::Error>
    where
        K: serde::de::DeserializeOwned,
    {
        let rows = self
            .annotate(&[group_col], &[("__count", crate::orm::Aggregate::count())])
            .await?;
        decode_group_counts(rows, group_col)
    }

    /// Grouped conditional count on a single column: runs
    /// `SELECT <group_col>, COUNT(CASE WHEN <pred> THEN 1 END) ... GROUP BY
    /// <group_col>` and returns typed `(key, count)` pairs (gaps6 #28).
    ///
    /// Unlike `.filter(pred).group_count_by(col)` (which drops groups with
    /// zero matching rows), this preserves every group present in the `FROM`/
    /// `JOIN` set with count `0` when none of its rows satisfy `pred`.
    pub async fn group_count_where_by<K>(
        self,
        group_col: &str,
        pred: Predicate<T>,
    ) -> Result<Vec<(K, i64)>, sqlx::Error>
    where
        K: serde::de::DeserializeOwned,
    {
        let rows = self
            .annotate(
                &[group_col],
                &[("__count", crate::orm::Aggregate::count_where(pred))],
            )
            .await?;
        decode_group_counts(rows, group_col)
    }

    pub async fn annotate(
        self,
        group_cols: &[&str],
        aggs: &[(&str, crate::orm::Aggregate)],
    ) -> Result<Vec<JsonValue>, sqlx::Error> {
        self.check_annotations()?;
        let meta = crate::migrate::ModelMeta::for_::<T>();
        // Resolve group columns up front so unknown names fail
        // before any SQL runs.
        let mut chosen_groups: Vec<&crate::migrate::Column> = Vec::with_capacity(group_cols.len());
        for name in group_cols {
            let col = meta
                .fields
                .iter()
                .find(|c| c.name == *name)
                .ok_or_else(|| {
                    sqlx::Error::Protocol(format!(
                        "umbral::orm::annotate: unknown group column `{}` on model `{}`",
                        name,
                        T::NAME
                    ))
                })?;
            chosen_groups.push(col);
        }
        // Validate aggregate source columns.
        for (name, agg) in aggs {
            if let Some(col) = agg.source_column()
                && !meta.fields.iter().any(|c| c.name == col)
            {
                return Err(sqlx::Error::Protocol(format!(
                    "umbral::orm::annotate: unknown column `{}` on model `{}` for aggregate `{}`",
                    col,
                    T::NAME,
                    name
                )));
            }
        }
        let pool = resolve_pool::<T>(self.explicit_pool.clone(), crate::db::RouteOp::Read);
        let backend = pool.backend_name();
        let qualify_base = self.extra_joins.first().map(|j| j.base_table);
        let mut q = self.build_query_for(backend);
        q.clear_selects();
        // GROUP BY columns appear in the SELECT list AND the GROUP BY
        // clause. Aggregates only in the SELECT.
        for col in &chosen_groups {
            if let Some(tbl) = qualify_base {
                q.column((Alias::new(tbl), Alias::new(col.name.as_str())));
                q.add_group_by([Expr::col((Alias::new(tbl), Alias::new(col.name.as_str())))]);
            } else {
                q.column(Alias::new(col.name.as_str()));
                q.add_group_by([Expr::col(Alias::new(col.name.as_str()))]);
            }
        }
        for (name, agg) in aggs {
            q.expr_as(
                agg.to_simple_expr_for(backend, qualify_base),
                Alias::new(*name),
            );
        }
        match pool {
            DbPool::Sqlite(pool) => {
                let (sql, vals) = q.build_sqlx(SqliteQueryBuilder);
                let rows =
                    sqlx::query_with::<sqlx::Sqlite, _>(sqlx::AssertSqlSafe(sql.as_str()), vals)
                        .fetch_all(&pool)
                        .await?;
                let mut out: Vec<JsonValue> = Vec::with_capacity(rows.len());
                for row in &rows {
                    let mut obj = serde_json::Map::with_capacity(chosen_groups.len() + aggs.len());
                    for col in &chosen_groups {
                        obj.insert(
                            col.name.clone(),
                            crate::orm::dynamic::decode_to_json(row, col)?,
                        );
                    }
                    for (name, agg) in aggs {
                        let source_ty = agg
                            .source_column()
                            .and_then(|c| meta.fields.iter().find(|f| f.name == c).map(|f| f.ty));
                        obj.insert(
                            name.to_string(),
                            backend_sqlite::decode_agg(row, name, agg, source_ty)?,
                        );
                    }
                    out.push(JsonValue::Object(obj));
                }
                Ok(out)
            }
            DbPool::Postgres(pool) => {
                let (sql, vals) = q.build_sqlx(PostgresQueryBuilder);
                let rows = sqlx::query_with::<sqlx::Postgres, _>(sqlx::AssertSqlSafe(sql), vals)
                    .fetch_all(&pool)
                    .await?;
                let mut out: Vec<JsonValue> = Vec::with_capacity(rows.len());
                for row in &rows {
                    let mut obj = serde_json::Map::with_capacity(chosen_groups.len() + aggs.len());
                    for col in &chosen_groups {
                        obj.insert(
                            col.name.clone(),
                            crate::orm::dynamic::decode_pg_to_json(row, col)?,
                        );
                    }
                    for (name, agg) in aggs {
                        let source_ty = agg
                            .source_column()
                            .and_then(|c| meta.fields.iter().find(|f| f.name == c).map(|f| f.ty));
                        obj.insert(
                            name.to_string(),
                            backend_pg::decode_agg(row, name, agg, source_ty)?,
                        );
                    }
                    out.push(JsonValue::Object(obj));
                }
                Ok(out)
            }
        }
    }

    /// The chainable `annotate(alias=Agg("relation"))`: attach a
    /// related-aggregate annotation to this QuerySet. The annotation
    /// is **query-builder state** — it renders as a correlated scalar
    /// subquery inside the one SELECT every terminal builds, so it
    /// composes with `.filter` / `.order_by` / `.limit`, stacks with
    /// further annotations, and shows up in [`Self::explain`] /
    /// [`Self::to_sql`] out of the box. Never a side query, never an
    /// N+1.
    ///
    /// `relation` names a `ReverseSet` relation on the model
    /// (`#[umbral(reverse_fk = "...")]`), the same names
    /// `prefetch_related` accepts. When no declared relation matches,
    /// the resolver AUTO-DISCOVERS the relation (gaps2 #45): it scans
    /// the model registry for any child whose FK targets this parent's
    /// table and matches `relation` against the child's conventional
    /// name forms (table name, `snake_case` / lowercase struct name,
    /// any of those with a `_set` suffix). Declared relations always
    /// take precedence; an ambiguous auto-match (two children, or a
    /// child with two FKs to this parent) poisons the annotation with
    /// an error that names the candidates and points at the
    /// `#[umbral(reverse_fk = "...")]` escape hatch. Any
    /// [`crate::orm::Aggregate`] works; non-count aggregates name a
    /// column on the CHILD model:
    ///
    /// ```rust,ignore
    /// let rows = Plugin::objects()
    ///     .filter(plugin::MODERATION.eq("approved"))
    ///     .annotate_count("comment_set")                                // COUNT(*)
    ///     .annotate_related("rating_avg", "review_set", Aggregate::avg("rating"))
    ///     .fetch_annotated()
    ///     .await?;                       // Vec<(Plugin, Map<alias, value>)>
    /// ```
    ///
    /// An unknown relation name doesn't panic the (infallible)
    /// builder — it poisons the annotation, and every fallible
    /// consumer (`fetch_annotated`, `explain`) reports it loudly.
    /// v1 caveats: child rows aggregate unconditionally — a
    /// child-side predicate (a filtered count)
    /// and child soft-delete awareness are tracked follow-ups
    /// (gaps2 #39).
    pub fn annotate_related(
        mut self,
        alias: &str,
        relation: &str,
        agg: crate::orm::Aggregate,
    ) -> Self {
        let rev_spec = T::REVERSE_FK_RELATIONS
            .iter()
            .find(|r| r.field_name == relation);
        let m2m_spec = T::M2M_RELATIONS.iter().find(|r| r.field_name == relation);

        let pk = T::FIELDS
            .iter()
            .find(|f| f.primary_key)
            .map(|f| f.name)
            .unwrap_or("id");

        let mut child_soft_delete = false;
        let mut m2m_junction: Option<String> = None;

        let resolved = if let Some(spec) = rev_spec {
            child_soft_delete = spec.soft_delete;
            Ok((
                spec.target_table.to_string(),
                spec.fk_column.to_string(),
                T::TABLE.to_string(),
                pk.to_string(),
            ))
        } else if let Some(spec) = m2m_spec {
            // M2M count: junction table = "<parent>_<field>", columns
            // parent_id / child_id. The subquery counts junction rows.
            m2m_junction = Some(format!("{}_{}", T::TABLE, spec.field_name));
            // child_table / fk_column are unused for the M2M shape, but
            // the tuple still carries parent_table + parent_pk for the
            // correlation in build_query_for.
            Ok((
                spec.target_table.to_string(),
                "child_id".to_string(),
                T::TABLE.to_string(),
                pk.to_string(),
            ))
        } else {
            // No DECLARED relation matched. Fall back to auto-discovery
            // (gaps2 #45): scan the model registry for any child whose
            // FK points back at this parent's table, and match `relation`
            // against the conventional name forms. Declared relations
            // always win above; this only runs as a fallback.
            match discover_reverse_relation::<T>(relation) {
                AutoDiscovery::Resolved {
                    child_table,
                    fk_column,
                    soft_delete,
                } => {
                    child_soft_delete = soft_delete;
                    Ok((child_table, fk_column, T::TABLE.to_string(), pk.to_string()))
                }
                AutoDiscovery::Ambiguous(candidates) => Err(format!(
                    "umbral::orm::annotate_related: ambiguous reverse relation `{relation}` on `{}` — candidates: [{}]; declare a `#[umbral(reverse_fk = \"<fk>\")] ReverseSet<Child>` field to disambiguate",
                    T::NAME,
                    candidates.join(", "),
                )),
                AutoDiscovery::NotFound(discoverable) => {
                    let declared = T::REVERSE_FK_RELATIONS
                        .iter()
                        .map(|r| r.field_name)
                        .collect::<Vec<_>>()
                        .join(", ");
                    let m2m = T::M2M_RELATIONS
                        .iter()
                        .map(|r| r.field_name)
                        .collect::<Vec<_>>()
                        .join(", ");
                    Err(format!(
                        "umbral::orm::annotate_related: `{relation}` is not a reverse-FK or M2M relation on `{}` — reverse-FK relations: [{declared}], M2M relations: [{m2m}], auto-discoverable children: [{}]",
                        T::NAME,
                        discoverable.join(", "),
                    ))
                }
            }
        };

        self.annotations.push(RelatedAnnotation {
            alias: alias.to_string(),
            agg,
            resolved,
            child_soft_delete,
            child_filter: None,
            m2m_junction,
            deep_subquery: None,
        });
        self.prefetched = None;
        self
    }

    /// Sugar for the overwhelmingly common annotation:
    /// `annotate_related("<relation>_count", relation, Aggregate::count())`.
    /// `.annotate_count("comment_set")` exposes the value under the
    /// `comment_set_count` alias in [`Self::fetch_annotated`].
    /// `ORDER BY <annotation alias>` — sort by a value you annotated, not by a
    /// column (gaps3 #29).
    ///
    /// This is what a leaderboard needs and what the ORM could not express:
    /// `order_by` is typed against the model's own columns, so it cannot name a
    /// computed alias, and without this there was no way to ask for "the top 20
    /// authors *by post count*". A live consumer worked around it by pulling
    /// whole tables into a `HashMap` and sorting in Rust — the aggregation engine
    /// was already there, it just wasn't reachable.
    ///
    /// ```ignore
    /// AuthUser::objects()
    ///     .annotate_count("post_set")
    ///     .order_by_annotation("post_set__count", true)   // desc
    ///     .limit(20)
    ///     .fetch_annotated()
    ///     .await?
    /// ```
    ///
    /// An alias that was never annotated is a loud error at query time, not
    /// silently-wrong SQL — see [`Self::check_annotations`].
    pub fn order_by_annotation(mut self, alias: &str, desc: bool) -> Self {
        self.annotation_order.push((alias.to_string(), desc));
        self.explicit_order = true;
        self.prefetched = None;
        self
    }

    /// `annotate_count` also accepts a DEEP `__`-separated relation path
    /// (heavy-relations epic Task 3), e.g. `"posts__comments"` — count
    /// comments across every post a user has, in one correlated subquery.
    /// The alias keeps the `__`: `posts__comments_count`.
    ///
    /// Routing: a bare (no `__`) name that matches a DECLARED
    /// `#[umbral(reverse_fk = "...")]` field, OR that auto-discovers as a
    /// reverse-FK relation, keeps the ORIGINAL single-hop mechanism
    /// unchanged (same SQL shape, same soft-delete/child-filter/auto-discovery-error
    /// behavior every existing caller depends on). A path with a `__` OR a
    /// bare name that is a declared M2M field routes through the new
    /// [`aggregate_path::build_aggregate_subquery`] correlated-subquery
    /// builder, which walks the path via [`relation_resolve::walk_joins`] —
    /// the single-hop M2M case is routed here too specifically so a plain
    /// `annotate_count("tags")` over an `M2M<T>` field exercises the SAME
    /// `walk_joins` M2M arm a deep path does (heavy-relations epic Task 3
    /// ruling: `walk_joins`' M2M/`ReverseFk` arms need a real behavioral
    /// caller, not just this one going through the pre-existing junction-
    /// row-counting shape).
    ///
    /// ```rust,ignore
    /// let rows = User::objects()
    ///     .annotate_count("posts__comments")
    ///     .fetch_annotated()
    ///     .await?;
    /// ```
    pub fn annotate_count(self, relation: &str) -> Self {
        if relation.contains("__") || T::M2M_RELATIONS.iter().any(|r| r.field_name == relation) {
            return self.annotate_path_agg(
                &format!("{relation}_count"),
                relation,
                crate::orm::AggregateKind::Count,
            );
        }
        let alias = format!("{relation}_count");
        self.annotate_related(&alias, relation, crate::orm::Aggregate::count())
    }

    /// `SUM` across a relation path — `annotate_sum("price_total",
    /// "posts__price")` sums the `price` column of every post the user has,
    /// as one correlated subquery. The LAST `__` segment names the column
    /// on the related model; the prefix names the path to it. Sibling of
    /// [`Self::annotate_avg`] / [`Self::annotate_min`] / [`Self::annotate_max`]
    /// (same signature, same path-splitting rule, differ only in the SQL
    /// aggregate function).
    ///
    /// An unresolvable path, or a path with no `__` at all (nothing to split
    /// a relation prefix from), poisons this annotation — every fallible
    /// consumer (`fetch_annotated`, `explain`, `values`) reports it loudly,
    /// same as an unknown `annotate_count` relation does.
    pub fn annotate_sum(self, alias: &str, path: &str) -> Self {
        self.annotate_path_agg(alias, path, crate::orm::AggregateKind::Sum)
    }

    /// `AVG` across a relation path. See [`Self::annotate_sum`].
    pub fn annotate_avg(self, alias: &str, path: &str) -> Self {
        self.annotate_path_agg(alias, path, crate::orm::AggregateKind::Avg)
    }

    /// `MIN` across a relation path. See [`Self::annotate_sum`].
    pub fn annotate_min(self, alias: &str, path: &str) -> Self {
        self.annotate_path_agg(alias, path, crate::orm::AggregateKind::Min)
    }

    /// `MAX` across a relation path. See [`Self::annotate_sum`].
    pub fn annotate_max(self, alias: &str, path: &str) -> Self {
        self.annotate_path_agg(alias, path, crate::orm::AggregateKind::Max)
    }

    /// Shared builder behind [`Self::annotate_count`]'s deep-path branch and
    /// [`Self::annotate_sum`]/`annotate_avg`/`annotate_min`/`annotate_max`.
    ///
    /// `AggregateKind::Count` treats the WHOLE `path` as the relation path
    /// (no column to aggregate — it counts `DISTINCT <leaf pk>`). Every
    /// other kind splits `path` at the LAST `__`: everything before is the
    /// relation path, everything after is the column on the leaf model.
    fn annotate_path_agg(
        mut self,
        alias: &str,
        path: &str,
        kind: crate::orm::AggregateKind,
    ) -> Self {
        let (rel_path, column): (&str, Option<&str>) = match kind {
            crate::orm::AggregateKind::Count => (path, None),
            _ => match path.rfind("__") {
                Some(idx) => (&path[..idx], Some(&path[idx + 2..])),
                None => {
                    self.annotations.push(RelatedAnnotation {
                        alias: alias.to_string(),
                        agg: crate::orm::Aggregate::count(),
                        resolved: Err(format!(
                            "umbral::orm::annotate_{}(\"{alias}\", \"{path}\"): the path must be \
                             `<relation>__<column>` (e.g. \"posts__price\") — sum/avg/min/max \
                             aggregate a COLUMN on the related model, not the relation itself",
                            agg_kind_name(kind),
                        )),
                        child_soft_delete: false,
                        child_filter: None,
                        m2m_junction: None,
                        deep_subquery: None,
                    });
                    self.prefetched = None;
                    return self;
                }
            },
        };

        match aggregate_path::build_aggregate_subquery::<T>(rel_path, kind, column) {
            Ok((sub, leaf_table)) => {
                let agg = match kind {
                    crate::orm::AggregateKind::Count => crate::orm::Aggregate::count(),
                    crate::orm::AggregateKind::Sum => {
                        crate::orm::Aggregate::sum(column.expect("checked above"))
                    }
                    crate::orm::AggregateKind::Avg => {
                        crate::orm::Aggregate::avg(column.expect("checked above"))
                    }
                    crate::orm::AggregateKind::Min => {
                        crate::orm::Aggregate::min(column.expect("checked above"))
                    }
                    crate::orm::AggregateKind::Max => {
                        crate::orm::Aggregate::max(column.expect("checked above"))
                    }
                };
                self.annotations.push(RelatedAnnotation {
                    alias: alias.to_string(),
                    agg,
                    // Only `leaf_table` is read back (by `fetch_annotated`'s
                    // per-column `SqlType` lookup, keyed on `(child_table,
                    // column)`); the other three legacy-shape slots are
                    // unused once `deep_subquery` is `Some(_)`.
                    resolved: Ok((leaf_table, String::new(), String::new(), String::new())),
                    child_soft_delete: false,
                    child_filter: None,
                    m2m_junction: None,
                    deep_subquery: Some(sub),
                });
            }
            Err(e) => {
                self.annotations.push(RelatedAnnotation {
                    alias: alias.to_string(),
                    agg: crate::orm::Aggregate::count(),
                    resolved: Err(e.to_string()),
                    child_soft_delete: false,
                    child_filter: None,
                    m2m_junction: None,
                    deep_subquery: None,
                });
            }
        }
        self.prefetched = None;
        self
    }

    /// Like [`Self::annotate_count`] but counts only the children
    /// matching `pred` — a filtered count over `"comments"`.
    /// `C` is the CHILD model, so the predicate is typed against the
    /// child's columns (`comment::MODERATION.eq("visible")`). The
    /// predicate renders into the correlated count subquery's WHERE
    /// alongside the FK correlation and the auto soft-delete filter.
    ///
    /// ```rust,ignore
    /// Plugin::objects()
    ///     .annotate_count_where::<PluginComment>(
    ///         "visible_comments",
    ///         "comment_set",
    ///         plugin_comment::MODERATION.eq("visible"),
    ///     )
    /// ```
    pub fn annotate_count_where<C: crate::orm::Model>(
        self,
        alias: &str,
        relation: &str,
        pred: crate::orm::Predicate<C>,
    ) -> Self {
        // Render the child predicate to a backend-default SimpleExpr.
        // The count subquery embeds one expression; the equality /
        // comparison predicates used for child filters render the same
        // on both backends, so the default `cond` is correct.
        let child_filter = pred.cond_for("postgres");
        let mut queryset = self.annotate_related(alias, relation, crate::orm::Aggregate::count());
        // The just-pushed annotation is the last one; attach the filter.
        if let Some(last) = queryset.annotations.last_mut() {
            last.child_filter = Some(child_filter);
        }
        queryset
    }

    /// Filter on a PREVIOUSLY-annotated alias — a portable stand-in for SQL
    /// `HAVING`, since an annotation is a SELECT-list expression rather
    /// than a real column and neither backend accepts one directly in a
    /// `WHERE`. Implemented by wrapping the whole built statement as a
    /// derived table exactly once (`SELECT * FROM (<annotated>) AS __anno
    /// WHERE <alias> <op> <value>`) inside [`Self::build_query_for`] — every
    /// terminal shares that one build, so the wrap can never be re-run per
    /// row. Multiple `filter_annotation` calls AND together, like
    /// `.filter()`.
    ///
    /// ```rust,ignore
    /// use umbral::orm::Cmp;
    ///
    /// let active_authors = User::objects()
    ///     .annotate_count("posts__comments")
    ///     .filter_annotation("posts__comments_count", Cmp::Gt, 0.into())
    ///     .order_by_annotation("posts__comments_count", true)
    ///     .values(&["id"])
    ///     .await?;
    /// ```
    ///
    /// An alias that was never annotated is a loud error at query time —
    /// see [`Self::check_annotations`] — the same "poison now, fail at the
    /// terminal" contract [`Self::order_by_annotation`] already uses.
    ///
    /// `.limit()`/`.offset()` may be called BEFORE OR AFTER
    /// `filter_annotation` in the chain — either way, pagination applies to
    /// the FILTERED set, never the pre-filter one. `build_query_for` moves
    /// any `.limit()`/`.offset()` from the pre-filter statement onto the
    /// wrapped (post-filter) one specifically so this holds regardless of
    /// call order.
    pub fn filter_annotation(
        mut self,
        alias: &str,
        cmp: crate::orm::Cmp,
        value: sea_query::Value,
    ) -> Self {
        self.annotation_filters
            .push((alias.to_string(), cmp, value));
        self.prefetched = None;
        self
    }

    /// Loud-failure check for BOTH poison kinds an infallible builder can
    /// record: the general `poison` field, and poisoned annotations
    /// (unknown relation names from `annotate_related`).
    /// Called by every fallible consumer — read AND write terminals alike
    /// — before any SQL runs, so a poisoned `QuerySet` never silently
    /// executes as an unscoped read or, worse, an unscoped write.
    pub(super) fn check_annotations(&self) -> Result<(), sqlx::Error> {
        if let Some(msg) = &self.poison {
            return Err(sqlx::Error::Protocol(msg.clone()));
        }
        for ann in &self.annotations {
            if let Err(msg) = &ann.resolved {
                return Err(sqlx::Error::Protocol(msg.clone()));
            }
        }
        // gaps3 #29: `order_by_annotation("typo")` must fail loudly here, not
        // emit SQL that orders by a column the database has never heard of (or,
        // worse, silently matches a real column and returns confidently wrong
        // rows).
        for (alias, _) in &self.annotation_order {
            if !self.annotations.iter().any(|a| &a.alias == alias) {
                let known: Vec<&str> = self.annotations.iter().map(|a| a.alias.as_str()).collect();
                return Err(sqlx::Error::Protocol(format!(
                    "order_by_annotation(\"{alias}\") names an annotation that was never added; \
                     annotated aliases on this queryset: {known:?}"
                )));
            }
        }
        // Heavy-relations epic Task 3 — `filter_annotation("typo", ..)` must
        // fail loudly here too, for the same reason `order_by_annotation`
        // does: the wrap's outer WHERE would otherwise reference a column
        // the derived table never produced.
        for (alias, _, _) in &self.annotation_filters {
            if !self.annotations.iter().any(|a| &a.alias == alias) {
                let known: Vec<&str> = self.annotations.iter().map(|a| a.alias.as_str()).collect();
                return Err(sqlx::Error::Protocol(format!(
                    "filter_annotation(\"{alias}\") names an annotation that was never added; \
                     annotated aliases on this queryset: {known:?}"
                )));
            }
        }
        Ok(())
    }

    /// [`Self::fetch_annotated`], deserialized into one struct of your own
    /// (gaps3 #29).
    ///
    /// `fetch_annotated` hands back `(T, Map<String, JsonValue>)`, so a handler
    /// that wants a flat row still writes `map["post_count"].as_i64().unwrap_or(0)`
    /// per field. That JSON-poking is plausibly *why* a live consumer skipped the
    /// aggregation engine entirely and rebuilt GROUP BY with `HashMap`s in Rust —
    /// the feature existed but wasn't reachable from a handler.
    ///
    /// The model's own columns and its annotations are merged into one object and
    /// deserialized, so the target struct just names what it wants:
    ///
    /// ```ignore
    /// #[derive(Deserialize)]
    /// struct Leader { id: i64, username: String, post_set__count: i64 }
    ///
    /// let top: Vec<Leader> = AuthUser::objects()
    ///     .annotate_count("post_set")
    ///     .order_by_annotation("post_set__count", true)
    ///     .limit(20)
    ///     .fetch_annotated_as::<Leader>()
    ///     .await?;
    /// ```
    ///
    /// A field the query didn't produce is a deserialize error, not a silent
    /// default — a typo in the struct should not read as "zero posts".
    pub async fn fetch_annotated_as<R>(self) -> Result<Vec<R>, sqlx::Error>
    where
        R: serde::de::DeserializeOwned,
        T: serde::Serialize
            + for<'r> sqlx::FromRow<'r, sqlx::sqlite::SqliteRow>
            + for<'r> sqlx::FromRow<'r, sqlx::postgres::PgRow>
            + crate::orm::HydrateRelated,
    {
        let rows = self.fetch_annotated().await?;
        let mut out = Vec::with_capacity(rows.len());
        for (model, annotations) in rows {
            let mut obj = match serde_json::to_value(&model) {
                Ok(JsonValue::Object(o)) => o,
                _ => serde_json::Map::new(),
            };
            // Annotations win on a name clash: you asked for the computed value.
            for (k, v) in annotations {
                obj.insert(k, v);
            }
            out.push(
                serde_json::from_value::<R>(JsonValue::Object(obj))
                    .map_err(|e| sqlx::Error::Protocol(format!("fetch_annotated_as: {e}")))?,
            );
        }
        Ok(out)
    }

    /// Run the SELECT and return every matching row **with its
    /// annotation values** — the execution terminal for
    /// [`Self::annotate_related`] / [`Self::annotate_count`]. One
    /// query; each row's annotations arrive as an `alias → JSON
    /// value` map (count → integer, AVG → float/null, SUM/MAX/MIN →
    /// typed per the child column, NULL on empty sets for the
    /// non-count aggregates).
    pub async fn fetch_annotated(
        self,
    ) -> Result<Vec<(T, serde_json::Map<String, JsonValue>)>, sqlx::Error>
    where
        T: for<'r> sqlx::FromRow<'r, sqlx::sqlite::SqliteRow>
            + for<'r> sqlx::FromRow<'r, sqlx::postgres::PgRow>
            + crate::orm::HydrateRelated,
    {
        self.check_annotations()?;
        // Child-column types for SUM/MAX/MIN decoding, resolved from
        // the runtime registry (the child model is known by table
        // name only). `None` falls back to decode_agg's string path.
        let source_types: Vec<(String, crate::orm::Aggregate, Option<crate::orm::SqlType>)> = {
            let registry_up = crate::migrate::is_initialised();
            self.annotations
                .iter()
                .map(|ann| {
                    let ty = match (&ann.resolved, registry_up, ann.agg.source_column()) {
                        (Ok((child_table, ..)), true, Some(col)) => {
                            crate::migrate::registered_models()
                                .into_iter()
                                .find(|m| m.table == *child_table)
                                .and_then(|m| m.fields.iter().find(|f| f.name == col).map(|f| f.ty))
                        }
                        _ => None,
                    };
                    (ann.alias.clone(), ann.agg.clone(), ty)
                })
                .collect()
        };

        let pool = resolve_pool::<T>(self.explicit_pool.clone(), crate::db::RouteOp::Read);
        match pool {
            DbPool::Sqlite(pool) => {
                let q = self.build_query_for("sqlite");
                let (sql, vals) = q.build_sqlx(SqliteQueryBuilder);
                let rows =
                    sqlx::query_with::<sqlx::Sqlite, _>(sqlx::AssertSqlSafe(sql.as_str()), vals)
                        .fetch_all(&pool)
                        .await?;
                let mut models = Vec::with_capacity(rows.len());
                for row in &rows {
                    models.push(<T as sqlx::FromRow<_>>::from_row(row)?);
                }
                // `select_related` COMPOSES with annotations. Without this the
                // terminal silently returned unhydrated rows — related slots
                // empty, callers falling back to raw FK ids — the same
                // silent-composition class as the prefetch hydration bug
                // (2026-10-14). Annotated rows are still parent rows; they
                // hydrate exactly like any other fetch.
                if !self.select_related.is_empty() {
                    hydrate_select_related::<T>(
                        &mut models,
                        &self.select_related,
                        &DbPool::Sqlite(pool.clone()),
                    )
                    .await?;
                }
                let mut out = Vec::with_capacity(rows.len());
                for (row, t) in rows.iter().zip(models) {
                    let mut anns = serde_json::Map::with_capacity(source_types.len());
                    for (alias, agg, ty) in &source_types {
                        anns.insert(
                            alias.clone(),
                            backend_sqlite::decode_agg(row, alias, agg, *ty)?,
                        );
                    }
                    out.push((t, anns));
                }
                Ok(out)
            }
            DbPool::Postgres(pool) => {
                let q = self.build_query_for("postgres");
                let (sql, vals) = q.build_sqlx(PostgresQueryBuilder);
                let rows = sqlx::query_with::<sqlx::Postgres, _>(sqlx::AssertSqlSafe(sql), vals)
                    .fetch_all(&pool)
                    .await?;
                let mut models = Vec::with_capacity(rows.len());
                for row in &rows {
                    models.push(<T as sqlx::FromRow<_>>::from_row(row)?);
                }
                // See the SQLite arm above — same composition guarantee.
                if !self.select_related.is_empty() {
                    hydrate_select_related::<T>(
                        &mut models,
                        &self.select_related,
                        &DbPool::Postgres(pool.clone()),
                    )
                    .await?;
                }
                let mut out = Vec::with_capacity(rows.len());
                for (row, t) in rows.iter().zip(models) {
                    let mut anns = serde_json::Map::with_capacity(source_types.len());
                    for (alias, agg, ty) in &source_types {
                        anns.insert(alias.clone(), backend_pg::decode_agg(row, alias, agg, *ty)?);
                    }
                    out.push((t, anns));
                }
                Ok(out)
            }
        }
    }

    /// `DELETE FROM table WHERE <predicates>`. Returns the number of
    /// rows deleted. With no `.filter` calls, deletes every row.
    ///
    /// Fires `bulk_post_delete:<table>` once with the list of removed PKs,
    /// and a per-row `post_delete:<table>` for each row, when at least one
    /// row was deleted. `pre_delete` is NOT fired by this path (there is no
    /// single moment to fire it for a multi-row statement) — use
    /// [`Manager::delete_instance`] when `pre_delete` is required.
    ///
    /// The per-row `post_delete` payload is PK-only (`{"<pk>": <id>}`)
    /// unless something is actually subscribed to `post_delete:<table>`
    /// (gaps6 #14): with a subscriber present the DELETE uses
    /// `RETURNING *` and the payload carries the full deleted row, matching
    /// `Manager::delete_instance`'s payload shape.
    ///
    /// Feature #72: for `#[umbral(soft_delete)]` models this rewrites
    /// to `UPDATE ... SET deleted_at = NOW() WHERE ...` so rows
    /// survive in the DB (filtered out of subsequent queries by the
    /// auto `WHERE deleted_at IS NULL`). Call `.hard_delete()`
    /// beforehand for a real DELETE (GDPR purge, test cleanup).
    pub async fn delete(self) -> Result<u64, sqlx::Error> {
        self.check_annotations()?;
        // features #73: a view is read-only. Refuse before any SQL is built, so the
        // error names the model instead of surfacing as the driver's opaque
        // "cannot modify a view".
        if T::VIEW.is_some() {
            return Err(sqlx::Error::Protocol(
                crate::orm::write::WriteError::ReadOnlyView {
                    table: T::TABLE.to_string(),
                }
                .to_string(),
            ));
        }
        // Feature #72 — soft-delete redirect. The whole `delete()`
        // contract collapses to an UPDATE setting `deleted_at`. We
        // keep the bulk_post_delete signal so subscribers see the
        // same event shape regardless of the underlying SQL.
        if self.soft_delete_active && !self.hard_delete {
            return self.soft_delete_update().await;
        }
        let atomic = self.should_atomic_wrap();
        let pool = resolve_pool::<T>(self.explicit_pool.clone(), crate::db::RouteOp::Write);
        let backend = pool.backend_name();
        // gaps3 #54: the pre-image, read before the write lands. Free unless audited.
        let audit_before = self.audit_pre(backend).await?;
        let mut stmt = self.build_delete_for(backend);
        let pk = pk_field::<T>();
        // gaps6 #14: a subscribed `post_delete:<table>` needs the FULL row
        // (media_invalidate_on and SignalsPlugin both deserialize the whole
        // model), not just the PK — RETURNING * instead of RETURNING <pk>.
        // Gated on `has_subscribers` so the unsubscribed common case stays
        // on the cheap pk-only RETURNING.
        let has_sub =
            pk.is_some() && crate::signals::has_subscribers(&format!("post_delete:{}", T::TABLE));
        if has_sub {
            match crate::orm::write::typed_returning::<T>() {
                Some(clause) => {
                    stmt.returning(clause);
                }
                None => {
                    stmt.returning_all();
                }
            }
        } else if let Some(field) = pk {
            stmt.returning_col(Alias::new(field.name));
        }
        let (ids, full_rows): (Vec<JsonValue>, Vec<JsonValue>) = match pool {
            DbPool::Sqlite(pool) => {
                let (sql, values) = stmt.build_sqlx(SqliteQueryBuilder);
                let rows = if atomic {
                    let mut tx = pool.begin().await?;
                    let r = sqlx::query_with::<sqlx::Sqlite, _>(
                        sqlx::AssertSqlSafe(sql.as_str()),
                        values,
                    )
                    .fetch_all(&mut *tx)
                    .await;
                    match r {
                        Ok(rows) => {
                            tx.commit().await?;
                            rows
                        }
                        Err(e) => {
                            let _ = tx.rollback().await;
                            return Err(e);
                        }
                    }
                } else {
                    sqlx::query_with::<sqlx::Sqlite, _>(sqlx::AssertSqlSafe(sql.as_str()), values)
                        .fetch_all(&pool)
                        .await?
                };
                if has_sub {
                    let full: Vec<JsonValue> =
                        rows.iter().map(backend_sqlite::row_to_json).collect();
                    let ids: Vec<JsonValue> = match pk {
                        Some(field) => full
                            .iter()
                            .map(|r| r.get(field.name).cloned().unwrap_or(JsonValue::Null))
                            .collect(),
                        None => Vec::new(),
                    };
                    (ids, full)
                } else {
                    let ids = match pk {
                        Some(field) => rows
                            .iter()
                            .map(|r| backend_sqlite::pk_to_json(r, field.name, field.ty))
                            .collect::<Result<_, _>>()?,
                        None => Vec::new(),
                    };
                    (ids, Vec::new())
                }
            }
            DbPool::Postgres(pool) => {
                let (sql, values) = stmt.build_sqlx(PostgresQueryBuilder);
                let rows = if atomic {
                    let mut tx = pool.begin().await?;
                    let r = sqlx::query_with::<sqlx::Postgres, _>(
                        sqlx::AssertSqlSafe(sql.as_str()),
                        values,
                    )
                    .fetch_all(&mut *tx)
                    .await;
                    match r {
                        Ok(rows) => {
                            tx.commit().await?;
                            rows
                        }
                        Err(e) => {
                            let _ = tx.rollback().await;
                            return Err(e);
                        }
                    }
                } else {
                    sqlx::query_with::<sqlx::Postgres, _>(sqlx::AssertSqlSafe(sql), values)
                        .fetch_all(&pool)
                        .await?
                };
                if has_sub {
                    let full: Vec<JsonValue> = rows.iter().map(backend_pg::row_to_json).collect();
                    let ids: Vec<JsonValue> = match pk {
                        Some(field) => full
                            .iter()
                            .map(|r| r.get(field.name).cloned().unwrap_or(JsonValue::Null))
                            .collect(),
                        None => Vec::new(),
                    };
                    (ids, full)
                } else {
                    let ids = match pk {
                        Some(field) => rows
                            .iter()
                            .map(|r| backend_pg::pk_to_json(r, field.name, field.ty))
                            .collect::<Result<_, _>>()?,
                        None => Vec::new(),
                    };
                    (ids, Vec::new())
                }
            }
        };
        let count = ids.len() as u64;
        if !ids.is_empty() {
            Self::audit_post(audit_before, &ids, crate::orm::audit::DELETE, &[]).await;

            // gaps3 #29 / gaps6 #14: PER-ROW `post_delete:<table>`, not only the
            // bulk signal. `save()` and `update_or_create()` emit per-row signals;
            // `delete()` emitted only the bulk one, so `RealtimePlugin::on_model`
            // — which subscribes per-row — never saw a delete. A live consumer
            // hand-pushed a realtime event after every delete because of this.
            //
            // When nothing is subscribed the payload stays PK-only (no extra
            // read cost). When something IS subscribed we already paid for
            // RETURNING * above, so the payload carries the full row —
            // `media_invalidate_on` and `SignalsPlugin<M>` both deserialize
            // the whole model and need every field, not just the PK.
            if pk_field::<T>().is_some() {
                if has_sub {
                    // gaps6 #14 follow-up (CRITICAL): the full row bypasses
                    // `serialize_for_signal`'s redaction (that helper only runs
                    // on the typed `M: Serialize` emit path); strip
                    // `SIGNAL_SKIP_FIELDS` here too, or a secret/PII column
                    // (e.g. `AuthUser.password_hash`) leaks to every
                    // `post_delete:<table>` subscriber, including
                    // `RealtimePlugin` → WebSocket clients.
                    for row in &full_rows {
                        let mut row = row.clone();
                        if let JsonValue::Object(map) = &mut row {
                            for f in T::SIGNAL_SKIP_FIELDS {
                                map.remove(*f);
                            }
                            for f in T::FIELDS {
                                if f.secret || crate::orm::secrets::is_hard_denied_field(f.name) {
                                    map.remove(f.name);
                                }
                            }
                        }
                        crate::signals::emit_post_delete_by_table(T::TABLE, row).await;
                    }
                } else if let Some(pk) = pk {
                    for id in &ids {
                        let payload = serde_json::json!({ pk.name: id });
                        crate::signals::emit_post_delete_by_table(T::TABLE, payload).await;
                    }
                }
            }
            crate::signals::emit_bulk_post_delete::<T>(ids).await;
        }
        Ok(count)
    }

    /// `UPDATE table SET col = <expr> WHERE <predicates>` using an
    /// F-expression for the new value.
    ///
    /// This is the companion to `update_values` for atomic column
    /// arithmetic. `F::col("views").add(1)` produces an [`FExpr`] that
    /// renders as `SET views = views + 1` — the database computes the
    /// increment atomically on the server side rather than needing a
    /// read-modify-write round-trip in application code.
    ///
    /// ```rust,ignore
    /// use umbral::orm::F;
    ///
    /// Post::objects()
    ///     .filter(post::ID.eq(42))
    ///     .update_expr("views", F::col("views").add(1))
    ///     .await?;
    /// ```
    ///
    /// Mixing `update_values` and `update_expr` for different columns in
    /// one statement requires two separate calls. A combined API (a map
    /// where values can be either JSON or FExpr) would require a new sum
    /// type; deferred until a consumer surfaces the need.
    pub async fn update_expr(
        self,
        col_name: &str,
        expr: FExpr,
    ) -> Result<u64, crate::orm::write::WriteError> {
        use crate::orm::write::WriteError;
        self.check_annotations()?;
        // features #73: a view is read-only. Refuse before any SQL is built, so the
        // error names the model instead of surfacing as the driver's opaque
        // "cannot modify a view".
        if T::VIEW.is_some() {
            return Err(crate::orm::write::WriteError::ReadOnlyView {
                table: T::TABLE.to_string(),
            });
        }
        // Validate the column exists on the model.
        let field = T::FIELDS
            .iter()
            .find(|f| f.name == col_name)
            .ok_or_else(|| WriteError::UnknownColumn {
                field: col_name.to_string(),
            })?;
        if field.primary_key {
            // Silently skip PK rewrites, same as update_values.
            return Ok(0);
        }
        let pool = resolve_pool::<T>(self.explicit_pool.clone(), crate::db::RouteOp::Write);
        let backend = pool.backend_name();
        // gaps3 #54: the pre-image, read before the write lands. Free unless audited.
        let audit_before = self.audit_pre(backend).await?;

        let mut stmt = sea_query::Query::update();
        stmt.table(crate::db::router::schema_qualified_table(T::TABLE));
        stmt.value(Alias::new(field.name), expr.to_simple_expr());
        for p in &self.predicates {
            stmt.and_where(p.cond_for(backend));
        }
        // Route the implicit visibility filter through the single seam
        // (`implicit_predicates`) instead of a 4th hand-inlined copy of the
        // soft-delete guard — so a future implicit predicate (row-level
        // tenant scope) reaches update_expr too, not just reads/update_values.
        for e in self.implicit_predicates() {
            stmt.and_where(e);
        }
        let pk = pk_field::<T>();
        if let Some(pkf) = pk {
            stmt.returning_col(Alias::new(pkf.name));
        }

        let ids: Vec<JsonValue> = match pool {
            DbPool::Sqlite(pool) => {
                let (sql, values) = stmt.build_sqlx(SqliteQueryBuilder);
                let rows =
                    sqlx::query_with::<sqlx::Sqlite, _>(sqlx::AssertSqlSafe(sql.as_str()), values)
                        .fetch_all(&pool)
                        .await?;
                match pk {
                    Some(pkf) => rows
                        .iter()
                        .map(|r| backend_sqlite::pk_to_json(r, pkf.name, pkf.ty))
                        .collect::<Result<_, _>>()
                        .map_err(crate::orm::write::WriteError::Sqlx)?,
                    None => Vec::new(),
                }
            }
            DbPool::Postgres(pool) => {
                let (sql, values) = stmt.build_sqlx(PostgresQueryBuilder);
                let rows = sqlx::query_with::<sqlx::Postgres, _>(sqlx::AssertSqlSafe(sql), values)
                    .fetch_all(&pool)
                    .await?;
                match pk {
                    Some(pkf) => rows
                        .iter()
                        .map(|r| backend_pg::pk_to_json(r, pkf.name, pkf.ty))
                        .collect::<Result<_, _>>()
                        .map_err(crate::orm::write::WriteError::Sqlx)?,
                    None => Vec::new(),
                }
            }
        };
        let count = ids.len() as u64;
        if !ids.is_empty() {
            Self::audit_post(audit_before, &ids, crate::orm::audit::UPDATE, &[col_name]).await;
            crate::signals::emit_bulk_post_save::<T>(ids, false).await;
        }
        Ok(count)
    }

    /// `UPDATE table SET k=v[, ...] WHERE <predicates>`. The values
    /// map provides `column_name → JSON value` pairs; each is
    /// converted to a `sea_query::Value` per the column's declared
    /// `SqlType` via [`crate::orm::write::json_to_sea_value`]. Returns
    /// the number of rows affected.
    ///
    /// Unknown columns in the map fail loudly with
    /// `WriteError::UnknownColumn`. JSON `null` is rejected for
    /// non-nullable columns; supplying a column that exists but is
    /// absent from the map is silently a no-op (the column keeps its
    /// current value — PATCH semantics, not PUT).
    ///
    /// Fires `bulk_post_save:<table>` once with `{ ids, created:
    /// false, actor }` when at least one row matched. Per-row
    /// `pre_save` / `post_save` are NOT fired — use [`Manager::save`]
    /// when per-row signal semantics are required.
    ///
    /// **The unchecked bulk write (gaps8 #115).** Values here are the
    /// program's own, not a client's, so the pre-write checks that every
    /// client-input write runs (required and blank, `choices`, text
    /// length, numeric bounds, text format, foreign-key existence) do not
    /// run: each value is only converted to its column's type, and the
    /// database's own constraints are the last word. Never pass request
    /// input through it; send that through `DynQuerySet::update_json` or
    /// `update_form`, which run the checks.
    pub async fn update_values(
        self,
        values: serde_json::Map<String, serde_json::Value>,
    ) -> Result<u64, crate::orm::write::WriteError> {
        self.update_values_inner(values, true).await
    }

    /// Guarded column update like [`Self::update_values`] that also returns
    /// every matched fresh row and emits per-row `post_save:<table>`
    /// (`created = false`, with `SIGNAL_SKIP_FIELDS` stripped) in addition to
    /// `bulk_post_save` (gaps6 #27).
    ///
    /// Use this when you want a lost-update-safe `filter(id & status = expected)`
    /// update whose changes still reach `umbral-realtime` `expose` subscribers
    /// and per-row `post_save` listeners without a whole-row `save()`.
    pub async fn update_values_and_emit(
        self,
        values: serde_json::Map<String, serde_json::Value>,
    ) -> Result<Vec<T>, crate::orm::write::WriteError>
    where
        T: for<'r> sqlx::FromRow<'r, sqlx::sqlite::SqliteRow>
            + for<'r> sqlx::FromRow<'r, sqlx::postgres::PgRow>
            + serde::Serialize,
    {
        self.check_annotations()?;
        if T::VIEW.is_some() {
            return Err(crate::orm::write::WriteError::ReadOnlyView {
                table: T::TABLE.to_string(),
            });
        }
        let atomic = self.should_atomic_wrap();
        let pool = resolve_pool::<T>(self.explicit_pool.clone(), crate::db::RouteOp::Write);
        let backend = pool.backend_name();
        let audit_before = self.audit_pre(backend).await?;
        let mut stmt = self.build_update_for(backend, &values, true)?;
        let input_values = values;
        match crate::orm::write::typed_returning::<T>() {
            Some(clause) => {
                stmt.returning(clause);
            }
            None => {
                stmt.returning_all();
            }
        }

        let rows: Vec<T> = match pool {
            DbPool::Sqlite(pool) => {
                let (sql, vals) = stmt.build_sqlx(SqliteQueryBuilder);
                if atomic {
                    let mut tx = pool
                        .begin()
                        .await
                        .map_err(crate::orm::write::WriteError::Sqlx)?;
                    let res = sqlx::query_as_with::<sqlx::Sqlite, T, _>(
                        sqlx::AssertSqlSafe(sql.as_str()),
                        vals,
                    )
                    .fetch_all(&mut *tx)
                    .await;
                    match res {
                        Ok(rows) => {
                            tx.commit()
                                .await
                                .map_err(crate::orm::write::WriteError::Sqlx)?;
                            rows
                        }
                        Err(e) => {
                            let _ = tx.rollback().await;
                            return Err(crate::orm::validation::classify_sql_error(
                                &e,
                                &input_values,
                            )
                            .unwrap_or_else(|| crate::orm::write::WriteError::Sqlx(e)));
                        }
                    }
                } else {
                    sqlx::query_as_with::<sqlx::Sqlite, T, _>(
                        sqlx::AssertSqlSafe(sql.as_str()),
                        vals,
                    )
                    .fetch_all(&pool)
                    .await
                    .map_err(|e| {
                        crate::orm::validation::classify_sql_error(&e, &input_values)
                            .unwrap_or_else(|| crate::orm::write::WriteError::Sqlx(e))
                    })?
                }
            }
            DbPool::Postgres(pool) => {
                let (sql, vals) = stmt.build_sqlx(PostgresQueryBuilder);
                if atomic {
                    let mut tx = pool
                        .begin()
                        .await
                        .map_err(crate::orm::write::WriteError::Sqlx)?;
                    let res = sqlx::query_as_with::<sqlx::Postgres, T, _>(
                        sqlx::AssertSqlSafe(sql.as_str()),
                        vals,
                    )
                    .fetch_all(&mut *tx)
                    .await;
                    match res {
                        Ok(rows) => {
                            tx.commit()
                                .await
                                .map_err(crate::orm::write::WriteError::Sqlx)?;
                            rows
                        }
                        Err(e) => {
                            let _ = tx.rollback().await;
                            return Err(crate::orm::validation::classify_sql_error(
                                &e,
                                &input_values,
                            )
                            .unwrap_or_else(|| crate::orm::write::WriteError::Sqlx(e)));
                        }
                    }
                } else {
                    sqlx::query_as_with::<sqlx::Postgres, T, _>(sqlx::AssertSqlSafe(sql), vals)
                        .fetch_all(&pool)
                        .await
                        .map_err(|e| {
                            crate::orm::validation::classify_sql_error(&e, &input_values)
                                .unwrap_or_else(|| crate::orm::write::WriteError::Sqlx(e))
                        })?
                }
            }
        };

        if !rows.is_empty() {
            let pk_name = pk_field::<T>().map(|f| f.name);
            let ids: Vec<JsonValue> = pk_name
                .map(|pk_col| {
                    rows.iter()
                        .filter_map(|r| serde_json::to_value(r).ok()?.get(pk_col).cloned())
                        .collect()
                })
                .unwrap_or_default();
            if !ids.is_empty() {
                Self::audit_post(
                    audit_before,
                    &ids,
                    crate::orm::audit::UPDATE,
                    &input_values.keys().map(String::as_str).collect::<Vec<_>>(),
                )
                .await;
                crate::signals::emit_bulk_post_save::<T>(ids, false).await;
            }
            for row in &rows {
                crate::signals::emit_post_save::<T>(row, false).await;
            }
        }
        Ok(rows)
    }

    /// Internal `update_values` that lets `update_or_create` pass an already
    /// serde-serialized model map (where `Masked<T>` was already sealed by
    /// `Masked::serialize`) without double-sealing.
    async fn update_values_inner(
        self,
        values: serde_json::Map<String, serde_json::Value>,
        seal_masked: bool,
    ) -> Result<u64, crate::orm::write::WriteError> {
        self.check_annotations()?;
        // features #73: a view is read-only. Refuse before any SQL is built, so the
        // error names the model instead of surfacing as the driver's opaque
        // "cannot modify a view".
        if T::VIEW.is_some() {
            return Err(crate::orm::write::WriteError::ReadOnlyView {
                table: T::TABLE.to_string(),
            });
        }
        let atomic = self.should_atomic_wrap();
        let pool = resolve_pool::<T>(self.explicit_pool.clone(), crate::db::RouteOp::Write);
        let backend = pool.backend_name();
        // gaps3 #54: the pre-image, read before the write lands. Free unless audited.
        let audit_before = self.audit_pre(backend).await?;
        let mut stmt = self.build_update_for(backend, &values, seal_masked)?;
        let input_values = values;
        // RETURNING <pk> so bulk_post_save can include the matched ids.
        let pk = pk_field::<T>();
        if let Some(field) = pk {
            stmt.returning_col(Alias::new(field.name));
        }
        let ids: Vec<JsonValue> = match pool {
            DbPool::Sqlite(pool) => {
                let (sql, values) = stmt.build_sqlx(SqliteQueryBuilder);
                let rows = if atomic {
                    let mut tx = pool
                        .begin()
                        .await
                        .map_err(crate::orm::write::WriteError::Sqlx)?;
                    let r = sqlx::query_with::<sqlx::Sqlite, _>(
                        sqlx::AssertSqlSafe(sql.as_str()),
                        values,
                    )
                    .fetch_all(&mut *tx)
                    .await;
                    match r {
                        Ok(rows) => {
                            tx.commit()
                                .await
                                .map_err(crate::orm::write::WriteError::Sqlx)?;
                            rows
                        }
                        Err(e) => {
                            let _ = tx.rollback().await;
                            return Err(crate::orm::validation::classify_sql_error(
                                &e,
                                &input_values,
                            )
                            .unwrap_or_else(|| crate::orm::write::WriteError::Sqlx(e)));
                        }
                    }
                } else {
                    sqlx::query_with::<sqlx::Sqlite, _>(sqlx::AssertSqlSafe(sql.as_str()), values)
                        .fetch_all(&pool)
                        .await
                        .map_err(|e| {
                            crate::orm::validation::classify_sql_error(&e, &input_values)
                                .unwrap_or_else(|| crate::orm::write::WriteError::Sqlx(e))
                        })?
                };
                match pk {
                    Some(field) => rows
                        .iter()
                        .map(|r| backend_sqlite::pk_to_json(r, field.name, field.ty))
                        .collect::<Result<_, _>>()
                        .map_err(crate::orm::write::WriteError::Sqlx)?,
                    None => Vec::new(),
                }
            }
            DbPool::Postgres(pool) => {
                let (sql, values) = stmt.build_sqlx(PostgresQueryBuilder);
                let rows = if atomic {
                    let mut tx = pool
                        .begin()
                        .await
                        .map_err(crate::orm::write::WriteError::Sqlx)?;
                    let r = sqlx::query_with::<sqlx::Postgres, _>(
                        sqlx::AssertSqlSafe(sql.as_str()),
                        values,
                    )
                    .fetch_all(&mut *tx)
                    .await;
                    match r {
                        Ok(rows) => {
                            tx.commit()
                                .await
                                .map_err(crate::orm::write::WriteError::Sqlx)?;
                            rows
                        }
                        Err(e) => {
                            let _ = tx.rollback().await;
                            return Err(crate::orm::validation::classify_sql_error(
                                &e,
                                &input_values,
                            )
                            .unwrap_or_else(|| crate::orm::write::WriteError::Sqlx(e)));
                        }
                    }
                } else {
                    sqlx::query_with::<sqlx::Postgres, _>(sqlx::AssertSqlSafe(sql), values)
                        .fetch_all(&pool)
                        .await
                        .map_err(|e| {
                            crate::orm::validation::classify_sql_error(&e, &input_values)
                                .unwrap_or_else(|| crate::orm::write::WriteError::Sqlx(e))
                        })?
                };
                match pk {
                    Some(field) => rows
                        .iter()
                        .map(|r| backend_pg::pk_to_json(r, field.name, field.ty))
                        .collect::<Result<_, _>>()
                        .map_err(crate::orm::write::WriteError::Sqlx)?,
                    None => Vec::new(),
                }
            }
        };
        let count = ids.len() as u64;
        if !ids.is_empty() {
            Self::audit_post(
                audit_before,
                &ids,
                crate::orm::audit::UPDATE,
                &input_values.keys().map(String::as_str).collect::<Vec<_>>(),
            )
            .await;
            crate::signals::emit_bulk_post_save::<T>(ids, false).await;
        }
        Ok(count)
    }

    /// Helper: build the DELETE statement for the active backend.
    /// Public-by-virtue-of-being-pub(crate) so the `_pg` and (future)
    /// `_sqlite` explicit-pool variants can share the SQL builder.
    fn build_delete_for(&self, backend_name: &str) -> sea_query::DeleteStatement {
        let mut stmt = Query::delete();
        stmt.from_table(crate::db::router::schema_qualified_table(T::TABLE));
        for p in &self.predicates {
            stmt.and_where(p.cond_for(backend_name));
        }
        stmt
    }

    /// Feature #72 — soft-delete rewrite: turn `DELETE FROM table
    /// WHERE ...` into `UPDATE table SET deleted_at = NOW() WHERE
    /// ... AND deleted_at IS NULL`. The trailing `IS NULL` guard
    /// makes the operation idempotent: re-soft-deleting an already-
    /// soft-deleted row doesn't bump its timestamp. Fires
    /// `bulk_post_delete:<table>` so subscribers see the same event
    /// shape as a hard delete.
    async fn soft_delete_update(self) -> Result<u64, sqlx::Error> {
        let pool = resolve_pool::<T>(self.explicit_pool.clone(), crate::db::RouteOp::Write);
        let backend = pool.backend_name();
        // gaps3 #54: the pre-image, read before the write lands. Free unless audited.
        let audit_before = self.audit_pre(backend).await?;
        let now = chrono::Utc::now();
        let mut stmt = sea_query::Query::update();
        stmt.table(crate::db::router::schema_qualified_table(T::TABLE));
        stmt.value(
            Alias::new("deleted_at"),
            sea_query::Value::ChronoDateTimeUtc(Some(now)),
        );
        for p in &self.predicates {
            stmt.and_where(p.cond_for(backend));
        }
        // Idempotency guard — never bump an already-set deleted_at.
        stmt.and_where(sea_query::Expr::col(Alias::new("deleted_at")).is_null());
        let pk = pk_field::<T>();
        if let Some(pkf) = pk {
            stmt.returning_col(Alias::new(pkf.name));
        }
        // The cascade must find the children BEFORE the parent is stamped: it
        // locates them through the parent's still-matching live-rows predicate
        // (same predicates + `deleted_at IS NULL` guard as the UPDATE above).
        let meta = crate::migrate::ModelMeta::for_::<T>();
        let cascade_sel = pk.map(|pkf| {
            let mut sel = sea_query::Query::select();
            sel.column(Alias::new(pkf.name))
                .from(crate::db::router::schema_qualified_table(T::TABLE));
            for p in &self.predicates {
                sel.and_where(p.cond_for(backend));
            }
            sel.and_where(sea_query::Expr::col(Alias::new("deleted_at")).is_null());
            sel
        });

        // Parent + cascade in ONE transaction, ALWAYS (gaps3 #53) — not gated on
        // `should_atomic_wrap`. A half-applied cascade leaves exactly the orphaned
        // live children this fix exists to prevent.
        let ids: Vec<JsonValue> = match pool {
            DbPool::Sqlite(pool) => {
                let (sql, values) = stmt.build_sqlx(SqliteQueryBuilder);
                let mut tx = pool.begin().await?;
                if let Some(sel) = cascade_sel {
                    let mut conn = crate::orm::soft_delete_cascade::CascadeConn::Sqlite(&mut tx);
                    crate::orm::soft_delete_cascade::cascade_soft_delete(
                        &mut conn, &meta, sel, now,
                    )
                    .await?;
                }
                let rows =
                    sqlx::query_with::<sqlx::Sqlite, _>(sqlx::AssertSqlSafe(sql.as_str()), values)
                        .fetch_all(&mut *tx)
                        .await?;
                tx.commit().await?;
                match pk {
                    Some(field) => rows
                        .iter()
                        .map(|r| backend_sqlite::pk_to_json(r, field.name, field.ty))
                        .collect::<Result<_, _>>()?,
                    None => Vec::new(),
                }
            }
            DbPool::Postgres(pool) => {
                let (sql, values) = stmt.build_sqlx(PostgresQueryBuilder);
                let mut tx = pool.begin().await?;
                if let Some(sel) = cascade_sel {
                    let mut conn = crate::orm::soft_delete_cascade::CascadeConn::Pg(&mut tx);
                    crate::orm::soft_delete_cascade::cascade_soft_delete(
                        &mut conn, &meta, sel, now,
                    )
                    .await?;
                }
                let rows = sqlx::query_with::<sqlx::Postgres, _>(sqlx::AssertSqlSafe(sql), values)
                    .fetch_all(&mut *tx)
                    .await?;
                tx.commit().await?;
                match pk {
                    Some(field) => rows
                        .iter()
                        .map(|r| backend_pg::pk_to_json(r, field.name, field.ty))
                        .collect::<Result<_, _>>()?,
                    None => Vec::new(),
                }
            }
        };
        let count = ids.len() as u64;
        if !ids.is_empty() {
            Self::audit_post(audit_before, &ids, crate::orm::audit::DELETE, &[]).await;
            crate::signals::emit_bulk_post_delete::<T>(ids).await;
        }
        Ok(count)
    }

    /// Helper: build the UPDATE statement for the active backend.
    /// Walks the `values` map, validates each column against the
    /// model's `FIELDS` metadata, converts the JSON value via
    /// `write::json_to_sea_value`, and threads the accumulated
    /// predicates into the WHERE clause.
    fn build_update_for(
        &self,
        backend_name: &str,
        values: &serde_json::Map<String, serde_json::Value>,
        seal_masked: bool,
    ) -> Result<sea_query::UpdateStatement, crate::orm::write::WriteError> {
        use crate::orm::write::{WriteError, now_for_column, user_for_column};
        let mut stmt = Query::update();
        stmt.table(crate::db::router::schema_qualified_table(T::TABLE));
        for (col_name, val) in values {
            // Look up the column on the model. Unknown column names
            // fail loudly here rather than producing a bad UPDATE.
            let field = T::FIELDS
                .iter()
                .find(|f| f.name == col_name.as_str())
                .ok_or_else(|| WriteError::UnknownColumn {
                    field: col_name.clone(),
                })?;
            // `auto_now` / `auto_user` are stamped unconditionally in the pass
            // below even when omitted from `values`.
            if field.auto_now || field.auto_user {
                continue;
            }
            if let Some(sea_value) = prepare_update_field_value(T::TABLE, field, val, seal_masked)?
            {
                stmt.value(Alias::new(field.name), sea_value);
            }
        }
        // gap68: `auto_now` refreshes to `now()` on EVERY update, whether or not
        // the caller's map named the column — mirroring the dynamic `update_json`
        // contract (auto_now fires even when the body omits it). Added once here,
        // after the caller's columns, so it always wins.
        for field in T::FIELDS {
            if field.auto_now && !field.primary_key {
                stmt.value(Alias::new(field.name), now_for_column(field.ty));
            }
        }
        // gaps4 #85: `auto_user` refreshes to the current ambient caller on
        // EVERY update, whether or not the caller's map named the column —
        // mirroring the dynamic `update_json` contract and the `auto_now`
        // pass just above. Added once here, after the caller's columns, so
        // it always wins over any (now-dropped) caller-supplied value.
        for field in T::FIELDS {
            if field.auto_user && !field.primary_key {
                stmt.value(Alias::new(field.name), user_for_column(field.ty));
            }
        }
        for p in &self.predicates {
            stmt.and_where(p.cond_for(backend_name));
        }
        for implicit in self.implicit_predicates() {
            stmt.and_where(implicit);
        }
        Ok(stmt)
    }

    /// Run the SELECT against an explicit `PgPool` and return every
    /// matching row. Bound by `FromRow<PgRow>` alone so models with
    /// Postgres-only field types compile.
    pub async fn fetch_pg(self, pool: &sqlx::PgPool) -> Result<Vec<T>, sqlx::Error>
    where
        T: for<'r> sqlx::FromRow<'r, sqlx::postgres::PgRow>,
    {
        // Final-review Finding 1: the explicit-Postgres escape hatch must
        // honor the same poison contract as the ambient terminals — a
        // poisoned QuerySet (unsupported deep relation chain, unresolved
        // annotation) must error here too, not fall through to an
        // unscoped query.
        self.check_annotations()?;
        // gaps4 #24: refuse a chained hydration feature this low-level terminal
        // would silently drop, rather than hand back un-hydrated rows.
        guard_pg_terminal_unsupported(
            "fetch_pg",
            &self.select_related,
            &self.prefetch_related,
            &self.join_related,
            &self.only_cols,
        )?;
        let q = self.build_query_for("postgres");
        let (sql, values) = q.build_sqlx(PostgresQueryBuilder);
        sqlx::query_as_with::<sqlx::Postgres, T, _>(sqlx::AssertSqlSafe(sql), values)
            .fetch_all(pool)
            .await
    }

    /// Run the SELECT against an explicit `PgPool` with LIMIT 1.
    pub async fn first_pg(mut self, pool: &sqlx::PgPool) -> Result<Option<T>, sqlx::Error>
    where
        T: for<'r> sqlx::FromRow<'r, sqlx::postgres::PgRow>,
    {
        // See fetch_pg: enforce the same poison contract.
        self.check_annotations()?;
        guard_pg_terminal_unsupported(
            "first_pg",
            &self.select_related,
            &self.prefetch_related,
            &self.join_related,
            &self.only_cols,
        )?;
        self.query.limit(1);
        self.user_limit = Some(1);
        let q = self.build_query_for("postgres");
        let (sql, values) = q.build_sqlx(PostgresQueryBuilder);
        sqlx::query_as_with::<sqlx::Postgres, T, _>(sqlx::AssertSqlSafe(sql), values)
            .fetch_optional(pool)
            .await
    }

    /// Run `SELECT COUNT(*)` against an explicit `PgPool`. No FromRow
    /// bound on `T` — the count tuple type is `(i64,)`.
    pub async fn count_pg(self, pool: &sqlx::PgPool) -> Result<i64, sqlx::Error> {
        // See fetch_pg: enforce the same poison contract.
        self.check_annotations()?;
        let mut rebuilt = self.build_query_for("postgres");
        rebuilt.clear_selects();
        // Mirror the ambient `count()`'s leaf-DISTINCT branch (Phase 1 Task
        // 4): a deep to-many chain must count DISTINCT leaf rows, not the
        // JOIN-multiplied row count, or a poisoned/deep chain reaching this
        // explicit-Postgres terminal would over-count.
        if let Some((table, pk_col)) = &self.leaf_distinct {
            rebuilt.expr(Func::count_distinct(Expr::col((
                Alias::new(table.as_str()),
                Alias::new(pk_col.as_str()),
            ))));
        } else {
            rebuilt.expr(Func::count(Expr::col(sea_query::Asterisk)));
        }
        rebuilt.clear_order_by();
        rebuilt.reset_limit();
        rebuilt.reset_offset();
        let (sql, values) = rebuilt.build_sqlx(PostgresQueryBuilder);
        let (n,): (i64,) = sqlx::query_as_with::<sqlx::Postgres, (i64,), _>(
            sqlx::AssertSqlSafe(sql.as_str()),
            values,
        )
        .fetch_one(pool)
        .await?;
        Ok(n)
    }

    /// Return whether any row matches, against an explicit `PgPool`.
    pub async fn exists_pg(self, pool: &sqlx::PgPool) -> Result<bool, sqlx::Error>
    where
        T: for<'r> sqlx::FromRow<'r, sqlx::postgres::PgRow>,
    {
        // See fetch_pg: enforce the same poison contract. Also caught by
        // the `fetch_pg` call below, but checked explicitly up front so
        // the contract is visible at every `_pg` terminal, not only the
        // ones that happen to delegate.
        self.check_annotations()?;
        let rows = self.limit(1).fetch_pg(pool).await?;
        Ok(!rows.is_empty())
    }

    /// Exactly-one terminal against an explicit `PgPool`.
    /// See [`QuerySet::get`] for the error-variant semantics.
    pub async fn get_pg(self, pool: &sqlx::PgPool) -> Result<T, GetError>
    where
        T: for<'r> sqlx::FromRow<'r, sqlx::postgres::PgRow>,
    {
        // See fetch_pg: enforce the same poison contract, up front.
        self.check_annotations()?;
        let mut rows = self.limit(2).fetch_pg(pool).await.map_err(GetError::Sqlx)?;
        match rows.len() {
            0 => Err(GetError::NotFound),
            1 => Ok(rows.pop().unwrap()),
            _ => Err(GetError::MultipleObjectsReturned),
        }
    }
}

/// Delegating chainable + terminal surface on `Manager<T>`.
///
/// Lets users write `Post::objects().filter(...).fetch().await` without
/// a separate `.query()` hop. Each method constructs the initial
/// `SelectStatement` against `T::TABLE` with one column per
/// `T::FIELDS` entry, wraps it in a fresh `QuerySet<T>`, and forwards.
impl<T: Model> Manager<T> {
    fn queryset(&self) -> QuerySet<T> {
        let mut select = Query::select();
        for f in T::FIELDS {
            push_typed_column(&mut select, f.name, f.ty);
        }
        let query = select
            .from(crate::db::router::schema_qualified_table(T::TABLE))
            .take();
        let mut qs = QuerySet::new(query);
        // BUG-8: seed the default ORDER BY from `Model::ORDERING` so
        // terminals that don't see an explicit `.order_by(...)` still
        // get a deterministic row order.
        qs.default_ordering = T::ORDERING.to_vec();
        // Propagate the Manager's atomic override so QuerySet
        // terminals inherit it without the caller re-specifying.
        qs.atomic = self.atomic;
        // Feature #72 — snapshot the model's soft-delete opt-in into
        // the QuerySet so the build_query_for path knows whether to
        // auto-inject `WHERE deleted_at IS NULL`. Without this
        // snapshot the `impl<T> QuerySet<T>` path can't read
        // `T::SOFT_DELETE` (T is unbounded there).
        qs.soft_delete_active = T::SOFT_DELETE;
        qs
    }

    /// Resolve whether write terminals on this Manager should auto-wrap
    /// in a transaction. Per-call override > builder global.
    fn should_atomic_wrap(&self) -> bool {
        self.atomic.unwrap_or_else(crate::db::atomic_default)
    }

    /// See `QuerySet::filter`.
    pub fn filter(&self, p: Predicate<T>) -> QuerySet<T> {
        self.queryset().filter(p)
    }

    /// See `QuerySet::exclude`.
    pub fn exclude(&self, p: Predicate<T>) -> QuerySet<T> {
        self.queryset().exclude(p)
    }

    /// A bare [`QuerySet`] over every row — the `Model::objects().all()` form.
    ///
    /// The entry point when you need a `QuerySet` terminal without a
    /// filter: a grouped aggregate over the whole table, an unfiltered
    /// `aggregate`, or just an explicit "all rows" for readability.
    pub fn all(&self) -> QuerySet<T> {
        self.queryset()
    }

    /// See [`QuerySet::aggregate`] — single-row aggregate over every row.
    ///
    /// Forwards from the manager so `Model::objects().aggregate(...)`
    /// works without an intervening `.filter(...)` / `.on(...)`.
    pub async fn aggregate(
        &self,
        aggs: &[(&str, crate::orm::Aggregate)],
    ) -> Result<JsonValue, sqlx::Error> {
        self.queryset().aggregate(aggs).await
    }

    /// See [`QuerySet::annotate`] — grouped aggregate (`GROUP BY <group_cols>`).
    ///
    /// Forwards from the manager so the documented
    /// `Model::objects().annotate(&["status"], &[("count", Aggregate::count())])`
    /// (a grouped count over `"status"`) compiles
    /// directly, without a filter first.
    pub async fn annotate(
        &self,
        group_cols: &[&str],
        aggs: &[(&str, crate::orm::Aggregate)],
    ) -> Result<Vec<JsonValue>, sqlx::Error> {
        self.queryset().annotate(group_cols, aggs).await
    }

    /// See [`QuerySet::join_model`] (gaps6 #28).
    pub fn join_model<J: Model>(
        &self,
        kind: JoinKind,
        local_col: &str,
        foreign_col: &str,
        on_extra: Option<Predicate<J>>,
    ) -> QuerySet<T> {
        self.queryset()
            .join_model(kind, local_col, foreign_col, on_extra)
    }

    /// See [`QuerySet::group_count_by`] (gaps6 #28).
    pub async fn group_count_by<K>(&self, group_col: &str) -> Result<Vec<(K, i64)>, sqlx::Error>
    where
        K: serde::de::DeserializeOwned,
    {
        self.queryset().group_count_by(group_col).await
    }

    /// See [`QuerySet::group_count_where_by`] (gaps6 #28).
    pub async fn group_count_where_by<K>(
        &self,
        group_col: &str,
        pred: Predicate<T>,
    ) -> Result<Vec<(K, i64)>, sqlx::Error>
    where
        K: serde::de::DeserializeOwned,
    {
        self.queryset().group_count_where_by(group_col, pred).await
    }

    /// Feature #72 — see `QuerySet::with_deleted`.
    pub fn with_deleted(&self) -> QuerySet<T> {
        self.queryset().with_deleted()
    }

    /// Feature #72 — see `QuerySet::only_deleted`.
    pub fn only_deleted(&self) -> QuerySet<T> {
        self.queryset().only_deleted()
    }

    /// Gap #111 — see [`QuerySet::only`].
    pub fn only(&self, cols: &[&str]) -> QuerySet<T> {
        self.queryset().only(cols)
    }

    /// See [`QuerySet::join_related`].
    pub fn join_related(&self, field_name: impl Into<String>) -> QuerySet<T> {
        self.queryset().join_related(field_name)
    }

    /// See [`QuerySet::join_related_many`].
    pub fn join_related_many(&self, field_names: &[&str]) -> QuerySet<T> {
        self.queryset().join_related_many(field_names)
    }

    /// See [`QuerySet::left_join_related`].
    pub fn left_join_related(&self, path: impl Into<String>) -> QuerySet<T> {
        self.queryset().left_join_related(path)
    }

    /// See [`QuerySet::inner_join_related`].
    pub fn inner_join_related(&self, path: impl Into<String>) -> QuerySet<T> {
        self.queryset().inner_join_related(path)
    }

    /// See [`QuerySet::right_join_related`].
    pub fn right_join_related(&self, path: impl Into<String>) -> QuerySet<T> {
        self.queryset().right_join_related(path)
    }

    /// See [`QuerySet::select_related`].
    pub fn select_related(&self, field_name: impl Into<String>) -> QuerySet<T> {
        self.queryset().select_related(field_name)
    }

    /// See [`QuerySet::select_related_many`].
    pub fn select_related_many(&self, field_names: &[&str]) -> QuerySet<T> {
        self.queryset().select_related_many(field_names)
    }

    /// See [`QuerySet::prefetch_related`].
    pub fn prefetch_related(&self, field_name: impl Into<String>) -> QuerySet<T> {
        self.queryset().prefetch_related(field_name)
    }

    /// See [`QuerySet::prefetch_related_many`].
    pub fn prefetch_related_many(&self, field_names: &[&str]) -> QuerySet<T> {
        self.queryset().prefetch_related_many(field_names)
    }

    /// See [`QuerySet::prefetch_map`].
    pub fn prefetch_map<C>(&self) -> PrefetchMapQuery<T, C> {
        self.queryset().prefetch_map()
    }

    /// Feature #72 — see `QuerySet::hard_delete`.
    pub fn hard_delete(&self) -> QuerySet<T> {
        self.queryset().hard_delete()
    }

    /// See `QuerySet::into_subquery`.
    pub fn into_subquery(&self, col_name: &str) -> crate::orm::Subquery {
        self.queryset().into_subquery(col_name)
    }

    /// See `QuerySet::order_by`.
    pub fn order_by(&self, o: OrderExpr<T>) -> QuerySet<T> {
        self.queryset().order_by(o)
    }

    /// See `QuerySet::limit`.
    pub fn limit(&self, n: u64) -> QuerySet<T> {
        self.queryset().limit(n)
    }

    /// See `QuerySet::offset`.
    pub fn offset(&self, n: u64) -> QuerySet<T> {
        self.queryset().offset(n)
    }

    /// See `QuerySet::on`.
    pub fn on(&self, pool: &sqlx::SqlitePool) -> QuerySet<T> {
        self.queryset().on(pool)
    }

    /// See `QuerySet::on_pg`.
    pub fn on_pg(&self, pool: &sqlx::PgPool) -> QuerySet<T> {
        self.queryset().on_pg(pool)
    }

    /// See `QuerySet::fetch`.
    #[track_caller]
    pub fn fetch(&self) -> impl std::future::Future<Output = Result<Vec<T>, sqlx::Error>>
    where
        T: for<'r> sqlx::FromRow<'r, sqlx::sqlite::SqliteRow>
            + for<'r> sqlx::FromRow<'r, sqlx::postgres::PgRow>
            + HydrateRelated,
    {
        let caller = std::panic::Location::caller();
        self.queryset().fetch_with_caller(caller)
    }

    /// See `QuerySet::first`.
    pub async fn first(&self) -> Result<Option<T>, sqlx::Error>
    where
        T: for<'r> sqlx::FromRow<'r, sqlx::sqlite::SqliteRow>
            + for<'r> sqlx::FromRow<'r, sqlx::postgres::PgRow>
            + HydrateRelated,
    {
        self.queryset().first().await
    }

    /// See `QuerySet::count`.
    pub async fn count(&self) -> Result<i64, sqlx::Error> {
        self.queryset().count().await
    }

    /// See [`QuerySet::annotate_related`] — starts an annotated chain
    /// from the manager, like `filter` does.
    pub fn annotate_related(
        &self,
        alias: &str,
        relation: &str,
        agg: crate::orm::Aggregate,
    ) -> QuerySet<T> {
        self.queryset().annotate_related(alias, relation, agg)
    }

    /// See [`QuerySet::annotate_count`].
    pub fn annotate_count(&self, relation: &str) -> QuerySet<T> {
        self.queryset().annotate_count(relation)
    }

    /// See [`QuerySet::order_by_annotation`].
    pub fn order_by_annotation(&self, alias: &str, desc: bool) -> QuerySet<T> {
        self.queryset().order_by_annotation(alias, desc)
    }

    /// See [`QuerySet::annotate_sum`].
    pub fn annotate_sum(&self, alias: &str, path: &str) -> QuerySet<T> {
        self.queryset().annotate_sum(alias, path)
    }

    /// See [`QuerySet::annotate_avg`].
    pub fn annotate_avg(&self, alias: &str, path: &str) -> QuerySet<T> {
        self.queryset().annotate_avg(alias, path)
    }

    /// See [`QuerySet::annotate_min`].
    pub fn annotate_min(&self, alias: &str, path: &str) -> QuerySet<T> {
        self.queryset().annotate_min(alias, path)
    }

    /// See [`QuerySet::annotate_max`].
    pub fn annotate_max(&self, alias: &str, path: &str) -> QuerySet<T> {
        self.queryset().annotate_max(alias, path)
    }

    /// See [`QuerySet::filter_annotation`].
    pub fn filter_annotation(
        &self,
        alias: &str,
        cmp: crate::orm::Cmp,
        value: sea_query::Value,
    ) -> QuerySet<T> {
        self.queryset().filter_annotation(alias, cmp, value)
    }

    /// See [`QuerySet::annotate_as`] — the typed GROUP BY rollup.
    pub async fn annotate_as<R>(
        &self,
        group_cols: &[&str],
        aggs: &[(&str, crate::orm::Aggregate)],
    ) -> Result<Vec<R>, sqlx::Error>
    where
        R: serde::de::DeserializeOwned,
    {
        self.queryset().annotate_as::<R>(group_cols, aggs).await
    }

    /// See [`QuerySet::annotate_count_where`] — starts a filtered
    /// annotated chain from the manager.
    pub fn annotate_count_where<C: crate::orm::Model>(
        &self,
        alias: &str,
        relation: &str,
        pred: crate::orm::Predicate<C>,
    ) -> QuerySet<T> {
        self.queryset()
            .annotate_count_where::<C>(alias, relation, pred)
    }

    /// See [`QuerySet::fetch_annotated`].
    pub async fn fetch_annotated(
        &self,
    ) -> Result<Vec<(T, serde_json::Map<String, JsonValue>)>, sqlx::Error>
    where
        T: for<'r> sqlx::FromRow<'r, sqlx::sqlite::SqliteRow>
            + for<'r> sqlx::FromRow<'r, sqlx::postgres::PgRow>
            + crate::orm::HydrateRelated,
    {
        self.queryset().fetch_annotated().await
    }

    /// See [`QuerySet::values`].
    pub async fn values(&self, columns: &[&str]) -> Result<Vec<JsonValue>, sqlx::Error> {
        self.queryset().values(columns).await
    }

    /// See `QuerySet::exists`.
    pub async fn exists(&self) -> Result<bool, sqlx::Error>
    where
        T: for<'r> sqlx::FromRow<'r, sqlx::sqlite::SqliteRow>
            + for<'r> sqlx::FromRow<'r, sqlx::postgres::PgRow>
            + HydrateRelated,
    {
        self.queryset().exists().await
    }

    /// `.get(predicate)` — sugar for `.filter(predicate).get()`.
    ///
    /// The one-liner: `User::objects().get(user::ID.eq(1))`.
    /// See [`QuerySet::get`] for error-variant semantics.
    pub async fn get(&self, p: Predicate<T>) -> Result<T, GetError>
    where
        T: for<'r> sqlx::FromRow<'r, sqlx::sqlite::SqliteRow>
            + for<'r> sqlx::FromRow<'r, sqlx::postgres::PgRow>
            + HydrateRelated,
    {
        self.queryset().filter(p).get().await
    }

    /// See [`QuerySet::fetch_pg`].
    pub async fn fetch_pg(&self, pool: &sqlx::PgPool) -> Result<Vec<T>, sqlx::Error>
    where
        T: for<'r> sqlx::FromRow<'r, sqlx::postgres::PgRow>,
    {
        self.queryset().fetch_pg(pool).await
    }

    /// See [`QuerySet::first_pg`].
    pub async fn first_pg(&self, pool: &sqlx::PgPool) -> Result<Option<T>, sqlx::Error>
    where
        T: for<'r> sqlx::FromRow<'r, sqlx::postgres::PgRow>,
    {
        self.queryset().first_pg(pool).await
    }

    /// See [`QuerySet::count_pg`].
    pub async fn count_pg(&self, pool: &sqlx::PgPool) -> Result<i64, sqlx::Error> {
        self.queryset().count_pg(pool).await
    }

    /// See [`QuerySet::exists_pg`].
    pub async fn exists_pg(&self, pool: &sqlx::PgPool) -> Result<bool, sqlx::Error>
    where
        T: for<'r> sqlx::FromRow<'r, sqlx::postgres::PgRow>,
    {
        self.queryset().exists_pg(pool).await
    }

    /// Postgres-only sugar for `.filter(predicate).get_pg(pool)`.
    pub async fn get_pg(&self, pool: &sqlx::PgPool, p: Predicate<T>) -> Result<T, GetError>
    where
        T: for<'r> sqlx::FromRow<'r, sqlx::postgres::PgRow>,
    {
        self.queryset().filter(p).get_pg(pool).await
    }

    // =====================================================================
    // Write methods — INSERT.
    //
    // `create(instance)` does one row; `bulk_create([...])` does many in
    // a single multi-VALUES INSERT. Both serialise the instance(s) to a
    // JSON map via `serde::Serialize`, look up each field in the model's
    // `FIELDS` metadata, and bind values through
    // [`crate::orm::write::json_to_sea_value`].
    //
    // PK handling:
    // - Default value (0 for ints, nil for UUIDs, empty for String):
    //   omitted from the INSERT column list so the DB autoincrement /
    //   default kicks in.
    // - Explicit non-default value: included in the INSERT so the
    //   caller can supply UUIDs / slug PKs themselves.
    // =====================================================================

    /// INSERT one row, return the row as it now exists in the
    /// database (with any autoincrement PK populated). Uses the
    /// ambient pool via `Manager::queryset().resolve_pool`.
    pub async fn create(&self, instance: impl Into<T>) -> Result<T, crate::orm::write::WriteError>
    where
        T: serde::Serialize
            + for<'r> sqlx::FromRow<'r, sqlx::sqlite::SqliteRow>
            + for<'r> sqlx::FromRow<'r, sqlx::postgres::PgRow>
            + HydrateRelated,
    {
        use crate::orm::write::WriteError;
        // features #73: a view is read-only. Refuse before any SQL is built, so the
        // error names the model instead of surfacing as the driver's opaque
        // "cannot modify a view".
        if T::VIEW.is_some() {
            return Err(crate::orm::write::WriteError::ReadOnlyView {
                table: T::TABLE.to_string(),
            });
        }
        // gaps4 #88: accept a partial insert shape (`<Model>New`) as well as a
        // full `T` — `T: Into<T>` is identity, so existing calls are unchanged.
        let mut instance: T = instance.into();
        let map = serialize_to_map(&instance)?;

        // Same pre-DB validation pipeline the dynamic
        // `insert_json` path runs — choices + FK existence +
        // M2M shape. Empty-string + required-field checks are
        // intentionally relaxed on the typed path: a Rust
        // `pub title: String` field set to `""` is the caller's
        // deliberate choice, not a form-default leak, and
        // missing-required can't happen because the struct
        // forced the caller to supply every column at compile
        // time. We only validate the things the typed path
        // can't catch at compile time.
        let meta = crate::migrate::ModelMeta::for_::<T>();
        let validation_errors = crate::orm::validation::validate_on_typed_create(&meta, &map).await;
        if !validation_errors.is_empty() {
            return Err(WriteError::Multiple {
                errors: validation_errors,
            });
        }

        let pool = resolve_pool::<T>(None, crate::db::RouteOp::Write);
        let backend = pool.backend_name();
        let stmt = build_insert_one_for::<T>(backend, &map)?;

        // gaps4 #92: transactional after-create hooks. When a subscriber
        // registered an IN-TRANSACTION hook for this model's post_save signal,
        // run the INSERT and every hook on ONE transaction so a dependent-row
        // failure rolls the parent back — "create A ⇒ B exists" becomes atomic
        // instead of a racy async fire-and-forget. Only models with such a
        // subscriber take this path; everything else keeps the fast path below
        // unchanged (zero extra transaction).
        let txn_signal = format!("post_save:{}", T::TABLE);
        if crate::signals::has_txn_subscribers(&txn_signal) {
            // Begin on the model's ROUTED write pool (not the default) so a
            // multi-DB model's hooks run on the right database.
            let mut tx = match &pool {
                DbPool::Sqlite(p) => crate::db::begin_sqlite(p).await,
                DbPool::Postgres(p) => crate::db::begin_pg(p).await,
            }
            .map_err(WriteError::Sqlx)?;
            // Insert the parent on the tx (still uncommitted).
            let insert_res = match &pool {
                DbPool::Sqlite(_) => {
                    let (sql, values) = stmt.build_sqlx(SqliteQueryBuilder);
                    let t = tx.as_sqlite_mut().expect("sqlite tx just begun");
                    sqlx::query_as_with::<sqlx::Sqlite, T, _>(
                        sqlx::AssertSqlSafe(sql.as_str()),
                        values,
                    )
                    .fetch_one(&mut **t)
                    .await
                }
                DbPool::Postgres(_) => {
                    let (sql, values) = stmt.build_sqlx(PostgresQueryBuilder);
                    let t = tx.as_pg_mut().expect("postgres tx just begun");
                    sqlx::query_as_with::<sqlx::Postgres, T, _>(
                        sqlx::AssertSqlSafe(sql.as_str()),
                        values,
                    )
                    .fetch_one(&mut **t)
                    .await
                }
            };
            let mut row = insert_res.map_err(|e| {
                crate::orm::validation::classify_sql_error(&e, &map).unwrap_or(WriteError::Sqlx(e))
            })?;
            row.set_m2m_parent_ids();
            // Run the in-transaction hooks. The first `Err` short-circuits;
            // `tx` is then dropped un-committed, so the DB rolls the parent (and
            // anything a prior hook wrote on this tx) back — nothing persists.
            let payload = serde_json::json!({
                "instance": serde_json::to_value(&row).map_err(|e| {
                    WriteError::Sqlx(sqlx::Error::Protocol(format!(
                        "post_save payload serialize: {e}"
                    )))
                })?,
                "created": true,
            });
            crate::signals::emit_txn(&txn_signal, payload, &mut tx).await?;
            tx.commit().await.map_err(WriteError::Sqlx)?;
            // Post-commit tail, mirroring the fast path. (M2M pending on the
            // parent flushes post-commit here too, so it is NOT inside the
            // atomic hook window in this version — the #92 case has no M2M.)
            instance.take_pending_m2m_into(&mut row);
            row.write_pending_m2m().await?;
            crate::signals::emit_post_save::<T>(&row, true).await;
            if T::AUDITED {
                let meta = crate::migrate::ModelMeta::for_::<T>();
                let after = serde_json::to_value(&row)
                    .ok()
                    .and_then(|v| v.as_object().cloned());
                let pk = after
                    .as_ref()
                    .map(|o| crate::orm::audit::pk_of(&meta, o))
                    .unwrap_or_default();
                crate::orm::audit::record(
                    &meta,
                    &pk,
                    crate::orm::audit::CREATE,
                    None,
                    after.as_ref(),
                )
                .await;
            }
            return Ok(row);
        }

        let atomic = self.should_atomic_wrap();
        // Post-execution SQL classification: turns the DB's
        // UNIQUE / FK / NOT NULL / CHECK violations into the
        // structured `WriteError` variants instead of a raw
        // `Sqlx(_)` 500. Symmetric with `DynQuerySet::insert_json`.
        match pool {
            DbPool::Sqlite(pool) => {
                let (sql, values) = stmt.build_sqlx(SqliteQueryBuilder);
                let row_result = if atomic {
                    let mut tx = pool.begin().await.map_err(WriteError::Sqlx)?;
                    let r = sqlx::query_as_with::<sqlx::Sqlite, T, _>(
                        sqlx::AssertSqlSafe(sql.as_str()),
                        values,
                    )
                    .fetch_one(&mut *tx)
                    .await;
                    match r {
                        Ok(row) => {
                            tx.commit().await.map_err(WriteError::Sqlx)?;
                            Ok(row)
                        }
                        Err(e) => {
                            let _ = tx.rollback().await;
                            Err(e)
                        }
                    }
                } else {
                    sqlx::query_as_with::<sqlx::Sqlite, T, _>(
                        sqlx::AssertSqlSafe(sql.as_str()),
                        values,
                    )
                    .fetch_one(&pool)
                    .await
                };
                let mut row = row_result.map_err(|e| {
                    crate::orm::validation::classify_sql_error(&e, &map)
                        .unwrap_or(WriteError::Sqlx(e))
                })?;
                // BUG-16 step 2: every materialised row, including the
                // post-INSERT readback, needs `parent_id` +
                // `junction_table` seeded on its M2M slots — otherwise
                // `row.tags.add(...)` is a silent no-op.
                row.set_m2m_parent_ids();
                // Carry form-staged M2M pending ids from the caller's
                // instance onto the readback row, then flush them to
                // junction rows now that parent_id + junction_table are
                // seeded on the readback row.
                instance.take_pending_m2m_into(&mut row);
                row.write_pending_m2m().await?;
                // gaps3 #29: `create()` emitted NOTHING, while `save()` and
                // `update_or_create()` both emit per-row `post_save`. So every
                // `.create()` was invisible to signals — and therefore to
                // `RealtimePlugin::on_model`, which is why a live consumer
                // hand-pushed a realtime event after all 13 of its writes.
                crate::signals::emit_post_save::<T>(&row, true).await;
                // gaps3 #54: the created row IS the after-image.
                if T::AUDITED {
                    let meta = crate::migrate::ModelMeta::for_::<T>();
                    let after = serde_json::to_value(&row)
                        .ok()
                        .and_then(|v| v.as_object().cloned());
                    let pk = after
                        .as_ref()
                        .map(|o| crate::orm::audit::pk_of(&meta, o))
                        .unwrap_or_default();
                    crate::orm::audit::record(
                        &meta,
                        &pk,
                        crate::orm::audit::CREATE,
                        None,
                        after.as_ref(),
                    )
                    .await;
                }
                Ok(row)
            }
            DbPool::Postgres(pool) => {
                let (sql, values) = stmt.build_sqlx(PostgresQueryBuilder);
                let row_result = if atomic {
                    let mut tx = pool.begin().await.map_err(WriteError::Sqlx)?;
                    let r = sqlx::query_as_with::<sqlx::Postgres, T, _>(
                        sqlx::AssertSqlSafe(sql.as_str()),
                        values,
                    )
                    .fetch_one(&mut *tx)
                    .await;
                    match r {
                        Ok(row) => {
                            tx.commit().await.map_err(WriteError::Sqlx)?;
                            Ok(row)
                        }
                        Err(e) => {
                            let _ = tx.rollback().await;
                            Err(e)
                        }
                    }
                } else {
                    sqlx::query_as_with::<sqlx::Postgres, T, _>(sqlx::AssertSqlSafe(sql), values)
                        .fetch_one(&pool)
                        .await
                };
                let mut row = row_result.map_err(|e| {
                    crate::orm::validation::classify_sql_error(&e, &map)
                        .unwrap_or(WriteError::Sqlx(e))
                })?;
                row.set_m2m_parent_ids();
                instance.take_pending_m2m_into(&mut row);
                row.write_pending_m2m().await?;
                // gaps3 #29: `create()` emitted NOTHING, while `save()` and
                // `update_or_create()` both emit per-row `post_save`. So every
                // `.create()` was invisible to signals — and therefore to
                // `RealtimePlugin::on_model`, which is why a live consumer
                // hand-pushed a realtime event after all 13 of its writes.
                crate::signals::emit_post_save::<T>(&row, true).await;
                // gaps3 #54: the created row IS the after-image.
                if T::AUDITED {
                    let meta = crate::migrate::ModelMeta::for_::<T>();
                    let after = serde_json::to_value(&row)
                        .ok()
                        .and_then(|v| v.as_object().cloned());
                    let pk = after
                        .as_ref()
                        .map(|o| crate::orm::audit::pk_of(&meta, o))
                        .unwrap_or_default();
                    crate::orm::audit::record(
                        &meta,
                        &pk,
                        crate::orm::audit::CREATE,
                        None,
                        after.as_ref(),
                    )
                    .await;
                }
                Ok(row)
            }
        }
    }

    /// INSERT many rows in a single statement. Returns the number of
    /// rows inserted. The full populated rows aren't materialised —
    /// use a follow-up `Model::objects().filter(...).fetch()` if you
    /// need them.
    ///
    /// Empty input is a no-op (returns Ok(0)) — the alternative
    /// (building an `INSERT INTO t () VALUES ()` and failing at the
    /// DB) doesn't help anyone.
    ///
    /// Fires `bulk_post_save:<table>` once with `{ ids, created: true,
    /// actor }` when at least one row was inserted. Per-row
    /// `pre_save` / `post_save` are NOT fired — use [`Self::save`]
    /// when per-row signal semantics are required.
    pub async fn bulk_create(&self, instances: Vec<T>) -> Result<u64, crate::orm::write::WriteError>
    where
        T: serde::Serialize,
    {
        use crate::orm::write::WriteError;
        // features #73: a view is read-only. Refuse before any SQL is built, so the
        // error names the model instead of surfacing as the driver's opaque
        // "cannot modify a view".
        if T::VIEW.is_some() {
            return Err(crate::orm::write::WriteError::ReadOnlyView {
                table: T::TABLE.to_string(),
            });
        }
        if instances.is_empty() {
            return Ok(0);
        }
        let maps: Result<Vec<_>, _> = instances.iter().map(serialize_to_map).collect();
        let maps = maps?;
        // Validate every instance through the typed-create
        // pipeline. Collected into one `Multiple` so a caller
        // that submitted ten rows and got two bad ones can fix
        // both in one pass.
        let meta = crate::migrate::ModelMeta::for_::<T>();
        let mut all_errors: Vec<WriteError> = Vec::new();
        for map in &maps {
            let errs = crate::orm::validation::validate_on_typed_create(&meta, map).await;
            all_errors.extend(errs);
        }
        if !all_errors.is_empty() {
            return Err(WriteError::Multiple { errors: all_errors });
        }
        let pool = resolve_pool::<T>(None, crate::db::RouteOp::Write);
        let backend = pool.backend_name();
        let mut stmt = build_insert_many_for::<T>(backend, &maps)?;
        // First row's map is used to enrich UNIQUE / FK
        // messages with the offending value when the engine
        // doesn't name it. Imperfect for bulk (the failing row
        // could be later in the batch) but better than the raw
        // sqlx error.
        let first_map = maps.first().cloned().unwrap_or_default();
        // Add `RETURNING <pk>` so the bulk_post_save signal payload can
        // carry the inserted PKs. Both backends support this — SQLite
        // since 3.35, Postgres natively. Replaces the previous
        // `execute()` + rows_affected path; count comes from the
        // returned row vector instead.
        let pk = pk_field::<T>();
        if let Some(field) = pk {
            stmt.returning_col(Alias::new(field.name));
        }
        let atomic = self.should_atomic_wrap();
        let ids: Vec<JsonValue> = match pool {
            DbPool::Sqlite(pool) => {
                let (sql, values) = stmt.build_sqlx(SqliteQueryBuilder);
                let rows = if atomic {
                    let mut tx = pool.begin().await.map_err(WriteError::Sqlx)?;
                    let r = sqlx::query_with::<sqlx::Sqlite, _>(
                        sqlx::AssertSqlSafe(sql.as_str()),
                        values,
                    )
                    .fetch_all(&mut *tx)
                    .await;
                    match r {
                        Ok(rows) => {
                            tx.commit().await.map_err(WriteError::Sqlx)?;
                            rows
                        }
                        Err(e) => {
                            let _ = tx.rollback().await;
                            return Err(crate::orm::validation::classify_sql_error(&e, &first_map)
                                .unwrap_or(WriteError::Sqlx(e)));
                        }
                    }
                } else {
                    sqlx::query_with::<sqlx::Sqlite, _>(sqlx::AssertSqlSafe(sql.as_str()), values)
                        .fetch_all(&pool)
                        .await
                        .map_err(|e| {
                            crate::orm::validation::classify_sql_error(&e, &first_map)
                                .unwrap_or(WriteError::Sqlx(e))
                        })?
                };
                match pk {
                    Some(field) => rows
                        .iter()
                        .map(|r| backend_sqlite::pk_to_json(r, field.name, field.ty))
                        .collect::<Result<_, _>>()
                        .map_err(WriteError::Sqlx)?,
                    None => Vec::new(),
                }
            }
            DbPool::Postgres(pool) => {
                let (sql, values) = stmt.build_sqlx(PostgresQueryBuilder);
                let rows = if atomic {
                    let mut tx = pool.begin().await.map_err(WriteError::Sqlx)?;
                    let r = sqlx::query_with::<sqlx::Postgres, _>(
                        sqlx::AssertSqlSafe(sql.as_str()),
                        values,
                    )
                    .fetch_all(&mut *tx)
                    .await;
                    match r {
                        Ok(rows) => {
                            tx.commit().await.map_err(WriteError::Sqlx)?;
                            rows
                        }
                        Err(e) => {
                            let _ = tx.rollback().await;
                            return Err(crate::orm::validation::classify_sql_error(&e, &first_map)
                                .unwrap_or(WriteError::Sqlx(e)));
                        }
                    }
                } else {
                    sqlx::query_with::<sqlx::Postgres, _>(sqlx::AssertSqlSafe(sql), values)
                        .fetch_all(&pool)
                        .await
                        .map_err(|e| {
                            crate::orm::validation::classify_sql_error(&e, &first_map)
                                .unwrap_or(WriteError::Sqlx(e))
                        })?
                };
                match pk {
                    Some(field) => rows
                        .iter()
                        .map(|r| backend_pg::pk_to_json(r, field.name, field.ty))
                        .collect::<Result<_, _>>()
                        .map_err(WriteError::Sqlx)?,
                    None => Vec::new(),
                }
            }
        };
        let count = ids.len() as u64;
        if !ids.is_empty() {
            let written: Vec<&str> = if meta.audited {
                meta.fields
                    .iter()
                    .filter(|f| {
                        crate::orm::secrets::is_secret_column(f)
                            && maps
                                .iter()
                                .any(|m| m.get(f.name.as_str()).is_some_and(|v| !v.is_null()))
                    })
                    .map(|f| f.name.as_str())
                    .collect()
            } else {
                Vec::new()
            };
            QuerySet::<T>::audit_post(Vec::new(), &ids, crate::orm::audit::CREATE, &written).await;
            crate::signals::emit_bulk_post_save::<T>(ids, true).await;
        }
        Ok(count)
    }

    /// The `get_or_create` terminal: fetch the first row matching `predicate`;
    /// if none exists, insert `defaults` and return it. Returns
    /// `(row, created)` so the caller can branch on whether the write
    /// happened. Two queries on the miss path (filter+first then create),
    /// one query on the hit path.
    ///
    /// ## Concurrency
    ///
    /// Convergent under concurrent callers: if two callers both miss the
    /// SELECT and race to INSERT, the one that loses gets a
    /// `UniqueViolation`; that error is caught here and the existing row
    /// is re-fetched, so both callers return the same row with
    /// `created = false` for the loser. A UNIQUE constraint on the
    /// predicate columns is required for true at-most-one semantics — the
    /// constraint is what makes the convergence deterministic.
    pub async fn get_or_create(
        &self,
        predicate: Predicate<T>,
        defaults: impl Into<T>,
    ) -> Result<(T, bool), crate::orm::write::WriteError>
    where
        T: serde::Serialize
            + for<'r> sqlx::FromRow<'r, sqlx::sqlite::SqliteRow>
            + for<'r> sqlx::FromRow<'r, sqlx::postgres::PgRow>
            + HydrateRelated,
    {
        use crate::orm::write::WriteError;
        // gaps4 #88: `defaults` accepts a partial insert shape (`<Model>New`)
        // as well as a full `T` — `T: Into<T>` is identity for existing calls.
        let defaults: T = defaults.into();

        // Read-your-writes: probe for the existing row on the WRITE database,
        // not a (possibly lagging) read replica — otherwise a read/write-split
        // router could miss a just-written row and insert a duplicate. The
        // following `create()` already resolves the same write target.
        let write_pool = resolve_pool::<T>(None, crate::db::RouteOp::Write);
        if let Some(existing) = pin_to_pool(self.filter(predicate.clone()), &write_pool)
            .first()
            .await
            .map_err(WriteError::Sqlx)?
        {
            return Ok((existing, false));
        }

        // Attempt the INSERT. On a UNIQUE violation (concurrent writer won the
        // race between our SELECT and this INSERT), catch the error and
        // re-SELECT to return the now-existing row with created=false.
        // This is the standard try-insert-then-fetch convergence pattern.
        //
        // Note on transaction semantics: a plain INSERT is atomic at the
        // statement level. Wrapping SELECT+INSERT in a serialisable transaction
        // would be stricter but requires SAVEPOINT support to recover from the
        // Postgres "aborted transaction" state after a constraint violation —
        // a per-operation SAVEPOINT would add two extra round-trips on every
        // write for marginal gain. The UNIQUE-constraint backstop plus this
        // re-fetch gives the same observable guarantee: callers always converge
        // on the same row and never see a spurious UniqueViolation.
        // Snapshot the defaults as a column map BEFORE the move into `create`,
        // so the cross-constraint diagnostic (gap69) can look up the colliding
        // value if the INSERT trips a UNIQUE on a column the predicate doesn't
        // cover.
        let defaults_map = serialize_to_map(&defaults)?;
        match self.create(defaults).await {
            Ok(created) => Ok((created, true)),
            Err(WriteError::UniqueViolation {
                field: violated, ..
            }) => {
                // A concurrent writer inserted the row between our SELECT and
                // our INSERT. Re-fetch the now-existing row by our predicate.
                if let Some(existing) = pin_to_pool(self.filter(predicate.clone()), &write_pool)
                    .first()
                    .await
                    .map_err(WriteError::Sqlx)?
                {
                    return Ok((existing, false));
                }
                // gap69: the re-fetch by predicate found nothing. This is NOT
                // the "row vanished" mystery it used to report — it almost
                // always means the UNIQUE that fired is a DIFFERENT column than
                // the predicate (e.g. predicate on `name`, but a non-injective
                // `slug` collided). Disambiguate cross-constraint collision from
                // a genuine concurrent delete and name both the constraint and
                // the predicate.
                Err(self
                    .diagnose_upsert_vanish(
                        "get_or_create",
                        &violated,
                        &predicate,
                        &defaults_map,
                        &write_pool,
                    )
                    .await)
            }
            Err(e) => Err(e),
        }
    }

    /// Build the disambiguated error for the `get_or_create` /
    /// `update_or_create` convergence path when the post-`UniqueViolation`
    /// re-fetch by predicate finds no row (gap69).
    ///
    /// Two genuinely different failures used to collapse into one cryptic "row
    /// vanished after UniqueViolation re-fetch":
    ///
    /// 1. **Cross-constraint collision** — the INSERT tripped a UNIQUE on a
    ///    column the predicate does not cover, so a *different* row owns the
    ///    colliding value and the predicate can't find it. This is a caller bug
    ///    (the predicate must correspond to the unique constraint that can
    ///    collide). We confirm it by checking whether a row still holds the
    ///    colliding value under the violated column.
    /// 2. **Concurrent delete** — the violated constraint genuinely is the
    ///    predicate's, but the racing row was deleted between the failed INSERT
    ///    and the re-fetch. A real race; kept as a distinct, honest message.
    async fn diagnose_upsert_vanish(
        &self,
        method: &str,
        violated: &Option<String>,
        predicate: &Predicate<T>,
        defaults_map: &serde_json::Map<String, serde_json::Value>,
        write_pool: &DbPool,
    ) -> crate::orm::write::WriteError
    where
        T: for<'r> sqlx::FromRow<'r, sqlx::sqlite::SqliteRow>
            + for<'r> sqlx::FromRow<'r, sqlx::postgres::PgRow>
            + HydrateRelated,
    {
        use crate::orm::write::WriteError;
        let table = T::TABLE;
        let predicate_desc = describe_predicate(predicate);
        let Some(col) = violated else {
            // The driver didn't name the violated constraint (rare — SQLite
            // always names it; Postgres names it via the `<table>_<col>_key`
            // convention). We can't point at the column, but we can still be
            // honest about the two possibilities instead of "row vanished".
            return WriteError::Sqlx(sqlx::Error::Protocol(format!(
                "{method}: a UNIQUE constraint fired on `{table}` but the driver did not name it, and no row matches \
                 your predicate ({predicate_desc}). This is either a collision on a unique column your predicate does \
                 not cover, or a concurrent delete of the racing row."
            )));
        };
        // Does a row still hold the colliding value under the violated column?
        // If yes → cross-constraint collision (a different row owns it). If no →
        // the colliding row was deleted concurrently (a genuine race).
        let still_present = 'probe: {
            let Some(spec) = T::FIELDS.iter().find(|f| f.name == col.as_str()) else {
                break 'probe false;
            };
            let Some(value) = defaults_map.get(col.as_str()) else {
                break 'probe false;
            };
            let Ok(sea) = crate::orm::write::json_to_sea_value(
                spec.ty,
                value,
                spec.nullable,
                spec.name,
                None,
            ) else {
                break 'probe false;
            };
            let pred: Predicate<T> = Predicate::new(Expr::col(Alias::new(spec.name)).eq(sea));
            pin_to_pool(self.filter(pred), write_pool)
                .first()
                .await
                .map(|r| r.is_some())
                .unwrap_or(false)
        };
        if still_present {
            WriteError::Sqlx(sqlx::Error::Protocol(format!(
                "{method}: UniqueViolation on `{table}.{col}`, which your predicate ({predicate_desc}) does not cover \
                 — the predicate must correspond to the unique constraint that can collide. A different row already \
                 holds this `{col}` value, so re-fetching by your predicate finds nothing."
            )))
        } else {
            WriteError::Sqlx(sqlx::Error::Protocol(format!(
                "{method}: the row matching your predicate ({predicate_desc}) vanished after a UniqueViolation on \
                 `{table}.{col}` — the racing row was deleted concurrently between the failed insert and the re-fetch."
            )))
        }
    }

    /// The `update_or_create` terminal: fetch the first row matching
    /// `predicate`; if found, update its non-PK columns with the
    /// `defaults` instance's values and return the fresh row;
    /// otherwise insert `defaults` and return it. Returns
    /// `(row, created)` so the caller can branch on the path taken.
    ///
    /// The defaults' PK is intentionally ignored on the update path —
    /// the matched row keeps its original PK. On the insert path the
    /// defaults' PK is honoured (autoincrement sentinel `0` → DB
    /// assigns; explicit value → DB uses it).
    ///
    /// ## Concurrency
    ///
    /// Convergent under concurrent callers: if two callers both miss the
    /// SELECT and race to INSERT, the loser gets a `UniqueViolation`; that
    /// error is caught here and the existing row is re-fetched, then the
    /// update is applied to it. Both callers converge on the same row, with
    /// `created = false` for the loser. A UNIQUE constraint on the predicate
    /// columns is required for deterministic convergence.
    ///
    /// Implementation: 2 queries on the hit path (`first` + UPDATE + re-fetch),
    /// 2 queries on the miss+create path (`first` + `create`), or
    /// 4 queries on the miss+race path (`first` + failed-INSERT + `first`
    /// + UPDATE + re-fetch).
    pub async fn update_or_create(
        &self,
        predicate: Predicate<T>,
        defaults: impl Into<T>,
    ) -> Result<(T, bool), crate::orm::write::WriteError>
    where
        T: serde::Serialize
            + Clone
            + for<'r> sqlx::FromRow<'r, sqlx::sqlite::SqliteRow>
            + for<'r> sqlx::FromRow<'r, sqlx::postgres::PgRow>
            + HydrateRelated,
    {
        use crate::orm::write::WriteError;
        // gaps4 #88: `defaults` accepts a partial insert shape (`<Model>New`)
        // as well as a full `T` — `T: Into<T>` is identity for existing calls.
        let defaults: T = defaults.into();
        let pk = pk_field::<T>().ok_or_else(|| {
            WriteError::Sqlx(sqlx::Error::Protocol(
                "update_or_create: model has no primary key".to_string(),
            ))
        })?;
        let pk_name = pk.name;

        // Read-your-writes: the existence probe and the post-update re-fetch
        // run on the WRITE database, so a read/write-split router doesn't miss
        // a just-written row (duplicate insert) or read a stale row back. The
        // intervening UPDATE already routes to the same write target.
        let write_pool = resolve_pool::<T>(None, crate::db::RouteOp::Write);

        // Shared helper: given the existing row (already fetched) and the
        // defaults instance, apply the non-PK column update and return the
        // re-fetched row. Used by both the direct-hit path and the
        // UniqueViolation-convergence path so the update logic is in one place.
        macro_rules! do_update {
            ($existing:expr, $defaults:expr) => {{
                let existing: T = $existing;
                let defaults: T = $defaults;

                // Serialize defaults, drop the PK so the matched row's PK is
                // preserved, then UPDATE WHERE <pk_col> = <existing_pk>.
                let mut update_map = serialize_to_map(&defaults)?;
                update_map.remove(pk_name);

                // Build a PK predicate from the existing row's serialized PK
                // value. Goes through serde_json so any PK type (i64, String,
                // Uuid) round-trips correctly through sea-query.
                let existing_json =
                    serde_json::to_value(&existing).map_err(WriteError::SerializeFailed)?;
                let pk_value_json = existing_json
                    .get(pk_name)
                    .cloned()
                    .unwrap_or(serde_json::Value::Null);
                let pk_sea = crate::orm::write::json_to_sea_value(
                    pk.ty,
                    &pk_value_json,
                    false,
                    pk_name,
                    None,
                )?;
                let pk_pred: Predicate<T> =
                    Predicate::new(sea_query::Expr::col(sea_query::Alias::new(pk_name)).eq(pk_sea));

                // Run the UPDATE (`defaults` was already serialized through
                // `Masked::serialize`, so pass `seal_masked = false`).
                self.filter(pk_pred)
                    .update_values_inner(update_map, false)
                    .await?;

                // Re-fetch to return the populated row.
                let pk_sea2 = crate::orm::write::json_to_sea_value(
                    pk.ty,
                    &pk_value_json,
                    false,
                    pk_name,
                    None,
                )?;
                let refetch_pred: Predicate<T> = Predicate::new(
                    sea_query::Expr::col(sea_query::Alias::new(pk_name)).eq(pk_sea2),
                );
                let updated_row: T = pin_to_pool(self.filter(refetch_pred), &write_pool)
                    .first()
                    .await
                    .map_err(WriteError::Sqlx)?
                    .ok_or_else(|| {
                        WriteError::Sqlx(sqlx::Error::Protocol(
                            "update_or_create: row vanished between UPDATE and re-fetch"
                                .to_string(),
                        ))
                    })?;

                // `update_values` above fires `bulk_post_save`; ALSO fire the
                // per-row `post_save` so signal / realtime `on_model` consumers
                // (which subscribe to the per-row event) see this upsert-update.
                // Without it, the CREATE branch (via `self.create()`) emits
                // `post_save` but the UPDATE branch was silent to those
                // consumers — an asymmetry that's very hard to reason about
                // from the call site (gaps3 #14). `bulk_post_save` and
                // `post_save` are distinct signal names, so no single consumer
                // fires twice.
                crate::signals::emit_post_save::<T>(&updated_row, false).await;
                updated_row
            }};
        }

        if let Some(existing) = pin_to_pool(self.filter(predicate.clone()), &write_pool)
            .first()
            .await
            .map_err(WriteError::Sqlx)?
        {
            let updated = do_update!(existing, defaults);
            return Ok((updated, false));
        }

        // Snapshot the defaults' columns before the move-into-create, for the
        // gap69 cross-constraint diagnostic on the vanish path below.
        let defaults_map = serialize_to_map(&defaults)?;
        // Attempt the INSERT. On a UNIQUE violation (concurrent writer won the
        // race between our SELECT and this INSERT), catch the error, re-fetch
        // the now-existing row, and apply the update to it — same convergence
        // as get_or_create but with an extra UPDATE step.
        match self.create(defaults.clone()).await {
            Ok(created) => {
                // `create()` now fires `post_save` and records the audit row
                // itself (gaps3 #29), so this branch must NOT do either again —
                // it delegates to `create()` above. Before #29, `create()` was
                // signal-free and gaps3 #14 patched the gap here; that patch is
                // now a double-emit (and, since gaps3 #54, a double audit row).
                Ok((created, true))
            }
            Err(WriteError::UniqueViolation {
                field: violated, ..
            }) => {
                // A concurrent writer inserted the row between our SELECT and
                // our INSERT. Re-fetch then update, same as the direct-hit path.
                if let Some(existing) = pin_to_pool(self.filter(predicate.clone()), &write_pool)
                    .first()
                    .await
                    .map_err(WriteError::Sqlx)?
                {
                    let updated = do_update!(existing, defaults);
                    return Ok((updated, false));
                }
                // gap69: predicate re-fetch found nothing — the UNIQUE that
                // fired is a different column than the predicate (or a genuine
                // concurrent delete). Name the constraint and the predicate
                // instead of the old "row vanished" mystery.
                Err(self
                    .diagnose_upsert_vanish(
                        "update_or_create",
                        &violated,
                        &predicate,
                        &defaults_map,
                        &write_pool,
                    )
                    .await)
            }
            Err(e) => Err(e),
        }
    }

    /// INSERT-or-UPDATE keyed on the primary key. The row's PK column
    /// is the conflict target; on a hit, every non-PK column is
    /// overwritten with the supplied value. Returns the row as the DB
    /// stored it (post-upsert).
    ///
    /// Both backends use `INSERT ... ON CONFLICT(<pk>) DO UPDATE SET
    /// col = excluded.col, ...`. The SQLite and Postgres syntax happens
    /// to match exactly here so a single sea-query `OnConflict` builder
    /// covers both.
    pub async fn upsert(&self, mut instance: T) -> Result<T, crate::orm::write::WriteError>
    where
        T: serde::Serialize
            + HydrateRelated
            + for<'r> sqlx::FromRow<'r, sqlx::sqlite::SqliteRow>
            + for<'r> sqlx::FromRow<'r, sqlx::postgres::PgRow>,
    {
        reject_view_write::<T>()?;
        let map = serialize_to_map(&instance)?;
        let pool = resolve_pool::<T>(None, crate::db::RouteOp::Write);
        let backend = pool.backend_name();
        let mut stmt = build_insert_one_for::<T>(backend, &map)?;
        validate_typed_create_map::<T>(&map).await?;

        // Conflict target = PK column. update_columns = every non-PK
        // column the body included. sea-query renders `DO UPDATE SET
        // col = excluded.col` (SQLite) / `DO UPDATE SET col =
        // EXCLUDED.col` (PG) — both forms work cross-dialect.
        let pk_name = T::FIELDS
            .iter()
            .find(|f| f.primary_key)
            .map(|f| f.name)
            .ok_or_else(|| {
                crate::orm::write::WriteError::Sqlx(sqlx::Error::Protocol(
                    "upsert: model has no primary key — use get_or_create or create instead"
                        .to_string(),
                ))
            })?;
        let update_cols: Vec<Alias> = T::FIELDS
            .iter()
            .filter(|f| !f.primary_key && map.contains_key(f.name))
            .map(|f| Alias::new(f.name))
            .collect();
        let mut on_conflict = sea_query::OnConflict::column(Alias::new(pk_name));
        if !update_cols.is_empty() {
            on_conflict.update_columns(update_cols);
        } else {
            // No non-PK columns to overwrite — this is a "INSERT OR
            // IGNORE" shape. sea-query encodes that as `DO NOTHING`.
            on_conflict.do_nothing();
        }
        stmt.on_conflict(on_conflict);

        // `upsert` was the one write terminal invisible to the signal
        // system: a row written through it (e.g. the session store's own
        // save path) emitted nothing, so any cache or audit built on
        // `post_save:<table>` had a silent hole — found while designing the
        // session cache's signal-driven invalidation (2026-10-15).
        //
        // `created` is `false` by documented contract, not by ignorance:
        // INSERT vs conflict-UPDATE is not distinguishable without an extra
        // round trip (PG's `xmax = 0` trick has no SQLite counterpart), and
        // claiming `true` when wrong would be worse than a conservative
        // `false` — callers needing creation semantics use `create` /
        // `update_or_create`, which detect it.
        crate::signals::emit_pre_save::<T>(&instance, false).await;

        // gaps7 #38: snapshot the pre-image when `T::AUDITED` so upsert records
        // CREATE vs UPDATE accurately with before/after diff. Zero overhead when
        // `!T::AUDITED`.
        let audit_before: Option<serde_json::Map<String, JsonValue>> = if T::AUDITED {
            let pk_field = T::FIELDS.iter().find(|f| f.primary_key);
            if let Some(pkf) = pk_field {
                let pk_val = map.get(pkf.name).cloned().unwrap_or(JsonValue::Null);
                let mut sel = sea_query::Query::select();
                sel.from(crate::db::router::schema_qualified_table(T::TABLE));
                for f in T::FIELDS {
                    push_typed_column(&mut sel, f.name, f.ty);
                }
                if let Ok(pk_sea) =
                    crate::orm::write::json_to_sea_value(pkf.ty, &pk_val, false, pkf.name, None)
                {
                    sel.and_where(sea_query::Expr::col(Alias::new(pkf.name)).eq(pk_sea));
                    sel.limit(1);
                    let prev_row: Option<T> = match pool {
                        DbPool::Sqlite(ref p) => {
                            let (sql, values) = sel.build_sqlx(SqliteQueryBuilder);
                            sqlx::query_as_with::<sqlx::Sqlite, T, _>(
                                sqlx::AssertSqlSafe(sql.as_str()),
                                values,
                            )
                            .fetch_optional(p)
                            .await?
                        }
                        DbPool::Postgres(ref p) => {
                            let (sql, values) = sel.build_sqlx(PostgresQueryBuilder);
                            sqlx::query_as_with::<sqlx::Postgres, T, _>(
                                sqlx::AssertSqlSafe(sql.as_str()),
                                values,
                            )
                            .fetch_optional(p)
                            .await?
                        }
                    };
                    prev_row.and_then(|r| {
                        serde_json::to_value(&r)
                            .ok()
                            .and_then(|v| v.as_object().cloned())
                    })
                } else {
                    None
                }
            } else {
                None
            }
        } else {
            None
        };

        let mut row = match pool {
            DbPool::Sqlite(pool) => {
                let (sql, values) = stmt.build_sqlx(SqliteQueryBuilder);
                sqlx::query_as_with::<sqlx::Sqlite, T, _>(sqlx::AssertSqlSafe(sql.as_str()), values)
                    .fetch_one(&pool)
                    .await?
            }
            DbPool::Postgres(pool) => {
                let (sql, values) = stmt.build_sqlx(PostgresQueryBuilder);
                sqlx::query_as_with::<sqlx::Postgres, T, _>(sqlx::AssertSqlSafe(sql), values)
                    .fetch_one(&pool)
                    .await?
            }
        };
        // gaps7 #3 / CORE-2: seed M2M/reverse handles and flush staged pending
        // M2M ids on the returned row, matching `Manager::create()`.
        row.set_m2m_parent_ids();
        instance.take_pending_m2m_into(&mut row);
        row.write_pending_m2m().await?;
        if T::AUDITED {
            let meta = crate::migrate::ModelMeta::for_::<T>();
            let after = serde_json::to_value(&row)
                .ok()
                .and_then(|v| v.as_object().cloned());
            let pk = after
                .as_ref()
                .map(|o| crate::orm::audit::pk_of(&meta, o))
                .unwrap_or_default();
            let action = if audit_before.is_some() {
                crate::orm::audit::UPDATE
            } else {
                crate::orm::audit::CREATE
            };
            crate::orm::audit::record(&meta, &pk, action, audit_before.as_ref(), after.as_ref())
                .await;
        }
        crate::signals::emit_post_save::<T>(&row, false).await;
        Ok(row)
    }

    /// `create` against an explicit Postgres pool. The Postgres
    /// counterpart of [`Self::create`] for models with Postgres-only
    /// field types (Array, Inet, MacAddr, FullText), whose `FromRow`
    /// impl exists only for `PgRow`.
    ///
    /// **Low-level escape hatch (gaps4 #24).** Unlike [`Self::create`], this
    /// serializes + inserts + returns the row and NOTHING ELSE: it does not run
    /// validation, does not classify a DB error into a structured
    /// [`WriteError`], does not write form-staged **M2M** junctions, and does
    /// not fire `post_save` **signals** or record an **audit** entry. For a
    /// model with M2M relations, `#[umbral(audited)]`, or registered signal
    /// handlers, prefer the generic [`Self::create`] — it routes to Postgres
    /// through the ambient pool / `DatabaseRouter` and runs the full lifecycle.
    /// Reach for `create_pg` only for a Postgres-only-typed model that has none
    /// of those, or when you explicitly want the bare insert.
    pub async fn create_pg(
        &self,
        instance: T,
        pool: &sqlx::PgPool,
    ) -> Result<T, crate::orm::write::WriteError>
    where
        T: serde::Serialize + for<'r> sqlx::FromRow<'r, sqlx::postgres::PgRow>,
    {
        let map = serialize_to_map(&instance)?;
        let stmt = build_insert_one_for::<T>("postgres", &map)?;
        let (sql, values) = stmt.build_sqlx(PostgresQueryBuilder);
        let row = sqlx::query_as_with::<sqlx::Postgres, T, _>(sqlx::AssertSqlSafe(sql), values)
            .fetch_one(pool)
            .await?;
        Ok(row)
    }

    /// Apply per-row differing values to a list of instances in one
    /// statement. Each instance carries its own PK and its own
    /// column values; the generated SQL uses one `CASE pk WHEN ...
    /// THEN ... END` per non-PK column, plus a `WHERE pk IN (...)`
    /// to scope the update.
    ///
    /// A `bulk_update(objs, fields)` that
    /// updates every non-PK column rather than asking the caller to
    /// list them. Returns the number of rows affected.
    ///
    /// Empty input is a no-op (returns 0). The pattern works on both
    /// SQLite and Postgres — the `CASE` expression is SQL-standard.
    ///
    /// Limitations:
    /// - All instances must have a non-default PK (the caller has
    ///   already loaded the rows). Default-PK instances are skipped.
    /// - Bulk-write signals are NOT fired by this path — it's the
    ///   `Manager::bulk_create` analogue for UPDATE, deliberately
    ///   silent for speed.
    pub async fn bulk_update(&self, instances: Vec<T>) -> Result<u64, crate::orm::write::WriteError>
    where
        T: serde::Serialize,
    {
        use crate::orm::write::{WriteError, is_default_pk, json_to_sea_value};
        reject_view_write::<T>()?;
        if instances.is_empty() {
            return Ok(0);
        }
        let pk = pk_field::<T>().ok_or_else(|| {
            WriteError::Sqlx(sqlx::Error::Protocol(
                "bulk_update: model has no primary key".to_string(),
            ))
        })?;
        let pk_name = pk.name;
        let pk_ty = pk.ty;

        // Serialize every instance, collecting (pk_value, full_map)
        // for the CASE branches and the IN clause. Skip rows whose
        // PK is still the default sentinel — they were never
        // persisted and a bulk UPDATE on them is a no-op anyway.
        let mut serialized: Vec<(
            serde_json::Value,
            serde_json::Map<String, serde_json::Value>,
        )> = Vec::with_capacity(instances.len());
        for instance in &instances {
            let map = serialize_to_map(instance)?;
            let pk_val = map.get(pk_name).cloned().unwrap_or(serde_json::Value::Null);
            if is_default_pk(pk_ty, &pk_val) {
                continue;
            }
            serialized.push((pk_val, map));
        }
        if serialized.is_empty() {
            return Ok(0);
        }
        // gaps8 #116: the file-column rules run where the value is written.
        for (_, map) in &serialized {
            validate_typed_update_files::<T>(map).await?;
        }

        // Collect non-PK, non-insert-only columns to update (gaps7 #40:
        // freeze `auto_now_add` / `auto_user_add`, refresh `auto_now` /
        // `auto_user`, and normalize every cell via `prepare_update_field_value`).
        let update_cols: Vec<&crate::orm::FieldSpec> = T::FIELDS
            .iter()
            .filter(|f| !f.primary_key && !f.auto_now_add && !f.auto_user_add)
            .collect();

        // Build the UPDATE: one CASE per column, IN clause for the
        // WHERE. Goes through sea-query's update statement for
        // backend portability.
        let mut stmt = sea_query::Query::update();
        stmt.table(crate::db::router::schema_qualified_table(T::TABLE));

        for field in &update_cols {
            // `auto_now` / `auto_user` stamp every updated row identically.
            if field.auto_now {
                stmt.value(
                    Alias::new(field.name),
                    crate::orm::write::now_for_column(field.ty),
                );
                continue;
            }
            if field.auto_user {
                stmt.value(
                    Alias::new(field.name),
                    crate::orm::write::user_for_column(field.ty),
                );
                continue;
            }
            // CASE pk_col
            //   WHEN <pk1> THEN <val1>
            //   WHEN <pk2> THEN <val2>
            //   ...
            // END
            let mut case = sea_query::CaseStatement::new();
            for (pk_val, map) in &serialized {
                let val = map
                    .get(field.name)
                    .cloned()
                    .unwrap_or(serde_json::Value::Null);
                let Some(cell) = prepare_update_field_value(T::TABLE, field, &val, false)? else {
                    continue;
                };
                let pk_sea = json_to_sea_value(pk_ty, pk_val, false, pk_name, None)?;
                case = case.case(sea_query::Expr::col(Alias::new(pk_name)).eq(pk_sea), cell);
            }
            stmt.value(Alias::new(field.name), case);
        }

        // WHERE pk IN (<pk1>, <pk2>, ...)
        let pk_seas: Vec<sea_query::Value> = serialized
            .iter()
            .map(|(pk_val, _)| json_to_sea_value(pk_ty, pk_val, false, pk_name, None))
            .collect::<Result<_, _>>()?;
        stmt.and_where(sea_query::Expr::col(Alias::new(pk_name)).is_in(pk_seas));

        // gaps8 #73: an audited model reads the rows it is about to change (by primary key, the
        // same set the UPDATE targets) so the UPDATE can be recorded with a before-image.
        let audit_meta = if T::AUDITED {
            Some(crate::migrate::ModelMeta::for_::<T>())
        } else {
            None
        };
        let audit_before = match &audit_meta {
            Some(meta) => {
                let pks: Vec<serde_json::Value> = serialized
                    .iter()
                    .map(|(pk_val, _)| pk_val.clone())
                    .collect();
                match crate::orm::audit::pk_in_condition(meta, &pks) {
                    Some(cond) => crate::orm::dynamic::audit_before_image(meta, &[cond]).await?,
                    None => Vec::new(),
                }
            }
            None => Vec::new(),
        };

        let pool = resolve_pool::<T>(None, crate::db::RouteOp::Write);
        let affected = match pool {
            DbPool::Sqlite(pool) => {
                let (sql, values) = stmt.build_sqlx(SqliteQueryBuilder);
                sqlx::query_with::<sqlx::Sqlite, _>(sqlx::AssertSqlSafe(sql.as_str()), values)
                    .execute(&pool)
                    .await
                    .map_err(WriteError::Sqlx)?
                    .rows_affected()
            }
            DbPool::Postgres(pool) => {
                let (sql, values) = stmt.build_sqlx(PostgresQueryBuilder);
                sqlx::query_with::<sqlx::Postgres, _>(sqlx::AssertSqlSafe(sql), values)
                    .execute(&pool)
                    .await
                    .map_err(WriteError::Sqlx)?
                    .rows_affected()
            }
        };
        // gaps8 #73: every non-PK column is SET by a bulk update, so a secret column is recorded
        // as "changed" (never by value, gaps8 #31), even where the new value equals the old.
        if let Some(meta) = &audit_meta
            && !audit_before.is_empty()
        {
            let written: Vec<String> = update_cols.iter().map(|f| f.name.to_string()).collect();
            crate::orm::dynamic::audit_record_update(meta, audit_before, &written).await;
        }
        Ok(affected)
    }

    /// Run a hand-written SQL query and return typed `Vec<T>` rows.
    ///
    /// The escape hatch for queries the QuerySet builder can't (or
    /// shouldn't) model — CTEs, vendor-specific functions, ad-hoc
    /// reporting. Delegates to `sqlx::query_as` against the ambient
    /// pool and dispatches on backend, so user code stays portable.
    /// The string is sent verbatim; no parameter binding (use
    /// `Predicate` / the typed query path for parameterised
    /// queries). Inject input only after manual sanitisation.
    ///
    /// `sql` is sqlx's `SqlSafeStr`: a string literal is accepted as it is, and any other
    /// string must be wrapped in `sqlx::AssertSqlSafe(..)` by the caller. That is the point
    /// of the type. It makes the person who built the SQL text say, at the call site, that
    /// it carries no unsanitised input, so the framework does not assert it for them.
    ///
    /// Skips the `select_related` / `prefetch_related` chain — those
    /// only apply to the typed QuerySet build path.
    pub async fn raw(&self, sql: impl sqlx::SqlSafeStr) -> Result<Vec<T>, sqlx::Error>
    where
        T: for<'r> sqlx::FromRow<'r, sqlx::sqlite::SqliteRow>
            + for<'r> sqlx::FromRow<'r, sqlx::postgres::PgRow>,
    {
        // Routing: `raw` resolves to the READ database (most raw statements
        // are SELECTs, which this returns as `Vec<T>`). Under a read/write-
        // split router, a raw statement that WRITES must pin the write pool
        // explicitly via `.on(&pool)` / `.on_pg(&pool)`, since the router
        // cannot inspect arbitrary SQL to know it mutates.
        let pool = resolve_pool::<T>(None, crate::db::RouteOp::Read);
        match pool {
            DbPool::Sqlite(pool) => {
                sqlx::query_as::<sqlx::Sqlite, T>(sql)
                    .fetch_all(&pool)
                    .await
            }
            DbPool::Postgres(pool) => {
                sqlx::query_as::<sqlx::Postgres, T>(sql)
                    .fetch_all(&pool)
                    .await
            }
        }
    }

    /// Like [`Self::raw`] but with BOUND parameters (gaps4 #24).
    ///
    /// `raw` sends its string verbatim and has no way to bind user input — the
    /// caller is on their own for escaping, which is an injection waiting to
    /// happen. `raw_with` binds each `values[i]` as a real parameter, so the
    /// placeholders in `sql` (`?` on SQLite, `$1..$N` on Postgres) carry data
    /// safely. Values are the framework's own `sea_query::Value`, so the same
    /// call is portable across both backends.
    ///
    /// ```ignore
    /// use umbral::db::query::Value;  // sea_query::Value
    /// let rows: Vec<Report> = Report::objects()
    ///     .raw_with(
    ///         "SELECT * FROM report WHERE region = ? AND year >= ?",
    ///         vec![Value::from(region), Value::from(year)],
    ///     )
    ///     .await?;
    /// ```
    ///
    /// Still a low-level escape hatch: it skips `select_related` /
    /// `prefetch_related`, and (like `raw`) routes to the READ pool — a raw
    /// statement that WRITES under a read/write split must pin the write pool
    /// with `.on(&pool)` / `.on_pg(&pool)`.
    pub async fn raw_with(
        &self,
        sql: impl sqlx::SqlSafeStr,
        values: Vec<sea_query::Value>,
    ) -> Result<Vec<T>, sqlx::Error>
    where
        T: for<'r> sqlx::FromRow<'r, sqlx::sqlite::SqliteRow>
            + for<'r> sqlx::FromRow<'r, sqlx::postgres::PgRow>,
    {
        let bound = sea_query_sqlx::SqlxValues(sea_query::Values(values));
        let pool = resolve_pool::<T>(None, crate::db::RouteOp::Read);
        match pool {
            DbPool::Sqlite(pool) => {
                sqlx::query_as_with::<sqlx::Sqlite, T, _>(sql, bound)
                    .fetch_all(&pool)
                    .await
            }
            DbPool::Postgres(pool) => {
                sqlx::query_as_with::<sqlx::Postgres, T, _>(sql, bound)
                    .fetch_all(&pool)
                    .await
            }
        }
    }

    /// `bulk_create` against an explicit Postgres pool.
    pub async fn bulk_create_pg(
        &self,
        instances: Vec<T>,
        pool: &sqlx::PgPool,
    ) -> Result<u64, crate::orm::write::WriteError>
    where
        T: serde::Serialize,
    {
        if instances.is_empty() {
            return Ok(0);
        }
        let maps: Result<Vec<_>, _> = instances.iter().map(serialize_to_map).collect();
        let maps = maps?;
        let stmt = build_insert_many_for::<T>("postgres", &maps)?;
        let (sql, values) = stmt.build_sqlx(PostgresQueryBuilder);
        let result = sqlx::query_with::<sqlx::Postgres, _>(sqlx::AssertSqlSafe(sql), values)
            .execute(pool)
            .await?;
        Ok(result.rows_affected())
    }
}

// QuerySetTx (struct + impl) moved to `super::tx`; re-exported above.

impl<T: Model> Manager<T> {
    /// Begin a new query on this manager attached to the given open transaction.
    ///
    /// Sugar for `T::objects().on_tx(tx)` — lets callers skip the intermediate
    /// `QuerySet` construction when they want to go straight to a terminal:
    ///
    /// ```rust,ignore
    /// umbral::db::transaction(|tx| async move {
    ///     let post = Post::objects().on_tx(tx).create(new_post).await?;
    ///     Ok::<_, MyError>(post)
    /// }).await?;
    /// ```
    pub fn on_tx<'a>(&self, tx: &'a mut crate::db::Transaction) -> QuerySetTx<'a, T> {
        self.queryset().on_tx(tx)
    }

    /// INSERT one row inside `tx` and return the populated row.
    ///
    /// This is the primary Manager-level entry point for transactional writes.
    /// Equivalent to `Post::objects().on_tx(tx).create(instance)` but more
    /// ergonomic when you only need the one INSERT (no filter chain needed).
    ///
    /// ```rust,ignore
    /// umbral::db::transaction(|tx| async move {
    ///     let post = Post::objects().create_in_tx(new_post, tx).await?;
    ///     Ok::<_, MyError>(post)
    /// }).await?;
    /// ```
    pub async fn create_in_tx(
        &self,
        instance: T,
        tx: &mut crate::db::Transaction,
    ) -> Result<T, crate::orm::write::WriteError>
    where
        T: serde::Serialize
            + for<'r> sqlx::FromRow<'r, sqlx::sqlite::SqliteRow>
            + for<'r> sqlx::FromRow<'r, sqlx::postgres::PgRow>
            + HydrateRelated,
    {
        reject_view_write::<T>()?;
        let map = serialize_to_map(&instance)?;
        let stmt = build_insert_one_for::<T>(tx.backend_name(), &map)?;
        validate_typed_create_map_in_tx::<T>(&map, tx).await?;
        match tx.backend_name() {
            "sqlite" => {
                let inner = tx.as_sqlite_mut().unwrap();
                let (sql, values) = stmt.build_sqlx(SqliteQueryBuilder);
                let mut row = sqlx::query_as_with::<sqlx::Sqlite, T, _>(
                    sqlx::AssertSqlSafe(sql.as_str()),
                    values,
                )
                .fetch_one(&mut **inner)
                .await?;
                row.set_m2m_parent_ids();
                Ok(row)
            }
            _ => {
                let inner = tx.as_pg_mut().unwrap();
                let (sql, values) = stmt.build_sqlx(PostgresQueryBuilder);
                let mut row =
                    sqlx::query_as_with::<sqlx::Postgres, T, _>(sqlx::AssertSqlSafe(sql), values)
                        .fetch_one(&mut **inner)
                        .await?;
                row.set_m2m_parent_ids();
                Ok(row)
            }
        }
    }

    /// INSERT many rows inside `tx`.
    ///
    /// Returns the number of rows inserted. Empty input is a no-op.
    pub async fn bulk_create_in_tx(
        &self,
        instances: Vec<T>,
        tx: &mut crate::db::Transaction,
    ) -> Result<u64, crate::orm::write::WriteError>
    where
        T: serde::Serialize,
    {
        reject_view_write::<T>()?;
        if instances.is_empty() {
            return Ok(0);
        }
        let maps: Result<Vec<_>, _> = instances.iter().map(serialize_to_map).collect();
        let maps = maps?;
        let stmt = build_insert_many_for::<T>(tx.backend_name(), &maps)?;
        for map in &maps {
            validate_typed_create_map_in_tx::<T>(map, tx).await?;
        }
        match tx.backend_name() {
            "sqlite" => {
                let inner = tx.as_sqlite_mut().unwrap();
                let (sql, values) = stmt.build_sqlx(SqliteQueryBuilder);
                let result =
                    sqlx::query_with::<sqlx::Sqlite, _>(sqlx::AssertSqlSafe(sql.as_str()), values)
                        .execute(&mut **inner)
                        .await?;
                Ok(result.rows_affected())
            }
            _ => {
                let inner = tx.as_pg_mut().unwrap();
                let (sql, values) = stmt.build_sqlx(PostgresQueryBuilder);
                let result =
                    sqlx::query_with::<sqlx::Postgres, _>(sqlx::AssertSqlSafe(sql), values)
                        .execute(&mut **inner)
                        .await?;
                Ok(result.rows_affected())
            }
        }
    }

    // =====================================================================
    // Per-instance signal-firing write methods.
    //
    // `save(instance)` and `delete_instance(instance)` are the methods that
    // fire the ORM lifecycle signals (`pre_save` / `post_save` /
    // `pre_delete` / `post_delete`). The existing bulk methods
    // (`create`, `bulk_create`, `QuerySet::update_values`,
    // `QuerySet::delete`) remain signal-free by design:
    // bulk operations bypass signals for performance.
    //
    // Signal name format: `<event>:<table>` — e.g. `post_save:post`.
    // Payload shapes:
    //   save:   `{ "instance": <M as JSON>, "created": bool }`
    //   delete: `{ "instance": <M as JSON> }`
    //
    // The `created` flag on save follows the convention:
    //   `true`  when the PK is the default sentinel → INSERT path.
    //   `false` when the PK is non-default           → UPDATE path.
    // =====================================================================

    /// Save one instance, firing `pre_save` + `post_save` signals.
    ///
    /// Determines INSERT vs UPDATE by checking whether the primary key
    /// is the autoincrement sentinel (`0` for integers, nil UUID, empty
    /// string). If it is, an INSERT is performed (`created = true`);
    /// otherwise an `UPDATE ... WHERE pk = <value>` is run (`created = false`).
    ///
    /// Returns the row as it exists in the database after the write
    /// (populated PK for inserts, same row for updates).
    ///
    /// ## Signal contract
    ///
    /// - `pre_save:<table>` fires before the database write with
    ///   `{ "instance": ..., "created": bool, "actor": ... }`.
    /// - `post_save:<table>` fires after the database write with the
    ///   DB-read-back row and the same envelope keys.
    ///
    /// The `"actor"` value is set by the nearest enclosing
    /// [`crate::signals::with_actor`] scope; `Value::Null` when no
    /// scope is active.
    ///
    /// ## Bulk paths fire bulk signals, not per-row signals
    ///
    /// `Manager::bulk_create`, and `QuerySet::update_values` /
    /// `QuerySet::delete` do NOT fire per-row `post_save` /
    /// `post_delete`. They fire `bulk_post_save:<table>` /
    /// `bulk_post_delete:<table>` once per statement with the affected
    /// PKs in the payload. Use `create`, `save`, or `delete_instance`
    /// when per-row signal semantics are needed.
    pub async fn save(&self, mut instance: T) -> Result<T, crate::orm::write::SaveError>
    where
        T: serde::Serialize
            + HydrateRelated
            + for<'r> sqlx::FromRow<'r, sqlx::sqlite::SqliteRow>
            + for<'r> sqlx::FromRow<'r, sqlx::postgres::PgRow>,
    {
        use crate::orm::write::{SaveError, is_default_pk};
        reject_view_write::<T>().map_err(SaveError::Write)?;
        // Determine INSERT vs UPDATE by inspecting the PK field.
        let pk_field = T::FIELDS
            .iter()
            .find(|f| f.primary_key)
            .ok_or(SaveError::NoPrimaryKey)?;
        let map = serialize_to_map(&instance).map_err(SaveError::Write)?;
        let pk_val = map
            .get(pk_field.name)
            .cloned()
            .unwrap_or(serde_json::Value::Null);
        let created = is_default_pk(pk_field.ty, &pk_val);

        // Fire pre_save before the write.
        crate::signals::emit_pre_save::<T>(&instance, created).await;

        let pool = resolve_pool::<T>(None, crate::db::RouteOp::Write);
        let backend = pool.backend_name();

        if created {
            // INSERT path.
            let stmt = build_insert_one_for::<T>(backend, &map).map_err(SaveError::Write)?;
            validate_typed_create_map::<T>(&map)
                .await
                .map_err(SaveError::Write)?;
            let mut row = match pool {
                DbPool::Sqlite(pool) => {
                    let (sql, values) = stmt.build_sqlx(SqliteQueryBuilder);
                    sqlx::query_as_with::<sqlx::Sqlite, T, _>(
                        sqlx::AssertSqlSafe(sql.as_str()),
                        values,
                    )
                    .fetch_one(&pool)
                    .await
                    .map_err(|e| SaveError::Write(crate::orm::write::WriteError::Sqlx(e)))?
                }
                DbPool::Postgres(pool) => {
                    let (sql, values) = stmt.build_sqlx(PostgresQueryBuilder);
                    sqlx::query_as_with::<sqlx::Postgres, T, _>(
                        sqlx::AssertSqlSafe(sql.as_str()),
                        values,
                    )
                    .fetch_one(&pool)
                    .await
                    .map_err(|e| SaveError::Write(crate::orm::write::WriteError::Sqlx(e)))?
                }
            };
            // gaps7 #3 / CORE-2: seed M2M/reverse handles and flush staged
            // pending M2M ids on the returned row, matching `Manager::create()`.
            row.set_m2m_parent_ids();
            instance.take_pending_m2m_into(&mut row);
            row.write_pending_m2m().await.map_err(SaveError::Write)?;
            // Fire post_save with the DB-populated row.
            if T::AUDITED {
                let meta = crate::migrate::ModelMeta::for_::<T>();
                let after = serde_json::to_value(&row)
                    .ok()
                    .and_then(|v| v.as_object().cloned());
                let pk = after
                    .as_ref()
                    .map(|o| crate::orm::audit::pk_of(&meta, o))
                    .unwrap_or_default();
                crate::orm::audit::record(
                    &meta,
                    &pk,
                    crate::orm::audit::CREATE,
                    None,
                    after.as_ref(),
                )
                .await;
            }
            crate::signals::emit_post_save::<T>(&row, true).await;
            Ok(row)
        } else {
            // UPDATE path: UPDATE ... WHERE <pk> = <value> RETURNING *.
            use sea_query::{Alias, Expr, Query};

            // gaps8 #116: the file-column rules run where the value is written.
            validate_typed_update_files::<T>(&map)
                .await
                .map_err(SaveError::Write)?;

            // gaps2 #92 — snapshot the pre-UPDATE row for `pre_update` /
            // `post_update` subscribers, but ONLY when one exists. The
            // extra SELECT-by-PK is gated on `has_subscribers` so the
            // common UPDATE path (no `*_update` listener) pays nothing.
            // Best-effort TOCTOU: the snapshot reads the row before the
            // UPDATE; a concurrent writer between the two is accepted.
            let pre_table = T::TABLE;
            let want_pre = crate::signals::has_subscribers(&format!("pre_update:{pre_table}"));
            let want_post = crate::signals::has_subscribers(&format!("post_update:{pre_table}"));
            let previous: Option<T> = if want_pre || want_post || T::AUDITED {
                let mut sel = Query::select();
                sel.from(crate::db::router::schema_qualified_table(T::TABLE));
                for field in T::FIELDS {
                    push_typed_column(&mut sel, field.name, field.ty);
                }
                let pk_sea_sel = crate::orm::write::json_to_sea_value(
                    pk_field.ty,
                    &pk_val,
                    false,
                    pk_field.name,
                    None,
                )
                .map_err(SaveError::Write)?;
                sel.and_where(Expr::col(Alias::new(pk_field.name)).eq(pk_sea_sel));
                sel.limit(1);
                match pool {
                    DbPool::Sqlite(ref pool) => {
                        let (sql, values) = sel.build_sqlx(SqliteQueryBuilder);
                        sqlx::query_as_with::<sqlx::Sqlite, T, _>(
                            sqlx::AssertSqlSafe(sql.as_str()),
                            values,
                        )
                        .fetch_optional(pool)
                        .await
                        .map_err(|e| SaveError::Write(crate::orm::write::WriteError::Sqlx(e)))?
                    }
                    DbPool::Postgres(ref pool) => {
                        let (sql, values) = sel.build_sqlx(PostgresQueryBuilder);
                        sqlx::query_as_with::<sqlx::Postgres, T, _>(
                            sqlx::AssertSqlSafe(sql.as_str()),
                            values,
                        )
                        .fetch_optional(pool)
                        .await
                        .map_err(|e| SaveError::Write(crate::orm::write::WriteError::Sqlx(e)))?
                    }
                }
            } else {
                None
            };
            // Fire pre_update before the UPDATE when both a snapshot exists
            // and a subscriber wants it.
            if want_pre && let Some(prev) = &previous {
                crate::signals::emit_pre_update::<T>(prev, &instance).await;
            }

            let mut stmt = Query::update();
            stmt.table(crate::db::router::schema_qualified_table(T::TABLE));
            for field in T::FIELDS {
                let val = map
                    .get(field.name)
                    .cloned()
                    .unwrap_or(serde_json::Value::Null);
                // gaps7 #40: share one UPDATE cell builder with `build_update_for`
                // and `bulk_update` so normalization, `auto_now`/`auto_user`
                // refresh, and `auto_now_add`/`auto_user_add` freezing never drift.
                if let Some(sea_val) = prepare_update_field_value(T::TABLE, field, &val, false)
                    .map_err(SaveError::Write)?
                {
                    stmt.value(Alias::new(field.name), sea_val);
                }
            }
            // WHERE pk = <value>
            let pk_sea = crate::orm::write::json_to_sea_value(
                pk_field.ty,
                &pk_val,
                false,
                pk_field.name,
                None,
            )
            .map_err(SaveError::Write)?;
            stmt.and_where(Expr::col(Alias::new(pk_field.name)).eq(pk_sea));
            // RETURNING * so we can return the updated row.
            match crate::orm::write::typed_returning::<T>() {
                Some(clause) => {
                    stmt.returning(clause);
                }
                None => {
                    stmt.returning_all();
                }
            }

            let mut row = match pool {
                DbPool::Sqlite(pool) => {
                    let (sql, values) = stmt.build_sqlx(SqliteQueryBuilder);
                    sqlx::query_as_with::<sqlx::Sqlite, T, _>(
                        sqlx::AssertSqlSafe(sql.as_str()),
                        values,
                    )
                    .fetch_one(&pool)
                    .await
                    .map_err(|e| SaveError::Write(crate::orm::write::WriteError::Sqlx(e)))?
                }
                DbPool::Postgres(pool) => {
                    let (sql, values) = stmt.build_sqlx(PostgresQueryBuilder);
                    sqlx::query_as_with::<sqlx::Postgres, T, _>(sqlx::AssertSqlSafe(sql), values)
                        .fetch_one(&pool)
                        .await
                        .map_err(|e| SaveError::Write(crate::orm::write::WriteError::Sqlx(e)))?
                }
            };
            // gaps7 #3 / CORE-2: seed M2M/reverse handles and flush staged
            // pending M2M ids on the returned row.
            row.set_m2m_parent_ids();
            instance.take_pending_m2m_into(&mut row);
            row.write_pending_m2m().await.map_err(SaveError::Write)?;
            if T::AUDITED {
                let meta = crate::migrate::ModelMeta::for_::<T>();
                let before = previous.as_ref().and_then(|r| {
                    serde_json::to_value(r)
                        .ok()
                        .and_then(|v| v.as_object().cloned())
                });
                let after = serde_json::to_value(&row)
                    .ok()
                    .and_then(|v| v.as_object().cloned());
                let pk = after
                    .as_ref()
                    .map(|o| crate::orm::audit::pk_of(&meta, o))
                    .unwrap_or_default();
                crate::orm::audit::record(
                    &meta,
                    &pk,
                    crate::orm::audit::UPDATE,
                    before.as_ref(),
                    after.as_ref(),
                )
                .await;
            }
            // Fire post_save with created=false.
            crate::signals::emit_post_save::<T>(&row, false).await;
            // gaps2 #92 — post_update carries the pre-UPDATE snapshot (old)
            // and the freshly-written row (new). Only when a subscriber
            // exists and the snapshot was captured.
            if want_post && let Some(prev) = &previous {
                crate::signals::emit_post_update::<T>(prev, &row).await;
            }
            Ok(row)
        }
    }

    /// Delete one instance by primary key, firing `pre_delete` +
    /// `post_delete` signals.
    ///
    /// Issues `DELETE FROM <table> WHERE <pk> = <value>`. Returns the
    /// number of rows affected (0 if the row was already gone, 1 otherwise).
    ///
    /// ## Signal contract
    ///
    /// - `pre_delete:<table>` fires before the DELETE with
    ///   `{ "instance": ..., "actor": ... }`.
    /// - `post_delete:<table>` fires after the DELETE with the same
    ///   payload shape.
    ///
    /// The `"actor"` value is set by the nearest enclosing
    /// [`crate::signals::with_actor`] scope; `Value::Null` when no
    /// scope is active. The instance value passed to both signals is
    /// the value supplied by the caller — not a DB read-back. If you
    /// need the freshest DB state before deletion, fetch it first with
    /// `.get(...)` then pass to this method.
    ///
    /// ## Bulk paths fire bulk signals
    ///
    /// `QuerySet::delete()` (the filter-chain DELETE) fires
    /// `bulk_post_delete:<table>` with the list of affected PKs, not
    /// per-row `pre_delete` / `post_delete`. Use `delete_instance` for
    /// per-row signal semantics.
    pub async fn delete_instance(&self, instance: &T) -> Result<u64, crate::orm::write::SaveError>
    where
        T: serde::Serialize,
    {
        use crate::orm::write::SaveError;
        reject_view_write::<T>().map_err(SaveError::Write)?;
        let pk_field = T::FIELDS
            .iter()
            .find(|f| f.primary_key)
            .ok_or(SaveError::NoPrimaryKey)?;
        let map = serialize_to_map(instance).map_err(SaveError::Write)?;
        let pk_val = map
            .get(pk_field.name)
            .cloned()
            .unwrap_or(serde_json::Value::Null);

        // Fire pre_delete before the write.
        crate::signals::emit_pre_delete::<T>(instance).await;

        let pk_sea =
            crate::orm::write::json_to_sea_value(pk_field.ty, &pk_val, false, pk_field.name, None)
                .map_err(SaveError::Write)?;

        use sea_query::{Alias, Expr, Query};
        // Feature #72 — soft-delete redirect. For models tagged
        // `#[umbral(soft_delete)]`, set deleted_at instead of issuing
        // DELETE. Pre/post_delete signals still fire because the
        // logical contract ("this row is gone from the visible
        // table") is preserved — only the physical SQL changed.
        // Hard-delete is not exposed through delete_instance (it's
        // a typed per-row helper); call `QuerySet::filter(pk =
        // instance.id).hard_delete().delete()` when you need it.
        let stmt_sql = if T::SOFT_DELETE {
            let now = chrono::Utc::now();
            let mut up = Query::update();
            up.table(crate::db::router::schema_qualified_table(T::TABLE));
            up.value(
                Alias::new("deleted_at"),
                sea_query::Value::ChronoDateTimeUtc(Some(now)),
            );
            up.and_where(Expr::col(Alias::new(pk_field.name)).eq(pk_sea));
            // Idempotency guard — don't bump an already-set timestamp.
            up.and_where(Expr::col(Alias::new("deleted_at")).is_null());
            SoftOrHardStatement::Update(up)
        } else {
            let mut stmt = Query::delete();
            stmt.from_table(crate::db::router::schema_qualified_table(T::TABLE));
            stmt.and_where(Expr::col(Alias::new(pk_field.name)).eq(pk_sea));
            SoftOrHardStatement::Delete(stmt)
        };

        let pool = resolve_pool::<T>(None, crate::db::RouteOp::Write);
        let affected = match (&pool, stmt_sql) {
            (DbPool::Sqlite(pool), SoftOrHardStatement::Delete(stmt)) => {
                let (sql, values) = stmt.build_sqlx(SqliteQueryBuilder);
                sqlx::query_with::<sqlx::Sqlite, _>(sqlx::AssertSqlSafe(sql.as_str()), values)
                    .execute(pool)
                    .await
                    .map_err(|e| SaveError::Write(crate::orm::write::WriteError::Sqlx(e)))?
                    .rows_affected()
            }
            (DbPool::Postgres(pool), SoftOrHardStatement::Delete(stmt)) => {
                let (sql, values) = stmt.build_sqlx(PostgresQueryBuilder);
                sqlx::query_with::<sqlx::Postgres, _>(sqlx::AssertSqlSafe(sql.as_str()), values)
                    .execute(pool)
                    .await
                    .map_err(|e| SaveError::Write(crate::orm::write::WriteError::Sqlx(e)))?
                    .rows_affected()
            }
            (DbPool::Sqlite(pool), SoftOrHardStatement::Update(stmt)) => {
                let (sql, values) = stmt.build_sqlx(SqliteQueryBuilder);
                sqlx::query_with::<sqlx::Sqlite, _>(sqlx::AssertSqlSafe(sql.as_str()), values)
                    .execute(pool)
                    .await
                    .map_err(|e| SaveError::Write(crate::orm::write::WriteError::Sqlx(e)))?
                    .rows_affected()
            }
            (DbPool::Postgres(pool), SoftOrHardStatement::Update(stmt)) => {
                let (sql, values) = stmt.build_sqlx(PostgresQueryBuilder);
                sqlx::query_with::<sqlx::Postgres, _>(sqlx::AssertSqlSafe(sql), values)
                    .execute(pool)
                    .await
                    .map_err(|e| SaveError::Write(crate::orm::write::WriteError::Sqlx(e)))?
                    .rows_affected()
            }
        };

        // gaps7 #38: only audit and fire post_delete when a row was actually
        // deleted (`affected > 0`).
        if affected > 0 {
            if T::AUDITED {
                let meta = crate::migrate::ModelMeta::for_::<T>();
                let pk = crate::orm::audit::pk_of(&meta, &map);
                crate::orm::audit::record(&meta, &pk, crate::orm::audit::DELETE, Some(&map), None)
                    .await;
            }
            // Fire post_delete after the write. For soft-delete models, tag the
            // payload with `"soft_delete": true` so downstream cleanup listeners
            // (e.g. `umbral-storage`) keep attached files intact until a hard delete.
            if T::SOFT_DELETE {
                crate::signals::emit_post_delete_soft::<T>(instance).await;
            } else {
                crate::signals::emit_post_delete::<T>(instance).await;
            }
        }

        Ok(affected)
    }
}

/// Default row threshold above which an unbounded `QuerySet::fetch()` (no
/// `WHERE` predicates and no `LIMIT`/`OFFSET`) emits a Dev-mode `tracing::warn!`
/// (gaps8 #5). Override at runtime via [`set_unbounded_fetch_warn_threshold`]
/// (pass `0` to disable).
pub const DEFAULT_UNBOUNDED_FETCH_WARN_THRESHOLD: usize = 1000;

static UNBOUNDED_FETCH_WARN_THRESHOLD: std::sync::atomic::AtomicUsize =
    std::sync::atomic::AtomicUsize::new(DEFAULT_UNBOUNDED_FETCH_WARN_THRESHOLD);

/// Current row threshold for the Dev-mode unbounded `QuerySet::fetch()`
/// warning (`0` disables the warning).
pub fn unbounded_fetch_warn_threshold() -> usize {
    UNBOUNDED_FETCH_WARN_THRESHOLD.load(std::sync::atomic::Ordering::Relaxed)
}

/// Configure the row threshold above which an unbounded `QuerySet::fetch()`
/// warns in `Environment::Dev` (`0` disables the warning).
pub fn set_unbounded_fetch_warn_threshold(threshold: usize) {
    UNBOUNDED_FETCH_WARN_THRESHOLD.store(threshold, std::sync::atomic::Ordering::Relaxed);
}

fn maybe_warn_unbounded_fetch<T: Model>(
    row_count: usize,
    caller: &'static std::panic::Location<'static>,
) {
    let threshold = unbounded_fetch_warn_threshold();
    if threshold == 0 || row_count <= threshold {
        return;
    }
    let is_dev = crate::settings::get_opt()
        .is_none_or(|s| matches!(s.environment, crate::settings::Environment::Dev));
    if !is_dev {
        return;
    }
    tracing::warn!(
        target: "umbral::orm",
        model = T::NAME,
        table = T::TABLE,
        rows = row_count,
        threshold = threshold,
        caller = %caller,
        "unbounded QuerySet::fetch() on `{}` (table `{}`) returned {} rows with no WHERE and no LIMIT (threshold: {}, called at {}). Use Paginator, .limit(), .count()/.aggregate(), try_for_each(), or ID.in_(ids) batch hydration instead.",
        T::NAME,
        T::TABLE,
        row_count,
        threshold,
        caller,
    );
}

/// Internal enum used by `Manager::delete_instance` to dispatch on
/// soft-delete vs hard-delete without duplicating the four backend ×
/// statement match arms inline. One variant per SQL shape.
enum SoftOrHardStatement {
    Delete(sea_query::DeleteStatement),
    Update(sea_query::UpdateStatement),
}

// Hydration helpers (hydrate_select_related, hydrate_select_related_nested,
// hydrate_prefetch_related, hydrate_reverse_fk_for_field, fetch_related_as_json,
// fetch_reverse_fk_children) moved to `super::hydration`.

// Insert builders (serialize_to_map, build_insert_one_for, build_insert_many_for)
// and pk_field moved to `super::write_helpers`.

// `decode_agg_sqlite` / `decode_agg_pg` moved to
// `backend_sqlite::decode_agg` / `backend_pg::decode_agg`.

// =========================================================================
// #113: M2M-via-JOIN dedup decoders
//
// When .join_related() includes one or more M2M fields, the result
// set has one row per (parent, child) combo, so a parent with N
// matching children appears N times. The caller wants ONE T per
// parent with the M2M slot populated.
//
// The algorithm:
//   - First time we see a parent PK: decode T via FromRow, hydrate
//     any FK joins from this row.
//   - Every subsequent row for the same parent: extract the M2M
//     child JsonValue (or skip on LEFT JOIN miss).
//   - Dedup children by (parent_pk, field, child_pk) so that
//     joining TWO M2Ms doesn't multiply the child sets (the JOIN
//     produces parent × m2m1 × m2m2 rows).
//   - Hand each parent its M2M buckets via set_m2m_resolved_json.
// =========================================================================

fn dedup_decode_sqlite<T>(
    raw_rows: &[sqlx::sqlite::SqliteRow],
    fk_join_fields: &[String],
    m2m_join_fields: &[String],
) -> Result<Vec<T>, sqlx::Error>
where
    T: Model + HydrateRelated + for<'r> sqlx::FromRow<'r, sqlx::sqlite::SqliteRow>,
{
    // PK-agnostic dedup: read the parent PK back through the shape-aware
    // decoder (using the parent model's PK SqlType) and key by `pk_key`,
    // so i64 / String / Uuid parents all dedup correctly.
    let parent_pk_col = crate::migrate::ModelMeta::for_::<T>()
        .fields
        .into_iter()
        .find(|c| c.primary_key)
        .ok_or_else(|| {
            sqlx::Error::Protocol(format!(
                "umbral::orm::join_related: model `{}` has no primary key, M2M JOIN \
                 dedup requires one",
                T::NAME
            ))
        })?;
    let registered = crate::migrate::registered_models();
    let mut typed: Vec<T> = Vec::new();
    let mut idx_by_pk: HashMap<String, usize> = HashMap::new();
    // (parent_pk_key, field) → Vec<JsonValue> + a Set of seen child PK keys.
    let mut buckets: HashMap<(String, String), Vec<JsonValue>> = HashMap::new();
    let mut seen_children: HashMap<(String, String), std::collections::HashSet<String>> =
        HashMap::new();
    for row in raw_rows {
        let Ok(parent_json) = crate::orm::dynamic::decode_to_json(row, &parent_pk_col) else {
            continue;
        };
        let parent_key = crate::orm::pk_key(&parent_json);
        if let std::collections::hash_map::Entry::Vacant(e) = idx_by_pk.entry(parent_key.clone()) {
            let mut t = <T as sqlx::FromRow<_>>::from_row(row)?;
            backend_sqlite::hydrate_joined_rels::<T>(&mut t, row, fk_join_fields)?;
            e.insert(typed.len());
            typed.push(t);
        }
        for m2m_field in m2m_join_fields {
            // The M2M slot is keyed by the FIRST segment (the M2M field
            // name); the full `m2m_field` path may carry an onward FK
            // chain (`"tags__category"`) the child decoder nests.
            let m2m_seg = m2m_field.split("__").next().unwrap_or(m2m_field.as_str());
            let Some(rel) = T::M2M_RELATIONS.iter().find(|r| r.field_name == m2m_seg) else {
                continue;
            };
            let Some(child_meta) = registered.iter().find(|m| m.table == rel.target_table) else {
                continue;
            };
            let Some(child_json) =
                backend_sqlite::extract_m2m_child_json::<T>(row, m2m_field, child_meta)?
            else {
                continue;
            };
            // Dedup by child PK (PK-agnostic) so multi-M2M cartesian
            // doesn't duplicate this field's children.
            let child_key = child_json
                .as_object()
                .and_then(|m| {
                    let pk_col = child_meta.fields.iter().find(|c| c.primary_key)?;
                    m.get(&pk_col.name).map(crate::orm::pk_key)
                })
                .unwrap_or_default();
            let key = (parent_key.clone(), m2m_seg.to_string());
            let seen = seen_children.entry(key.clone()).or_default();
            if seen.insert(child_key) {
                buckets.entry(key).or_default().push(child_json);
            }
        }
    }
    for ((parent_key, field), children) in buckets {
        if let Some(&idx) = idx_by_pk.get(&parent_key) {
            typed[idx].set_m2m_resolved_json(&field, children);
        }
    }
    // LEFT JOIN miss handling: walk every (parent, field) pair
    // we expected to populate and zero-init any slot that never
    // got a hit. Without this a parent with no matching M2M
    // children would leave its slot None — distinguishable from
    // "loaded, empty" only by callers checking the absence.
    for (parent_key, &idx) in idx_by_pk.iter() {
        for field in m2m_join_fields {
            let seg = field.split("__").next().unwrap_or(field.as_str());
            if !seen_children.contains_key(&(parent_key.clone(), seg.to_string())) {
                typed[idx].set_m2m_resolved_json(seg, Vec::new());
            }
        }
    }
    Ok(typed)
}

fn dedup_decode_pg<T>(
    raw_rows: &[sqlx::postgres::PgRow],
    fk_join_fields: &[String],
    m2m_join_fields: &[String],
) -> Result<Vec<T>, sqlx::Error>
where
    T: Model + HydrateRelated + for<'r> sqlx::FromRow<'r, sqlx::postgres::PgRow>,
{
    // PK-agnostic dedup — see the SQLite variant.
    let parent_pk_col = crate::migrate::ModelMeta::for_::<T>()
        .fields
        .into_iter()
        .find(|c| c.primary_key)
        .ok_or_else(|| {
            sqlx::Error::Protocol(format!(
                "umbral::orm::join_related: model `{}` has no primary key, M2M JOIN \
                 dedup requires one",
                T::NAME
            ))
        })?;
    let registered = crate::migrate::registered_models();
    let mut typed: Vec<T> = Vec::new();
    let mut idx_by_pk: HashMap<String, usize> = HashMap::new();
    let mut buckets: HashMap<(String, String), Vec<JsonValue>> = HashMap::new();
    let mut seen_children: HashMap<(String, String), std::collections::HashSet<String>> =
        HashMap::new();
    for row in raw_rows {
        let Ok(parent_json) = crate::orm::dynamic::decode_pg_to_json(row, &parent_pk_col) else {
            continue;
        };
        let parent_key = crate::orm::pk_key(&parent_json);
        if let std::collections::hash_map::Entry::Vacant(e) = idx_by_pk.entry(parent_key.clone()) {
            let mut t = <T as sqlx::FromRow<_>>::from_row(row)?;
            backend_pg::hydrate_joined_rels::<T>(&mut t, row, fk_join_fields)?;
            e.insert(typed.len());
            typed.push(t);
        }
        for m2m_field in m2m_join_fields {
            let m2m_seg = m2m_field.split("__").next().unwrap_or(m2m_field.as_str());
            let Some(rel) = T::M2M_RELATIONS.iter().find(|r| r.field_name == m2m_seg) else {
                continue;
            };
            let Some(child_meta) = registered.iter().find(|m| m.table == rel.target_table) else {
                continue;
            };
            let Some(child_json) =
                backend_pg::extract_m2m_child_json::<T>(row, m2m_field, child_meta)?
            else {
                continue;
            };
            let child_key = child_json
                .as_object()
                .and_then(|m| {
                    let pk_col = child_meta.fields.iter().find(|c| c.primary_key)?;
                    m.get(&pk_col.name).map(crate::orm::pk_key)
                })
                .unwrap_or_default();
            let key = (parent_key.clone(), m2m_seg.to_string());
            let seen = seen_children.entry(key.clone()).or_default();
            if seen.insert(child_key) {
                buckets.entry(key).or_default().push(child_json);
            }
        }
    }
    for ((parent_key, field), children) in buckets {
        if let Some(&idx) = idx_by_pk.get(&parent_key) {
            typed[idx].set_m2m_resolved_json(&field, children);
        }
    }
    // Same LEFT JOIN miss zero-init as the SQLite path.
    for (parent_key, &idx) in idx_by_pk.iter() {
        for field in m2m_join_fields {
            let seg = field.split("__").next().unwrap_or(field.as_str());
            if !seen_children.contains_key(&(parent_key.clone(), seg.to_string())) {
                typed[idx].set_m2m_resolved_json(seg, Vec::new());
            }
        }
    }
    Ok(typed)
}

/// Decode `QuerySet::annotate(&[group_col], &[("__count", ...)])` rows into
/// typed `(K, i64)` pairs for [`QuerySet::group_count_by`] and
/// [`QuerySet::group_count_where_by`] (gaps6 #28).
fn decode_group_counts<K>(
    rows: Vec<JsonValue>,
    group_col: &str,
) -> Result<Vec<(K, i64)>, sqlx::Error>
where
    K: serde::de::DeserializeOwned,
{
    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        let Some(obj) = row.as_object() else {
            return Err(sqlx::Error::Protocol(
                "umbral::orm::group_count: expected object row".into(),
            ));
        };
        let key_val = obj.get(group_col).cloned().ok_or_else(|| {
            sqlx::Error::Protocol(format!(
                "umbral::orm::group_count: missing group column `{group_col}`"
            ))
        })?;
        let key: K = serde_json::from_value(key_val).map_err(|e| {
            sqlx::Error::Protocol(format!(
                "umbral::orm::group_count: failed to decode `{group_col}`: {e}"
            ))
        })?;
        let count = obj.get("__count").and_then(|v| v.as_i64()).ok_or_else(|| {
            sqlx::Error::Protocol("umbral::orm::group_count: missing `__count`".into())
        })?;
        out.push((key, count));
    }
    Ok(out)
}
