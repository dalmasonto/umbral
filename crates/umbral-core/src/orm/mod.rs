//! The ORM: declarative models, typed queries, and SQL generation.
//!
//! At M1 the design is intentionally narrow: one hardcoded model (`Post`),
//! a single QuerySet type backed by sea-query, and basic predicates. No
//! `Model` trait abstraction yet (that's M2), no derive macro (that's M3),
//! no joins / aggregates / relations (later milestones). See
//! `docs/specs/03-orm-querysets.md` for the target shape and the
//! M1→M2→M3 progression.
//!
//! Module layout:
//!
//! - `post` — the hardcoded `Post` struct and its sibling column module.
//! - `column` — column types (`StrCol`, `IntCol`, `NullableDateTimeCol`,
//!   etc.) carrying inherent methods that build `Predicate`s.
//! - `queryset` — `QuerySet<T>` and `Manager<T>`, the chainable / lazy
//!   SQL builder plus its terminal methods.
//!
//! The shared types — `Predicate<T>` and `OrderExpr<T>` — live here in
//! `mod.rs` so both `column` and `queryset` can reach them without
//! crossing each other.

pub mod aggregate;
pub mod audit;
pub mod choices;
pub mod cleaners;
pub mod column;
pub mod dynamic;
pub mod exposure;
pub mod expr;
pub mod file_field;
pub mod foreign_key;
pub mod forms_runtime;
/// PostGIS spatial value type. Behind the `postgis` feature: a non-geo app
/// compiles none of the geo stack. See [`gis::Geometry`].
#[cfg(feature = "postgis")]
pub mod gis;
pub mod m2m;
pub mod masked;
pub mod materialized;
pub mod model;
pub mod multichoice;
pub mod nested;
pub mod one_to_one;
pub mod post;
pub mod queryset;
pub mod relation;
pub mod reverse_accessor;
pub mod reverse_set;
pub mod search;
pub mod secrets;
pub mod soft_delete_cascade;
pub mod tsvector;
pub mod validation;
pub mod validators;
pub mod write;

use sea_query::ExprTrait;
use std::marker::PhantomData;
use std::ops::{BitAnd, BitOr};

pub use aggregate::{Aggregate, AggregateKind};
pub use queryset::{
    DEFAULT_UNBOUNDED_FETCH_WARN_THRESHOLD, set_unbounded_fetch_warn_threshold,
    unbounded_fetch_warn_threshold,
};

/// Canonical string key for a primary-key (or FK) value, for bucketing
/// relation children by their parent's PK in a `HashMap` / `HashSet`.
///
/// `serde_json::Value` is not `Hash`, and the relation-hydration paths
/// need to group children by parent PK whatever the PK type — `i64`,
/// `String`, `uuid::Uuid`. This is the **PK-agnostic** replacement for the
/// historical `i64` keys: the value is namespaced by shape (`n:` number,
/// `s:` string, `o:` other) so a numeric `42` and the string `"42"` never
/// collide in the same bucket. Pairs with
/// [`Model::pk_as_json`](crate::orm::Model::pk_as_json) and
/// [`HydrateRelated::fk_id_for`](crate::orm::HydrateRelated::fk_id_for),
/// both of which return a `serde_json::Value`.
pub fn pk_key(value: &serde_json::Value) -> String {
    match value {
        serde_json::Value::Number(n) => format!("n:{n}"),
        serde_json::Value::String(s) => format!("s:{s}"),
        other => format!("o:{other}"),
    }
}

/// Diagnosability hook for the related-row hydration arms that
/// `#[derive(Model)]` generates (`hydrate_fk`, `set_m2m_resolved_json`,
/// `set_reverse_fk_resolved_json`) — not a user-facing API, but `pub`
/// because macro-expanded code in downstream crates has to reach it.
///
/// Those arms deserialize decoded related rows into typed values and
/// historically dropped any row whose deserialization failed **with no trace
/// anywhere**. That silence is how a real Postgres bug survived: the
/// prefetch's row→JSON decode nulled every `timestamptz`, so hydration of
/// any datetime-bearing related model failed invisibly and payloads quietly
/// served fallback values (bench rig, 2026-10-14 — see
/// `tests/select_related_datetime_postgres.rs`). The decode side is fixed;
/// this hook exists so that the *next* hydration failure is visible instead
/// of silently changing what the app serves. A failure here means the row's
/// decoded JSON does not round-trip through the model's own `Deserialize` —
/// a decode/deserialize shape mismatch, not a data condition.
///
/// **What the caller sees (gaps8 #116).** A stored value never causes this any more: a
/// `FileField` / `ImageField` reads whatever the column holds (the rules for a value run
/// where it is written), so a row written before those rules hydrates. What remains is a
/// framework decode bug, and it is reported at `error` level, not returned: the read itself
/// succeeded and the main row is complete, only the related row is missing, and
/// `HydrateRelated::hydrate_fk` is a public trait method that returns `()`, so an error value
/// would break every implementor for a case that is a bug to fix and not a condition a caller
/// can act on. The relation stays unresolved, and `.author().await` style accessors still fetch
/// it on demand.
#[doc(hidden)]
pub fn __hydrate_failed(model: &str, field: &str, err: &serde_json::Error) {
    tracing::error!(
        target: "umbral::orm::hydrate",
        model,
        field,
        error = %err,
        "related-row hydration failed; the relation stays unresolved for this row"
    );
}

/// Escape SQL `LIKE` wildcards in a user-supplied **literal** substring.
///
/// `contains` / `startswith` / `icontains` / the REST `__contains`
/// family treat their argument as a literal to find, then wrap it in
/// structural `%`. Without escaping, a user typing `%`, `_` or `\` would
/// inject wildcards into the pattern — a search for `"100%"` matches
/// every row starting with `100`, and `"a_b"` matches `axb` (ORM-1).
/// This backslash-escapes the three LIKE metacharacters; the caller then
/// adds its own structural `%` and pairs the predicate with
/// `LikeExpr::escape('\\')` so the database honours the escape. Not SQL
/// injection (the pattern is still a bound parameter) — a match-semantics
/// correctness fix. The user-facing `.like()` / `.ilike()` builders take
/// a raw pattern on purpose and must NOT call this.
pub fn escape_like_literal(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        if matches!(ch, '\\' | '%' | '_') {
            out.push('\\');
        }
        out.push(ch);
    }
    out
}

/// A typed wrapper around a `sea_query::SelectStatement` for use in
/// `col IN (SELECT col FROM ...)` predicates (gap #26).
///
/// Built by [`QuerySet::into_subquery`] or
/// [`Manager::into_subquery`]; consumed by `IntCol::in_subquery` /
/// `ForeignKeyCol::in_subquery` to produce a `Predicate`. The inner
/// SelectStatement only knows the projected column the caller
/// requested.
pub struct Subquery {
    inner: sea_query::SelectStatement,
}

impl Subquery {
    /// Construct from a `SelectStatement` (internal — the
    /// QuerySet/Manager helpers are the supported entry points).
    pub(crate) fn from_select(inner: sea_query::SelectStatement) -> Self {
        Self { inner }
    }

    /// Consume the wrapper and hand back the inner SelectStatement
    /// — sea-query's `in_subquery` builder takes ownership.
    pub(crate) fn into_statement(self) -> sea_query::SelectStatement {
        self.inner
    }
}
pub use choices::ChoiceField;
pub use dynamic::{
    Cmp, CsvImportReport, DirectJsonPage, DynError, DynQuerySet, InsertedPk, SearchMatch,
    decode_to_string, import_table_rows, never_matches, stored_value_unchanged,
    typed_cmp_condition, typed_eq_condition, typed_eq_expr, typed_json_value,
    typed_timestamp_window,
};
pub use expr::{F, FColExt, FExpr, Q};
pub use file_field::{FileField, ImageField};
pub use foreign_key::ForeignKey;
pub use m2m::{M2M, load_junction_selection, set_junction_dynamic, set_junction_dynamic_in_tx};
pub use masked::{MaskError, MaskKeyring, Masked, mask_keyring_configured, set_mask_keyring};
pub use materialized::{Materialized, MaterializedSpec};
pub use model::{
    ArrayElement, DecimalSpec, FieldSpec, FkAction, GeometryKind, GeometrySpec, HydrateRelated,
    M2MRelationSpec, Model, ModelBase, OneToOneRelationSpec, PrimaryKey, ReverseFkRelationSpec,
    SqlType, concat_field_specs,
};
pub use multichoice::MultiChoice;
pub use one_to_one::OneToOne;
pub use post::Post;
/// Registry-driven forward FK/O2O `__` relation-path resolver — the dynamic
/// (no static `Model` type) counterpart of [`Predicate::related`]. Power-user
/// surface: `umbral-rest`'s `ResourceConfig::owned_via` (gaps4 #78) is the
/// intended caller; most application code wants the typed `related` form.
pub use queryset::relation_filter::build_dynamic_relation;
// Macro-generated `prefetch_typed` arms call the typed batch fetch; the
// counter is test-support for proving the fast path ran. Not for direct use.
#[cfg(any(test, feature = "bench-support"))]
#[doc(hidden)]
pub use queryset::hydration::{
    __bench_decode_row_json, __bench_fetch_raw, __bench_fetch_related_as_json,
};
#[doc(hidden)]
pub use queryset::hydration::{__fetch_typed_by_pk, __typed_prefetch_count};
pub use queryset::{
    GetError, JoinKind, Manager, PrefetchMapQuery, Prefetched, QuerySet, QuerySetTx,
    TryForEachError,
};
pub use relation::Relation;
pub use reverse_accessor::{ReverseError, ReverseRelations};
pub use reverse_set::ReverseSet;
pub use search::{Search, SearchHit, SearchSources, Searchable};
pub use tsvector::TsVector;
pub use validators::{Email, Slug, Url, ValidatorError, validate_text_format};
pub use write::{SaveError, slugify};

/// A typed boolean condition on rows of `T`.
///
/// Built by inherent methods on the column types in `column` and passed
/// to `QuerySet::filter` / `QuerySet::exclude` to constrain a query. The
/// type parameter `T` ties the predicate to its model so a `Predicate<Post>`
/// can't accidentally be applied to a `QuerySet<Comment>`.
///
/// `Clone` is implemented manually (rather than derived) so the bound does
/// not bleed onto `T` — `sea_query::SimpleExpr` is `Clone` regardless of
/// whether `T` is. The `get_or_create` / `update_or_create` convergence path
/// needs to re-issue the same predicate after a `UniqueViolation` re-fetch.
pub struct Predicate<T> {
    /// The default condition. Renders correctly on Postgres and on
    /// any backend whose operators match sea-query's defaults.
    pub(crate) cond: sea_query::SimpleExpr,
    /// Optional SQLite-specific override. Set by predicates that need
    /// dialect-specific rendering — Phase 4.2.2 JSON operators are the
    /// first consumer (`json_extract` instead of Postgres's `->` /
    /// `->>`). When `None`, `cond` is used for both backends. The
    /// QuerySet picks at terminal time based on the resolved pool
    /// variant.
    pub(crate) cond_sqlite: Option<sea_query::SimpleExpr>,
    _phantom: PhantomData<T>,
}

impl<T> Predicate<T> {
    /// Build a `col = value` predicate by column name. Use when the
    /// column constant isn't reachable at the call site — typically
    /// generic-over-`T` helper functions in plugin code (e.g.
    /// `authenticate<U: UserModel>` filtering on `"username"` without
    /// knowing `U`'s column module).
    ///
    /// The typed sibling-module path (`my_model::USERNAME.eq(...)`) is
    /// preferred when you have a concrete `T`, because it catches typos
    /// at compile time. This constructor is the escape hatch for
    /// genuinely-generic code.
    pub fn col_eq(col: &'static str, value: impl Into<sea_query::Value>) -> Self {
        let expr = sea_query::Expr::col(sea_query::Alias::new(col)).eq(value);
        Self::new(expr)
    }

    pub(crate) fn new(cond: sea_query::SimpleExpr) -> Self {
        Self {
            cond,
            cond_sqlite: None,
            _phantom: PhantomData,
        }
    }

    /// Construct a predicate that renders differently on each backend.
    /// Phase 4.2.2's JSON-operator path uses this to ship one
    /// predicate that resolves to `col -> 'a' ->> 'b'` under Postgres
    /// and `json_extract(col, '$.a.b')` under SQLite.
    pub(crate) fn new_with_sqlite(
        cond: sea_query::SimpleExpr,
        cond_sqlite: sea_query::SimpleExpr,
    ) -> Self {
        Self {
            cond,
            cond_sqlite: Some(cond_sqlite),
            _phantom: PhantomData,
        }
    }

    /// Pick the SimpleExpr appropriate for `backend_name` (`"sqlite"`
    /// or `"postgres"`). Falls back to the default `cond` when no
    /// SQLite override is set or the backend isn't SQLite. Cloning
    /// the SimpleExpr is cheap (it's a tree of small enum values).
    pub(crate) fn cond_for(&self, backend_name: &str) -> sea_query::SimpleExpr {
        match backend_name {
            "sqlite" => self
                .cond_sqlite
                .clone()
                .unwrap_or_else(|| self.cond.clone()),
            _ => self.cond.clone(),
        }
    }

    /// Consuming form of [`cond_for`](Self::cond_for) — moves `SimpleExpr`
    /// without cloning on owning query-builder paths (`take_query_for`).
    pub(crate) fn into_cond_for(self, backend_name: &str) -> sea_query::SimpleExpr {
        match backend_name {
            "sqlite" => self.cond_sqlite.unwrap_or(self.cond),
            _ => self.cond,
        }
    }
}

impl<T: model::Model> Predicate<T> {
    /// Django-style forward FK / O2O traversal filter (gaps4 #76).
    ///
    /// `path` is a `__`-joined field chain whose leading segments are forward
    /// foreign-key / one-to-one fields and whose final segment is the leaf
    /// column to compare — e.g. `"user__username"` filters `T` by its related
    /// user's username, resolved in ONE query via a nested `IN (SELECT …)`
    /// subquery (no extra round-trip, no JOIN row-multiplication). A trailing
    /// recognized lookup selects the operator: `exact`/`eq` (default), `ne`,
    /// `gt`, `gte`, `lt`, `lte`, `contains`, `icontains`, `startswith`,
    /// `endswith` — so `"author__name__icontains"` is a case-insensitive
    /// substring match on the author's name.
    ///
    /// Hops resolve against the model registry, so this needs a booted `App`.
    /// A malformed path (unknown field, a non-FK hop, a missing leaf column, or
    /// a reverse-FK / M2M segment — those `__` filters are a documented
    /// follow-up) is a clear `Err`, never a literal-column SQL error. For a
    /// registry-free, value-type-checked alternative use the typed
    /// [`ForeignKeyCol::to`](column::ForeignKeyCol::to) form.
    ///
    /// # Examples
    ///
    /// ```ignore
    /// // developers whose related user is named "ada", in one query:
    /// Developer::objects()
    ///     .filter(Predicate::<Developer>::related("user__username", "ada")?)
    ///     .first()
    ///     .await?;
    /// ```
    pub fn related(
        path: &str,
        value: impl Into<sea_query::Value>,
    ) -> Result<Predicate<T>, sqlx::Error> {
        queryset::relation_filter::build_string_relation::<T>(path, value.into())
    }
}

/// Manual `Clone` for `Predicate<T>`.
///
/// `sea_query::SimpleExpr` is `Clone` regardless of `T`, so we implement the
/// trait by hand rather than deriving it. A derived impl would add an
/// unnecessary `T: Clone` bound that would propagate to every QuerySet caller.
impl<T> Clone for Predicate<T> {
    fn clone(&self) -> Self {
        Self {
            cond: self.cond.clone(),
            cond_sqlite: self.cond_sqlite.clone(),
            _phantom: PhantomData,
        }
    }
}

/// Compose two predicates with logical AND. Both per-backend variants
/// combine element-wise — if either side has a SQLite override, the
/// combined predicate carries the AND of (lhs's sqlite-or-default)
/// with (rhs's sqlite-or-default). When neither side overrides, the
/// combined predicate keeps `cond_sqlite = None` so the default render
/// path stays uniform.
impl<T> BitAnd for Predicate<T> {
    type Output = Predicate<T>;
    fn bitand(self, rhs: Predicate<T>) -> Predicate<T> {
        let any_sqlite_override = self.cond_sqlite.is_some() || rhs.cond_sqlite.is_some();
        let combined_sqlite = if any_sqlite_override {
            let lhs_sql = self
                .cond_sqlite
                .clone()
                .unwrap_or_else(|| self.cond.clone());
            let rhs_sql = rhs.cond_sqlite.clone().unwrap_or_else(|| rhs.cond.clone());
            Some(lhs_sql.and(rhs_sql))
        } else {
            None
        };
        Predicate {
            cond: self.cond.and(rhs.cond),
            cond_sqlite: combined_sqlite,
            _phantom: PhantomData,
        }
    }
}

/// Compose two predicates with logical OR. Same backend-variant story
/// as [`BitAnd`].
impl<T> BitOr for Predicate<T> {
    type Output = Predicate<T>;
    fn bitor(self, rhs: Predicate<T>) -> Predicate<T> {
        let any_sqlite_override = self.cond_sqlite.is_some() || rhs.cond_sqlite.is_some();
        let combined_sqlite = if any_sqlite_override {
            let lhs_sql = self
                .cond_sqlite
                .clone()
                .unwrap_or_else(|| self.cond.clone());
            let rhs_sql = rhs.cond_sqlite.clone().unwrap_or_else(|| rhs.cond.clone());
            Some(lhs_sql.or(rhs_sql))
        } else {
            None
        };
        Predicate {
            cond: self.cond.or(rhs.cond),
            cond_sqlite: combined_sqlite,
            _phantom: PhantomData,
        }
    }
}

/// One forward-FK hop along a related `ORDER BY` path (gaps8 #16), e.g.
/// `membership::ACCOUNT.to(account::FULL_NAME.asc())`.
#[derive(Debug, Clone)]
pub(crate) struct RelatedOrderHop {
    pub(crate) owner_table: &'static str,
    pub(crate) fk_col: &'static str,
    pub(crate) target_table: &'static str,
    pub(crate) target_pk: &'static str,
}

/// An ordering directive for one column — either a column on `T` itself
/// (`col.asc()` / `col.desc()`) or a column on a related model reached via
/// forward FK hops (`fk.to(related::COL.asc())`, gaps8 #16).
///
/// Built by `.asc()` / `.desc()` on a column constant (optionally wrapped in
/// `.to(...)`) and passed to `QuerySet::order_by`. The type parameter `T` ties
/// the directive to its model the same way `Predicate<T>` does.
pub struct OrderExpr<T> {
    pub(crate) column: &'static str,
    pub(crate) descending: bool,
    pub(crate) hops: Vec<RelatedOrderHop>,
    _phantom: PhantomData<T>,
}

impl<T> Clone for OrderExpr<T> {
    fn clone(&self) -> Self {
        Self {
            column: self.column,
            descending: self.descending,
            hops: self.hops.clone(),
            _phantom: PhantomData,
        }
    }
}

impl<T> OrderExpr<T> {
    pub(crate) fn new(column: &'static str, descending: bool) -> Self {
        Self {
            column,
            descending,
            hops: Vec::new(),
            _phantom: PhantomData,
        }
    }

    /// Prepend one forward-FK hop (`owner.<fk_col> -> Target.<pk>`) onto a
    /// target-model `OrderExpr`, lifting `OrderExpr<Target>` to `OrderExpr<Owner>`.
    pub(crate) fn with_hop<Target: model::Model>(
        owner_table: &'static str,
        fk_col: &'static str,
        inner: OrderExpr<Target>,
    ) -> OrderExpr<T> {
        let target_pk = Target::FIELDS
            .iter()
            .find(|f| f.primary_key)
            .map(|f| f.name)
            .unwrap_or("id");
        let mut hops = Vec::with_capacity(inner.hops.len() + 1);
        hops.push(RelatedOrderHop {
            owner_table,
            fk_col,
            target_table: Target::TABLE,
            target_pk,
        });
        hops.extend(inner.hops);
        OrderExpr {
            column: inner.column,
            descending: inner.descending,
            hops,
            _phantom: PhantomData,
        }
    }

    /// Render this ordering directive as a `sea_query::SimpleExpr`.
    /// When `outer_alias_override` is `Some("__anno")` (derived-table wrap),
    /// the outermost hop correlates against that alias instead of `owner_table`.
    pub(crate) fn to_sea_expr(&self, outer_alias_override: Option<&str>) -> sea_query::SimpleExpr {
        use sea_query::{Alias, Expr, Query, SimpleExpr, SubQueryStatement};
        if self.hops.is_empty() {
            return Expr::col(Alias::new(self.column));
        }
        // Build from the innermost hop outward.
        let last_idx = self.hops.len() - 1;
        let mut inner_expr: SimpleExpr = Expr::col((
            Alias::new(format!("__umbral_ord_{last_idx}")),
            Alias::new(self.column),
        ));
        for idx in (0..self.hops.len()).rev() {
            let hop = &self.hops[idx];
            let my_alias = Alias::new(format!("__umbral_ord_{idx}"));
            let parent_alias = if idx == 0 {
                Alias::new(outer_alias_override.unwrap_or(hop.owner_table))
            } else {
                Alias::new(format!("__umbral_ord_{}", idx - 1))
            };
            let mut sub = Query::select();
            sub.expr(inner_expr)
                .from_as(
                    crate::db::router::schema_qualified_table(hop.target_table),
                    my_alias.clone(),
                )
                .and_where(
                    Expr::col((my_alias, Alias::new(hop.target_pk)))
                        .equals((parent_alias, Alias::new(hop.fk_col))),
                )
                .limit(1);
            inner_expr =
                SimpleExpr::SubQuery(None, Box::new(SubQueryStatement::SelectStatement(sub)));
        }
        inner_expr
    }
}
