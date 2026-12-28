//! Runtime-typed QuerySet — the ORM's answer to "I know my model at
//! request time, not compile time."
//!
//! `Manager<T>` is parameterised by a `T: Model` so the typed columns
//! (`post::TITLE`, `post::ID`) carry their `SqlType` and Rust type at
//! the type level. That's wrong for the admin: it walks the registry
//! at request time, so the model is a `ModelMeta` value, the column
//! name is a `String`, and the result row is a `HashMap<String,
//! String>` (templates can't see typed structs anyway).
//!
//! `DynQuerySet` is the parallel surface. It accepts string column
//! names against a `ModelMeta`, validates them at chain time (unknown
//! names are silently dropped so a stale `search_fields` config can't
//! crash a request), and renders to the same `sea_query` machinery
//! the typed path uses. Decoding goes through `SqlType` dispatch —
//! [`decode_to_string`] is the new pub helper that mirrors the
//! admin's private `column_to_string`.
//!
//! ## Scope of this first pass
//!
//! v0 ships the surface the admin's list / changelist / rows-fragment
//! handlers need today: `search`, `filter_eq_string`, `order_by_col`,
//! `limit`, `offset`, `count`, `fetch_as_strings`. INSERT / UPDATE /
//! DELETE plus a typed `DynValue` enum land as call sites
//! migrate. Postgres dispatch lands when the admin runs against
//! Postgres in earnest — for now the Postgres branches panic with a
//! clear message.

use std::collections::HashMap;

use sea_query::{
    Alias, Asterisk, Condition, Expr, ExprTrait, Func, Order, PostgresQueryBuilder, Query,
    SqliteQueryBuilder, Value as SeaValue,
};
use sea_query_sqlx::SqlxBinder;
use sqlx::Row;

use crate::db::{DbPool, pool_for_dispatched};
use crate::migrate::{Column, ModelMeta};
use crate::orm::SqlType;
use crate::orm::write::{WriteError, json_to_sea_value, null_for};

/// Resolve the pool for a dynamic (late-bound) query on `meta`, routing
/// through the `DatabaseRouter` exactly like the typed path.
fn resolve_pool_dyn(meta: &crate::migrate::ModelMeta, op: crate::db::RouteOp) -> crate::db::DbPool {
    let ctx = crate::db::route_context();
    let r = crate::db::router::router();
    let alias = match op {
        crate::db::RouteOp::Read => r.db_for_read(meta, &ctx),
        crate::db::RouteOp::Write => r.db_for_write(meta, &ctx),
    };
    pool_for_dispatched(alias.as_str()).clone()
}

/// Result of [`DynQuerySet::fetch_as_json_bytes`] (improvments #4): a
/// pre-serialized JSON array (`[...]`) streamed directly from database rows
/// without materializing intermediate `serde_json::Map` / `serde_json::Value`
/// DOM trees.
#[derive(Debug, Clone)]
pub struct DirectJsonPage {
    /// Pre-serialized JSON array bytes (`[...]`).
    pub results_json: Vec<u8>,
    /// Number of rows written into `results_json`.
    pub row_count: usize,
    /// Value of the optional `window_total_alias` (`COUNT(*) OVER()`) column
    /// from the first row, if requested and at least one row was returned.
    pub window_total: Option<i64>,
    /// Stringified primary key of the last emitted row (when `capture_last_pk`
    /// is `true`), used for keyset `CursorPagination::next_cursor`.
    pub last_pk: Option<String>,
    /// True when more rows were returned than `truncate_at` (for `LIMIT + 1`
    /// cursor / unpaginated truncation probes).
    pub truncated: bool,
}

/// Errors a runtime-typed query can produce.
///
/// Carries the structured [`WriteError`] when the failure originates
/// in the umbral write-validator (form-coercion failures, required-
/// field misses, future per-field validation), and bare
/// [`sqlx::Error`] otherwise — DB-driver failures, constraint
/// violations the validator can't pre-detect, connection drops.
///
/// gaps2 #12: prior to this change `DynError` was a bare alias for
/// `sqlx::Error`, so every `WriteError` that flowed through the
/// `DynQuerySet` form path was flattened to
/// `sqlx::Error::Protocol("umbral::orm::write: <message>")` and the
/// per-field map (`field_errors()` / `non_field_errors()`) was lost
/// before the admin handler could render it. The enum preserves the
/// structure all the way to the response surface; the admin's
/// per-field rendering work (gaps2 #12 part 2) and the `Form<T>`
/// extractor (gaps2 #19) both consume it directly.
///
/// The two-arm shape composes with `?` ergonomically because both
/// `sqlx::Error` and `WriteError` lift via `From` — handlers can
/// keep their existing `?` chains and reach for `match` only at the
/// boundary where the per-field map is rendered.
#[derive(Debug)]
pub enum DynError {
    /// Structured umbral-validator failure (per-field errors,
    /// validator rules, FK / unique violations the validator
    /// pre-detected). The carried [`WriteError`] keeps its
    /// `field_errors()` / `non_field_errors()` accessors.
    Write(WriteError),
    /// Bare sqlx failure (driver-level error, connection drop,
    /// constraint violation the validator didn't catch). Surface
    /// the message via [`sqlx::Error`]'s own `Display`.
    Sqlx(sqlx::Error),
}

impl std::fmt::Display for DynError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Write(e) => write!(f, "{e}"),
            Self::Sqlx(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for DynError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Write(e) => Some(e),
            Self::Sqlx(e) => Some(e),
        }
    }
}

impl From<sqlx::Error> for DynError {
    fn from(e: sqlx::Error) -> Self {
        Self::Sqlx(e)
    }
}

impl From<WriteError> for DynError {
    fn from(e: WriteError) -> Self {
        Self::Write(e)
    }
}

/// A runtime-typed, lazy SQL query against one `ModelMeta`.
///
/// Built by [`DynQuerySet::for_meta`]; chain `.search(...)` /
/// `.filter_eq_string(...)` / `.order_by_col(...)` / `.limit(...)` /
/// `.offset(...)` to refine; finish with `.count()` or
/// `.fetch_as_strings()`.
pub struct DynQuerySet<'a> {
    meta: &'a ModelMeta,
    /// Accumulated WHERE clauses, ANDed together at terminal time.
    /// Stored as `Condition` (not pushed into a `SelectStatement`
    /// directly) so `count()` and `fetch_as_strings()` can reuse the
    /// same predicate set against different SELECT projections.
    where_clauses: Vec<Condition>,
    order: Vec<(String, bool)>,
    order_nulls_last: bool,
    limit: Option<u64>,
    offset: Option<u64>,
    select_cols: Vec<String>,
    with_deleted: bool,
    only_deleted: bool,
    hard_delete: bool,
    /// FK column names to expand via a batched `IN (...)` lookup
    /// after the main query — same one-hop semantics as the typed
    /// `QuerySet::select_related`. Each entry must be a single-hop
    /// FK column on `meta` (validated when added). When non-empty,
    /// `fetch_as_json` / `first_as_json` swap the FK integer values
    /// in the response for the full related-row JSON object.
    /// Drives the REST plugin's `?include=fk1,fk2` query param.
    select_related: Vec<String>,
    /// Names of `#[umbral(privileged)]` columns the caller has authorized to
    /// write on the JSON path. Empty by default → every privileged column is
    /// stripped from the insert/update body (default-DENY mass assignment,
    /// audit_2 H3). The REST/admin layer fills this from the requester's
    /// authorization (e.g. only a superuser may set `is_superuser`).
    allow_privileged: Vec<String>,
    /// Names of `noform` (or `noedit`) columns the caller has explicitly
    /// authorized for server-produced values on form writes (e.g. a freshly
    /// hashed password on user create). Empty by default → `noform` columns
    /// are stripped and `noedit` changes are refused in core even if omitted
    /// from `skip`.
    allow_server_cols: Vec<String>,
    /// `#[umbral(private)]` columns this READ has unlocked. Empty by default → every
    /// private column is stripped. The read-path twin of `allow_privileged`.
    allow_private: Vec<String>,
    /// Bypass the read-side field policy entirely. Database dumps only; see
    /// [`DynQuerySet::unredacted_for_backup`].
    unredacted: bool,
    /// The write-side twin of [`Self::unredacted`]: the incoming values for
    /// `Masked` columns are ALREADY sealed ciphertext, so bind them verbatim
    /// instead of sealing again. Database RESTORE only; see
    /// [`DynQuerySet::presealed`]. gaps4 #2.
    presealed: bool,
    /// Skip the app-level create/update validation (required/choices/text-format
    /// AND the FK-existence SELECT). For a trusted bulk copy from a CONSISTENT
    /// source (the data-transfer engine): re-validation is redundant, and the
    /// FK-existence check would reject a legitimate cyclic / not-yet-loaded
    /// reference. DB constraints still apply. See [`DynQuerySet::trusted`].
    trusted: bool,
    /// Reveal ALL hidden columns in serialized output for a caller the app
    /// has already authorized: include `private` / `secret` columns AND
    /// decrypt `Masked<T>` to plaintext (not ciphertext). Trusted
    /// server-side unlock; REST/GraphQL only set it behind a per-resource
    /// permission gate. See [`DynQuerySet::revealed`].
    revealed: bool,
    /// Reveal only these named columns (the per-column form of `revealed`),
    /// leaving every other hidden column stripped. See
    /// [`DynQuerySet::reveal`].
    reveal_cols: Vec<String>,
    /// Extra computed SELECT expressions projected alongside the model's
    /// columns as `<expr> AS "<alias>"` (gaps8 #1 — REST aggregate annotations).
    /// Also valid targets for `order_by_col` so `?ordering=-sold_today` sorts
    /// in SQL before `LIMIT`/`OFFSET`.
    extra_selects: Vec<(String, sea_query::SimpleExpr)>,
}

/// Turn a string that arrived from a URL, a form or an identity into a correctly-TYPED
/// `serde_json::Value` for `col`.
///
/// The JSON twin of [`typed_eq_condition`], and it exists for the same reason. Callers
/// that need to *write* a value they only have as a string — the parent id in a nested
/// route, the owner id from the authenticated identity — were reaching for
///
/// ```ignore
/// match s.parse::<i64>() { Ok(n) => Value::from(n), Err(_) => Value::String(s) }
/// ```
///
/// which is a **guess about the column's type made from the shape of the value**. It has
/// two failure modes, and the second is the nasty one:
///
/// - A `Uuid` or `String` pk falls to the string arm and happens to work, so the guess
///   looks correct in testing.
/// - A `String` pk whose value is *numeric* (`"12345"`, a Stripe id, an external
///   reference) is written as a JSON **number** — the wrong type, silently, for the one
///   row shape nobody thought to test.
///
/// Ask the column, not the value. Returns `None` when the string cannot be that column's
/// type at all; the caller turns that into a 400 or a 404, never into a guess.
pub fn typed_json_value(col: &Column, value: &str) -> Option<serde_json::Value> {
    use serde_json::Value as J;
    match crate::migrate::fk_effective_type(col) {
        SqlType::SmallInt | SqlType::Integer | SqlType::BigInt | SqlType::ForeignKey => {
            value.parse::<i64>().ok().map(J::from)
        }
        SqlType::Real | SqlType::Double => value.parse::<f64>().ok().map(J::from),
        SqlType::Boolean => Some(J::Bool(matches!(value, "true" | "on" | "1"))),
        // A UUID crosses JSON as its hyphenated string — but it is still VALIDATED here,
        // so a non-UUID string cannot be written into a UUID column.
        SqlType::Uuid => uuid::Uuid::parse_str(value)
            .ok()
            .map(|u| J::String(u.to_string())),
        _ => Some(J::String(value.to_string())),
    }
}

/// A predicate no row can satisfy (`1 = 0`).
///
/// The safe answer whenever a filter cannot be expressed. See gaps3 #56: the unsafe
/// answer — adding no predicate — silently promotes "match this one row" into "match
/// every row", which on a DELETE is the whole table.
pub fn never_matches() -> Condition {
    Condition::all().add(Expr::val(1).eq(0))
}

/// Build a typed `col = value` predicate from a **string** value, coercing it to the
/// column's declared type.
///
/// Every value that arrives from a URL, a query string or a form is a string, and the
/// column it is compared against usually is not. Binding the raw string against an
/// `INTEGER` column is the quiet failure mode here: SQLite applies column affinity and
/// silently makes it work, while Postgres has no `integer = text` operator and errors —
/// so the bug ships green and detonates on the backend that matters. Coerce once, here,
/// and let every caller share it.
///
/// Returns `None` for an unknown column, or a value that cannot be coerced (e.g. `"abc"`
/// for a BigInt). A `None` obliges the caller to produce NO ROWS — either
/// [`never_matches`] or a 404. Treating it as "no filter" is the gaps3 #56 bug: it turns
/// a by-id lookup into a whole-table scan, and a by-id DELETE into a whole-table DELETE.
pub fn typed_eq_condition(meta: &ModelMeta, col: &str, value: &str) -> Option<Condition> {
    let meta_col = meta.fields.iter().find(|c| c.name == col)?;
    typed_eq_expr(meta_col, value).map(|p| Condition::all().add(p))
}

/// The coercion core of [`typed_eq_condition`], factored out so a caller that
/// already holds the target `Column` (e.g. a leaf column resolved off the END
/// of a relation-path traversal — see
/// [`crate::orm::queryset::relation_filter::build_dynamic_relation`], gaps4
/// #78) can build the same typed `col = value` comparison without a
/// `ModelMeta` lookup by name.
///
/// Returns `None` when the string cannot be that column's type at all — same
/// contract as `typed_eq_condition`: the caller must turn that into "no rows
/// match" (a 400/404), never fall through to an unfiltered query.
pub fn typed_eq_expr(meta_col: &Column, value: &str) -> Option<sea_query::SimpleExpr> {
    let expr = Expr::col(Alias::new(&meta_col.name));
    // FK-to-non-i64-target columns resolve to their target PK type, so a String/Uuid FK
    // matches the `_` arm and binds the raw string.
    match crate::migrate::fk_effective_type(meta_col) {
        SqlType::SmallInt | SqlType::Integer => value.parse::<i32>().ok().map(|v| expr.eq(v)),
        SqlType::BigInt | SqlType::ForeignKey => value.parse::<i64>().ok().map(|v| expr.eq(v)),
        SqlType::Real | SqlType::Double => value.parse::<f64>().ok().map(|v| expr.eq(v)),
        SqlType::Boolean => {
            let v = matches!(value, "true" | "on" | "1");
            Some(expr.eq(v))
        }
        // UUIDs stored as BLOB in SQLite — parse the string into a typed Uuid so
        // sea-query-binder emits a blob bind that matches the row.
        SqlType::Uuid => uuid::Uuid::parse_str(value).ok().map(|u| expr.eq(u)),
        _ => Some(expr.eq(value.to_string())),
    }
}

/// A portable scalar comparison operator.
///
/// Originally just the two directions [`typed_cmp_condition`] needs for
/// keyset pagination (`Gt`/`Lt`); extended to the full six-member set
/// (heavy-relations epic Task 3 review) so
/// [`crate::orm::queryset::QuerySet::filter_annotation`] — which compares an
/// ANNOTATION ALIAS (not a typed model column, so it can't go through
/// `column`'s typed combinators) against a value — has one comparison enum
/// to reuse instead of a second, near-duplicate one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cmp {
    /// `col = value`
    Eq,
    /// `col <> value`
    Ne,
    /// `col > value`
    Gt,
    /// `col >= value`
    Gte,
    /// `col < value`
    Lt,
    /// `col <= value`
    Lte,
}

impl Cmp {
    /// Apply this operator to a plain (already-qualified) expression and a
    /// sea-query value: `lhs <op> rhs`. Used by `filter_annotation`, which
    /// compares an annotation alias — not a model column `typed_cmp_condition`
    /// can validate against `ModelMeta` — so it builds the `Expr` itself and
    /// only needs the operator dispatch this method provides.
    pub(crate) fn apply(self, lhs: Expr, rhs: SeaValue) -> sea_query::SimpleExpr {
        match self {
            Cmp::Eq => lhs.eq(rhs),
            Cmp::Ne => lhs.ne(rhs),
            Cmp::Gt => lhs.gt(rhs),
            Cmp::Gte => lhs.gte(rhs),
            Cmp::Lt => lhs.lt(rhs),
            Cmp::Lte => lhs.lte(rhs),
        }
    }
}

/// Build a typed `col > value` / `col < value` predicate from a **string** value.
///
/// The ordering sibling of [`typed_eq_condition`], and it exists for the same reason: the
/// value arrives as a string (out of a URL, a form, or a **pagination cursor**) and the
/// column it is compared against usually is not. Bind the raw string against an `INTEGER`
/// column and SQLite silently coerces it while Postgres refuses — but worse for an
/// inequality than for an equality, because a *string* comparison against a numeric column
/// orders lexicographically: `"10" < "9"`. A keyset paginator built on that skips rows and
/// repeats others, and it does it silently.
///
/// Returns `None` for an unknown column or a value that cannot be coerced. As with
/// `typed_eq_condition`, a `None` obliges the caller to produce NO ROWS — never to drop the
/// predicate (gaps3 #56).
pub fn typed_cmp_condition(
    meta: &ModelMeta,
    col: &str,
    value: &str,
    cmp: Cmp,
) -> Option<Condition> {
    let meta_col = meta.fields.iter().find(|c| c.name == col)?;
    let expr = Expr::col(Alias::new(col));
    macro_rules! go {
        ($v:expr) => {
            match cmp {
                Cmp::Eq => expr.eq($v),
                Cmp::Ne => expr.ne($v),
                Cmp::Gt => expr.gt($v),
                Cmp::Gte => expr.gte($v),
                Cmp::Lt => expr.lt($v),
                Cmp::Lte => expr.lte($v),
            }
        };
    }
    let predicate = match crate::migrate::fk_effective_type(meta_col) {
        SqlType::SmallInt | SqlType::Integer => value.parse::<i32>().ok().map(|v| go!(v)),
        SqlType::BigInt | SqlType::ForeignKey => value.parse::<i64>().ok().map(|v| go!(v)),
        SqlType::Real | SqlType::Double => value.parse::<f64>().ok().map(|v| go!(v)),
        // Booleans and UUIDs have no useful ordering to paginate by: `WHERE is_active > true`
        // is not a page boundary, it is a mistake. Refuse rather than emit nonsense.
        SqlType::Boolean | SqlType::Uuid => None,
        // Text, dates and timestamps all compare correctly as strings in both backends
        // (ISO-8601 is lexicographically ordered — that is the whole reason to store it).
        _ => Some(go!(value.to_string())),
    };
    predicate.map(|p| Condition::all().add(p))
}

/// A half-open time window on a `Timestamptz` column: `col >= start AND col < end`,
/// with either bound optional (`None` leaves that side open).
///
/// The bounds are bound as typed instants (`DateTime<Utc>`), the same value the
/// write path binds when it stores a timestamp (`json_to_sea_value`), never as
/// text. That is what makes the comparison right on both backends: Postgres
/// compares `timestamptz` to `timestamptz`, and SQLite compares two strings
/// produced by the same encoder, so the order is the chronological one whatever
/// sub-second precision either side carries. ([`typed_cmp_condition`] compares a
/// timestamp as the string it was given, which is only correct when that string
/// happens to be in the stored format.)
///
/// Returns `None` when `col` is not a `Timestamptz` column of `meta` (unknown, or
/// of another type). As with [`typed_eq_condition`], a `None` obliges the caller
/// to produce NO ROWS or an error, never to drop the predicate (gaps3 #56). With
/// both bounds `None` the condition is empty and matches every row.
pub fn typed_timestamp_window(
    meta: &ModelMeta,
    col: &str,
    start: Option<chrono::DateTime<chrono::Utc>>,
    end: Option<chrono::DateTime<chrono::Utc>>,
) -> Option<Condition> {
    let meta_col = meta.fields.iter().find(|c| c.name == col)?;
    if !matches!(meta_col.ty, SqlType::Timestamptz) {
        return None;
    }
    let instant = |at: chrono::DateTime<chrono::Utc>| SeaValue::ChronoDateTimeUtc(Some(at));
    let mut window = Condition::all();
    if let Some(start) = start {
        window = window.add(Expr::col(Alias::new(col)).gte(instant(start)));
    }
    if let Some(end) = end {
        window = window.add(Expr::col(Alias::new(col)).lt(instant(end)));
    }
    Some(window)
}

impl<'a> DynQuerySet<'a> {
    /// Start a `SELECT` against the model's table. The column list
    /// defaults to every field in declaration order; restrict it with
    /// `.select_cols(...)` before fetching when you only want a subset.
    pub fn for_meta(meta: &'a ModelMeta) -> Self {
        let select_cols = meta.fields.iter().map(|c| c.name.clone()).collect();
        Self {
            meta,
            where_clauses: Vec::new(),
            order: Vec::new(),
            order_nulls_last: false,
            limit: None,
            offset: None,
            select_cols,
            with_deleted: false,
            only_deleted: false,
            hard_delete: false,
            select_related: Vec::new(),
            allow_privileged: Vec::new(),
            allow_server_cols: Vec::new(),
            allow_private: Vec::new(),
            unredacted: false,
            presealed: false,
            trusted: false,
            revealed: false,
            reveal_cols: Vec::new(),
            extra_selects: Vec::new(),
        }
    }

    /// Unlock specific `#[umbral(private)]` columns for THIS read.
    ///
    /// Private columns are stripped from every JSON read by default — they are not even
    /// SELECTed, so the value never leaves the database. A caller that has established the
    /// requester may see them opts them back in here:
    ///
    /// ```ignore
    /// // staff endpoint: wholesale cost is legitimately visible
    /// DynQuerySet::for_meta(&meta)
    ///     .allow_private(&["cost"])
    ///     .fetch_as_json().await?;
    /// ```
    ///
    /// Per-field and at the call site ON PURPOSE. The verbosity IS the audit trail:
    /// `grep -rn allow_private` yields a complete inventory of every place confidential data
    /// is permitted to leave the process. A per-audience switch ("this whole surface is
    /// trusted") would be one line, and adding a new `private` field later would silently
    /// widen it.
    ///
    /// Cannot unlock a [`crate::orm::FieldSpec::secret`] column — that tier has no unlock,
    /// and naming one here does nothing. Names not on the model are ignored. Accumulates.
    pub fn allow_private(mut self, cols: &[&str]) -> Self {
        self.allow_private
            .extend(cols.iter().map(|c| (*c).to_string()));
        self
    }

    /// Read EVERY column, including `secret` ones. For database dumps only.
    ///
    /// The `secret` tier has no unlock because a client should never receive those bytes.
    /// A database dump is not a client: `dumpdata` must round-trip `password_hash` or a
    /// restore locks every user out of their account, and it must round-trip `Masked<T>`
    /// ciphertext or the encrypted columns come back empty.
    ///
    /// So this exists, and it is named the way it is on purpose — it should be jarring to
    /// read in a request handler, and `grep -rn unredacted_for_backup` should return the
    /// backup code and nothing else. If it ever shows up on a path that answers HTTP, that
    /// is the bug.
    pub fn unredacted_for_backup(mut self) -> Self {
        self.unredacted = true;
        self
    }

    /// The write-side twin of [`Self::unredacted_for_backup`], for RESTORE.
    ///
    /// A `dumpdata` writes each `Masked<T>` column's sealed ciphertext (via
    /// `unredacted_for_backup`). A `loaddata` must store that ciphertext
    /// VERBATIM — sealing it again produces `seal(ciphertext)`, and `reveal()`
    /// then returns the inner ciphertext, not the plaintext: the secret is
    /// silently unrecoverable. This flag tells the insert path the masked
    /// values are already at-rest form. gaps4 #2.
    ///
    /// Named to be jarring in a request handler, exactly like its read twin:
    /// `grep -rn presealed` should return the restore code and nothing else.
    pub fn presealed(mut self) -> Self {
        self.presealed = true;
        self
    }

    /// Skip app-level create/update validation on the write. For a trusted bulk
    /// copy from a CONSISTENT source (the data-transfer engine): the source
    /// already satisfies every constraint, so re-validating is redundant, and
    /// the FK-existence SELECT would wrongly reject a cyclic or not-yet-loaded
    /// reference. Database constraints (NOT NULL, UNIQUE, FK unless deferred)
    /// still apply, so this trusts the *source*, not the caller's payload.
    pub fn trusted(mut self) -> Self {
        self.trusted = true;
        self
    }

    /// Whether a column may appear in serialized output from this queryset.
    ///
    /// The single place the read-side field policy is decided. Every JSON terminal routes
    /// through it, so a new terminal inherits the policy instead of having to remember it —
    /// which is precisely the mistake that let `umbral-graphql` serve password hashes.
    pub(crate) fn may_serialize(&self, col: &Column) -> bool {
        if self.unredacted || self.is_revealed(col) {
            return true;
        }
        if crate::orm::secrets::is_secret_column(col) {
            return false;
        }
        if col.private {
            return self.allow_private.iter().any(|c| c == &col.name);
        }
        true
    }

    /// Whether this column is unlocked by a `revealed()` / `reveal([..])`
    /// call — the authorized-audience switch that includes it in output and
    /// decrypts `Masked<T>`.
    pub(crate) fn is_revealed(&self, col: &Column) -> bool {
        self.revealed || self.reveal_cols.iter().any(|c| c == &col.name)
    }

    /// Reveal hidden columns for a caller the application has ALREADY
    /// authorized: include every `#[umbral(private)]` / `#[umbral(secret)]`
    /// column in the output AND decrypt `Masked<T>` columns to plaintext
    /// (instead of the stored ciphertext).
    ///
    /// This is the read-side "trusted audience" switch. Unlike
    /// [`unredacted_for_backup`](Self::unredacted_for_backup) (which is named
    /// to be jarring because it's for database dumps and emits Masked as
    /// ciphertext), `revealed` is meant for a *request* surface — but ONLY
    /// behind an authorization gate. It is unconditional here (trusted
    /// server-side code); REST and GraphQL call it only when a resource opts
    /// in AND the caller passes the configured permission, so a plaintext
    /// secret never reaches an unauthorized client. `grep -rn revealed` is
    /// the inventory of every reveal path.
    pub fn revealed(mut self) -> Self {
        self.revealed = true;
        self
    }

    /// The per-column form of [`revealed`](Self::revealed): reveal only the
    /// named columns (include them + decrypt `Masked<T>`), leaving every
    /// other hidden column stripped. Accumulates; names not on the model are
    /// ignored. Same authorization contract as `revealed` — callers gate it.
    pub fn reveal(mut self, cols: &[&str]) -> Self {
        self.reveal_cols
            .extend(cols.iter().map(|c| (*c).to_string()));
        self
    }

    /// Post-decode transform applied to one serialized column value: when
    /// [`revealed`](Self::revealed) is set, a `Masked<T>` column's stored
    /// ciphertext is decrypted to plaintext. A decrypt failure (no private
    /// key, corrupt value) leaves the value untouched rather than erroring
    /// the read. No-op for every non-masked column and when not revealing.
    pub(crate) fn reveal_value(&self, col: &Column, v: serde_json::Value) -> serde_json::Value {
        if !self.is_revealed(col) || !crate::orm::write::is_masked_col(col) {
            return v;
        }
        match v.as_str() {
            Some(ct) if !ct.is_empty() => match crate::orm::masked::ambient_open(ct) {
                Ok(plain) => serde_json::Value::String(plain),
                Err(_) => v,
            },
            _ => v,
        }
    }

    /// `select_cols` minus everything this reader may not see. Not selecting the column at
    /// all is strictly better than selecting and then dropping it: the confidential value
    /// never crosses the database boundary, so it cannot be logged, cached, or leaked by a
    /// panic on the way out.
    pub(crate) fn visible_select_cols(&self) -> Vec<String> {
        self.select_cols
            .iter()
            .filter(|name| {
                self.meta
                    .fields
                    .iter()
                    .find(|c| &c.name == *name)
                    .is_none_or(|c| self.may_serialize(c))
            })
            .cloned()
            .collect()
    }

    /// Authorize specific `#[umbral(privileged)]` columns for this write.
    ///
    /// By default the dynamic JSON write path (`insert_json`/`update_json`)
    /// strips every privileged column from the body — the default-DENY guard
    /// against mass-assigning `is_superuser`/`is_staff`/ownership FKs (audit_2
    /// H3). A caller that has verified the requester is allowed to set those
    /// fields (e.g. an admin acting as a superuser) opts them back in here:
    ///
    /// ```ignore
    /// // superuser request: allow the privileged fields through
    /// DynQuerySet::for_meta(&meta)
    ///     .allow_privileged(&["is_superuser", "is_staff"])
    ///     .insert_json(&body).await?;
    /// ```
    ///
    /// Names not present on the model are ignored. Calling this repeatedly
    /// accumulates the allowlist.
    pub fn allow_privileged(mut self, cols: &[&str]) -> Self {
        self.allow_privileged
            .extend(cols.iter().map(|c| c.to_string()));
        self
    }

    /// Explicitly authorize writing server-produced values for named `noform`
    /// (or `noedit`) columns on form writes (e.g. a freshly hashed password on
    /// user create). Empty by default → `noform` columns are stripped and
    /// `noedit` changes are refused inside core even if omitted from `skip`.
    /// Never pass raw client input for these columns.
    pub fn allow_server_columns(mut self, cols: &[&str]) -> Self {
        self.allow_server_cols
            .extend(cols.iter().map(|c| (*c).to_string()));
        self
    }

    /// Restrict the SELECT list to only the named columns (unknown names are
    /// ignored). Useful for GraphQL selection-set column projection
    /// (improvments #6) and REST `?fields=` projection (improvments #4).
    ///
    /// Note: security visibility rules (`secret`, un-unlocked `private`,
    /// `HARD_DENIED_FIELDS`) still apply on top via `visible_select_cols()`.
    pub fn only_cols(mut self, cols: &[&str]) -> Self {
        self.select_cols
            .retain(|c| cols.iter().any(|wanted| wanted == c));
        self
    }

    /// Exclude specific columns from the SELECT list (e.g. REST `.hide()`
    /// columns on the direct JSON fast path, improvments #4).
    pub fn exclude_cols(mut self, cols: &[&str]) -> Self {
        self.select_cols
            .retain(|c| !cols.iter().any(|drop| drop == c));
        self
    }

    /// Include soft-deleted rows for models tagged with
    /// `#[umbral(soft_delete)]`.
    pub fn with_deleted(mut self) -> Self {
        self.with_deleted = true;
        self
    }

    /// Restrict a soft-delete model to only rows whose `deleted_at` is
    /// populated.
    pub fn only_deleted(mut self) -> Self {
        self.only_deleted = true;
        self
    }

    /// Force a real `DELETE` for a soft-delete model.
    pub fn hard_delete(mut self) -> Self {
        self.hard_delete = true;
        self
    }

    /// The caller's predicates plus whatever the ORM adds implicitly.
    ///
    /// **The single clause-composition seam for the dynamic path**, and the twin
    /// of `QuerySet::implicit_predicates` on the typed path. Everything that
    /// builds a statement here goes through this (or one of the two wrappers
    /// below) so admin and REST — which run *entirely* on `DynQuerySet` — cannot
    /// end up with weaker filtering than the typed API. The row-level tenant
    /// scope lands here (`docs/specs/row-level-tenancy.md`); scoping only the
    /// typed QuerySet would be a silent, complete bypass of the admin surface.
    ///
    /// `trashed` selects which soft-delete guard to add:
    /// `None` → follow the queryset's own `with_deleted`/`only_deleted` flags;
    /// `Some(false)` → force "live rows only"; `Some(true)` → force "trashed only".
    fn where_clauses_with(&self, trashed: Option<bool>) -> Vec<Condition> {
        let mut clauses = self.where_clauses.clone();
        if self.meta.soft_delete {
            let want_trashed = match trashed {
                Some(t) => Some(t),
                None if self.only_deleted => Some(true),
                None if !self.with_deleted => Some(false),
                None => None,
            };
            match want_trashed {
                Some(true) => clauses
                    .push(Condition::all().add(Expr::col(Alias::new("deleted_at")).is_not_null())),
                Some(false) => clauses
                    .push(Condition::all().add(Expr::col(Alias::new("deleted_at")).is_null())),
                None => {}
            }
        }
        clauses
    }

    fn effective_where_clauses(&self) -> Vec<Condition> {
        self.where_clauses_with(None)
    }

    fn live_where_clauses(&self) -> Vec<Condition> {
        self.where_clauses_with(Some(false))
    }

    /// Only the trashed rows the caller selected — the restore path. Went
    /// through a raw `self.where_clauses.clone()` before, the one site that
    /// bypassed the seam above.
    fn trashed_where_clauses(&self) -> Vec<Condition> {
        self.where_clauses_with(Some(true))
    }

    /// Restrict the SELECT list to the supplied column names. Names
    /// that don't exist on the model are silently dropped so a stale
    /// `list_display` config can't crash a request.
    pub fn select_cols(mut self, cols: &[String]) -> Self {
        let valid: Vec<String> = cols
            .iter()
            .filter(|n| self.meta.fields.iter().any(|c| &c.name == *n))
            .cloned()
            .collect();
        if !valid.is_empty() {
            self.select_cols = valid;
        }
        self
    }

    /// Expand the named FK columns via a batched `IN (...)` lookup
    /// after the main query — mirrors the typed
    /// `QuerySet::select_related` shape (single-hop and `__`-chained
    /// alike). After this call, every FK field along the chain in
    /// the response JSON renders as the full related-row object
    /// instead of the raw integer id. Query budget is
    /// `1 + len(hops)` per chain regardless of how many parent rows
    /// came back (no N+1) — gap2 #18.
    ///
    /// Names may use either `.` (URL-natural) or `__` (lookup
    /// style) as the hop separator; both normalize to the
    /// same canonical chain internally. Mixed separators in one
    /// token (e.g. `author.profile__org`) are accepted too.
    ///
    /// Names that don't exist on the model OR aren't FK columns at
    /// any hop are silently dropped — the REST plugin's `?include=`
    /// handler does its own up-front validation with a 400 on
    /// unknown names, so stale dynamic includes (e.g. an internal
    /// call site that hardcoded a name that was later renamed) just
    /// skip without crashing the request.
    ///
    /// ```ignore
    /// DynQuerySet::for_meta(&meta)
    ///     .select_related_dyn(&["user".into(), "author.profile".into()])
    ///     .fetch_as_json().await
    /// ```
    pub fn select_related_dyn(mut self, fields: &[String]) -> Self {
        for name in fields {
            let canonical = normalize_sr_token(name);
            if validate_sr_chain(self.meta, &canonical).is_none() {
                continue;
            }
            if !self.select_related.iter().any(|n| n == &canonical) {
                self.select_related.push(canonical);
            }
        }
        self
    }

    /// Read-side accessor for the resolved select_related list.
    /// Used by tests + the REST handler's debug-logging path.
    #[doc(hidden)]
    pub fn select_related_fields(&self) -> &[String] {
        &self.select_related
    }

    /// Add `WHERE (<predicate1> OR <predicate2> OR ...)` for a free-text
    /// term against the model's searchable columns. Per-column predicate
    /// depends on the column's [`SqlType`]:
    ///
    /// | SqlType | Predicate |
    /// |---|---|
    /// | `Text` | `UPPER(col) LIKE '%TERM%'` — case-insensitive substring |
    /// | `SmallInt` / `Integer` / `BigInt` / `ForeignKey` | `col = term` when `term.parse::<i64>().is_ok()` |
    /// | `Real` / `Double` | `col = term` when `term.parse::<f64>().is_ok()` |
    /// | `Boolean` | `col = term` when `term` parses as `true` / `false` |
    /// | everything else (Date, Time, Uuid, Json, Bytes, Array, …) | skipped |
    ///
    /// `fields` controls which columns participate:
    ///
    /// - **Non-empty:** restricted to the named columns. Names that
    ///   don't exist on the model are silently dropped.
    /// - **Empty:** every column on the model is a candidate; the
    ///   per-type table above decides which actually contribute. This
    ///   is the "no `search_fields` configured" default behaviour.
    ///
    /// Empty `term` (after trimming) is always a no-op. If the column
    /// A non-empty term that can match none of the candidate columns
    /// (e.g. `term = "abc"` when every searched column is numeric) matches
    /// NO rows ([`never_matches`]), never all of them (gaps8 #70). An
    /// empty term is still a no-op.
    pub fn search(mut self, fields: &[String], term: &str) -> Self {
        let term = term.trim();
        if term.is_empty() {
            return self;
        }
        let (cond, added) = self.search_condition(fields, term);
        if added > 0 {
            self.where_clauses.push(cond);
        } else {
            self.where_clauses.push(never_matches());
        }
        self
    }

    /// One search box over several kinds of match: the [`search`](Self::search)
    /// predicates on `fields`, OR any of `matches`. For a search whose term
    /// names things in OTHER tables (an actor's name resolved to user ids, a
    /// model's label resolved to table names, a record's label resolved to
    /// primary keys of its own table), the caller resolves those first and
    /// passes the keys here, so the whole box is one `OR` group inside the
    /// query's `AND`s.
    ///
    /// Unlike `search`, a term that can match nothing (no predicate from
    /// `fields`, every match empty or naming an unknown column) makes the
    /// queryset match NOTHING: a search box that found nothing must show no
    /// rows, never every row. An empty `term` is still a no-op.
    pub fn search_or_in(
        mut self,
        fields: &[String],
        term: &str,
        matches: &[SearchMatch<'_>],
    ) -> Self {
        let term = term.trim();
        if term.is_empty() {
            return self;
        }
        let (mut cond, mut added) = if fields.is_empty() {
            (Condition::any(), 0)
        } else {
            self.search_condition(fields, term)
        };
        let known = |col: &str| self.meta.fields.iter().any(|c| c.name == col);
        for m in matches {
            match *m {
                SearchMatch::In { column, values } => {
                    if values.is_empty() || !known(column) {
                        continue;
                    }
                    cond = cond.add(Expr::col(Alias::new(column)).is_in(values.iter().cloned()));
                }
                SearchMatch::InWhere {
                    column,
                    values,
                    scope_column,
                    scope_value,
                } => {
                    if values.is_empty() || !known(column) || !known(scope_column) {
                        continue;
                    }
                    cond = cond.add(
                        Condition::all()
                            .add(Expr::col(Alias::new(scope_column)).eq(scope_value))
                            .add(Expr::col(Alias::new(column)).is_in(values.iter().cloned())),
                    );
                }
            }
            added += 1;
        }
        if added == 0 {
            cond = never_matches();
        }
        self.where_clauses.push(cond);
        self
    }

    /// The `OR` group [`search`](Self::search) appends, and how many predicates it holds.
    fn search_condition(&self, fields: &[String], term: &str) -> (Condition, usize) {
        let restricted = !fields.is_empty();
        let as_int = term.parse::<i64>().ok();
        let as_float = term.parse::<f64>().ok();
        let as_bool = match term.to_ascii_lowercase().as_str() {
            "true" => Some(true),
            "false" => Some(false),
            _ => None,
        };
        // Escape LIKE wildcards in the user's term so `%`/`_` are matched
        // literally, not as wildcards (ORM-1). Paired with `.escape('\\')`.
        let like_pat = format!("%{}%", crate::orm::escape_like_literal(term)).to_uppercase();

        let mut cond = Condition::any();
        let mut added = 0;
        for col in &self.meta.fields {
            if restricted && !fields.iter().any(|f| f == &col.name) {
                continue;
            }
            let predicate: Option<sea_query::SimpleExpr> = match col.ty {
                SqlType::Text => Some(
                    Expr::expr(Func::upper(Expr::col(Alias::new(&col.name))))
                        .like(sea_query::LikeExpr::new(like_pat.clone()).escape('\\')),
                ),
                SqlType::SmallInt | SqlType::Integer | SqlType::BigInt | SqlType::ForeignKey => {
                    as_int.map(|n| Expr::col(Alias::new(&col.name)).eq(n))
                }
                SqlType::Real | SqlType::Double => {
                    as_float.map(|n| Expr::col(Alias::new(&col.name)).eq(n))
                }
                SqlType::Boolean => as_bool.map(|b| Expr::col(Alias::new(&col.name)).eq(b)),
                _ => None,
            };
            if let Some(p) = predicate {
                cond = cond.add(p);
                added += 1;
            }
        }
        (cond, added)
    }

    /// Splice an externally-built `sea_query::Condition` into the
    /// accumulated WHERE clauses. Used by callers that need lookups
    /// the typed builder methods don't cover (e.g. umbral-rest's
    /// query-string filter parser produces a `Condition` per
    /// `field__lookup=value` triple and feeds it in here).
    pub fn filter_condition(mut self, cond: sea_query::Condition) -> Self {
        self.where_clauses.push(cond);
        self
    }

    /// Add `WHERE <col> IN (?, ?, ...)` for an i64 column (PK / FK).
    /// Empty `vals` is a no-op; unknown columns are silently dropped.
    pub fn filter_in_i64(mut self, col: &str, vals: &[i64]) -> Self {
        if vals.is_empty() || !self.meta.fields.iter().any(|c| c.name == col) {
            return self;
        }
        let cond = Condition::all().add(Expr::col(Alias::new(col)).is_in(vals.iter().copied()));
        self.where_clauses.push(cond);
        self
    }

    /// Filter to the single row whose primary key equals `pk_value`, coercing
    /// the JSON scalar to the pk column's SQL type. Used by the materialized-
    /// field write-back (gaps6 #7), which knows the affected pk only as JSON.
    /// If the model has no single-column pk, or the value can't be coerced, the
    /// filter matches nothing — the write-back safely no-ops rather than
    /// touching every row.
    pub fn filter_pk_eq(self, pk_value: &serde_json::Value) -> Self {
        let Some(pk) = self.meta.pk_column() else {
            return self.filter_condition(Condition::all().add(Expr::val(1).eq(0)));
        };
        match json_to_sea_value(pk.ty, pk_value, false, &pk.name, None) {
            Ok(v) => {
                self.filter_condition(Condition::all().add(Expr::col(Alias::new(&pk.name)).eq(v)))
            }
            Err(_) => self.filter_condition(Condition::all().add(Expr::val(1).eq(0))),
        }
    }

    /// Filter the parent set down to rows that have an M2M link to at
    /// least one of `child_ids` through the named M2M field. Emits:
    ///
    /// ```sql
    /// WHERE <pk> IN (
    ///     SELECT parent_id FROM <parent_table>_<field_name>
    ///     WHERE child_id IN (?, ?, ...)
    /// )
    /// ```
    ///
    /// The junction table name follows the framework's
    /// `{parent_table}_{field_name}` convention (same as
    /// `set_junction_dynamic` and the migration emitter use). Returns
    /// `self` unchanged when:
    ///   - `child_ids` is empty,
    ///   - no M2M relation with that `field_name` exists on the model,
    ///   - the parent model has no PK column,
    ///   - every value in `child_ids` fails to parse as `i64`
    ///     (M2M PKs are i64 at v1 across the framework).
    ///
    /// Use case: admin filter for "products with tag 1 OR tag 2 OR
    /// tag 3" — call once with all three child ids; the IN subquery
    /// is one round-trip regardless of selection count.
    pub fn filter_m2m_contains_any(mut self, field_name: &str, child_ids: &[String]) -> Self {
        if child_ids.is_empty() {
            return self;
        }
        let Some(rel) = self
            .meta
            .m2m_relations
            .iter()
            .find(|r| r.field_name == field_name)
        else {
            return self;
        };
        let Some(pk_col) = self.meta.pk_column() else {
            return self;
        };
        // PK lift Pass B: bind child ids per the M2M target's PK
        // type, not always i64. Pre-fix, `permissions_permission`
        // (whose PK is the `codename` String column) couldn't be
        // filtered via this method because every string id parsed
        // as `i64::Err` and got dropped. The junction table's
        // `child_id` column type matches the target's PK type at
        // DDL emission, so binding correctly here keeps SQLite +
        // Postgres affinity happy.
        // PK lift Pass E: cached lookup. Previously cloned the full
        // model registry per `filter_m2m_contains_any` call.
        let target_pk_ty = crate::migrate::pk_meta_for_table(&rel.target_table)
            .map(|(_, ty)| ty)
            .unwrap_or(SqlType::BigInt);
        let junction_table = format!("{}_{}", self.meta.table, rel.field_name);
        let child_id_expr = Expr::col(Alias::new("child_id"));
        let in_clause: sea_query::SimpleExpr = match target_pk_ty {
            SqlType::Text | SqlType::Uuid => {
                // String / UUID PK: bind raw strings. Empty / all-
                // whitespace tokens drop out (no realistic PK is
                // blank); everything else goes in verbatim.
                let bound: Vec<String> = child_ids
                    .iter()
                    .filter_map(|s| {
                        let s = s.trim();
                        if s.is_empty() {
                            None
                        } else {
                            Some(s.to_string())
                        }
                    })
                    .collect();
                if bound.is_empty() {
                    return self.fail_closed();
                }
                child_id_expr.is_in(bound)
            }
            _ => {
                // Integer-PK target (default): parse to i64. Same
                // behaviour as pre-fix; this arm matches the
                // pre-existing semantics for every shipped model.
                let parsed: Vec<i64> = child_ids.iter().filter_map(|s| s.parse().ok()).collect();
                if parsed.is_empty() {
                    return self.fail_closed();
                }
                child_id_expr.is_in(parsed)
            }
        };
        let subq = Query::select()
            .column(Alias::new("parent_id"))
            .from(crate::db::router::schema_qualified_table(&junction_table))
            .and_where(in_clause)
            .to_owned();
        let cond =
            Condition::all().add(Expr::col(Alias::new(pk_col.name.clone())).in_subquery(subq));
        self.where_clauses.push(cond);
        self
    }

    /// Add `WHERE <col> IN (?, ?, ...)` for any column. Each value is
    /// parsed against the column's [`SqlType`] (same coercion as
    /// [`Self::filter_eq_string`]) so SQLite's affinity rules see the
    /// right operand type. Values that fail to parse are dropped from
    /// the IN list. Empty `vals` (or all-unparseable) is a no-op;
    /// unknown columns are silently dropped.
    ///
    /// Single-value calls degenerate to `<col> = ?` via sea-query's
    /// `is_in` lowering — callers can use this for both the "one
    /// selection" and "multi-selection" filter paths and get the
    /// natural SQL in each case.
    /// Push a predicate no row satisfies and return — the fail-CLOSED answer.
    ///
    /// gaps4 #7: a multi-value filter whose values were SUPPLIED but all failed
    /// coercion must match zero rows, not drop the predicate. Dropping it turns
    /// "delete rows 999999" (all garbage ids) into "delete every row" — the
    /// admin bulk-delete/restore/hard-delete paths run `.delete()` on exactly
    /// this queryset. The single-value `filter_eq_string` already fails closed
    /// (gaps3 #56); this is its multi-value twin.
    fn fail_closed(mut self) -> Self {
        self.where_clauses.push(never_matches());
        self
    }

    pub fn filter_in_strings(mut self, col: &str, vals: &[String]) -> Self {
        let Some(meta_col) = self.meta.fields.iter().find(|c| c.name == col) else {
            return self;
        };
        if vals.is_empty() {
            return self;
        }
        let expr = Expr::col(Alias::new(col));
        // Coerce each string value to the column's native type so the
        // bind kind matches and SQLite's STRICT mode (and Postgres's
        // type system) accepts the parameter. `fk_effective_type` resolves
        // a ForeignKey to its target's PK type, so an FK to a String/Uuid
        // target binds the raw string (via the `_` arm) instead of being
        // parsed as i64 and dropped.
        let cond = match crate::migrate::fk_effective_type(meta_col) {
            SqlType::SmallInt | SqlType::Integer => {
                let parsed: Vec<i32> = vals.iter().filter_map(|s| s.parse().ok()).collect();
                if parsed.is_empty() {
                    return self.fail_closed();
                }
                Condition::all().add(expr.is_in(parsed))
            }
            SqlType::BigInt | SqlType::ForeignKey => {
                let parsed: Vec<i64> = vals.iter().filter_map(|s| s.parse().ok()).collect();
                if parsed.is_empty() {
                    return self.fail_closed();
                }
                Condition::all().add(expr.is_in(parsed))
            }
            SqlType::Real | SqlType::Double => {
                let parsed: Vec<f64> = vals.iter().filter_map(|s| s.parse().ok()).collect();
                if parsed.is_empty() {
                    return self.fail_closed();
                }
                Condition::all().add(expr.is_in(parsed))
            }
            SqlType::Boolean => {
                let parsed: Vec<bool> = vals
                    .iter()
                    .map(|s| matches!(s.as_str(), "true" | "on" | "1"))
                    .collect();
                Condition::all().add(expr.is_in(parsed))
            }
            // UUIDs are stored as BLOB in SQLite (sqlx Encode<Sqlite> for Uuid
            // uses .as_bytes()). Binding them as strings would miss every row.
            // Parse each submitted string into a Uuid and pass the typed vec so
            // sea-query-binder emits blob binds that match the stored values.
            SqlType::Uuid => {
                let parsed: Vec<uuid::Uuid> = vals
                    .iter()
                    .filter_map(|s| uuid::Uuid::parse_str(s).ok())
                    .collect();
                if parsed.is_empty() {
                    return self.fail_closed();
                }
                Condition::all().add(expr.is_in(parsed))
            }
            _ => Condition::all().add(expr.is_in(vals.iter().map(|s| s.to_string()))),
        };
        self.where_clauses.push(cond);
        self
    }

    /// Add `WHERE <col> = <value>` where the value is parsed against
    /// the column's `SqlType` so SQLite's affinity rules see the right
    /// operand type.
    pub fn filter_eq_string(mut self, col: &str, value: &str) -> Self {
        // gaps3 #56 — FAIL CLOSED. When the value cannot be coerced to the column's type
        // (`"abc"` against a BigInt pk) or the column does not exist, this adds a
        // predicate that matches NOTHING.
        //
        // It used to add nothing at all, which is not the same thing and is not even
        // close: a dropped predicate does not narrow the query, it WIDENS it to the whole
        // table. The commonest caller is a by-primary-key lookup, so
        //
        //     DynQuerySet::for_meta(&model).filter_eq_string("id", "abc").delete()
        //
        // lowered to `DELETE FROM widget` with no WHERE — reachable from a plain
        // `DELETE /api/widget/abc` against any model with an integer pk. Reads returned
        // an arbitrary row instead of none; updates rewrote every row.
        //
        // A filter that cannot be honoured means NO ROWS. Never all of them.
        match typed_eq_condition(self.meta, col, value) {
            Some(cond) => self.where_clauses.push(cond),
            None => self.where_clauses.push(never_matches()),
        }
        self
    }

    /// Add `WHERE <col> IS NULL`.
    ///
    /// Fails closed like [`Self::filter_eq_string`] (gaps3 #56): a column the
    /// model does not have adds a predicate that matches NOTHING, never one that
    /// is dropped, because a dropped predicate widens the query to the whole table
    /// (and a `delete()` after it to every row). A column that can never be null
    /// matches nothing too, which is just what `IS NULL` means there.
    pub fn filter_is_null(mut self, col: &str) -> Self {
        if self.meta.fields.iter().any(|c| c.name == col) {
            self.where_clauses
                .push(Condition::all().add(Expr::col(Alias::new(col)).is_null()));
        } else {
            self.where_clauses.push(never_matches());
        }
        self
    }

    /// Project an extra computed SQL expression as `<expr> AS "<alias>"`
    /// (gaps8 #1 — e.g. correlated aggregate subqueries for REST annotations).
    /// The alias is decoded into each row's JSON map by `fetch_as_json` and
    /// is also accepted by [`Self::order_by_col`].
    pub fn annotate_expr(mut self, alias: impl Into<String>, expr: sea_query::SimpleExpr) -> Self {
        self.extra_selects.push((alias.into(), expr));
        self
    }

    /// Add `ORDER BY <col> ASC|DESC`. Unknown columns (not on the model and
    /// not declared via [`Self::annotate_expr`]) are silently dropped.
    /// Multiple calls append (sea-query semantics).
    pub fn order_by_col(mut self, col: &str, descending: bool) -> Self {
        if self.meta.fields.iter().any(|c| c.name == col)
            || self.extra_selects.iter().any(|(a, _)| a == col)
        {
            self.order.push((col.to_string(), descending));
        }
        self
    }

    /// Sort NULL values last across both SQLite and Postgres for all
    /// `order_by_col` clauses on this query (used by cursor pagination so
    /// NULL sort keys sit at a deterministic end on both backends, gaps7 #62).
    pub fn order_nulls_last(mut self) -> Self {
        self.order_nulls_last = true;
        self
    }

    /// Set `LIMIT`.
    pub fn limit(mut self, n: u64) -> Self {
        self.limit = Some(n);
        self
    }

    /// Set `OFFSET`.
    pub fn offset(mut self, n: u64) -> Self {
        self.offset = Some(n);
        self
    }

    /// Terminal: `SELECT COUNT(*)` with the accumulated WHERE
    /// clauses. ORDER BY / LIMIT / OFFSET are dropped (irrelevant
    /// to a count).
    /// Terminal: does *any* row match the accumulated WHERE?
    ///
    /// `SELECT 1 ... LIMIT 1` — it stops at the first hit rather than counting every
    /// match. The typed `QuerySet` has had this since M1; the dynamic path (which is
    /// what the admin and REST run on) did not, so callers reached for `count() > 0`
    /// and paid for a full aggregate to answer a yes/no question. The commonest caller
    /// is "does the parent row exist" on a nested route, which runs on every single
    /// request to that endpoint.
    pub async fn exists(self) -> Result<bool, DynError> {
        let mut q = Query::select();
        q.from(crate::db::router::schema_qualified_table(&self.meta.table));
        q.expr(Expr::val(1));
        let where_clauses = self.effective_where_clauses();
        for cond in &where_clauses {
            q.cond_where(cond.clone());
        }
        q.limit(1);

        match resolve_pool_dyn(self.meta, crate::db::RouteOp::Read) {
            DbPool::Sqlite(pool) => {
                let (sql, values) = q.build_sqlx(SqliteQueryBuilder);
                let row = sqlx::query_with(sqlx::AssertSqlSafe(sql.as_str()), values)
                    .fetch_optional(&pool)
                    .await?;
                Ok(row.is_some())
            }
            DbPool::Postgres(pool) => {
                let (sql, values) = q.build_sqlx(PostgresQueryBuilder);
                let row = sqlx::query_with(sqlx::AssertSqlSafe(sql), values)
                    .fetch_optional(&pool)
                    .await?;
                Ok(row.is_some())
            }
        }
    }

    pub async fn count(self) -> Result<i64, DynError> {
        let mut q = Query::select();
        q.from(crate::db::router::schema_qualified_table(&self.meta.table));
        q.expr(Func::count(Expr::col(Asterisk)));
        let where_clauses = self.effective_where_clauses();
        for cond in &where_clauses {
            q.cond_where(cond.clone());
        }

        match resolve_pool_dyn(self.meta, crate::db::RouteOp::Read) {
            DbPool::Sqlite(pool) => {
                let (sql, values) = q.build_sqlx(SqliteQueryBuilder);
                let row = sqlx::query_with(sqlx::AssertSqlSafe(sql.as_str()), values)
                    .fetch_one(&pool)
                    .await?;
                Ok(row.try_get::<i64, _>(0)?)
            }
            DbPool::Postgres(pool) => {
                let (sql, values) = q.build_sqlx(PostgresQueryBuilder);
                let row = sqlx::query_with(sqlx::AssertSqlSafe(sql), values)
                    .fetch_one(&pool)
                    .await?;
                Ok(row.try_get::<i64, _>(0)?)
            }
        }
    }

    /// Terminal: `SELECT DISTINCT <col>` with the accumulated WHERE.
    /// Returns each value as a string (via [`decode_to_string`]). LIMIT
    /// is honoured; ORDER BY isn't (DISTINCT ordering is whatever the
    /// underlying scan yields). Unknown column → empty result.
    pub async fn fetch_distinct_strings(self, col: &str) -> Result<Vec<String>, DynError> {
        let Some(col_meta) = self.meta.fields.iter().find(|c| c.name == col) else {
            return Ok(Vec::new());
        };
        if !self.may_serialize(col_meta) {
            return Ok(Vec::new());
        }
        let mut q = Query::select();
        q.distinct();
        q.from(crate::db::router::schema_qualified_table(&self.meta.table));
        // `DISTINCT` over an xml column is a database error (xml has no equality
        // operator), so the cast matters here beyond the decode.
        push_dyn_column(&mut q, &self.meta.fields, col);
        let where_clauses = self.effective_where_clauses();
        for cond in &where_clauses {
            q.cond_where(cond.clone());
        }
        if let Some(n) = self.limit {
            q.limit(n);
        }

        match resolve_pool_dyn(self.meta, crate::db::RouteOp::Read) {
            DbPool::Sqlite(pool) => {
                let (sql, values) = q.build_sqlx(SqliteQueryBuilder);
                let rows = sqlx::query_with(sqlx::AssertSqlSafe(sql.as_str()), values)
                    .fetch_all(&pool)
                    .await?;
                let mut out = Vec::with_capacity(rows.len());
                for row in rows {
                    out.push(decode_to_string(&row, col_meta)?);
                }
                Ok(out)
            }
            DbPool::Postgres(pool) => {
                let (sql, values) = q.build_sqlx(PostgresQueryBuilder);
                let rows = sqlx::query_with(sqlx::AssertSqlSafe(sql), values)
                    .fetch_all(&pool)
                    .await?;
                let mut out = Vec::with_capacity(rows.len());
                for row in rows {
                    out.push(decode_pg_to_string(&row, col_meta)?);
                }
                Ok(out)
            }
        }
    }

    /// Terminal: `DELETE FROM <table>` with the accumulated WHERE.
    /// Returns the number of rows affected.
    ///
    /// gaps #77: pre-collects the affected PKs (one extra SELECT per
    /// call) before the DELETE so `bulk_post_delete:<table>` can fire
    /// with the actual row ids. Subscribers that need to invalidate
    /// caches / write audit-log rows / sync a search index get the
    /// list of PKs that just left the table, not just a row count.
    /// features #73 — refuse a write against a model backed by a database VIEW.
    ///
    /// This is the DYNAMIC path, which is what the admin and REST actually run on.
    /// Guarding only the typed path would leave the framework's own surfaces able to
    /// POST to a view and get back a driver-level error that names neither the model
    /// nor the reason — a hole in exactly the place a user is most likely to find it.
    fn ensure_writable(&self) -> Result<(), crate::orm::write::WriteError> {
        if self.meta.view.is_some() {
            return Err(crate::orm::write::WriteError::ReadOnlyView {
                table: self.meta.table.clone(),
            });
        }
        Ok(())
    }

    pub async fn delete(self) -> Result<u64, DynError> {
        self.ensure_writable()?;
        if self.meta.soft_delete && !self.hard_delete {
            return self.soft_delete_update().await;
        }
        let where_clauses = self.effective_where_clauses();
        // gaps3 #54: once the DELETE runs the row is gone — the pre-image IS the
        // record. Snapshot before, not after.
        let audit_before = if self.meta.audited {
            audit_before_image(self.meta, &where_clauses).await?
        } else {
            Vec::new()
        };

        // gaps6 #14: this is the DYNAMIC path REST/admin actually run on.
        // Before this, it fired ONLY `bulk_post_delete:<table>` — never a
        // per-row `post_delete`, so a media_invalidate_on / SignalsPlugin
        // subscriber never saw a delete made through REST or the admin.
        // Gated on `has_subscribers`: unsubscribed stays on the cheap
        // pre-select-PKs-then-DELETE path below; subscribed pays for
        // `DELETE ... RETURNING *` instead so the payload carries full rows.
        let has_sub = self.meta.pk_column().is_some()
            && crate::signals::has_subscribers(&format!("post_delete:{}", self.meta.table));

        // Pre-collect the affected PKs only on the unsubscribed path; the
        // subscribed path gets PKs (and every other column) back from
        // RETURNING * below instead.
        let parent_pks: Vec<serde_json::Value> = if has_sub {
            Vec::new()
        } else {
            match self.meta.pk_column() {
                Some(pk_col) => collect_parent_pks(self.meta, pk_col, &where_clauses)
                    .await
                    .unwrap_or_default(),
                None => Vec::new(),
            }
        };

        let mut q = Query::delete();
        q.from_table(crate::db::router::schema_qualified_table(&self.meta.table));
        for cond in &where_clauses {
            q.cond_where(cond.clone());
        }
        if has_sub {
            // gaps8 #71: the returned rows are decoded as text, so an xml / ltree / bit
            // varying column is returned as `CAST(.. AS text)`. Any other model keeps
            // `RETURNING *`.
            match crate::orm::write::returning_with_text_casts(
                self.meta.fields.iter().map(|c| (c.name.as_str(), c.ty)),
            ) {
                Some(clause) => {
                    q.returning(clause);
                }
                None => {
                    q.returning_all();
                }
            }
        }

        let (rows_affected, full_rows) =
            match resolve_pool_dyn(self.meta, crate::db::RouteOp::Write) {
                DbPool::Sqlite(pool) => {
                    let (sql, values) = q.build_sqlx(SqliteQueryBuilder);
                    if has_sub {
                        let rows = sqlx::query_with(sqlx::AssertSqlSafe(sql.as_str()), values)
                            .fetch_all(&pool)
                            .await?;
                        let full: Vec<serde_json::Value> = rows
                            .iter()
                            .map(|r| row_to_full_json(self.meta, r, decode_to_json))
                            .collect::<Result<_, _>>()?;
                        (full.len() as u64, full)
                    } else {
                        let res = sqlx::query_with(sqlx::AssertSqlSafe(sql.as_str()), values)
                            .execute(&pool)
                            .await?;
                        (res.rows_affected(), Vec::new())
                    }
                }
                DbPool::Postgres(pool) => {
                    let (sql, values) = q.build_sqlx(PostgresQueryBuilder);
                    if has_sub {
                        let rows = sqlx::query_with(sqlx::AssertSqlSafe(sql.as_str()), values)
                            .fetch_all(&pool)
                            .await?;
                        let full: Vec<serde_json::Value> = rows
                            .iter()
                            .map(|r| row_to_full_json(self.meta, r, decode_pg_to_json))
                            .collect::<Result<_, _>>()?;
                        (full.len() as u64, full)
                    } else {
                        let res = sqlx::query_with(sqlx::AssertSqlSafe(sql), values)
                            .execute(&pool)
                            .await?;
                        (res.rows_affected(), Vec::new())
                    }
                }
            };

        // Per-row `post_delete:<table>` — full row, only when subscribed.
        // gaps6 #14 follow-up (CRITICAL): strip `meta.signal_skip_fields`
        // (the dynamic-path mirror of `Model::SIGNAL_SKIP_FIELDS`) before
        // emitting — otherwise a secret/PII column (e.g.
        // `AuthUser.password_hash`) leaks to every `post_delete:<table>`
        // subscriber, including `RealtimePlugin` → WebSocket clients.
        if has_sub {
            for row in &full_rows {
                let mut row = row.clone();
                if let serde_json::Value::Object(map) = &mut row {
                    for f in &self.meta.signal_skip_fields {
                        map.remove(f);
                    }
                    for col in &self.meta.fields {
                        if crate::orm::secrets::is_secret_column(col) {
                            map.remove(&col.name);
                        }
                    }
                }
                crate::signals::emit_post_delete_by_table(&self.meta.table, row).await;
            }
        }

        // gaps #77: emit `bulk_post_delete:<table>` with the PKs (from the
        // pre-select on the cheap path, or lifted out of the full rows on
        // the subscribed path). Fires even when zero rows matched —
        // matches the typed bulk-delete convention (subscribers that
        // want to skip empty events filter in their handler).
        let bulk_ids = if has_sub {
            match self.meta.pk_column() {
                Some(pk_col) => full_rows
                    .iter()
                    .map(|r| {
                        r.get(&pk_col.name)
                            .cloned()
                            .unwrap_or(serde_json::Value::Null)
                    })
                    .collect(),
                None => Vec::new(),
            }
        } else {
            parent_pks
        };
        crate::signals::emit_bulk_post_delete_by_table(&self.meta.table, bulk_ids).await;
        if self.meta.audited {
            let pairs = audit_pairs(self.meta, audit_before, Vec::new());
            crate::orm::audit::record_many(self.meta, crate::orm::audit::DELETE, pairs).await;
        }
        Ok(rows_affected)
    }

    async fn soft_delete_update(self) -> Result<u64, DynError> {
        let where_clauses = self.live_where_clauses();
        // gaps3 #54: a soft delete is an UPDATE on the wire, but it is a DELETE to
        // anyone reading the log. Record it as one, or the audit trail will not
        // say what a human means by "deleted".
        let audit_before = if self.meta.audited {
            audit_before_image(self.meta, &where_clauses).await?
        } else {
            Vec::new()
        };
        let parent_pks: Vec<serde_json::Value> = match self.meta.pk_column() {
            Some(pk_col) => collect_parent_pks(self.meta, pk_col, &where_clauses)
                .await
                .unwrap_or_default(),
            None => Vec::new(),
        };

        // One instant for the whole cascade: parent, children, grandchildren all
        // get this exact `deleted_at`, which is what lets `restore()` later undo
        // precisely this cascade and leave independently-trashed rows alone.
        let at = chrono::Utc::now();
        let meta = self.meta.clone();
        let clauses = where_clauses.clone();

        // Parent + cascade in ONE transaction — a half-applied cascade would be
        // its own corruption bug (gaps3 #53).
        let rows_affected = crate::db::transaction(move |tx| {
            Box::pin(async move {
                // Cascade FIRST: the child selector reads the parent's live-rows
                // predicate, which stops matching the moment the parent is stamped.
                if let Some(pk) = meta.pk_column() {
                    let mut sel = Query::select();
                    sel.column(Alias::new(&pk.name))
                        .from(crate::db::router::schema_qualified_table(&meta.table));
                    for cond in &clauses {
                        sel.cond_where(cond.clone());
                    }
                    let mut c = crate::orm::soft_delete_cascade::CascadeConn::from_tx(tx);
                    crate::orm::soft_delete_cascade::cascade_soft_delete(&mut c, &meta, sel, at)
                        .await?;
                }

                let mut q = Query::update();
                q.table(crate::db::router::schema_qualified_table(&meta.table));
                q.value(
                    Alias::new("deleted_at"),
                    sea_query::Value::ChronoDateTimeUtc(Some(at)),
                );
                for cond in &clauses {
                    q.cond_where(cond.clone());
                }
                let affected = match tx.backend_name() {
                    "sqlite" => {
                        let (sql, values) = q.build_sqlx(SqliteQueryBuilder);
                        let inner = tx.as_sqlite_mut().expect("sqlite backend_name");
                        sqlx::query_with(sqlx::AssertSqlSafe(sql.as_str()), values)
                            .execute(&mut **inner)
                            .await?
                            .rows_affected()
                    }
                    _ => {
                        let (sql, values) = q.build_sqlx(PostgresQueryBuilder);
                        let inner = tx.as_pg_mut().expect("postgres backend_name");
                        sqlx::query_with(sqlx::AssertSqlSafe(sql), values)
                            .execute(&mut **inner)
                            .await?
                            .rows_affected()
                    }
                };
                Ok::<u64, sqlx::Error>(affected)
            })
        })
        .await?;

        crate::signals::emit_bulk_post_delete_by_table(&self.meta.table, parent_pks).await;
        if self.meta.audited {
            let pairs = audit_pairs(self.meta, audit_before, Vec::new());
            crate::orm::audit::record_many(self.meta, crate::orm::audit::DELETE, pairs).await;
        }
        Ok(rows_affected)
    }

    /// Terminal: undo a soft-delete — `UPDATE <table> SET deleted_at =
    /// NULL` for the rows matching the accumulated WHERE that are
    /// currently soft-deleted (`deleted_at IS NOT NULL`). Returns the
    /// number of rows restored. A no-op (0 rows) on a model that isn't
    /// tagged `soft_delete`, since there is no `deleted_at` column to
    /// clear — the caller should gate on `meta.soft_delete` first.
    ///
    /// This is the inverse of [`Self::delete`] on a soft-delete model:
    /// `delete()` stamps `deleted_at = now()`, `restore()` clears it.
    /// The admin's "Restore selected" trash action drives this.
    pub async fn restore(self) -> Result<u64, DynError> {
        if !self.meta.soft_delete {
            return Ok(0);
        }
        // Restrict to the rows the caller selected AND that are
        // actually trashed — restoring a live row is a no-op but
        // narrowing here keeps the affected-count honest.
        let where_clauses = self.trashed_where_clauses();

        let parent_pks: Vec<serde_json::Value> = match self.meta.pk_column() {
            Some(pk_col) => collect_parent_pks(self.meta, pk_col, &where_clauses)
                .await
                .unwrap_or_default(),
            None => Vec::new(),
        };

        let meta = self.meta.clone();
        let clauses = where_clauses.clone();

        let rows_affected = crate::db::transaction(move |tx| {
            Box::pin(async move {
                // Undo each cascade against ITS OWN deletion instant. Restoring
                // three parents trashed on three different days undoes three
                // distinct cascades — and a child trashed independently carries a
                // different timestamp, so it is left trashed, as the user meant.
                // Runs BEFORE the parent is cleared: descendants are located
                // through the parent's still-present `deleted_at` (gaps3 #53).
                let ats = {
                    let mut c = crate::orm::soft_delete_cascade::CascadeConn::from_tx(tx);
                    crate::orm::soft_delete_cascade::deleted_at_values(&mut c, &meta, &clauses)
                        .await?
                };
                for at in ats {
                    if let Some(sel) =
                        crate::orm::soft_delete_cascade::selector_at(&meta, &clauses, at)
                    {
                        let mut c = crate::orm::soft_delete_cascade::CascadeConn::from_tx(tx);
                        crate::orm::soft_delete_cascade::cascade_restore(&mut c, &meta, sel, at)
                            .await?;
                    }
                }

                let mut q = Query::update();
                q.table(crate::db::router::schema_qualified_table(&meta.table));
                q.value(
                    Alias::new("deleted_at"),
                    sea_query::Value::ChronoDateTimeUtc(None),
                );
                for cond in &clauses {
                    q.cond_where(cond.clone());
                }
                let affected = match tx.backend_name() {
                    "sqlite" => {
                        let (sql, values) = q.build_sqlx(SqliteQueryBuilder);
                        let inner = tx.as_sqlite_mut().expect("sqlite backend_name");
                        sqlx::query_with(sqlx::AssertSqlSafe(sql.as_str()), values)
                            .execute(&mut **inner)
                            .await?
                            .rows_affected()
                    }
                    _ => {
                        let (sql, values) = q.build_sqlx(PostgresQueryBuilder);
                        let inner = tx.as_pg_mut().expect("postgres backend_name");
                        sqlx::query_with(sqlx::AssertSqlSafe(sql), values)
                            .execute(&mut **inner)
                            .await?
                            .rows_affected()
                    }
                };
                Ok::<u64, sqlx::Error>(affected)
            })
        })
        .await?;

        // Restoring a row is a "save" from the data model's POV — the
        // row re-enters the live set — so emit the bulk-post-save
        // signal, mirroring how soft-delete emits bulk-post-delete.
        crate::signals::emit_bulk_post_save_by_table(&self.meta.table, parent_pks, false).await;
        Ok(rows_affected)
    }

    /// Terminal: `UPDATE <table> SET <col> = <value>` with the
    /// accumulated WHERE. The value is parsed against the column's
    /// `SqlType` so SQLite affinity sees the right operand. Returns
    /// the number of rows affected. Unknown column → 0 rows.
    pub async fn update_one(self, col: &str, value: &str) -> Result<u64, DynError> {
        self.ensure_writable()?;
        let Some(col_meta) = self.meta.fields.iter().find(|c| c.name == col) else {
            return Ok(0);
        };
        // gaps4 #1: default-deny the write-safety flags every OTHER dynamic write
        // terminal enforces. `update_one` was the only one that skipped them, and
        // the admin inline-cell-edit endpoint drives it — so a staff user could
        // POST `is_superuser=true` to their own row and escalate. A privileged
        // column needs `.allow_privileged(...)`; a `noform`/`noedit` column is not
        // writable from an untrusted single-field request at all. Refuse loudly
        // (not a silent no-op) so the caller sees a 4xx rather than a false "saved".
        if is_unauthorized_privileged(col_meta, &self.allow_privileged) {
            return Err(DynError::Write(WriteError::Validator {
                field: col_meta.name.clone(),
                message: "privileged column: not writable without explicit authorization"
                    .to_string(),
            }));
        }
        if col_meta.noform || col_meta.noedit {
            return Err(DynError::Write(WriteError::Validator {
                field: col_meta.name.clone(),
                message: "column is not editable (noform/noedit)".to_string(),
            }));
        }
        self.update_one_unchecked(col, col_meta, value).await
    }

    /// Explicitly authorized single-column update for **server-produced**
    /// values (e.g. a freshly hashed password in `umbral-admin`'s
    /// `change_password_handler`, gaps7 #10 / ADMIN-3). Bypasses the generic
    /// `noform`/`noedit` and privileged guards because the caller — not an
    /// untrusted form field — produced `value`. Never pass raw user input here.
    pub async fn update_server_column(self, col: &str, value: &str) -> Result<u64, DynError> {
        self.ensure_writable()?;
        let Some(col_meta) = self.meta.fields.iter().find(|c| c.name == col) else {
            return Ok(0);
        };
        self.update_one_unchecked(col, col_meta, value).await
    }

    async fn update_one_unchecked(
        self,
        col: &str,
        col_meta: &crate::migrate::Column,
        value: &str,
    ) -> Result<u64, DynError> {
        let sea_value = match form_str_to_sea_value(col_meta, value) {
            Ok(v) => v,
            // gaps2 #12: per-field validator failure (see `update_form`).
            Err(e) => {
                return Err(DynError::Write(WriteError::Validator {
                    field: col_meta.name.clone(),
                    message: e.to_string(),
                }));
            }
        };

        let mut q = Query::update();
        q.table(crate::db::router::schema_qualified_table(&self.meta.table));
        q.value(
            Alias::new(col),
            crate::orm::write::bound_value_expr(col_meta.ty, sea_value),
        );
        let where_clauses = self.effective_where_clauses();
        for cond in &where_clauses {
            q.cond_where(cond.clone());
        }
        // gaps8 #73 / #80: a single-cell edit (the admin's inline edit, and its password
        // change through `update_server_column`) is a write like any other, so an audited
        // model reads its before-image first and records the UPDATE afterwards.
        let audit_before = if self.meta.audited {
            audit_before_image(self.meta, &where_clauses).await?
        } else {
            Vec::new()
        };

        let rows_affected = match resolve_pool_dyn(self.meta, crate::db::RouteOp::Write) {
            DbPool::Sqlite(pool) => {
                let (sql, values) = q.build_sqlx(SqliteQueryBuilder);
                let res = sqlx::query_with(sqlx::AssertSqlSafe(sql.as_str()), values)
                    .execute(&pool)
                    .await?;
                res.rows_affected()
            }
            DbPool::Postgres(pool) => {
                let (sql, values) = q.build_sqlx(PostgresQueryBuilder);
                let res = sqlx::query_with(sqlx::AssertSqlSafe(sql), values)
                    .execute(&pool)
                    .await?;
                res.rows_affected()
            }
        };
        if self.meta.audited && !audit_before.is_empty() {
            audit_record_update(self.meta, audit_before, &[col.to_string()]).await;
        }
        Ok(rows_affected)
    }

    /// Terminal: `UPDATE <table> SET <col1> = ?, <col2> = ?, ...` with
    /// the accumulated WHERE. Each form value is parsed against its
    /// column's `SqlType`. The primary key column is silently dropped
    /// from the form (it's the filter, not a target). `skip` lists
    /// columns the caller wants excluded (e.g. readonly fields the
    /// admin already enforced). Returns rows affected.
    pub async fn update_form(
        self,
        form: &HashMap<String, String>,
        skip: &[String],
    ) -> Result<u64, DynError> {
        self.ensure_writable()?;
        let echo_skip = self.settle_form_noedit(form, skip, None).await?;
        let effective_skip: Vec<String>;
        let skip = if echo_skip.is_empty() {
            skip
        } else {
            effective_skip = skip.iter().cloned().chain(echo_skip).collect();
            &effective_skip
        };
        let plan = self.build_update_form_query(form, skip)?;
        self.check_form_write(&plan.checked, FormWrite::Update, None, plan.coercion)
            .await?;
        let (Some(q), written) = (plan.stmt, plan.written) else {
            return Ok(0);
        };
        // gaps8 #73 / #80: the admin's edit forms write through here, and an audited model
        // records every edit: before-image first, UPDATE row afterwards.
        let audit_before = if self.meta.audited {
            audit_before_image(self.meta, &self.effective_where_clauses()).await?
        } else {
            Vec::new()
        };

        let rows_affected = match resolve_pool_dyn(self.meta, crate::db::RouteOp::Write) {
            DbPool::Sqlite(pool) => {
                let (sql, values) = q.build_sqlx(SqliteQueryBuilder);
                let res = sqlx::query_with(sqlx::AssertSqlSafe(sql.as_str()), values)
                    .execute(&pool)
                    .await?;
                res.rows_affected()
            }
            DbPool::Postgres(pool) => {
                let (sql, values) = q.build_sqlx(PostgresQueryBuilder);
                let res = sqlx::query_with(sqlx::AssertSqlSafe(sql), values)
                    .execute(&pool)
                    .await?;
                res.rows_affected()
            }
        };
        if self.meta.audited && !audit_before.is_empty() {
            audit_record_update(self.meta, audit_before, &written).await;
        }
        Ok(rows_affected)
    }

    /// Resolve `noedit` columns present in a form update (gaps9 #19): refuse
    /// any change with the same `NOEDIT_UPDATE_REFUSED` error as `update_json`,
    /// and return echoed (unchanged) column names to omit from the `UPDATE`.
    async fn settle_form_noedit(
        &self,
        form: &HashMap<String, String>,
        skip: &[String],
        tx: Option<&mut crate::db::Transaction>,
    ) -> Result<Vec<String>, DynError> {
        let mut candidate = serde_json::Map::new();
        for col in &self.meta.fields {
            if col.primary_key
                || skip.iter().any(|s| s == &col.name)
                || self.allow_server_cols.iter().any(|c| c == &col.name)
                || !col.refuses_update()
                || is_unauthorized_privileged(col, &self.allow_privileged)
            {
                continue;
            }
            if let Some(raw) = form.get(&col.name) {
                candidate.insert(col.name.clone(), form_value_for_checks(col, raw));
            }
        }
        if candidate.is_empty() {
            return Ok(Vec::new());
        }
        let named = noedit_named(self.meta, &candidate);
        if named.is_empty() {
            return Ok(Vec::new());
        }
        let before = match tx {
            Some(tx) => audit_snapshot_in_tx(self.meta, &self.live_where_clauses(), tx).await?,
            None => audit_snapshot(self.meta, &self.live_where_clauses()).await?,
        };
        let settled = settle_noedit(&named, &candidate, &before)?;
        Ok(named
            .into_iter()
            .filter(|c| !settled.contains_key(&c.name))
            .map(|c| c.name.clone())
            .collect())
    }

    /// Build the `UPDATE` statement (SET clauses + accumulated WHERE)
    /// for [`Self::update_form`] / [`Self::update_form_in_tx`]. Returns
    /// `None` when no column would be written (the callers translate
    /// that into a `0` return). Holds all per-field validation —
    /// PK/skip exclusion, `auto_now` refresh, and the structured
    /// [`WriteError::Validator`] — so the pool and transaction paths
    /// build provably the same statement.
    fn build_update_form_query(
        &self,
        form: &HashMap<String, String>,
        skip: &[String],
    ) -> Result<FormPlan<sea_query::UpdateStatement>, DynError> {
        let mut q = Query::update();
        // gaps8 #115: what the client supplied, for the shared pre-write checks.
        let mut checked = serde_json::Map::new();
        let mut coercion: Vec<WriteError> = Vec::new();
        // The columns this statement SETS, for the audit trail's secret-column markers.
        let mut written: Vec<String> = Vec::new();
        q.table(crate::db::router::schema_qualified_table(&self.meta.table));
        let mut any = false;
        for col in &self.meta.fields {
            if col.primary_key || skip.iter().any(|s| s == &col.name) {
                continue;
            }
            // audit_2 H3: default-deny a `#[umbral(privileged)]` column on the
            // untrusted form update path unless explicitly authorized (mirrors
            // the JSON path + the insert form path).
            if is_unauthorized_privileged(col, &self.allow_privileged) {
                continue;
            }
            // gaps9 #19: enforce `noform` inside core unless the caller
            // explicitly authorized this column for a server-produced value.
            if col.noform && !self.allow_server_cols.iter().any(|c| c == &col.name) {
                continue;
            }
            // `auto_now` columns refresh on every update — push
            // `Utc::now()` regardless of whether the form carried
            // the column. `auto_now_add` stays frozen on update
            // (fired once at INSERT time); it falls through to the
            // standard "form omitted → skip" path below. Mirrors
            // `update_json` (line ~1047) so form + JSON write paths
            // honor the annotation identically.
            // gaps3 #55: the author is SERVER-owned. Stamped unconditionally,
            // before the body is even consulted, so a client cannot forge it by
            // putting someone else's id in the payload. `auto_user_add` stays
            // frozen on update (it fired on create); `auto_user` refreshes.
            if col.auto_user {
                q.value(
                    Alias::new(&col.name),
                    crate::orm::write::user_for_column(col.ty),
                );
                written.push(col.name.clone());
                any = true;
                continue;
            }
            if col.auto_now {
                q.value(
                    Alias::new(&col.name),
                    crate::orm::write::now_for_column(col.ty),
                );
                written.push(col.name.clone());
                any = true;
                continue;
            }
            let Some(raw) = form.get(&col.name) else {
                continue;
            };
            // gaps4 #5: a Masked column submitted EMPTY or as the redaction
            // marker means "leave the stored secret unchanged" — never re-seal.
            // The admin edit form renders a Masked field as an editable (blank)
            // input, so every save used to carry `field=""`, which sealed the
            // empty string and crypto-shredded the real ciphertext. This honors
            // the same no-change contract `Masked`'s own `Deserialize` does,
            // but on the dynamic form path that never consulted it.
            if crate::orm::write::is_masked_col(col)
                && (raw.trim().is_empty() || raw == crate::orm::masked::REDACTED)
            {
                continue;
            }
            let cleaned = match apply_form_cleaner(&self.meta.table, col, raw) {
                Ok(v) => v,
                Err(e) => {
                    coercion.push(e);
                    continue;
                }
            };
            let raw = cleaned.as_deref().unwrap_or(raw);
            checked.insert(col.name.clone(), form_value_for_checks(col, raw));
            let sea_value = match form_str_to_sea_value(col, raw) {
                Ok(v) => v,
                // gaps2 #12: a structured per-field validator failure, so the
                // admin / Form<T> consumer can render it under the offending
                // input. gaps8 #115: collected, not returned, so the shared
                // checks still run and their more specific message wins.
                Err(e) => {
                    coercion.push(WriteError::Validator {
                        field: col.name.clone(),
                        message: e.to_string(),
                    });
                    continue;
                }
            };
            q.value(
                Alias::new(&col.name),
                crate::orm::write::bound_value_expr(col.ty, sea_value),
            );
            written.push(col.name.clone());
            any = true;
        }
        let where_clauses = self.effective_where_clauses();
        for cond in &where_clauses {
            q.cond_where(cond.clone());
        }
        Ok(FormPlan {
            stmt: any.then_some(q),
            written,
            checked,
            coercion,
        })
    }

    /// Transaction-aware sibling of [`Self::update_form`]. Builds and
    /// executes the identical `UPDATE` (same per-field validation,
    /// `skip` / PK exclusion, `auto_now` refresh, [`WriteError::Validator`]
    /// shape, and accumulated WHERE) but runs it on the caller-supplied
    /// `tx`. The caller owns `commit` / `rollback`, so the update is
    /// uncommitted until they say so — used by the admin to save a
    /// parent edit and its inline child changes atomically.
    pub async fn update_form_in_tx(
        self,
        tx: &mut crate::db::Transaction,
        form: &HashMap<String, String>,
        skip: &[String],
    ) -> Result<u64, DynError> {
        self.ensure_writable()?;
        let echo_skip = self.settle_form_noedit(form, skip, Some(&mut *tx)).await?;
        let effective_skip: Vec<String>;
        let skip = if echo_skip.is_empty() {
            skip
        } else {
            effective_skip = skip.iter().cloned().chain(echo_skip).collect();
            &effective_skip
        };
        let plan = self.build_update_form_query(form, skip)?;
        self.check_form_write(
            &plan.checked,
            FormWrite::Update,
            Some(&mut *tx),
            plan.coercion,
        )
        .await?;
        let (Some(q), written) = (plan.stmt, plan.written) else {
            return Ok(0);
        };
        // gaps8 #73 / #80: read through the open `tx`, record through it too, so the audit
        // row commits or rolls back with the write.
        let audit_before = if self.meta.audited {
            audit_before_image_in_tx(self.meta, &self.effective_where_clauses(), tx).await?
        } else {
            Vec::new()
        };

        let rows_affected = match tx.backend_name() {
            "sqlite" => {
                let (sql, values) = q.build_sqlx(SqliteQueryBuilder);
                let inner = tx.as_sqlite_mut().expect("sqlite backend_name");
                let res = sqlx::query_with(sqlx::AssertSqlSafe(sql.as_str()), values)
                    .execute(&mut **inner)
                    .await?;
                res.rows_affected()
            }
            _ => {
                let (sql, values) = q.build_sqlx(PostgresQueryBuilder);
                let inner = tx.as_pg_mut().expect("postgres backend_name");
                let res = sqlx::query_with(sqlx::AssertSqlSafe(sql), values)
                    .execute(&mut **inner)
                    .await?;
                res.rows_affected()
            }
        };
        if self.meta.audited && !audit_before.is_empty() {
            audit_record_update_in_tx(self.meta, audit_before, &written, tx).await;
        }
        Ok(rows_affected)
    }

    /// Terminal: `INSERT INTO <table> (...) VALUES (...)` from a form
    /// map. Auto-increment integer PKs are omitted when the form value
    /// is missing or empty (SQLite hands out the next id). Form keys
    /// that don't match a column are ignored. `skip` lets the caller
    /// drop fields the admin pre-filtered. Returns the new row's primary key in
    /// its true shape (see [`InsertedPk`]) — an integer PK comes back as
    /// [`InsertedPk::Int`], a String/Uuid PK as [`InsertedPk::Text`] (no more
    /// silent `0`), and an empty insert as [`InsertedPk::None`].
    pub async fn insert_form(
        self,
        form: &HashMap<String, String>,
        skip: &[String],
    ) -> Result<InsertedPk, DynError> {
        self.ensure_writable()?;
        let plan = self.build_insert_form_query(form, skip)?;
        self.check_form_write(&plan.checked, FormWrite::Create, None, plan.coercion)
            .await?;
        let (Some(mut q), written) = (plan.stmt, plan.written) else {
            return Ok(InsertedPk::None);
        };
        let pk_col = self.meta.fields.iter().find(|c| c.primary_key);

        let inserted: InsertedPk = match resolve_pool_dyn(self.meta, crate::db::RouteOp::Write) {
            DbPool::Sqlite(pool) => {
                // Integer PK: `last_insert_rowid` IS the PK, no RETURNING needed.
                // Non-integer PK (String/Uuid): the rowid is NOT the key, so ask
                // the row to hand its real PK back and decode it in true shape.
                match pk_col {
                    Some(pk) if !pk_is_integer(pk) => {
                        q.returning_col(Alias::new(&pk.name));
                        let (sql, vals) = q.build_sqlx(SqliteQueryBuilder);
                        let row = sqlx::query_with(sqlx::AssertSqlSafe(sql.as_str()), vals)
                            .fetch_one(&pool)
                            .await?;
                        InsertedPk::Text(decode_to_string(&row, pk)?)
                    }
                    _ => {
                        let (sql, vals) = q.build_sqlx(SqliteQueryBuilder);
                        let res = sqlx::query_with(sqlx::AssertSqlSafe(sql.as_str()), vals)
                            .execute(&pool)
                            .await?;
                        InsertedPk::Int(res.last_insert_rowid())
                    }
                }
            }
            DbPool::Postgres(pool) => {
                // Postgres has no last_insert_rowid; RETURNING the PK is the only
                // way, and it also lets a non-integer PK come back in true shape.
                match pk_col {
                    Some(pk) => {
                        q.returning_col(Alias::new(&pk.name));
                        let (sql, vals) = q.build_sqlx(PostgresQueryBuilder);
                        let row = sqlx::query_with(sqlx::AssertSqlSafe(sql.as_str()), vals)
                            .fetch_one(&pool)
                            .await?;
                        pg_inserted_pk(&row, pk)?
                    }
                    None => {
                        let (sql, vals) = q.build_sqlx(PostgresQueryBuilder);
                        let _ = sqlx::query_with(sqlx::AssertSqlSafe(sql), vals)
                            .execute(&pool)
                            .await?;
                        InsertedPk::None
                    }
                }
            }
        };
        // gaps8 #73 / #80: the form insert is a write like any other, so an audited model
        // records it, with the after-image read back by the new row's primary key.
        if self.meta.audited
            && let Some(pk) = audit_inserted_pk(&inserted)
        {
            audit_record_create(self.meta, &pk, &written).await;
        }
        Ok(inserted)
    }

    /// gaps8 #115: run the pre-write checks the JSON path runs (required and
    /// blank, choices, text length, FK and M2M existence, numeric bounds, text
    /// format) on the values a form write takes from the client, so the admin
    /// and any other form caller meet the same rules as REST and GraphQL.
    /// Columns the server fills or the caller skipped are not in `checked`; on
    /// a create they are not reported as missing either. `.trusted()` skips the
    /// structural half, as it does on `insert_json`.
    async fn check_form_write(
        &self,
        checked: &serde_json::Map<String, serde_json::Value>,
        write: FormWrite,
        mut tx: Option<&mut crate::db::Transaction>,
        coercion: Vec<WriteError>,
    ) -> Result<(), DynError> {
        use crate::orm::validation as v;
        let mut structural = if self.trusted {
            Vec::new()
        } else {
            match (write, tx.as_deref_mut()) {
                (FormWrite::Create, Some(tx)) => {
                    v::validate_on_create_in_tx(self.meta, checked, tx).await
                }
                (FormWrite::Create, None) => v::validate_on_create(self.meta, checked).await,
                (FormWrite::Update, Some(tx)) => {
                    v::validate_on_update_in_tx(self.meta, checked, tx).await
                }
                (FormWrite::Update, None) => v::validate_on_update(self.meta, checked).await,
            }
        };
        structural.retain(|e| match e {
            WriteError::RequiredFieldMissing { field } | WriteError::BlankNotAllowed { field } => {
                checked.contains_key(field)
            }
            _ => true,
        });
        let mut value_errors = v::validate_numeric_bounds(self.meta, checked);
        value_errors.extend(v::validate_text_format(self.meta, checked));
        // The file-value rules, as `update_json` runs them: a create gets them from
        // `validate_on_create`, but `validate_on_update` has no rows to compare with, so
        // an update judges a value for a file column against what the rows hold now (a
        // value a client sends back unchanged is not a new one), reading them only when
        // the form carries a value those rules would refuse.
        if matches!(write, FormWrite::Update) {
            let stored = if v::file_values_need_stored_rows(self.meta, checked) {
                Some(match tx {
                    Some(tx) => {
                        audit_snapshot_in_tx(self.meta, &self.live_where_clauses(), tx).await?
                    }
                    None => audit_snapshot(self.meta, &self.live_where_clauses()).await?,
                })
            } else {
                None
            };
            value_errors.extend(v::validate_file_values(
                self.meta,
                checked,
                stored.as_deref(),
            ));
        }
        // As on the JSON path: a field the checks above already named keeps
        // their message; a value that only fails to parse reports that.
        let named = errored_field_names(&structural, &value_errors);
        value_errors.extend(
            coercion
                .into_iter()
                .filter(|e| e.field_errors().keys().all(|field| !named.contains(field))),
        );
        match merge_write_errors(structural, value_errors) {
            Some(e) => Err(DynError::Write(e)),
            None => Ok(()),
        }
    }

    /// Build the `INSERT` statement for [`Self::insert_form`] /
    /// [`Self::insert_form_in_tx`]. Returns `None` when no column
    /// survives the `skip` / auto-increment-PK filtering (the callers
    /// translate that into a `0` return). All per-field validation —
    /// auto-now/auto-now-add stamping, the auto-increment PK omission,
    /// and the structured [`WriteError::Validator`] on a bad value —
    /// lives here so the pool and transaction paths build provably the
    /// same statement.
    fn build_insert_form_query(
        &self,
        form: &HashMap<String, String>,
        skip: &[String],
    ) -> Result<FormPlan<sea_query::InsertStatement>, DynError> {
        let mut cols: Vec<&str> = Vec::new();
        let mut values: Vec<sea_query::SimpleExpr> = Vec::new();
        // gaps8 #115: what the client supplied, for the shared pre-write checks.
        let mut checked = serde_json::Map::new();
        let mut coercion: Vec<WriteError> = Vec::new();
        for col in &self.meta.fields {
            if skip.iter().any(|s| s == &col.name) {
                continue;
            }
            // audit_2 H3: a `#[umbral(privileged)]` column is never written
            // from an untrusted form unless the caller authorized it via
            // `allow_privileged` — default-deny mass assignment, same guard the
            // JSON path applies, so the admin form and REST agree.
            if is_unauthorized_privileged(col, &self.allow_privileged) {
                continue;
            }
            // gaps9 #19: enforce `noform` inside core unless the caller
            // explicitly authorized this column for a server-produced value.
            if col.noform && !self.allow_server_cols.iter().any(|c| c == &col.name) {
                continue;
            }
            // Auto-increment PK: omit when the form supplies no value
            // or an empty one; the backend hands out the next id.
            if col.primary_key
                && matches!(
                    col.ty,
                    SqlType::Integer | SqlType::BigInt | SqlType::SmallInt
                )
                && form.get(&col.name).is_none_or(|v| v.is_empty())
            {
                continue;
            }
            // `auto_now_add` / `auto_now` columns: when the form
            // omits the field (the post-fix admin shape — these
            // columns are hidden from create + edit forms), fill
            // with `Utc::now()` here. Mirrors the same handling on
            // `insert_json` (line ~836) so the form path and the
            // JSON path stay consistent — both honor the annotation
            // without the body / form having to carry the value.
            // gaps3 #55: server-owned author on create. Ignores whatever the
            // form carried — you cannot create a row authored by someone else.
            if col.auto_user_add || col.auto_user {
                cols.push(&col.name);
                values.push(crate::orm::write::user_for_column(col.ty).into());
                continue;
            }
            if (col.auto_now_add || col.auto_now)
                && form.get(&col.name).is_none_or(|v| v.is_empty())
            {
                cols.push(&col.name);
                values.push(crate::orm::write::now_for_column(col.ty).into());
                continue;
            }
            let raw = form.get(&col.name).map(|s| s.as_str()).unwrap_or("");
            let cleaned = match apply_form_cleaner(&self.meta.table, col, raw) {
                Ok(v) => v,
                Err(e) => {
                    coercion.push(e);
                    continue;
                }
            };
            let raw = cleaned.as_deref().unwrap_or(raw);
            checked.insert(col.name.clone(), form_value_for_checks(col, raw));
            let sea_value = match form_str_to_sea_value(col, raw) {
                Ok(v) => v,
                // gaps2 #12 / gaps8 #115: collected, as in `update_form`.
                Err(e) => {
                    coercion.push(WriteError::Validator {
                        field: col.name.clone(),
                        message: e.to_string(),
                    });
                    continue;
                }
            };
            cols.push(&col.name);
            values.push(crate::orm::write::bound_value_expr(col.ty, sea_value));
        }
        let written: Vec<String> = cols.iter().map(|c| c.to_string()).collect();
        let stmt = (!cols.is_empty()).then(|| {
            let mut q = Query::insert();
            q.into_table(crate::db::router::schema_qualified_table(&self.meta.table));
            q.columns(cols.iter().map(|c| Alias::new(*c)).collect::<Vec<_>>());
            q.values_panic(values);
            q
        });
        Ok(FormPlan {
            stmt,
            written,
            checked,
            coercion,
        })
    }

    /// Transaction-aware sibling of [`Self::insert_form`]. Builds and
    /// executes the identical `INSERT` (same `form_str_to_sea_value`
    /// per-field validation, same `skip` / auto-increment-PK / auto-now
    /// handling, same [`WriteError::Validator`] shape, same returned-PK
    /// semantics) but runs it on the caller-supplied `tx` instead of a
    /// fresh pool connection. The caller owns `commit` / `rollback`, so
    /// the insert is uncommitted until they say so — this is what lets
    /// the admin save a parent row and its inline children atomically.
    pub async fn insert_form_in_tx(
        self,
        tx: &mut crate::db::Transaction,
        form: &HashMap<String, String>,
        skip: &[String],
    ) -> Result<InsertedPk, DynError> {
        self.ensure_writable()?;
        let plan = self.build_insert_form_query(form, skip)?;
        self.check_form_write(
            &plan.checked,
            FormWrite::Create,
            Some(&mut *tx),
            plan.coercion,
        )
        .await?;
        let (Some(mut q), written) = (plan.stmt, plan.written) else {
            return Ok(InsertedPk::None);
        };
        let pk_col = self.meta.fields.iter().find(|c| c.primary_key);

        let inserted: InsertedPk = match tx.backend_name() {
            "sqlite" => {
                let inner = tx.as_sqlite_mut().expect("sqlite backend_name");
                // Same split as the pool path: integer PK via last_insert_rowid,
                // non-integer PK via RETURNING so it keeps its true shape.
                match pk_col {
                    Some(pk) if !pk_is_integer(pk) => {
                        q.returning_col(Alias::new(&pk.name));
                        let (sql, vals) = q.build_sqlx(SqliteQueryBuilder);
                        let row = sqlx::query_with(sqlx::AssertSqlSafe(sql.as_str()), vals)
                            .fetch_one(&mut **inner)
                            .await?;
                        InsertedPk::Text(decode_to_string(&row, pk)?)
                    }
                    _ => {
                        let (sql, vals) = q.build_sqlx(SqliteQueryBuilder);
                        let res = sqlx::query_with(sqlx::AssertSqlSafe(sql.as_str()), vals)
                            .execute(&mut **inner)
                            .await?;
                        InsertedPk::Int(res.last_insert_rowid())
                    }
                }
            }
            _ => {
                // Postgres has no last_insert_rowid; RETURNING the PK mirrors the
                // pool path exactly and preserves a non-integer PK's shape.
                let inner = tx.as_pg_mut().expect("postgres backend_name");
                match pk_col {
                    Some(pk) => {
                        q.returning_col(Alias::new(&pk.name));
                        let (sql, vals) = q.build_sqlx(PostgresQueryBuilder);
                        let row = sqlx::query_with(sqlx::AssertSqlSafe(sql.as_str()), vals)
                            .fetch_one(&mut **inner)
                            .await?;
                        pg_inserted_pk(&row, pk)?
                    }
                    None => {
                        let (sql, vals) = q.build_sqlx(PostgresQueryBuilder);
                        let _ = sqlx::query_with(sqlx::AssertSqlSafe(sql), vals)
                            .execute(&mut **inner)
                            .await?;
                        InsertedPk::None
                    }
                }
            }
        };
        // gaps8 #73 / #80: the form insert is a write like any other, so an audited model
        // records it, with the after-image read back by the new row's primary key.
        if self.meta.audited
            && let Some(pk) = audit_inserted_pk(&inserted)
        {
            audit_record_create_in_tx(self.meta, &pk, &written, tx).await;
        }
        Ok(inserted)
    }

    /// Terminal: fetch every row, decoding each cell to its string
    /// form via [`decode_to_string`]. Returns one `HashMap` per row,
    /// keyed by column name, holding only the columns named in
    /// `select_cols` (defaults to all).
    pub async fn fetch_as_strings(self) -> Result<Vec<HashMap<String, String>>, DynError> {
        // Read-side field policy is applied to the SELECT LIST, not to the rows on the way
        // out: a column this reader may not see is never fetched, so its value never even
        // crosses the database boundary.
        let select_cols = self.visible_select_cols();
        let mut q = Query::select();
        q.from(crate::db::router::schema_qualified_table(&self.meta.table));
        for c in &select_cols {
            push_dyn_column(&mut q, &self.meta.fields, c);
        }
        for (alias, expr) in &self.extra_selects {
            q.expr_as(expr.clone(), Alias::new(alias));
        }
        let where_clauses = self.effective_where_clauses();
        for cond in &where_clauses {
            q.cond_where(cond.clone());
        }
        for (col, descending) in &self.order {
            let dir = if *descending { Order::Desc } else { Order::Asc };
            if self.order_nulls_last {
                q.order_by_with_nulls(Alias::new(col), dir, sea_query::NullOrdering::Last);
            } else {
                q.order_by(Alias::new(col), dir);
            }
        }
        if let Some(n) = self.limit {
            q.limit(n);
        }
        if let Some(n) = self.offset {
            q.offset(n);
        }

        match resolve_pool_dyn(self.meta, crate::db::RouteOp::Read) {
            DbPool::Sqlite(pool) => {
                let (sql, values) = q.build_sqlx(SqliteQueryBuilder);
                let rows = sqlx::query_with(sqlx::AssertSqlSafe(sql.as_str()), values)
                    .fetch_all(&pool)
                    .await?;
                let mut out: Vec<HashMap<String, String>> = Vec::with_capacity(rows.len());
                for row in rows {
                    let mut entry = HashMap::new();
                    for col_name in &select_cols {
                        if let Some(col_meta) =
                            self.meta.fields.iter().find(|c| &c.name == col_name)
                        {
                            let v = decode_to_string(&row, col_meta)?;
                            entry.insert(col_name.clone(), v);
                        }
                    }
                    out.push(entry);
                }
                Ok(out)
            }
            DbPool::Postgres(pool) => {
                let (sql, values) = q.build_sqlx(PostgresQueryBuilder);
                let rows = sqlx::query_with(sqlx::AssertSqlSafe(sql), values)
                    .fetch_all(&pool)
                    .await?;
                let mut out: Vec<HashMap<String, String>> = Vec::with_capacity(rows.len());
                for row in rows {
                    let mut entry = HashMap::new();
                    for col_name in &select_cols {
                        if let Some(col_meta) =
                            self.meta.fields.iter().find(|c| &c.name == col_name)
                        {
                            let v = decode_pg_to_string(&row, col_meta)?;
                            entry.insert(col_name.clone(), v);
                        }
                    }
                    out.push(entry);
                }
                Ok(out)
            }
        }
    }

    /// Terminal: fetch every row, decoding each cell to a
    /// `serde_json::Value` that preserves JSON shape (numbers stay
    /// numbers, booleans stay booleans, JSON columns nest verbatim).
    /// The right shape for HTTP API responses. Returns one
    /// `serde_json::Map` per row, keyed by column name.
    pub async fn fetch_as_json(
        self,
    ) -> Result<Vec<serde_json::Map<String, serde_json::Value>>, DynError> {
        // Read-side field policy is applied to the SELECT LIST, not to the rows on the way
        // out: a column this reader may not see is never fetched, so its value never even
        // crosses the database boundary.
        let select_cols = self.visible_select_cols();
        let mut q = Query::select();
        q.from(crate::db::router::schema_qualified_table(&self.meta.table));
        for c in &select_cols {
            push_dyn_column(&mut q, &self.meta.fields, c);
        }
        for (alias, expr) in &self.extra_selects {
            q.expr_as(expr.clone(), Alias::new(alias));
        }
        let where_clauses = self.effective_where_clauses();
        for cond in &where_clauses {
            q.cond_where(cond.clone());
        }
        for (col, descending) in &self.order {
            let dir = if *descending { Order::Desc } else { Order::Asc };
            if self.order_nulls_last {
                q.order_by_with_nulls(Alias::new(col), dir, sea_query::NullOrdering::Last);
            } else {
                q.order_by(Alias::new(col), dir);
            }
        }
        if let Some(n) = self.limit {
            q.limit(n);
        }
        if let Some(n) = self.offset {
            q.offset(n);
        }

        let pk_name = self
            .meta
            .pk_column()
            .map(|c| c.name.clone())
            .unwrap_or_default();
        let selected_cols: Vec<(&String, &Column)> = select_cols
            .iter()
            .filter_map(|col_name| {
                self.meta
                    .fields
                    .iter()
                    .find(|c| &c.name == col_name)
                    .map(|col| (col_name, col))
            })
            .collect();
        let mut out: Vec<serde_json::Map<String, serde_json::Value>> =
            match resolve_pool_dyn(self.meta, crate::db::RouteOp::Read) {
                DbPool::Sqlite(pool) => {
                    let (sql, values) = q.build_sqlx(SqliteQueryBuilder);
                    let rows = sqlx::query_with(sqlx::AssertSqlSafe(sql.as_str()), values)
                        .fetch_all(&pool)
                        .await?;
                    let mut out: Vec<serde_json::Map<String, serde_json::Value>> =
                        Vec::with_capacity(rows.len());
                    for row in rows {
                        let mut entry = serde_json::Map::new();
                        for (col_name, col_meta) in &selected_cols {
                            let v = self.reveal_value(col_meta, decode_to_json(&row, col_meta)?);
                            entry.insert((*col_name).clone(), v);
                        }
                        for (alias, _) in &self.extra_selects {
                            entry.insert(alias.clone(), decode_sqlite_dynamic_expr(&row, alias));
                        }
                        out.push(entry);
                    }
                    out
                }
                DbPool::Postgres(pool) => {
                    let (sql, values) = q.build_sqlx(PostgresQueryBuilder);
                    let rows = sqlx::query_with(sqlx::AssertSqlSafe(sql), values)
                        .fetch_all(&pool)
                        .await?;
                    let mut out: Vec<serde_json::Map<String, serde_json::Value>> =
                        Vec::with_capacity(rows.len());
                    for row in rows {
                        let mut entry = serde_json::Map::new();
                        for (col_name, col_meta) in &selected_cols {
                            let v = self.reveal_value(col_meta, decode_pg_to_json(&row, col_meta)?);
                            entry.insert((*col_name).clone(), v);
                        }
                        for (alias, _) in &self.extra_selects {
                            entry.insert(alias.clone(), decode_pg_dynamic_expr(&row, alias));
                        }
                        out.push(entry);
                    }
                    out
                }
            };

        // M2M echo via one batched IN per relation across every
        // parent row in `out`. Replaces the per-row, per-relation
        // SELECT that ran inside the row loop above (gap2 #16) —
        // query budget drops from `1 + N*M` to `1 + count(M2M
        // relations)` regardless of how many parent rows came back.
        // Each row picks up its `<relation>: [child_id, ...]`
        // array via PK→children grouping, with an empty array
        // for parents that have no junction rows (preserves the
        // per-row helper's "always echo the key" contract).
        if !self.meta.m2m_relations.is_empty() && !out.is_empty() {
            hydrate_m2m_batched(self.meta, &pk_name, &mut out).await?;
        }

        // FK expansion via select_related — one batched
        // `IN (...)` per requested FK after the main query, then
        // splice the resolved row's JSON in where the integer id
        // was. No N+1: each FK costs one round-trip regardless of
        // how many parent rows came back. Reuses the same
        // `fetch_related_as_json` helper that powers the typed
        // `QuerySet::select_related` path so SQLite + Postgres
        // dispatch stays in one place.
        if !self.select_related.is_empty() && !out.is_empty() {
            hydrate_select_related_into(self.meta, &self.select_related, &mut out).await?;
        }
        Ok(out)
    }

    /// Stream rows directly from SQLite/Postgres into a pre-allocated JSON
    /// array byte buffer (`[...]`), bypassing intermediate `serde_json::Map`
    /// and `serde_json::Value` DOM trees (improvments #4).
    ///
    /// - `window_total_alias`: if `Some(alias)`, reads that `extra_selects`
    ///   column (e.g. `COUNT(*) OVER()`) from the first row into
    ///   `DirectJsonPage::window_total` and omits it from the JSON output.
    /// - `truncate_at`: if `Some(limit)`, writes at most `limit` rows into
    ///   `results_json` and sets `truncated = total_fetched > limit` (for
    ///   `LIMIT + 1` cursor / unpaginated probes).
    /// - `capture_last_pk`: if `true`, records the PK string of the last
    ///   emitted row in `DirectJsonPage::last_pk`.
    pub async fn fetch_as_json_bytes(
        self,
        window_total_alias: Option<&str>,
        truncate_at: Option<usize>,
        capture_last_pk: bool,
    ) -> Result<DirectJsonPage, DynError> {
        use std::io::Write;

        let select_cols = self.visible_select_cols();
        let mut q = Query::select();
        q.from(crate::db::router::schema_qualified_table(&self.meta.table));
        for c in &select_cols {
            push_dyn_column(&mut q, &self.meta.fields, c);
        }
        for (alias, expr) in &self.extra_selects {
            q.expr_as(expr.clone(), Alias::new(alias));
        }
        let where_clauses = self.effective_where_clauses();
        for cond in &where_clauses {
            q.cond_where(cond.clone());
        }
        for (col, descending) in &self.order {
            let dir = if *descending { Order::Desc } else { Order::Asc };
            if self.order_nulls_last {
                q.order_by_with_nulls(Alias::new(col), dir, sea_query::NullOrdering::Last);
            } else {
                q.order_by(Alias::new(col), dir);
            }
        }
        if let Some(n) = self.limit {
            q.limit(n);
        }
        if let Some(n) = self.offset {
            q.offset(n);
        }

        let pk_col_meta = self.meta.pk_column();
        let selected_cols: Vec<(&String, &Column)> = select_cols
            .iter()
            .filter_map(|col_name| {
                self.meta
                    .fields
                    .iter()
                    .find(|c| &c.name == col_name)
                    .map(|col| (col_name, col))
            })
            .collect();
        // Pre-serialize quoted JSON key prefixes `"col":` once per query rather
        // than per row, avoiding repeated key allocations and escaping.
        let col_prefixes: Vec<Vec<u8>> = selected_cols
            .iter()
            .map(|(name, _)| {
                let mut k = Vec::with_capacity(name.len() + 3);
                let _ = serde_json::to_writer(&mut k, name.as_str());
                k.push(b':');
                k
            })
            .collect();
        let extra_visible: Vec<(&String, Vec<u8>)> = self
            .extra_selects
            .iter()
            .filter(|(a, _)| window_total_alias != Some(a.as_str()))
            .map(|(a, _)| {
                let mut k = Vec::with_capacity(a.len() + 3);
                let _ = serde_json::to_writer(&mut k, a.as_str());
                k.push(b':');
                (a, k)
            })
            .collect();

        let mut buf: Vec<u8> = Vec::with_capacity(2048);
        buf.push(b'[');
        let mut window_total: Option<i64> = None;
        let mut last_pk: Option<String> = None;
        let mut emitted = 0usize;
        let mut truncated = false;

        match resolve_pool_dyn(self.meta, crate::db::RouteOp::Read) {
            DbPool::Sqlite(pool) => {
                let (sql, values) = q.build_sqlx(SqliteQueryBuilder);
                let rows = sqlx::query_with(sqlx::AssertSqlSafe(sql.as_str()), values)
                    .fetch_all(&pool)
                    .await?;
                if let Some(alias) = window_total_alias
                    && let Some(first) = rows.first()
                {
                    window_total = decode_sqlite_dynamic_expr(first, alias).as_i64();
                }
                let max_emit = match truncate_at {
                    Some(lim) if rows.len() > lim => {
                        truncated = true;
                        lim
                    }
                    _ => rows.len(),
                };
                // Resolve each visible column's ordinal index ONCE from the first
                // row so the hot loop decodes positionally (`row.try_get(ord)`)
                // instead of doing a HashMap name lookup per cell per row.
                let col_ordinals: Vec<Option<usize>> = if let Some(first) = rows.first() {
                    use sqlx::Column as _;
                    let cols = first.columns();
                    selected_cols
                        .iter()
                        .map(|(_, c)| cols.iter().position(|rc| rc.name() == c.name))
                        .collect()
                } else {
                    Vec::new()
                };
                let col_masked: Vec<bool> = selected_cols
                    .iter()
                    .map(|(_, c)| crate::orm::write::is_masked_col(c))
                    .collect();
                buf.reserve(max_emit * (selected_cols.len() * 24 + 8));
                for (row_idx, row) in rows.iter().take(max_emit).enumerate() {
                    if row_idx > 0 {
                        buf.push(b',');
                    }
                    buf.push(b'{');
                    let mut first_field = true;
                    for (((_, col_meta), key_prefix), (&ord, &masked)) in selected_cols
                        .iter()
                        .zip(&col_prefixes)
                        .zip(col_ordinals.iter().zip(&col_masked))
                    {
                        if !first_field {
                            buf.push(b',');
                        }
                        first_field = false;
                        buf.extend_from_slice(key_prefix);
                        write_sqlite_col_json(&mut buf, row, col_meta, ord, masked, &self)?;
                    }
                    for (alias, key_prefix) in &extra_visible {
                        if !first_field {
                            buf.push(b',');
                        }
                        first_field = false;
                        buf.extend_from_slice(key_prefix);
                        let v = decode_sqlite_dynamic_expr(row, alias);
                        let _ = serde_json::to_writer(&mut buf, &v);
                    }
                    buf.push(b'}');
                    emitted += 1;
                    if capture_last_pk
                        && row_idx + 1 == max_emit
                        && let Some(pk_c) = pk_col_meta
                    {
                        let pk_val = decode_to_json(row, pk_c)?;
                        last_pk = Some(match pk_val {
                            serde_json::Value::String(s) => s,
                            other => other.to_string(),
                        });
                    }
                }
            }
            DbPool::Postgres(pool) => {
                let (sql, values) = q.build_sqlx(PostgresQueryBuilder);
                let rows = sqlx::query_with(sqlx::AssertSqlSafe(sql), values)
                    .fetch_all(&pool)
                    .await?;
                if let Some(alias) = window_total_alias
                    && let Some(first) = rows.first()
                {
                    window_total = decode_pg_dynamic_expr(first, alias).as_i64();
                }
                let max_emit = match truncate_at {
                    Some(lim) if rows.len() > lim => {
                        truncated = true;
                        lim
                    }
                    _ => rows.len(),
                };
                let col_ordinals: Vec<Option<usize>> = if let Some(first) = rows.first() {
                    use sqlx::Column as _;
                    let cols = first.columns();
                    selected_cols
                        .iter()
                        .map(|(_, c)| cols.iter().position(|rc| rc.name() == c.name))
                        .collect()
                } else {
                    Vec::new()
                };
                let col_masked: Vec<bool> = selected_cols
                    .iter()
                    .map(|(_, c)| crate::orm::write::is_masked_col(c))
                    .collect();
                buf.reserve(max_emit * (selected_cols.len() * 24 + 8));
                for (row_idx, row) in rows.iter().take(max_emit).enumerate() {
                    if row_idx > 0 {
                        buf.push(b',');
                    }
                    buf.push(b'{');
                    let mut first_field = true;
                    for (((_, col_meta), key_prefix), (&ord, &masked)) in selected_cols
                        .iter()
                        .zip(&col_prefixes)
                        .zip(col_ordinals.iter().zip(&col_masked))
                    {
                        if !first_field {
                            buf.push(b',');
                        }
                        first_field = false;
                        buf.extend_from_slice(key_prefix);
                        write_pg_col_json(&mut buf, row, col_meta, ord, masked, &self)?;
                    }
                    for (alias, key_prefix) in &extra_visible {
                        if !first_field {
                            buf.push(b',');
                        }
                        first_field = false;
                        buf.extend_from_slice(key_prefix);
                        let v = decode_pg_dynamic_expr(row, alias);
                        let _ = serde_json::to_writer(&mut buf, &v);
                    }
                    buf.push(b'}');
                    emitted += 1;
                    if capture_last_pk
                        && row_idx + 1 == max_emit
                        && let Some(pk_c) = pk_col_meta
                    {
                        let pk_val = decode_pg_to_json(row, pk_c)?;
                        last_pk = Some(match pk_val {
                            serde_json::Value::String(s) => s,
                            other => other.to_string(),
                        });
                    }
                }
            }
        }

        buf.push(b']');
        let _ = buf.flush();
        Ok(DirectJsonPage {
            results_json: buf,
            row_count: emitted,
            window_total,
            last_pk,
            truncated,
        })
    }
}

/// Zero-alloc decimal integer writer for the JSON bytes fast path (avoids `std::fmt`).
#[inline]
fn push_i64_ascii(buf: &mut Vec<u8>, mut n: i64) {
    let neg = n < 0;
    let mut u = if neg {
        n.wrapping_neg() as u64
    } else {
        n as u64
    };
    let mut tmp = [0u8; 20];
    let mut i = tmp.len();
    if u == 0 {
        buf.push(b'0');
        return;
    }
    while u > 0 {
        i -= 1;
        tmp[i] = b'0' + (u % 10) as u8;
        u /= 10;
    }
    if neg {
        buf.push(b'-');
    }
    buf.extend_from_slice(&tmp[i..]);
    let _ = &mut n;
}

/// Write one SQLite column value straight into `buf` as JSON without
/// allocating an intermediate `serde_json::Value` or doing a HashMap column
/// lookup for common scalar types (improvments #4). Masked and complex column
/// types fall back cleanly to `reveal_value(col, decode_to_json)`.
fn write_sqlite_col_json(
    buf: &mut Vec<u8>,
    row: &sqlx::sqlite::SqliteRow,
    col: &Column,
    ord: Option<usize>,
    is_masked: bool,
    qs: &DynQuerySet<'_>,
) -> Result<(), sqlx::Error> {
    if !is_masked && let Some(idx) = ord {
        match col.ty {
            SqlType::SmallInt | SqlType::Integer | SqlType::BigInt => {
                match row.try_get::<Option<i64>, _>(idx)? {
                    Some(n) => push_i64_ascii(buf, n),
                    None => buf.extend_from_slice(b"null"),
                }
                return Ok(());
            }
            SqlType::Boolean => {
                match row.try_get::<Option<bool>, _>(idx)? {
                    Some(true) => buf.extend_from_slice(b"true"),
                    Some(false) => buf.extend_from_slice(b"false"),
                    None => buf.extend_from_slice(b"null"),
                }
                return Ok(());
            }
            SqlType::Real | SqlType::Double => {
                match row.try_get::<Option<f64>, _>(idx)? {
                    Some(f) if f.is_finite() => {
                        let _ = serde_json::to_writer(&mut *buf, &f);
                    }
                    _ => buf.extend_from_slice(b"null"),
                }
                return Ok(());
            }
            SqlType::Text => {
                match row.try_get::<Option<String>, _>(idx)? {
                    Some(s) => {
                        let _ = serde_json::to_writer(&mut *buf, &s);
                    }
                    None => buf.extend_from_slice(b"null"),
                }
                return Ok(());
            }
            _ => {}
        }
    }
    let v = qs.reveal_value(col, decode_to_json(row, col)?);
    let _ = serde_json::to_writer(buf, &v);
    Ok(())
}

/// Postgres sibling of [`write_sqlite_col_json`] (improvments #4).
fn write_pg_col_json(
    buf: &mut Vec<u8>,
    row: &sqlx::postgres::PgRow,
    col: &Column,
    ord: Option<usize>,
    is_masked: bool,
    qs: &DynQuerySet<'_>,
) -> Result<(), sqlx::Error> {
    if !is_masked && let Some(idx) = ord {
        match col.ty {
            SqlType::SmallInt => {
                match row.try_get::<Option<i16>, _>(idx)? {
                    Some(n) => push_i64_ascii(buf, i64::from(n)),
                    None => buf.extend_from_slice(b"null"),
                }
                return Ok(());
            }
            SqlType::Integer => {
                match row.try_get::<Option<i32>, _>(idx)? {
                    Some(n) => push_i64_ascii(buf, i64::from(n)),
                    None => buf.extend_from_slice(b"null"),
                }
                return Ok(());
            }
            SqlType::BigInt => {
                match row.try_get::<Option<i64>, _>(idx)? {
                    Some(n) => push_i64_ascii(buf, n),
                    None => buf.extend_from_slice(b"null"),
                }
                return Ok(());
            }
            SqlType::Boolean => {
                match row.try_get::<Option<bool>, _>(idx)? {
                    Some(true) => buf.extend_from_slice(b"true"),
                    Some(false) => buf.extend_from_slice(b"false"),
                    None => buf.extend_from_slice(b"null"),
                }
                return Ok(());
            }
            SqlType::Real => {
                match row.try_get::<Option<f32>, _>(idx)? {
                    Some(f) if f.is_finite() => {
                        let _ = serde_json::to_writer(&mut *buf, &f);
                    }
                    _ => buf.extend_from_slice(b"null"),
                }
                return Ok(());
            }
            SqlType::Double => {
                match row.try_get::<Option<f64>, _>(idx)? {
                    Some(f) if f.is_finite() => {
                        let _ = serde_json::to_writer(&mut *buf, &f);
                    }
                    _ => buf.extend_from_slice(b"null"),
                }
                return Ok(());
            }
            SqlType::Text => {
                match pg_text_or_enum(row, col.name.as_str())? {
                    Some(s) => {
                        let _ = serde_json::to_writer(&mut *buf, &s);
                    }
                    None => buf.extend_from_slice(b"null"),
                }
                return Ok(());
            }
            _ => {}
        }
    }
    let v = qs.reveal_value(col, decode_pg_to_json(row, col)?);
    let _ = serde_json::to_writer(buf, &v);
    Ok(())
}

impl<'a> DynQuerySet<'a> {}

/// Best-effort dynamic JSON decode for an `annotate_expr` alias on SQLite
/// (gaps8 #1). Handles integers, floats, strings, booleans, and NULL.
fn decode_sqlite_dynamic_expr(row: &sqlx::sqlite::SqliteRow, alias: &str) -> serde_json::Value {
    use sqlx::Row;
    if let Ok(v) = row.try_get::<Option<i64>, _>(alias) {
        return match v {
            Some(n) => serde_json::Value::from(n),
            None => serde_json::Value::Null,
        };
    }
    if let Ok(v) = row.try_get::<Option<f64>, _>(alias) {
        return match v {
            Some(n) => serde_json::Value::from(n),
            None => serde_json::Value::Null,
        };
    }
    if let Ok(v) = row.try_get::<Option<String>, _>(alias) {
        return match v {
            Some(s) => serde_json::Value::String(s),
            None => serde_json::Value::Null,
        };
    }
    if let Ok(v) = row.try_get::<Option<bool>, _>(alias) {
        return match v {
            Some(b) => serde_json::Value::Bool(b),
            None => serde_json::Value::Null,
        };
    }
    serde_json::Value::Null
}

/// Best-effort dynamic JSON decode for an `annotate_expr` alias on Postgres
/// (gaps8 #1). Also decodes `NUMERIC` (which Postgres returns for `SUM(int)` /
/// `AVG(int)`) via `rust_decimal::Decimal` so integer sums stay JSON numbers.
fn decode_pg_dynamic_expr(row: &sqlx::postgres::PgRow, alias: &str) -> serde_json::Value {
    use rust_decimal::prelude::ToPrimitive;
    use sqlx::Row;
    if let Ok(v) = row.try_get::<Option<i64>, _>(alias) {
        return match v {
            Some(n) => serde_json::Value::from(n),
            None => serde_json::Value::Null,
        };
    }
    if let Ok(v) = row.try_get::<Option<i32>, _>(alias) {
        return match v {
            Some(n) => serde_json::Value::from(n),
            None => serde_json::Value::Null,
        };
    }
    if let Ok(v) = row.try_get::<Option<rust_decimal::Decimal>, _>(alias) {
        return match v {
            Some(d) => {
                if d.is_integer()
                    && let Some(n) = d.to_i64()
                {
                    serde_json::Value::from(n)
                } else if let Some(f) = d.to_f64() {
                    serde_json::Value::from(f)
                } else {
                    serde_json::Value::String(d.to_string())
                }
            }
            None => serde_json::Value::Null,
        };
    }
    if let Ok(v) = row.try_get::<Option<f64>, _>(alias) {
        return match v {
            Some(n) => serde_json::Value::from(n),
            None => serde_json::Value::Null,
        };
    }
    if let Ok(v) = row.try_get::<Option<String>, _>(alias) {
        return match v {
            Some(s) => serde_json::Value::String(s),
            None => serde_json::Value::Null,
        };
    }
    if let Ok(v) = row.try_get::<Option<bool>, _>(alias) {
        return match v {
            Some(b) => serde_json::Value::Bool(b),
            None => serde_json::Value::Null,
        };
    }
    serde_json::Value::Null
}

impl<'a> DynQuerySet<'a> {
    /// Terminal: fetch the first row (LIMIT 1) as a JSON object.
    /// Returns `None` when the filter matches zero rows.
    pub async fn first_as_json(
        mut self,
    ) -> Result<Option<serde_json::Map<String, serde_json::Value>>, DynError> {
        self.limit = Some(1);
        let mut rows = self.fetch_as_json().await?;
        Ok(rows.pop())
    }

    /// Column-level read against an EXPLICIT pool (not the ambient router).
    /// Mirrors [`Self::fetch_as_json`] — same visibility policy (so
    /// `.unredacted_for_backup()` reads every column, secrets included) and the
    /// same `reveal_value` decode — but runs on the pool you hand it and does
    /// NOT hydrate M2M arrays or `select_related`. Built for the data-transfer
    /// engine, which reads from a source pool that is not the app's ambient one.
    pub async fn fetch_as_json_on(
        self,
        pool: &crate::db::DbPool,
    ) -> Result<Vec<serde_json::Map<String, serde_json::Value>>, DynError> {
        let select_cols = self.visible_select_cols();
        let mut q = Query::select();
        q.from(crate::db::router::schema_qualified_table(&self.meta.table));
        for c in &select_cols {
            push_dyn_column(&mut q, &self.meta.fields, c);
        }
        for cond in &self.effective_where_clauses() {
            q.cond_where(cond.clone());
        }
        for (col, descending) in &self.order {
            let dir = if *descending { Order::Desc } else { Order::Asc };
            if self.order_nulls_last {
                q.order_by_with_nulls(Alias::new(col), dir, sea_query::NullOrdering::Last);
            } else {
                q.order_by(Alias::new(col), dir);
            }
        }
        if let Some(n) = self.limit {
            q.limit(n);
        }
        if let Some(n) = self.offset {
            q.offset(n);
        }
        let selected_cols: Vec<(&String, &Column)> = select_cols
            .iter()
            .filter_map(|col_name| {
                self.meta
                    .fields
                    .iter()
                    .find(|c| &c.name == col_name)
                    .map(|col| (col_name, col))
            })
            .collect();
        let out = match pool {
            DbPool::Sqlite(pool) => {
                let (sql, values) = q.build_sqlx(SqliteQueryBuilder);
                let rows = sqlx::query_with(sqlx::AssertSqlSafe(sql.as_str()), values)
                    .fetch_all(pool)
                    .await?;
                let mut out = Vec::with_capacity(rows.len());
                for row in rows {
                    let mut entry = serde_json::Map::new();
                    for (col_name, col_meta) in &selected_cols {
                        let v = self.reveal_value(col_meta, decode_to_json(&row, col_meta)?);
                        entry.insert((*col_name).clone(), v);
                    }
                    out.push(entry);
                }
                out
            }
            DbPool::Postgres(pool) => {
                let (sql, values) = q.build_sqlx(PostgresQueryBuilder);
                let rows = sqlx::query_with(sqlx::AssertSqlSafe(sql), values)
                    .fetch_all(pool)
                    .await?;
                let mut out = Vec::with_capacity(rows.len());
                for row in rows {
                    let mut entry = serde_json::Map::new();
                    for (col_name, col_meta) in &selected_cols {
                        let v = self.reveal_value(col_meta, decode_pg_to_json(&row, col_meta)?);
                        entry.insert((*col_name).clone(), v);
                    }
                    out.push(entry);
                }
                out
            }
        };
        Ok(out)
    }

    /// Transaction-aware single-row read: `SELECT <cols> ... LIMIT 1` for
    /// the accumulated WHERE, run on the open `tx`. Decodes every model
    /// column into a JSON map. Used by REST bulk update to read a row back
    /// on the same (uncommitted) transaction so the response reflects the
    /// in-flight write. Returns `None` when the filter matches no row.
    ///
    /// Unlike [`Self::fetch_as_json`] this does NOT hydrate M2M arrays or
    /// `select_related` — it's the column-level read the bulk write path
    /// needs, matching what the single-object PATCH read-back returns.
    pub async fn fetch_one_json_in_tx(
        self,
        tx: &mut crate::db::Transaction,
    ) -> Result<Option<serde_json::Map<String, serde_json::Value>>, DynError> {
        let mut q = Query::select();
        q.from(crate::db::router::schema_qualified_table(&self.meta.table));
        for c in &self.meta.fields {
            push_dyn_column(&mut q, &self.meta.fields, &c.name);
        }
        let where_clauses = self.effective_where_clauses();
        for cond in &where_clauses {
            q.cond_where(cond.clone());
        }
        q.limit(1);

        let mut out = match tx.backend_name() {
            "sqlite" => {
                let (sql, values) = q.build_sqlx(SqliteQueryBuilder);
                let inner = tx.as_sqlite_mut().expect("sqlite backend_name");
                let row = sqlx::query_with(sqlx::AssertSqlSafe(sql.as_str()), values)
                    .fetch_optional(&mut **inner)
                    .await?;
                match row {
                    Some(row) => {
                        let mut entry = serde_json::Map::new();
                        for col in self.meta.fields.iter().filter(|c| self.may_serialize(c)) {
                            entry.insert(col.name.clone(), decode_to_json(&row, col)?);
                        }
                        Some(entry)
                    }
                    None => None,
                }
            }
            _ => {
                let (sql, values) = q.build_sqlx(PostgresQueryBuilder);
                let inner = tx.as_pg_mut().expect("postgres backend_name");
                let row = sqlx::query_with(sqlx::AssertSqlSafe(sql), values)
                    .fetch_optional(&mut **inner)
                    .await?;
                match row {
                    Some(row) => {
                        let mut entry = serde_json::Map::new();
                        // gaps4 #3: filter through the field-visibility policy, exactly like the
                        // SQLite twin above. The PG arm used to iterate every column, leaking
                        // secret/private/Masked values on the production backend.
                        for col in self.meta.fields.iter().filter(|c| self.may_serialize(c)) {
                            entry.insert(col.name.clone(), decode_pg_to_json(&row, col)?);
                        }
                        Some(entry)
                    }
                    None => None,
                }
            }
        };
        if let Some(ref mut row) = out
            && !self.meta.m2m_relations.is_empty()
        {
            let pk_val = self
                .meta
                .pk_column()
                .and_then(|pk| row.get(&pk.name))
                .cloned();
            hydrate_m2m_into_tx(self.meta, pk_val.as_ref(), row, tx).await?;
        }
        Ok(out)
    }

    /// Transaction-aware multi-row read: `SELECT <cols> ... ` for the
    /// accumulated WHERE, run on the open `tx`, decoding every model column
    /// into a JSON map per row. The multi-row sibling of
    /// [`Self::fetch_one_json_in_tx`]; used by [`audit_snapshot_in_tx`] so an
    /// audited write inside `on_tx()` reads its pre- and after-image through
    /// the transaction (and therefore sees the tx's own uncommitted rows —
    /// the correct image for a write happening inside the same tx).
    pub async fn fetch_all_json_in_tx(
        self,
        tx: &mut crate::db::Transaction,
    ) -> Result<Vec<serde_json::Map<String, serde_json::Value>>, DynError> {
        let mut q = Query::select();
        q.from(crate::db::router::schema_qualified_table(&self.meta.table));
        // Intentionally SELECTs every model column (unlike `fetch_as_json`'s
        // `visible_select_cols()`, which trims the SELECT LIST up front): the
        // audit snapshot needs to detect a change on ANY column and this path
        // has no external reader to redact for. The per-column `may_serialize`
        // filter below still gates what lands in the returned JSON, so the
        // final shape matches the non-tx `audit_snapshot`/`fetch_as_json`
        // path column-for-column — this is not a redaction regression, just a
        // wider in-memory SELECT for an audit-only, non-reader-facing read.
        for c in &self.meta.fields {
            push_dyn_column(&mut q, &self.meta.fields, &c.name);
        }
        let where_clauses = self.effective_where_clauses();
        for cond in &where_clauses {
            q.cond_where(cond.clone());
        }

        let out = match tx.backend_name() {
            "sqlite" => {
                let (sql, values) = q.build_sqlx(SqliteQueryBuilder);
                let inner = tx.as_sqlite_mut().expect("sqlite backend_name");
                let rows = sqlx::query_with(sqlx::AssertSqlSafe(sql.as_str()), values)
                    .fetch_all(&mut **inner)
                    .await?;
                let mut out = Vec::with_capacity(rows.len());
                for row in rows {
                    let mut entry = serde_json::Map::new();
                    for col in self.meta.fields.iter().filter(|c| self.may_serialize(c)) {
                        entry.insert(col.name.clone(), decode_to_json(&row, col)?);
                    }
                    out.push(entry);
                }
                out
            }
            _ => {
                let (sql, values) = q.build_sqlx(PostgresQueryBuilder);
                let inner = tx.as_pg_mut().expect("postgres backend_name");
                let rows = sqlx::query_with(sqlx::AssertSqlSafe(sql), values)
                    .fetch_all(&mut **inner)
                    .await?;
                let mut out = Vec::with_capacity(rows.len());
                for row in rows {
                    let mut entry = serde_json::Map::new();
                    for col in self.meta.fields.iter().filter(|c| self.may_serialize(c)) {
                        entry.insert(col.name.clone(), decode_pg_to_json(&row, col)?);
                    }
                    out.push(entry);
                }
                out
            }
        };
        Ok(out)
    }

    /// Terminal: INSERT one row from a JSON map. Auto-increment integer
    /// PKs are omitted when missing or null (the backend assigns).
    /// Returns the newly-inserted row as JSON (via RETURNING * on
    /// Postgres; via last_insert_rowid → SELECT * on SQLite). The
    /// per-column JSON-to-SeaValue coercion goes through the existing
    /// `json_to_sea_value` so timestamp / uuid / json paths are the
    /// same as the typed Manager::create path.
    pub async fn insert_json(
        self,
        body: &serde_json::Map<String, serde_json::Value>,
    ) -> Result<serde_json::Map<String, serde_json::Value>, crate::orm::write::WriteError> {
        self.ensure_writable()?;

        // Phase -1 — normalise the body (strip `noform`, derive
        // `slug_from`). Shared with the tx path.
        let body_owned: serde_json::Map<String, serde_json::Value>;
        let body: &serde_json::Map<String, serde_json::Value> =
            match normalise_insert_body(self.meta, body, &self.allow_privileged) {
                Some(owned) => {
                    body_owned = owned;
                    &body_owned
                }
                None => body,
            };

        // Phase 0 — structural pre-DB validation against the ambient pool.
        // Skipped for a `.trusted()` bulk copy from a consistent source (the
        // FK-existence check would reject a cyclic / not-yet-loaded reference).
        // TaskFlow #436: run it WITHOUT early-returning so it can no longer
        // mask the value-level (Phase-1) errors below.
        let structural = if self.trusted {
            Vec::new()
        } else {
            crate::orm::validation::validate_on_create(self.meta, body).await
        };
        // Value-level validators (numeric bounds, text-format). Collecting
        // passes so every out-of-range / malformed field surfaces at once;
        // they run even under `.trusted()` (same as the old in-loop checks).
        let mut value_errors = crate::orm::validation::validate_numeric_bounds(self.meta, body);
        value_errors.extend(crate::orm::validation::validate_text_format(
            self.meta, body,
        ));

        // Phase 1 — build the INSERT + read back the PK shape (shared with
        // the tx path). Coercion / cleaner / seal failures accumulate rather
        // than abort; fields already flagged above are skipped.
        let skip = errored_field_names(&structural, &value_errors);
        let (plan, coercion_errors) = build_insert_plan(self.meta, body, self.presealed, &skip)?;
        value_errors.extend(coercion_errors);
        if let Some(err) = merge_write_errors(structural, value_errors) {
            return Err(err);
        }
        let InsertPlan {
            mut q,
            pk_name,
            pk_ty,
        } = plan;

        // gaps #77: fire `pre_save:<table>` for the dynamic-write
        // path so REST endpoints and admin form submits surface in
        // signal subscribers (audit logs, cache invalidation, search
        // index sync). Payload mirrors the typed `Manager::create`
        // shape — `{ "instance": <body JSON>, "created": true }`.
        crate::signals::emit_pre_save_by_table(
            &self.meta.table,
            serde_json::Value::Object(body.clone()),
            true,
        )
        .await;

        // audit_2 core-orm #2 — run the parent INSERT and the M2M
        // junction writes on ONE transaction so a junction failure
        // rolls the parent back instead of leaving an orphaned,
        // tag-less row durably committed. Previously the parent
        // INSERT auto-committed on the pool and the junctions were
        // written in a separate transaction; a junction failure then
        // returned `Err` while the parent stayed committed. `post_save`
        // fires only after the commit succeeds (a subscriber must never
        // observe a write that then rolled back — same reason the
        // `_in_tx` path skips the signal).
        let mut tx = match resolve_pool_dyn(self.meta, crate::db::RouteOp::Write) {
            DbPool::Sqlite(pool) => crate::db::begin_sqlite(&pool).await,
            DbPool::Postgres(pool) => crate::db::begin_pg(&pool).await,
        }?;

        let mut out = match tx.backend_name() {
            "sqlite" => {
                let (sql, vals) = q.build_sqlx(SqliteQueryBuilder);
                let res = {
                    let inner = tx.as_sqlite_mut().expect("sqlite backend_name");
                    sqlx::query_with(sqlx::AssertSqlSafe(sql.as_str()), vals)
                        .execute(&mut **inner)
                        .await
                        .map_err(|e| classify_or_sqlx(e, body))?
                };
                // Re-fetch by PK so the caller sees the row as the DB
                // stored it (defaults, autoincrement, server-side
                // coercion).
                let pk_pred = match pk_ty {
                    SqlType::Integer | SqlType::BigInt | SqlType::SmallInt => {
                        Expr::col(Alias::new(&pk_name)).eq(res.last_insert_rowid())
                    }
                    _ => {
                        // Client-supplied non-integer PK: pull it back
                        // from the body.
                        let supplied = body
                            .get(&pk_name)
                            .cloned()
                            .unwrap_or(serde_json::Value::Null);
                        let sea_value = crate::orm::write::json_to_sea_value(
                            pk_ty, &supplied, false, &pk_name, None,
                        )?;
                        Expr::col(Alias::new(&pk_name)).eq(sea_value)
                    }
                };
                let mut sel = Query::select();
                sel.from(crate::db::router::schema_qualified_table(&self.meta.table));
                for c in &self.meta.fields {
                    push_dyn_column(&mut sel, &self.meta.fields, &c.name);
                }
                sel.cond_where(Condition::all().add(pk_pred));
                let (sel_sql, sel_vals) = sel.build_sqlx(SqliteQueryBuilder);
                let mut out = serde_json::Map::new();
                {
                    let inner = tx.as_sqlite_mut().expect("sqlite backend_name");
                    let row = sqlx::query_with(sqlx::AssertSqlSafe(sel_sql), sel_vals)
                        .fetch_one(&mut **inner)
                        .await?;
                    for col in self.meta.fields.iter().filter(|c| self.may_serialize(c)) {
                        out.insert(col.name.clone(), decode_to_json(&row, col)?);
                    }
                }
                out
            }
            _ => {
                // `RETURNING *` fetches every column of the newly-inserted
                // row in one round trip. sea-query's chained
                // `returning_col` calls don't accumulate, so we use the
                // explicit "all columns" variant.
                match crate::orm::write::returning_with_text_casts(
                    self.meta.fields.iter().map(|c| (c.name.as_str(), c.ty)),
                ) {
                    Some(clause) => {
                        q.returning(clause);
                    }
                    None => {
                        q.returning_all();
                    }
                }
                let (sql, vals) = q.build_sqlx(PostgresQueryBuilder);
                let mut out = serde_json::Map::new();
                {
                    let inner = tx.as_pg_mut().expect("postgres backend_name");
                    let row = sqlx::query_with(sqlx::AssertSqlSafe(sql), vals)
                        .fetch_one(&mut **inner)
                        .await
                        .map_err(|e| classify_or_sqlx(e, body))?;
                    // gaps4 #3: filter through the field-visibility policy, exactly like the
                    // SQLite twin above. The PG arm used to iterate every column, leaking
                    // secret/private/Masked values on the production backend.
                    for col in self.meta.fields.iter().filter(|c| self.may_serialize(c)) {
                        out.insert(col.name.clone(), decode_pg_to_json(&row, col)?);
                    }
                }
                out
            }
        };

        // Phase 2 — write junction rows for every M2M relation the
        // body carried, on the SAME tx. Validation already confirmed
        // the array shape + element existence; we just mirror the ids
        // into the auto-generated `<table>_<field>` table. A failure
        // here drops `tx` (rolling back the parent INSERT) rather than
        // orphaning a committed parent.
        let pk_value = out.get(&pk_name).cloned();
        write_m2m_junctions_in_tx(self.meta, pk_value.as_ref(), body, &mut tx).await?;
        // Phase 3 — hydrate M2M arrays back into the response so the
        // caller sees `tags: [1, 2]` instead of an empty echo.
        hydrate_m2m_into_tx(self.meta, pk_value.as_ref(), &mut out, &mut tx).await?;

        tx.commit().await?;

        // gaps #77: post_save with the fully-hydrated row — fired only
        // after the commit is durable.
        crate::signals::emit_post_save_by_table(
            &self.meta.table,
            serde_json::Value::Object(out.clone()),
            true,
        )
        .await;
        // gaps3 #54: the inserted row IS the after-image; there is no before.
        // Boxed because the audit row is itself written through `insert_json` —
        // a real cycle. It terminates: the audit table is not `audited`, so
        // `record` returns before writing another.
        //
        // gaps8 #31: `out` is the row as a CLIENT may see it, so it cannot carry the
        // secret columns this insert wrote. Derive their `"changed"` markers from the
        // write set (the post-normalisation body) instead of reading a secret value
        // back; a null secret is not a recorded value, as on the typed create path.
        let marked = crate::orm::audit::secret_columns_written(
            self.meta,
            body.iter()
                .filter(|(_, v)| !v.is_null())
                .map(|(k, _)| k.as_str()),
        );
        Box::pin(crate::orm::audit::record_marked(
            self.meta,
            &crate::orm::audit::pk_of(self.meta, &out),
            crate::orm::audit::CREATE,
            None,
            Some(&out),
            &marked,
        ))
        .await;
        Ok(out)
    }

    /// Terminal: INSERT one row from a JSON map ON the passed
    /// transaction. The transactional sibling of [`Self::insert_json`]:
    /// the INSERT, the PK re-fetch, the M2M junction writes, the M2M
    /// read-back, AND the FK-existence validation all execute on `tx`
    /// rather than the ambient pool — so a caller can insert a parent
    /// and its children on one transaction and have the whole set
    /// commit (or roll back) atomically (`planning/orm_fixes.md` #2).
    ///
    /// Validation runs against the open transaction
    /// ([`crate::orm::validation::validate_on_create_in_tx`]) so a
    /// child whose FK targets a parent inserted earlier on the same
    /// (uncommitted) `tx` resolves. This is what makes a true-atomic
    /// nested create possible without the old compensating-delete
    /// dance.
    ///
    /// **Signals.** Unlike the auto-commit path, this does NOT fire
    /// `pre_save` / `post_save`. The row isn't durable until the
    /// caller commits `tx`, and a subscriber (audit log, cache
    /// invalidation, search index) firing before commit could observe
    /// — or react to — a write that then rolls back. The caller owns
    /// the commit, so the caller owns whatever post-commit signalling
    /// it wants. (The typed `Manager::create_in_tx` path makes the
    /// same choice for the same reason.)
    pub async fn insert_json_in_tx(
        self,
        body: &serde_json::Map<String, serde_json::Value>,
        tx: &mut crate::db::Transaction,
    ) -> Result<serde_json::Map<String, serde_json::Value>, crate::orm::write::WriteError> {
        self.ensure_writable()?;

        // Phase -1 — normalise (shared with the pool path).
        let body_owned: serde_json::Map<String, serde_json::Value>;
        let body: &serde_json::Map<String, serde_json::Value> =
            match normalise_insert_body(self.meta, body, &self.allow_privileged) {
                Some(owned) => {
                    body_owned = owned;
                    &body_owned
                }
                None => body,
            };

        // Phase 0 — structural validation reads through the transaction so an
        // FK at an uncommitted parent resolves. Skipped under `.trusted()` (the
        // transfer engine copying a consistent source): the FK-existence check
        // would reject a cyclic / not-yet-loaded reference even with DB-level
        // deferral, since it's an app-level SELECT, not the constraint.
        // TaskFlow #436: no early return, so Phase 0 can't mask Phase 1.
        let structural = if self.trusted {
            Vec::new()
        } else {
            crate::orm::validation::validate_on_create_in_tx(self.meta, body, tx).await
        };
        // Value-level validators (numeric bounds, text-format), collecting.
        let mut value_errors = crate::orm::validation::validate_numeric_bounds(self.meta, body);
        value_errors.extend(crate::orm::validation::validate_text_format(
            self.meta, body,
        ));

        // Phase 1 — build the INSERT (shared with the pool path). Coercion
        // errors accumulate; already-flagged fields are skipped.
        let skip = errored_field_names(&structural, &value_errors);
        let (plan, coercion_errors) = build_insert_plan(self.meta, body, self.presealed, &skip)?;
        value_errors.extend(coercion_errors);
        if let Some(err) = merge_write_errors(structural, value_errors) {
            return Err(err);
        }
        let InsertPlan {
            mut q,
            pk_name,
            pk_ty,
        } = plan;

        let out = match tx.backend_name() {
            "sqlite" => {
                let (sql, vals) = q.build_sqlx(SqliteQueryBuilder);
                let res = {
                    let inner = tx.as_sqlite_mut().expect("sqlite backend_name");
                    sqlx::query_with(sqlx::AssertSqlSafe(sql.as_str()), vals)
                        .execute(&mut **inner)
                        .await
                        .map_err(|e| classify_or_sqlx(e, body))?
                };
                // Re-fetch by PK on the same tx so the caller sees the
                // row the DB stored (defaults, autoincrement).
                let pk_pred = match pk_ty {
                    SqlType::Integer | SqlType::BigInt | SqlType::SmallInt => {
                        Expr::col(Alias::new(&pk_name)).eq(res.last_insert_rowid())
                    }
                    _ => {
                        let supplied = body
                            .get(&pk_name)
                            .cloned()
                            .unwrap_or(serde_json::Value::Null);
                        let sea_value = crate::orm::write::json_to_sea_value(
                            pk_ty, &supplied, false, &pk_name, None,
                        )?;
                        Expr::col(Alias::new(&pk_name)).eq(sea_value)
                    }
                };
                let mut sel = Query::select();
                sel.from(crate::db::router::schema_qualified_table(&self.meta.table));
                for c in &self.meta.fields {
                    push_dyn_column(&mut sel, &self.meta.fields, &c.name);
                }
                sel.cond_where(Condition::all().add(pk_pred));
                let (sel_sql, sel_vals) = sel.build_sqlx(SqliteQueryBuilder);
                let mut out = serde_json::Map::new();
                {
                    let inner = tx.as_sqlite_mut().expect("sqlite backend_name");
                    let row = sqlx::query_with(sqlx::AssertSqlSafe(sel_sql), sel_vals)
                        .fetch_one(&mut **inner)
                        .await?;
                    for col in self.meta.fields.iter().filter(|c| self.may_serialize(c)) {
                        out.insert(col.name.clone(), decode_to_json(&row, col)?);
                    }
                }
                // Phase 2/3 — junction writes + read-back on the tx.
                let pk_value = out.get(&pk_name).cloned();
                write_m2m_junctions_in_tx(self.meta, pk_value.as_ref(), body, tx).await?;
                hydrate_m2m_into_tx(self.meta, pk_value.as_ref(), &mut out, tx).await?;
                out
            }
            _ => {
                match crate::orm::write::returning_with_text_casts(
                    self.meta.fields.iter().map(|c| (c.name.as_str(), c.ty)),
                ) {
                    Some(clause) => {
                        q.returning(clause);
                    }
                    None => {
                        q.returning_all();
                    }
                }
                let (sql, vals) = q.build_sqlx(PostgresQueryBuilder);
                let mut out = serde_json::Map::new();
                {
                    let inner = tx.as_pg_mut().expect("postgres backend_name");
                    let row = sqlx::query_with(sqlx::AssertSqlSafe(sql), vals)
                        .fetch_one(&mut **inner)
                        .await
                        .map_err(|e| classify_or_sqlx(e, body))?;
                    // gaps4 #3: filter through the field-visibility policy, exactly like the
                    // SQLite twin above. The PG arm used to iterate every column, leaking
                    // secret/private/Masked values on the production backend.
                    for col in self.meta.fields.iter().filter(|c| self.may_serialize(c)) {
                        out.insert(col.name.clone(), decode_pg_to_json(&row, col)?);
                    }
                }
                let pk_value = out.get(&pk_name).cloned();
                write_m2m_junctions_in_tx(self.meta, pk_value.as_ref(), body, tx).await?;
                hydrate_m2m_into_tx(self.meta, pk_value.as_ref(), &mut out, tx).await?;
                out
            }
        };
        // gaps8 #73: the audit row is inserted through the SAME transaction, so it commits or
        // rolls back with the write. Boxed because the audit row is itself written through
        // `insert_json_in_tx`: a real cycle. It terminates, since the audit table is not
        // `audited`, so `record_in_tx_marked` returns before writing another.
        //
        // gaps8 #31: `out` is the row as a CLIENT may see it and cannot carry the secret
        // columns this insert wrote, so their `"changed"` markers come from the write set
        // (the post-normalisation body); a null secret is not a recorded value.
        if self.meta.audited {
            let marked = crate::orm::audit::secret_columns_written(
                self.meta,
                body.iter()
                    .filter(|(_, v)| !v.is_null())
                    .map(|(k, _)| k.as_str()),
            );
            Box::pin(crate::orm::audit::record_in_tx_marked(
                self.meta,
                &crate::orm::audit::pk_of(self.meta, &out),
                crate::orm::audit::CREATE,
                None,
                Some(&out),
                &marked,
                tx,
            ))
            .await;
        }
        Ok(out)
    }

    /// Transaction-aware sibling of [`Self::update_json`]. PATCH semantics —
    /// update only the columns present in `body` for the rows matched by the
    /// accumulated WHERE — but every statement runs on the open `tx` so a
    /// batch of updates commits or rolls back as a unit. M2M arrays in the
    /// body are mirrored into junction tables on the same tx. Returns the
    /// number of rows touched.
    ///
    /// Used by REST bulk update (one tx for the whole array). Mirrors the
    /// pool path's validation + `noform`/`slug_from`/`auto_now` handling;
    /// the only difference is the execution target.
    pub async fn update_json_in_tx(
        self,
        body: &serde_json::Map<String, serde_json::Value>,
        tx: &mut crate::db::Transaction,
    ) -> Result<u64, crate::orm::write::WriteError> {
        self.ensure_writable()?;

        // Phase -1 — strip `noform` + unauthorized-`privileged` columns and
        // derive `slug_from` (mirrors the pool path).
        let body_owned: serde_json::Map<String, serde_json::Value>;
        let body: &serde_json::Map<String, serde_json::Value> =
            match normalise_update_body(self.meta, body, &self.allow_privileged) {
                Some(owned) => {
                    body_owned = owned;
                    &body_owned
                }
                None => body,
            };

        // Phase -0.5 (gaps8 #104) — a `noedit` column is read-only once the row exists; the same
        // keyed read as the pool path, through the open tx.
        let body_settled: serde_json::Map<String, serde_json::Value>;
        let body: &serde_json::Map<String, serde_json::Value> = {
            let named = noedit_named(self.meta, body);
            if named.is_empty() {
                body
            } else {
                let before =
                    audit_snapshot_in_tx(self.meta, &self.live_where_clauses(), tx).await?;
                body_settled = settle_noedit(&named, body, &before)?;
                &body_settled
            }
        };

        // gaps8 #73: an audited update reads the rows it is about to change, through the
        // open tx (the same pre-image `update_json` reads on the pool).
        let audit_before = if self.meta.audited {
            audit_before_image_in_tx(self.meta, &self.live_where_clauses(), tx).await?
        } else {
            Vec::new()
        };

        // Phase 0 — structural pre-DB validation, same shape as `update_json`.
        // FK existence reads through the open tx so an FK at an uncommitted
        // sibling row in the same batch resolves. TaskFlow #436: collected,
        // not early-returned, so it can no longer mask the value-level errors.
        let structural =
            crate::orm::validation::validate_on_update_in_tx(self.meta, body, tx).await;
        let mut value_errors = crate::orm::validation::validate_numeric_bounds(self.meta, body);
        value_errors.extend(crate::orm::validation::validate_text_format(
            self.meta, body,
        ));
        // A file value the write rules refuse is judged against what the rows hold now:
        // sending the stored value back unchanged is not a new value. The rows are read
        // (through the tx) only when the body carries such a value.
        let stored_links = if crate::orm::validation::file_values_need_stored_rows(self.meta, body)
        {
            Some(audit_snapshot_in_tx(self.meta, &self.live_where_clauses(), tx).await?)
        } else {
            None
        };
        value_errors.extend(crate::orm::validation::validate_file_values(
            self.meta,
            body,
            stored_links.as_deref(),
        ));
        let skip = errored_field_names(&structural, &value_errors);

        let mut q = Query::update();
        q.table(crate::db::router::schema_qualified_table(&self.meta.table));
        let mut any = false;
        for col in &self.meta.fields {
            if col.primary_key {
                continue;
            }
            // gaps3 #55: the author is SERVER-owned. Stamped unconditionally,
            // before the body is even consulted, so a client cannot forge it by
            // putting someone else's id in the payload. `auto_user_add` stays
            // frozen on update (it fired on create); `auto_user` refreshes.
            if col.auto_user {
                q.value(
                    Alias::new(&col.name),
                    crate::orm::write::user_for_column(col.ty),
                );
                any = true;
                continue;
            }
            let Some(json) = body.get(&col.name) else {
                if col.auto_now {
                    let now_value = crate::orm::write::now_for_column(col.ty);
                    q.value(Alias::new(&col.name), now_value);
                    any = true;
                }
                continue;
            };
            // TaskFlow #436: numeric / text-format checks now run as collecting
            // passes above; skip a field already flagged (structural, numeric or
            // format) so it isn't reported twice.
            if skip.contains(&col.name) {
                continue;
            }
            // gaps3 #34: apply declared trim/lowercase to the incoming string
            // before masking / binding, so admin-form + REST writes store the
            // canonical value (the typed path is caller-controlled).
            let normalized_json = normalize_json_for_col(col, json);
            let json = normalized_json.as_ref().unwrap_or(json);
            // features #83: app-defined clean/validate hooks. Before masking, so a
            // hook sees the plaintext it is meant to inspect. Coercion / cleaner /
            // seal failures accumulate rather than abort (TaskFlow #436).
            let cleaned_json = match crate::orm::cleaners::apply(&self.meta.table, &col.name, json)
            {
                Ok(v) => v,
                Err(e) => {
                    value_errors.push(e);
                    continue;
                }
            };
            let json = cleaned_json.as_ref().unwrap_or(json);
            // gaps7 #5 / CORE-4: enforce FileField/ImageField storage-key guard
            // on the dynamic write path (not just serde Deserialize).
            if let Err(e) = crate::orm::write::validate_file_field_json(col, json) {
                value_errors.push(e);
                continue;
            }
            // Masked columns: seal the plaintext before binding so the dynamic
            // write path encrypts at rest too (audit_2 core-orm C1).
            let sealed = match crate::orm::write::seal_masked_json(col, json) {
                Ok(v) => v,
                Err(e) => {
                    value_errors.push(e);
                    continue;
                }
            };
            let sea_value = match crate::orm::write::json_to_sea_value(
                col.ty,
                sealed.as_ref().unwrap_or(json),
                col.nullable,
                &col.name,
                fk_target_pk_sql_type(col),
            ) {
                Ok(v) => v,
                Err(e) => {
                    value_errors.push(e);
                    continue;
                }
            };
            q.value(
                Alias::new(&col.name),
                crate::orm::write::bound_value_expr(col.ty, sea_value),
            );
            any = true;
        }
        // TaskFlow #436: return every field error together, before any SQL runs.
        if let Some(err) = merge_write_errors(structural, value_errors) {
            return Err(err);
        }
        let touches_m2m = self
            .meta
            .m2m_relations
            .iter()
            .any(|r| body.contains_key(&r.field_name));
        if !any && !touches_m2m {
            return Ok(0);
        }
        let where_clauses = self.effective_where_clauses();
        for cond in &where_clauses {
            q.cond_where(cond.clone());
        }

        // The PKs the WHERE matches — needed for the M2M mirror below. We
        // read them on the same tx so the bulk update sees its own
        // uncommitted siblings.
        let parent_pks: Vec<serde_json::Value> = match self.meta.pk_column() {
            Some(pk_col) => collect_parent_pks_in_tx(self.meta, pk_col, &where_clauses, tx).await?,
            None => Vec::new(),
        };

        let mut rows_affected: u64 = 0;
        if any {
            match tx.backend_name() {
                "sqlite" => {
                    let (sql, values) = q.build_sqlx(SqliteQueryBuilder);
                    let inner = tx.as_sqlite_mut().expect("sqlite backend_name");
                    rows_affected = sqlx::query_with(sqlx::AssertSqlSafe(sql.as_str()), values)
                        .execute(&mut **inner)
                        .await
                        .map_err(|e| classify_or_sqlx(e, body))?
                        .rows_affected();
                }
                _ => {
                    let (sql, values) = q.build_sqlx(PostgresQueryBuilder);
                    let inner = tx.as_pg_mut().expect("postgres backend_name");
                    rows_affected = sqlx::query_with(sqlx::AssertSqlSafe(sql), values)
                        .execute(&mut **inner)
                        .await
                        .map_err(|e| classify_or_sqlx(e, body))?
                        .rows_affected();
                }
            }
        }
        for pk in &parent_pks {
            write_m2m_junctions_in_tx(self.meta, Some(pk), body, tx).await?;
        }
        // gaps8 #73: record the UPDATE through the same tx, with the after-image re-read BY PK
        // (an update of the filtered column would otherwise find nothing), and the secret
        // columns this body SET as `"changed"` (gaps8 #31).
        if self.meta.audited && !audit_before.is_empty() {
            let written: Vec<String> = body.keys().cloned().collect();
            audit_record_update_in_tx(self.meta, audit_before, &written, tx).await;
        }
        // The REAL matched-row count — a WHERE that matched nothing must
        // report 0, exactly like `update_json` on the pool path. This used to
        // return `parent_pks.len().max(1)` whenever any column was set, so a
        // zero-row update claimed "1 affected" and a bulk update of a
        // nonexistent (or out-of-scope, gaps4 #37) pk answered 200 instead
        // of 404. An M2M-only update (no column writes) still reports the
        // rows whose junctions were rewritten.
        Ok(if any {
            rows_affected
        } else {
            parent_pks.len() as u64
        })
    }

    /// Transaction-aware sibling of [`Self::delete`]. Deletes (or
    /// soft-deletes, for a `soft_delete` model) the rows matched by the
    /// accumulated WHERE on the open `tx`, so a batch of deletes commits or
    /// rolls back as a unit. Returns the number of rows affected.
    ///
    /// Soft-delete models stamp `deleted_at = now()` (consistent with the
    /// pool path / gaps #35) unless [`Self::hard_delete`] was set.
    pub async fn delete_in_tx(self, tx: &mut crate::db::Transaction) -> Result<u64, DynError> {
        self.ensure_writable()?;
        let soft = self.meta.soft_delete && !self.hard_delete;
        let where_clauses = if soft {
            self.live_where_clauses()
        } else {
            self.effective_where_clauses()
        };
        // gaps8 #73: once the DELETE (or the soft-delete UPDATE) runs the row's old state is
        // gone, so an audited model reads its pre-image first, through the open tx.
        let audit_before = if self.meta.audited {
            audit_before_image_in_tx(self.meta, &where_clauses, tx).await?
        } else {
            Vec::new()
        };

        // Build the SQL for the active backend. Soft-delete is an UPDATE
        // stamping `deleted_at`; a hard delete is a DELETE. Each statement
        // type lowers to `(sql, values)` so the execute arm is uniform.
        let table = crate::db::router::schema_qualified_table(&self.meta.table);
        let build = |is_sqlite: bool| {
            if soft {
                let mut u = Query::update();
                u.table(table.clone());
                u.value(
                    Alias::new("deleted_at"),
                    sea_query::Value::ChronoDateTimeUtc(Some(chrono::Utc::now())),
                );
                for cond in &where_clauses {
                    u.cond_where(cond.clone());
                }
                if is_sqlite {
                    u.build_sqlx(SqliteQueryBuilder)
                } else {
                    u.build_sqlx(PostgresQueryBuilder)
                }
            } else {
                let mut d = Query::delete();
                d.from_table(table.clone());
                for cond in &where_clauses {
                    d.cond_where(cond.clone());
                }
                if is_sqlite {
                    d.build_sqlx(SqliteQueryBuilder)
                } else {
                    d.build_sqlx(PostgresQueryBuilder)
                }
            }
        };

        let rows_affected = match tx.backend_name() {
            "sqlite" => {
                let (sql, values) = build(true);
                let inner = tx.as_sqlite_mut().expect("sqlite backend_name");
                sqlx::query_with(sqlx::AssertSqlSafe(sql.as_str()), values)
                    .execute(&mut **inner)
                    .await?
                    .rows_affected()
            }
            _ => {
                let (sql, values) = build(false);
                let inner = tx.as_pg_mut().expect("postgres backend_name");
                sqlx::query_with(sqlx::AssertSqlSafe(sql), values)
                    .execute(&mut **inner)
                    .await?
                    .rows_affected()
            }
        };
        if self.meta.audited {
            let pairs = audit_pairs(self.meta, audit_before, Vec::new());
            crate::orm::audit::record_many_in_tx_marked(
                self.meta,
                crate::orm::audit::DELETE,
                pairs,
                &[],
                tx,
            )
            .await;
        }
        Ok(rows_affected)
    }

    /// Terminal: PATCH semantics — update only the columns present
    /// in `body`. The accumulated WHERE clauses narrow the target
    /// row(s). Returns the number of rows affected.
    pub async fn update_json(
        self,
        body: &serde_json::Map<String, serde_json::Value>,
    ) -> Result<u64, crate::orm::write::WriteError> {
        self.ensure_writable()?;

        // Phase -1 — strip `noform` + unauthorized-`privileged` columns
        // (server-managed fields the client must not overwrite).
        //
        // Gap 109: also auto-derive `slug_from` columns when the
        // source field is part of the update body (see
        // `apply_slug_from`'s update guard for why).
        let body_owned: serde_json::Map<String, serde_json::Value>;
        let body: &serde_json::Map<String, serde_json::Value> =
            match normalise_update_body(self.meta, body, &self.allow_privileged) {
                Some(owned) => {
                    body_owned = owned;
                    &body_owned
                }
                None => body,
            };

        // Phase -0.5 (gaps8 #104) — a `noedit` column is read-only once the row exists. One keyed
        // read of the rows this update will change, and only when the body names such a column.
        let body_settled: serde_json::Map<String, serde_json::Value>;
        let body: &serde_json::Map<String, serde_json::Value> = {
            let named = noedit_named(self.meta, body);
            if named.is_empty() {
                body
            } else {
                let before = audit_snapshot(self.meta, &self.live_where_clauses()).await?;
                body_settled = settle_noedit(&named, body, &before)?;
                &body_settled
            }
        };

        // Phase 0 — pre-DB validation. Update-shape: required-
        // field check only complains about EXPLICIT blanks
        // (preserving the partial-update contract); FK existence
        // + choices + M2M shape apply to whatever the body
        // carries.
        // gaps3 #54: the ORM keeps no pre-image, so an audited update reads the
        // rows it is about to change. Paid only by `#[umbral(audited)]` models.
        let audit_before = if self.meta.audited {
            audit_before_image(self.meta, &self.live_where_clauses()).await?
        } else {
            Vec::new()
        };

        // Phase 0 — structural validation, collected (not early-returned) so it
        // can no longer mask the value-level errors below (TaskFlow #436).
        let structural = crate::orm::validation::validate_on_update(self.meta, body).await;
        let mut value_errors = crate::orm::validation::validate_numeric_bounds(self.meta, body);
        value_errors.extend(crate::orm::validation::validate_text_format(
            self.meta, body,
        ));
        // A file value the write rules refuse is judged against what the rows hold now:
        // sending the stored value back unchanged is not a new value. The rows are read
        // only when the body carries such a value.
        let stored_links = if crate::orm::validation::file_values_need_stored_rows(self.meta, body)
        {
            Some(audit_snapshot(self.meta, &self.live_where_clauses()).await?)
        } else {
            None
        };
        value_errors.extend(crate::orm::validation::validate_file_values(
            self.meta,
            body,
            stored_links.as_deref(),
        ));
        let skip = errored_field_names(&structural, &value_errors);

        let mut q = Query::update();
        q.table(crate::db::router::schema_qualified_table(&self.meta.table));
        let mut any = false;
        for col in &self.meta.fields {
            if col.primary_key {
                continue;
            }
            // gaps3 #55: the author is SERVER-owned. Stamped unconditionally,
            // before the body is even consulted, so a client cannot forge it by
            // putting someone else's id in the payload. `auto_user_add` stays
            // frozen on update (it fired on create); `auto_user` refreshes.
            if col.auto_user {
                q.value(
                    Alias::new(&col.name),
                    crate::orm::write::user_for_column(col.ty),
                );
                any = true;
                continue;
            }
            let Some(json) = body.get(&col.name) else {
                // BUG-5 fix: `auto_now` columns refresh to
                // `Utc::now()` on every update, even if the body
                // doesn't mention them. `auto_now_add` columns
                // stay frozen (they fired on create only).
                if col.auto_now {
                    let now_value = crate::orm::write::now_for_column(col.ty);
                    q.value(Alias::new(&col.name), now_value);
                    any = true;
                }
                continue;
            };
            // TaskFlow #436: numeric bounds (BUG-11/12/13 text-format too) now run
            // as collecting passes above; skip a field already flagged so it isn't
            // reported twice.
            if skip.contains(&col.name) {
                continue;
            }
            // gaps3 #34: apply declared trim/lowercase to the incoming string
            // before masking / binding, so admin-form + REST writes store the
            // canonical value (the typed path is caller-controlled).
            let normalized_json = normalize_json_for_col(col, json);
            let json = normalized_json.as_ref().unwrap_or(json);
            // features #83: app-defined clean/validate hooks. Before masking, so a
            // hook sees the plaintext it is meant to inspect. Coercion / cleaner /
            // seal failures accumulate rather than abort (TaskFlow #436).
            let cleaned_json = match crate::orm::cleaners::apply(&self.meta.table, &col.name, json)
            {
                Ok(v) => v,
                Err(e) => {
                    value_errors.push(e);
                    continue;
                }
            };
            let json = cleaned_json.as_ref().unwrap_or(json);
            // gaps7 #5 / CORE-4: enforce FileField/ImageField storage-key guard
            // on the dynamic write path (not just serde Deserialize).
            if let Err(e) = crate::orm::write::validate_file_field_json(col, json) {
                value_errors.push(e);
                continue;
            }
            // Masked columns: seal the plaintext before binding so the dynamic
            // write path encrypts at rest too (audit_2 core-orm C1).
            let sealed = match crate::orm::write::seal_masked_json(col, json) {
                Ok(v) => v,
                Err(e) => {
                    value_errors.push(e);
                    continue;
                }
            };
            let sea_value = match crate::orm::write::json_to_sea_value(
                col.ty,
                sealed.as_ref().unwrap_or(json),
                col.nullable,
                &col.name,
                fk_target_pk_sql_type(col),
            ) {
                Ok(v) => v,
                Err(e) => {
                    value_errors.push(e);
                    continue;
                }
            };
            q.value(
                Alias::new(&col.name),
                crate::orm::write::bound_value_expr(col.ty, sea_value),
            );
            any = true;
        }
        // TaskFlow #436: return every field error together, before any SQL runs.
        if let Some(err) = merge_write_errors(structural, value_errors) {
            return Err(err);
        }
        // Detect whether the body wants to touch any M2M
        // relations. If so, we'll write junctions *after* the
        // UPDATE — and we'll need to know the matched parent
        // PKs even when no regular columns are being changed.
        let touches_m2m = self
            .meta
            .m2m_relations
            .iter()
            .any(|r| body.contains_key(&r.field_name));
        if !any && !touches_m2m {
            return Ok(0);
        }
        let where_clauses = self.effective_where_clauses();
        for cond in &where_clauses {
            q.cond_where(cond.clone());
        }

        // audit_2 core-orm #2 — run the UPDATE and the M2M junction
        // writes on ONE transaction so a junction failure rolls the
        // UPDATE back instead of leaving a half-applied write durably
        // committed. `bulk_post_save` fires only after commit.
        let mut tx = match resolve_pool_dyn(self.meta, crate::db::RouteOp::Write) {
            DbPool::Sqlite(pool) => crate::db::begin_sqlite(&pool).await,
            DbPool::Postgres(pool) => crate::db::begin_pg(&pool).await,
        }?;

        // Find every parent_id matched by the filter so we can
        // mirror the M2M arrays into each one's junction AND fire
        // `bulk_post_save:<table>` with the affected ids (gaps #77).
        // Done BEFORE the UPDATE so:
        //   - a no-op (`any = false`, `touches_m2m = true`) still
        //     gets the M2M write, and
        //   - the signal payload carries the exact PK set the WHERE
        //     matched, even when the UPDATE itself is a no-op.
        // audit_2 core-orm #4 — collect on the SAME transaction with
        // the SAME `effective_where_clauses()` the UPDATE uses (which
        // adds `deleted_at IS NULL` for soft-delete models), so the
        // signal payload and M2M targeting never pick up soft-deleted
        // rows the UPDATE itself skips.
        let parent_pks: Vec<serde_json::Value> = match self.meta.pk_column() {
            Some(pk_col) => {
                collect_parent_pks_in_tx(self.meta, pk_col, &where_clauses, &mut tx).await?
            }
            None => Vec::new(),
        };

        // audit_2 core-orm #4 — capture the UPDATE's real
        // `rows_affected` rather than deriving a matched-count from a
        // separate SELECT (which over-counted soft-deleted rows and
        // returned 1 for a no-match on PK-less models).
        let rows_affected = if any {
            match tx.backend_name() {
                "sqlite" => {
                    let (sql, values) = q.build_sqlx(SqliteQueryBuilder);
                    let inner = tx.as_sqlite_mut().expect("sqlite backend_name");
                    sqlx::query_with(sqlx::AssertSqlSafe(sql.as_str()), values)
                        .execute(&mut **inner)
                        .await
                        .map_err(|e| classify_or_sqlx(e, body))?
                        .rows_affected()
                }
                _ => {
                    let (sql, values) = q.build_sqlx(PostgresQueryBuilder);
                    let inner = tx.as_pg_mut().expect("postgres backend_name");
                    sqlx::query_with(sqlx::AssertSqlSafe(sql), values)
                        .execute(&mut **inner)
                        .await
                        .map_err(|e| classify_or_sqlx(e, body))?
                        .rows_affected()
                }
            }
        } else {
            0
        };

        for pk in &parent_pks {
            write_m2m_junctions_in_tx(self.meta, Some(pk), body, &mut tx).await?;
        }

        tx.commit().await?;

        // gaps #77: `bulk_post_save:<table>` fires after commit on the
        // dynamic path. `created = false` because this is UPDATE
        // (matches the typed bulk-save convention from gap #38). `ids`
        // is whatever the effective WHERE matched.
        crate::signals::emit_bulk_post_save_by_table(&self.meta.table, parent_pks.clone(), false)
            .await;

        // gaps3 #54: re-read by PK, not by the caller's filter — an update that
        // changed a column the filter matched on (`SET title='b' WHERE
        // title='a'`) would find nothing the second time, and the audit row would
        // claim the update wiped the data.
        if self.meta.audited && !audit_before.is_empty() {
            // gaps8 #31: both images come through the client-facing field policy, which
            // strips secret columns, so `diff` cannot see them. The helper marks the secret
            // columns this update SET (from the post-normalisation body, never by reading a
            // value back); an unchanged value written again still records "changed", which
            // is the honest answer for an audit trail. gaps8 #74: if the after-image cannot
            // be read the row is recorded as "after-image unavailable", not as a wipe.
            let written: Vec<String> = body.keys().cloned().collect();
            audit_record_after(
                self.meta,
                crate::orm::audit::UPDATE,
                audit_before,
                &parent_pks,
                &written,
            )
            .await;
        }

        // audit_2 core-orm #4 — report the UPDATE's real affected-row
        // count. For an M2M-only update (no scalar columns changed)
        // there is no UPDATE, so report the number of matched rows
        // whose junctions were mirrored.
        if any {
            Ok(rows_affected)
        } else {
            Ok(parent_pks.len() as u64)
        }
    }
}

/// The primary key of a freshly-inserted row, in its TRUE shape.
///
/// gaps4 #26 / gap #73: `insert_form` used to return a bare `i64` and hand back
/// `0` the moment a model's PK wasn't an integer (String / Uuid). That `0` is a
/// silent lie — a caller that redirects to `…/edit/{pk}` or wires a child to the
/// new parent would use `0` and address the wrong row (or none). This preserves
/// the shape so a non-integer PK round-trips out of the write.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InsertedPk {
    /// An auto-increment / integer PK (`last_insert_rowid` on SQLite, `RETURNING`
    /// on Postgres).
    Int(i64),
    /// A String or Uuid PK, in its canonical text form.
    Text(String),
    /// No PK could be determined — an empty insert (no column survived the
    /// `skip` filter) or a table with no primary key.
    None,
}

impl InsertedPk {
    /// The integer PK, if this row has one. `None` for a String/Uuid PK or an
    /// empty insert — a caller that needs an integer must decide what a
    /// non-integer PK means for it rather than silently reading `0`.
    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Self::Int(n) => Some(*n),
            _ => None,
        }
    }

    /// True when no PK was produced (empty insert / keyless table).
    pub fn is_none(&self) -> bool {
        matches!(self, Self::None)
    }
}

impl std::fmt::Display for InsertedPk {
    /// The canonical identifier text — what a redirect URL or a child FK wants.
    /// `None` renders empty, matching the old `0`-means-nothing callers that
    /// checked for an empty string.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Int(n) => write!(f, "{n}"),
            Self::Text(s) => f.write_str(s),
            Self::None => Ok(()),
        }
    }
}

/// Is this PK column an auto-increment / integer type (vs. String / Uuid)?
fn pk_is_integer(col: &Column) -> bool {
    matches!(
        col.ty,
        SqlType::SmallInt | SqlType::Integer | SqlType::BigInt
    )
}

/// Read a Postgres `RETURNING <pk>` cell into an [`InsertedPk`] of the right
/// shape: [`InsertedPk::Int`] for an integer PK, [`InsertedPk::Text`] (decoded
/// per the column's declared type) for a String/Uuid PK.
fn pg_inserted_pk(row: &sqlx::postgres::PgRow, pk: &Column) -> Result<InsertedPk, DynError> {
    if pk_is_integer(pk) {
        Ok(InsertedPk::Int(row.try_get::<i64, _>(pk.name.as_str())?))
    } else {
        Ok(InsertedPk::Text(decode_pg_to_string(row, pk)?))
    }
}

/// Decode a non-null Postgres geometry cell to a GeoJSON `serde_json::Value`
/// (the dynamic REST/admin read path). Feature-gated: without `postgis` there
/// is no geo codec, and a geometry column can only exist via a snapshot, so a
/// dynamic read of one reports the missing feature loudly.
#[cfg(feature = "postgis")]
fn pg_geometry_geojson(
    row: &sqlx::postgres::PgRow,
    name: &str,
) -> Result<serde_json::Value, sqlx::Error> {
    let geom: crate::orm::gis::Geometry = row.try_get(name)?;
    crate::orm::gis::geometry_to_geojson(&geom).map_err(|e| sqlx::Error::Decode(e.into()))
}

#[cfg(not(feature = "postgis"))]
fn pg_geometry_geojson(
    _row: &sqlx::postgres::PgRow,
    _name: &str,
) -> Result<serde_json::Value, sqlx::Error> {
    Err(sqlx::Error::Decode(
        "reading a PostGIS geometry requires the `postgis` cargo feature".into(),
    ))
}

/// Nullable twin of [`pg_geometry_geojson`].
#[cfg(feature = "postgis")]
fn pg_geometry_geojson_opt(
    row: &sqlx::postgres::PgRow,
    name: &str,
) -> Result<Option<serde_json::Value>, sqlx::Error> {
    let geom: Option<crate::orm::gis::Geometry> = row.try_get(name)?;
    geom.map(|g| {
        crate::orm::gis::geometry_to_geojson(&g).map_err(|e| sqlx::Error::Decode(e.into()))
    })
    .transpose()
}

#[cfg(not(feature = "postgis"))]
fn pg_geometry_geojson_opt(
    _row: &sqlx::postgres::PgRow,
    _name: &str,
) -> Result<Option<serde_json::Value>, sqlx::Error> {
    Err(sqlx::Error::Decode(
        "reading a PostGIS geometry requires the `postgis` cargo feature".into(),
    ))
}

/// Decode one SQLite cell to its template-friendly string form.
///
/// Public so admin-like crates can decode rows they fetched outside
/// `DynQuerySet` (typed row paths, ad-hoc joins). The dispatch mirrors
/// `bind_form_value`'s parse step in reverse.
pub fn decode_to_string(
    row: &sqlx::sqlite::SqliteRow,
    col: &Column,
) -> Result<String, sqlx::Error> {
    use chrono::{DateTime, NaiveDate, NaiveDateTime, NaiveTime, Utc};
    use serde_json::Value;
    use uuid::Uuid;

    let name = col.name.as_str();
    if col.nullable {
        return Ok(match col.ty {
            SqlType::SmallInt | SqlType::Integer => row
                .try_get::<Option<i32>, _>(name)?
                .map_or(String::new(), |v| v.to_string()),
            SqlType::BigInt => row
                .try_get::<Option<i64>, _>(name)?
                .map_or(String::new(), |v| v.to_string()),
            SqlType::Real => row
                .try_get::<Option<f32>, _>(name)?
                .map_or(String::new(), |v| v.to_string()),
            SqlType::Double => row
                .try_get::<Option<f64>, _>(name)?
                .map_or(String::new(), |v| v.to_string()),
            SqlType::Boolean => row
                .try_get::<Option<bool>, _>(name)?
                .map_or(String::new(), |v| {
                    if v { "true" } else { "false" }.to_string()
                }),
            SqlType::Text => row.try_get::<Option<String>, _>(name)?.unwrap_or_default(),
            SqlType::Date => row
                .try_get::<Option<NaiveDate>, _>(name)?
                .map_or(String::new(), |v| v.to_string()),
            SqlType::Time => row
                .try_get::<Option<NaiveTime>, _>(name)?
                .map_or(String::new(), |v| v.to_string()),
            SqlType::Timestamptz => row
                .try_get::<Option<DateTime<Utc>>, _>(name)?
                .map_or(String::new(), |v| v.to_rfc3339()),
            SqlType::Timestamp => row
                .try_get::<Option<NaiveDateTime>, _>(name)?
                .map_or(String::new(), |v| v.to_string()),
            SqlType::Uuid => row
                .try_get::<Option<Uuid>, _>(name)?
                .map_or(String::new(), |v| v.to_string()),
            SqlType::Json => row
                .try_get::<Option<Value>, _>(name)?
                .map_or(String::new(), |v| v.to_string()),
            SqlType::Array(_) => panic_array_unsupported(&col.name),
            SqlType::Inet
            | SqlType::Cidr
            | SqlType::MacAddr
            | SqlType::Xml
            | SqlType::Ltree
            | SqlType::Bit
            | SqlType::FullText => panic_pg_only_unsupported(&col.name),
            // PK lift (review #3): FK columns to a String/Uuid-PK target
            // store TEXT/UUID, not BIGINT — decode by the target PK type so
            // the admin display path doesn't fail on a non-i64 FK.
            SqlType::ForeignKey => match fk_target_pk_sql_type(col) {
                Some(SqlType::Text) => row.try_get::<Option<String>, _>(name)?.unwrap_or_default(),
                Some(SqlType::Uuid) => row
                    .try_get::<Option<Uuid>, _>(name)?
                    .map_or(String::new(), |v| v.to_string()),
                _ => row
                    .try_get::<Option<i64>, _>(name)?
                    .map_or(String::new(), |v| v.to_string()),
            },
            SqlType::Bytes => row
                .try_get::<Option<Vec<u8>>, _>(name)?
                .map_or(String::new(), |b| hex_encode(&b)),
            SqlType::Decimal
            | SqlType::BigDecimal
            | SqlType::Geometry(_)
            | SqlType::Geography(_)
            | SqlType::DecimalN(_) => panic_pg_only_unsupported(&col.name),
        });
    }
    Ok(match col.ty {
        SqlType::SmallInt | SqlType::Integer => row.try_get::<i32, _>(name)?.to_string(),
        SqlType::BigInt => row.try_get::<i64, _>(name)?.to_string(),
        SqlType::Real => row.try_get::<f32, _>(name)?.to_string(),
        SqlType::Double => row.try_get::<f64, _>(name)?.to_string(),
        SqlType::Boolean => if row.try_get::<bool, _>(name)? {
            "true"
        } else {
            "false"
        }
        .to_string(),
        SqlType::Text => row.try_get::<String, _>(name)?,
        SqlType::Date => row.try_get::<NaiveDate, _>(name)?.to_string(),
        SqlType::Time => row.try_get::<NaiveTime, _>(name)?.to_string(),
        SqlType::Timestamptz => row.try_get::<DateTime<Utc>, _>(name)?.to_rfc3339(),
        SqlType::Timestamp => row.try_get::<NaiveDateTime, _>(name)?.to_string(),
        SqlType::Uuid => row.try_get::<Uuid, _>(name)?.to_string(),
        SqlType::Json => row.try_get::<Value, _>(name)?.to_string(),
        SqlType::Array(_) => panic_array_unsupported(&col.name),
        SqlType::Inet
        | SqlType::Cidr
        | SqlType::MacAddr
        | SqlType::Xml
        | SqlType::Ltree
        | SqlType::Bit
        | SqlType::FullText => panic_pg_only_unsupported(&col.name),
        SqlType::ForeignKey => match fk_target_pk_sql_type(col) {
            Some(SqlType::Text) => row.try_get::<String, _>(name)?,
            Some(SqlType::Uuid) => row.try_get::<Uuid, _>(name)?.to_string(),
            _ => row.try_get::<i64, _>(name)?.to_string(),
        },
        SqlType::Bytes => hex_encode(&row.try_get::<Vec<u8>, _>(name)?),
        SqlType::Decimal
        | SqlType::BigDecimal
        | SqlType::DecimalN(_)
        | SqlType::Geometry(_)
        | SqlType::Geography(_) => panic_pg_only_unsupported(&col.name),
    })
}

/// Decode one Postgres cell to its template-friendly string form.
///
/// Decode a Postgres text column, tolerating a value whose column is actually a
/// NATIVE ENUM type (`CREATE TYPE ... AS ENUM`). umbral models a closed set as a
/// `TEXT`-backed choices column, but a raw / un-migrated source DB stores it as a
/// native enum; sqlx's checked `try_get::<String>` rejects the user-defined enum
/// OID even though the wire value IS its label text. When the checked decode
/// fails, retry with the unchecked path (which skips the type-compatibility
/// check and decodes the label bytes) so the choices column reads its label. A
/// genuine `TEXT` column always takes the checked path. Closes features #89b.
fn pg_text_or_enum(row: &sqlx::postgres::PgRow, name: &str) -> Result<Option<String>, sqlx::Error> {
    match row.try_get::<Option<String>, _>(name) {
        Ok(v) => Ok(v),
        // A native enum OID fails the compatibility check; its bytes are the
        // label, so the unchecked decode reads it correctly.
        Err(_) => row.try_get_unchecked::<Option<String>, _>(name),
    }
}

/// Sibling of [`decode_to_string`] for the Postgres backend. Same
/// dispatch table on `SqlType`; the only difference is the executor
/// type (`PgRow` instead of `SqliteRow`) and a handful of types that
/// Postgres binds differently — `i32` for SmallInt instead of SQLite's
/// affinity-coerced `i32`, native bool, native chrono / uuid /
/// serde_json::Value. Array / Inet / Cidr / MacAddr / FullText all
/// live on Postgres natively but are decoded as their JSON string
/// shape here (the admin templates only need a printable form).
pub fn decode_pg_to_string(
    row: &sqlx::postgres::PgRow,
    col: &Column,
) -> Result<String, sqlx::Error> {
    use chrono::{DateTime, NaiveDate, NaiveDateTime, NaiveTime, Utc};
    use serde_json::Value;
    use uuid::Uuid;

    let name = col.name.as_str();
    if col.nullable {
        return Ok(match col.ty {
            SqlType::SmallInt => row
                .try_get::<Option<i16>, _>(name)?
                .map_or(String::new(), |v| v.to_string()),
            SqlType::Integer => row
                .try_get::<Option<i32>, _>(name)?
                .map_or(String::new(), |v| v.to_string()),
            SqlType::BigInt => row
                .try_get::<Option<i64>, _>(name)?
                .map_or(String::new(), |v| v.to_string()),
            SqlType::Real => row
                .try_get::<Option<f32>, _>(name)?
                .map_or(String::new(), |v| v.to_string()),
            SqlType::Double => row
                .try_get::<Option<f64>, _>(name)?
                .map_or(String::new(), |v| v.to_string()),
            SqlType::Boolean => row
                .try_get::<Option<bool>, _>(name)?
                .map_or(String::new(), |v| {
                    if v { "true" } else { "false" }.to_string()
                }),
            SqlType::Text => pg_text_or_enum(row, name)?.unwrap_or_default(),
            SqlType::Date => row
                .try_get::<Option<NaiveDate>, _>(name)?
                .map_or(String::new(), |v| v.to_string()),
            SqlType::Time => row
                .try_get::<Option<NaiveTime>, _>(name)?
                .map_or(String::new(), |v| v.to_string()),
            SqlType::Timestamptz => row
                .try_get::<Option<DateTime<Utc>>, _>(name)?
                .map_or(String::new(), |v| v.to_rfc3339()),
            SqlType::Timestamp => row
                .try_get::<Option<NaiveDateTime>, _>(name)?
                .map_or(String::new(), |v| v.to_string()),
            SqlType::Uuid => row
                .try_get::<Option<Uuid>, _>(name)?
                .map_or(String::new(), |v| v.to_string()),
            SqlType::Json => row
                .try_get::<Option<Value>, _>(name)?
                .map_or(String::new(), |v| v.to_string()),
            // Array / network / FullText decode as their printable forms.
            // Pg drivers hand back typed Vec / IpNetwork / etc.; we lift
            // through a best-effort string decode for now since the admin
            // only needs a glance. Decode failures fall through to empty
            // string (the admin still renders something useful).
            // gaps8 #71: xml / ltree / bit varying are read as `CAST(col AS text)`; a decode that
            // still fails is an ORM bug to surface, never an empty string.
            SqlType::Xml | SqlType::Ltree | SqlType::Bit => row
                .try_get::<Option<String>, _>(name)
                .map_err(|e| text_backed_decode_error(col, e))?
                .unwrap_or_default(),
            SqlType::Array(_)
            | SqlType::Inet
            | SqlType::Cidr
            | SqlType::MacAddr
            | SqlType::FullText => row
                .try_get::<Option<String>, _>(name)
                .ok()
                .flatten()
                .unwrap_or_default(),
            // PK lift (review #3): FK to a String/Uuid-PK target is a
            // TEXT/native-uuid column on PG — decode by the target PK type.
            SqlType::ForeignKey => match fk_target_pk_sql_type(col) {
                Some(SqlType::Text) => row.try_get::<Option<String>, _>(name)?.unwrap_or_default(),
                Some(SqlType::Uuid) => row
                    .try_get::<Option<Uuid>, _>(name)?
                    .map_or(String::new(), |v| v.to_string()),
                _ => row
                    .try_get::<Option<i64>, _>(name)?
                    .map_or(String::new(), |v| v.to_string()),
            },
            SqlType::Bytes => row
                .try_get::<Option<Vec<u8>>, _>(name)?
                .map_or(String::new(), |b| hex_encode(&b)),
            SqlType::Decimal | SqlType::DecimalN(_) => row
                .try_get::<Option<rust_decimal::Decimal>, _>(name)?
                .map_or(String::new(), |v| v.to_string()),
            SqlType::BigDecimal => row
                .try_get::<Option<bigdecimal::BigDecimal>, _>(name)?
                .map_or(String::new(), |v| v.to_string()),
            SqlType::Geometry(_) | SqlType::Geography(_) => {
                pg_geometry_geojson_opt(row, name)?.map_or(String::new(), |v| v.to_string())
            }
        });
    }
    Ok(match col.ty {
        SqlType::SmallInt => row.try_get::<i16, _>(name)?.to_string(),
        SqlType::Integer => row.try_get::<i32, _>(name)?.to_string(),
        SqlType::BigInt => row.try_get::<i64, _>(name)?.to_string(),
        SqlType::Real => row.try_get::<f32, _>(name)?.to_string(),
        SqlType::Double => row.try_get::<f64, _>(name)?.to_string(),
        SqlType::Boolean => if row.try_get::<bool, _>(name)? {
            "true"
        } else {
            "false"
        }
        .to_string(),
        SqlType::Text => pg_text_or_enum(row, name)?.unwrap_or_default(),
        SqlType::Date => row.try_get::<NaiveDate, _>(name)?.to_string(),
        SqlType::Time => row.try_get::<NaiveTime, _>(name)?.to_string(),
        SqlType::Timestamptz => row.try_get::<DateTime<Utc>, _>(name)?.to_rfc3339(),
        SqlType::Timestamp => row.try_get::<NaiveDateTime, _>(name)?.to_string(),
        SqlType::Uuid => row.try_get::<Uuid, _>(name)?.to_string(),
        SqlType::Json => row.try_get::<Value, _>(name)?.to_string(),
        // Same as the nullable branch: lift through best-effort string.
        // gaps8 #71: see the nullable branch above.
        SqlType::Xml | SqlType::Ltree | SqlType::Bit => row
            .try_get::<String, _>(name)
            .map_err(|e| text_backed_decode_error(col, e))?,
        SqlType::Array(_)
        | SqlType::Inet
        | SqlType::Cidr
        | SqlType::MacAddr
        | SqlType::FullText => row.try_get::<String, _>(name).unwrap_or_default(),
        SqlType::ForeignKey => match fk_target_pk_sql_type(col) {
            Some(SqlType::Text) => row.try_get::<String, _>(name)?,
            Some(SqlType::Uuid) => row.try_get::<Uuid, _>(name)?.to_string(),
            _ => row.try_get::<i64, _>(name)?.to_string(),
        },
        SqlType::Bytes => hex_encode(&row.try_get::<Vec<u8>, _>(name)?),
        SqlType::Decimal | SqlType::DecimalN(_) => {
            row.try_get::<rust_decimal::Decimal, _>(name)?.to_string()
        }
        SqlType::BigDecimal => row.try_get::<bigdecimal::BigDecimal, _>(name)?.to_string(),
        SqlType::Geometry(_) | SqlType::Geography(_) => pg_geometry_geojson(row, name)?.to_string(),
    })
}

/// Decode one SQLite cell to a `serde_json::Value` that preserves the
/// column's JSON shape (numbers stay numbers, booleans stay booleans,
/// dates render as ISO strings, JSON columns nest verbatim, NULLs
/// become `Value::Null`). This is the row → JSON converter the REST
/// plugin's auto-CRUD list / detail handlers feed straight into their
/// HTTP body.
/// Alias-aware sibling of [`decode_to_json`] — same decode logic but
/// pulls from a different column name (the aliased name in a JOIN
/// SELECT). Used by `QuerySet::join_related` to read child columns
/// out of a JOIN row where every child column is exposed as
/// `<field>__<col>`. Cheap clone of `Column` because the existing
/// decoder is keyed off `col.name.as_str()`.
pub fn decode_to_json_aliased(
    row: &sqlx::sqlite::SqliteRow,
    col: &Column,
    alias: &str,
) -> Result<serde_json::Value, sqlx::Error> {
    let mut aliased = col.clone();
    aliased.name = alias.to_string();
    decode_to_json(row, &aliased)
}

/// Postgres counterpart to [`decode_to_json_aliased`].
pub fn decode_pg_to_json_aliased(
    row: &sqlx::postgres::PgRow,
    col: &Column,
    alias: &str,
) -> Result<serde_json::Value, sqlx::Error> {
    let mut aliased = col.clone();
    aliased.name = alias.to_string();
    decode_pg_to_json(row, &aliased)
}

/// PK lift Pass A — when `col` is an FK column (`SqlType::ForeignKey`)
/// pointing at a model whose PK is a `String` / `Uuid` (not the
/// default `i64`), the decoder needs to bind as `String` instead of
/// `i64` or sqlx errors with "Rust type i64 not compatible with SQL
/// type TEXT".
///
/// Looks the target table up in the model registry and reads its
/// PK column's `SqlType`. Returns `None` when:
///   - `col` isn't an FK (caller falls back to the normal arm),
///   - the FK has no target (defensive — shouldn't happen in
///     practice since the macro always sets `fk_target` on FK
///     columns),
///   - the target isn't in the registry (only possible when an
///     internal call site fires before `App::build()` finishes
///     wiring plugins).
///
/// PK lift Pass E — O(1) lookup via the `pk_meta_for_table` cache
/// (was O(n) `Vec<ModelMeta>` clone + linear scan per call). The
/// cache initialises lazily on first post-`App::build` call and
/// serves from a `HashMap` for every subsequent lookup. In a hot
/// decode loop (e.g. 1000 rows × 50 columns × per-FK decode) this
/// drops the per-row registry-walk cost from a few milliseconds
/// to a single hashmap probe.
/// Add one model column to a dynamic SELECT list (gaps8 #71).
///
/// `xml`, `ltree` and `bit varying` columns decode as strings, but sqlx's `String`
/// decode accepts only text-like Postgres types, so those three are selected as
/// `CAST("col" AS text) AS "col"`, the same projection the typed read path uses
/// ([`crate::orm::queryset::push_typed_column`]). Every other column, and a name the
/// model does not declare, is selected exactly as before.
pub(crate) fn push_dyn_column(sel: &mut sea_query::SelectStatement, fields: &[Column], name: &str) {
    match fields.iter().find(|c| c.name == name) {
        Some(c) => crate::orm::queryset::push_typed_column(sel, &c.name, c.ty),
        None => {
            sel.column(Alias::new(name));
        }
    }
}

/// The error for a Postgres `xml` / `ltree` / `bit varying` cell that reached a decoder
/// WITHOUT the `CAST(.. AS text)` projection (gaps8 #71).
///
/// This is an ORM bug (a SELECT builder that forgot the cast), not bad stored data, so
/// the message says so and the same text is logged here: the API's opaque `internal`
/// answer then still leaves an actionable line in the server log. The decoders have no
/// table name (a [`Column`] does not carry one), so the message names the column and its
/// declared type; the log line of the failing request names the rest.
fn text_backed_decode_error(col: &Column, source: sqlx::Error) -> sqlx::Error {
    let msg = format!(
        "umbral internal error: column `{}` ({:?}) was read without its CAST(.. AS text) \
         projection, so it could not be decoded as text ({source}). This is a bug in the ORM's \
         SELECT builder, not in the stored data",
        col.name, col.ty
    );
    tracing::error!(column = %col.name, ty = ?col.ty, "{msg}");
    sqlx::Error::ColumnDecode {
        index: col.name.clone(),
        source: msg.into(),
    }
}

fn fk_target_pk_sql_type(col: &Column) -> Option<SqlType> {
    if !matches!(col.ty, SqlType::ForeignKey) {
        return None;
    }
    let target_table = col.fk_target.as_deref()?;
    crate::migrate::pk_meta_for_table(target_table).map(|(_, ty)| ty)
}

pub fn decode_to_json(
    row: &sqlx::sqlite::SqliteRow,
    col: &Column,
) -> Result<serde_json::Value, sqlx::Error> {
    use chrono::{DateTime, NaiveDate, NaiveDateTime, NaiveTime, Utc};
    use serde_json::Value;
    use uuid::Uuid;

    let name = col.name.as_str();
    if col.nullable {
        return Ok(match col.ty {
            SqlType::SmallInt | SqlType::Integer => row
                .try_get::<Option<i32>, _>(name)?
                .map_or(Value::Null, Value::from),
            SqlType::BigInt => row
                .try_get::<Option<i64>, _>(name)?
                .map_or(Value::Null, Value::from),
            SqlType::Real => row
                .try_get::<Option<f32>, _>(name)?
                .map_or(Value::Null, |v| Value::from(v as f64)),
            SqlType::Double => row
                .try_get::<Option<f64>, _>(name)?
                .map_or(Value::Null, Value::from),
            SqlType::Boolean => row
                .try_get::<Option<bool>, _>(name)?
                .map_or(Value::Null, Value::from),
            SqlType::Text => row
                .try_get::<Option<String>, _>(name)?
                .map_or(Value::Null, Value::from),
            SqlType::Date => row
                .try_get::<Option<NaiveDate>, _>(name)?
                .map_or(Value::Null, |v| Value::from(v.to_string())),
            SqlType::Time => row
                .try_get::<Option<NaiveTime>, _>(name)?
                .map_or(Value::Null, |v| Value::from(v.to_string())),
            SqlType::Timestamptz => row
                .try_get::<Option<DateTime<Utc>>, _>(name)?
                .map_or(Value::Null, |v| Value::from(v.to_rfc3339())),
            SqlType::Timestamp => row
                .try_get::<Option<NaiveDateTime>, _>(name)?
                .map_or(Value::Null, |v| Value::from(v.to_string())),
            SqlType::Uuid => row
                .try_get::<Option<Uuid>, _>(name)?
                .map_or(Value::Null, |v| Value::from(v.to_string())),
            SqlType::Json => row
                .try_get::<Option<Value>, _>(name)?
                .unwrap_or(Value::Null),
            SqlType::Array(_) => panic_array_unsupported(&col.name),
            SqlType::Inet
            | SqlType::Cidr
            | SqlType::MacAddr
            | SqlType::Xml
            | SqlType::Ltree
            | SqlType::Bit
            | SqlType::FullText => panic_pg_only_unsupported(&col.name),
            // PK lift Pass A: FK columns that target a String /
            // Uuid PK store their values as TEXT, not BIGINT. Probe
            // the target meta to pick the right Rust type for the
            // bind.
            SqlType::ForeignKey => match fk_target_pk_sql_type(col) {
                Some(SqlType::Text) => row
                    .try_get::<Option<String>, _>(name)?
                    .map_or(Value::Null, Value::from),
                Some(SqlType::Uuid) => row
                    .try_get::<Option<Uuid>, _>(name)?
                    .map_or(Value::Null, |v| Value::from(v.to_string())),
                _ => row
                    .try_get::<Option<i64>, _>(name)?
                    .map_or(Value::Null, Value::from),
            },
            SqlType::Bytes => row
                .try_get::<Option<Vec<u8>>, _>(name)?
                .map_or(Value::Null, |b| bytes_to_json(&b)),
            SqlType::Decimal
            | SqlType::BigDecimal
            | SqlType::Geometry(_)
            | SqlType::Geography(_)
            | SqlType::DecimalN(_) => panic_pg_only_unsupported(&col.name),
        });
    }
    Ok(match col.ty {
        SqlType::SmallInt | SqlType::Integer => Value::from(row.try_get::<i32, _>(name)?),
        SqlType::BigInt => Value::from(row.try_get::<i64, _>(name)?),
        SqlType::Real => Value::from(row.try_get::<f32, _>(name)? as f64),
        SqlType::Double => Value::from(row.try_get::<f64, _>(name)?),
        SqlType::Boolean => Value::from(row.try_get::<bool, _>(name)?),
        SqlType::Text => Value::from(row.try_get::<String, _>(name)?),
        SqlType::Date => Value::from(row.try_get::<NaiveDate, _>(name)?.to_string()),
        SqlType::Time => Value::from(row.try_get::<NaiveTime, _>(name)?.to_string()),
        SqlType::Timestamptz => Value::from(row.try_get::<DateTime<Utc>, _>(name)?.to_rfc3339()),
        SqlType::Timestamp => Value::from(row.try_get::<NaiveDateTime, _>(name)?.to_string()),
        SqlType::Uuid => Value::from(row.try_get::<Uuid, _>(name)?.to_string()),
        SqlType::Json => row.try_get::<Value, _>(name)?,
        SqlType::Array(_) => panic_array_unsupported(&col.name),
        SqlType::Inet
        | SqlType::Cidr
        | SqlType::MacAddr
        | SqlType::Xml
        | SqlType::Ltree
        | SqlType::Bit
        | SqlType::FullText => panic_pg_only_unsupported(&col.name),
        // PK lift Pass A: see the nullable arm above for the same
        // String/Uuid target dispatch.
        SqlType::ForeignKey => match fk_target_pk_sql_type(col) {
            Some(SqlType::Text) => Value::from(row.try_get::<String, _>(name)?),
            Some(SqlType::Uuid) => Value::from(row.try_get::<Uuid, _>(name)?.to_string()),
            _ => Value::from(row.try_get::<i64, _>(name)?),
        },
        SqlType::Bytes => bytes_to_json(&row.try_get::<Vec<u8>, _>(name)?),
        SqlType::Decimal
        | SqlType::BigDecimal
        | SqlType::DecimalN(_)
        | SqlType::Geometry(_)
        | SqlType::Geography(_) => panic_pg_only_unsupported(&col.name),
    })
}

/// Postgres sibling of [`decode_to_json`]. Same dispatch table; the
/// only difference is the executor type (`PgRow`) and the i16 path
/// for SmallInt (PG binds i16, SQLite affinity-coerces to i32).
pub fn decode_pg_to_json(
    row: &sqlx::postgres::PgRow,
    col: &Column,
) -> Result<serde_json::Value, sqlx::Error> {
    use chrono::{DateTime, NaiveDate, NaiveDateTime, NaiveTime, Utc};
    use serde_json::Value;
    use uuid::Uuid;

    let name = col.name.as_str();
    if col.nullable {
        return Ok(match col.ty {
            SqlType::SmallInt => row
                .try_get::<Option<i16>, _>(name)?
                .map_or(Value::Null, Value::from),
            SqlType::Integer => row
                .try_get::<Option<i32>, _>(name)?
                .map_or(Value::Null, Value::from),
            SqlType::BigInt => row
                .try_get::<Option<i64>, _>(name)?
                .map_or(Value::Null, Value::from),
            SqlType::Real => row
                .try_get::<Option<f32>, _>(name)?
                .map_or(Value::Null, |v| Value::from(v as f64)),
            SqlType::Double => row
                .try_get::<Option<f64>, _>(name)?
                .map_or(Value::Null, Value::from),
            SqlType::Boolean => row
                .try_get::<Option<bool>, _>(name)?
                .map_or(Value::Null, Value::from),
            SqlType::Text => pg_text_or_enum(row, name)?.map_or(Value::Null, Value::from),
            SqlType::Date => row
                .try_get::<Option<NaiveDate>, _>(name)?
                .map_or(Value::Null, |v| Value::from(v.to_string())),
            SqlType::Time => row
                .try_get::<Option<NaiveTime>, _>(name)?
                .map_or(Value::Null, |v| Value::from(v.to_string())),
            SqlType::Timestamptz => row
                .try_get::<Option<DateTime<Utc>>, _>(name)?
                .map_or(Value::Null, |v| Value::from(v.to_rfc3339())),
            SqlType::Timestamp => row
                .try_get::<Option<NaiveDateTime>, _>(name)?
                .map_or(Value::Null, |v| Value::from(v.to_string())),
            SqlType::Uuid => row
                .try_get::<Option<Uuid>, _>(name)?
                .map_or(Value::Null, |v| Value::from(v.to_string())),
            SqlType::Json => row
                .try_get::<Option<Value>, _>(name)?
                .unwrap_or(Value::Null),
            // gaps8 #71: xml / ltree / bit varying are read as `CAST(col AS text)`; a decode that
            // still fails is an ORM bug to surface, never a `null` for a stored value.
            SqlType::Xml | SqlType::Ltree | SqlType::Bit => row
                .try_get::<Option<String>, _>(name)
                .map_err(|e| text_backed_decode_error(col, e))?
                .map_or(Value::Null, Value::from),
            SqlType::Array(_)
            | SqlType::Inet
            | SqlType::Cidr
            | SqlType::MacAddr
            | SqlType::FullText => row
                .try_get::<Option<String>, _>(name)
                .ok()
                .flatten()
                .map_or(Value::Null, Value::from),
            // PK lift Pass A: see the SQLite path for the same
            // String/Uuid target dispatch.
            SqlType::ForeignKey => match fk_target_pk_sql_type(col) {
                Some(SqlType::Text) => row
                    .try_get::<Option<String>, _>(name)?
                    .map_or(Value::Null, Value::from),
                Some(SqlType::Uuid) => row
                    .try_get::<Option<Uuid>, _>(name)?
                    .map_or(Value::Null, |v| Value::from(v.to_string())),
                _ => row
                    .try_get::<Option<i64>, _>(name)?
                    .map_or(Value::Null, Value::from),
            },
            SqlType::Bytes => row
                .try_get::<Option<Vec<u8>>, _>(name)?
                .map_or(Value::Null, |b| bytes_to_json(&b)),
            SqlType::Decimal | SqlType::DecimalN(_) => row
                .try_get::<Option<rust_decimal::Decimal>, _>(name)?
                .map_or(Value::Null, |v| Value::from(v.to_string())),
            SqlType::BigDecimal => row
                .try_get::<Option<bigdecimal::BigDecimal>, _>(name)?
                .map_or(Value::Null, |v| Value::from(v.to_string())),
            SqlType::Geometry(_) | SqlType::Geography(_) => {
                pg_geometry_geojson_opt(row, name)?.unwrap_or(Value::Null)
            }
        });
    }
    Ok(match col.ty {
        SqlType::SmallInt => Value::from(row.try_get::<i16, _>(name)?),
        SqlType::Integer => Value::from(row.try_get::<i32, _>(name)?),
        SqlType::BigInt => Value::from(row.try_get::<i64, _>(name)?),
        SqlType::Real => Value::from(row.try_get::<f32, _>(name)? as f64),
        SqlType::Double => Value::from(row.try_get::<f64, _>(name)?),
        SqlType::Boolean => Value::from(row.try_get::<bool, _>(name)?),
        SqlType::Text => pg_text_or_enum(row, name)?.map_or(Value::Null, Value::from),
        SqlType::Date => Value::from(row.try_get::<NaiveDate, _>(name)?.to_string()),
        SqlType::Time => Value::from(row.try_get::<NaiveTime, _>(name)?.to_string()),
        SqlType::Timestamptz => Value::from(row.try_get::<DateTime<Utc>, _>(name)?.to_rfc3339()),
        SqlType::Timestamp => Value::from(row.try_get::<NaiveDateTime, _>(name)?.to_string()),
        SqlType::Uuid => Value::from(row.try_get::<Uuid, _>(name)?.to_string()),
        SqlType::Json => row.try_get::<Value, _>(name)?,
        SqlType::Array(_)
        | SqlType::Inet
        | SqlType::Cidr
        | SqlType::MacAddr
        | SqlType::FullText => row
            .try_get::<String, _>(name)
            .map(Value::from)
            .unwrap_or(Value::Null),
        // gaps8 #71: see the nullable branch above.
        SqlType::Xml | SqlType::Ltree | SqlType::Bit => Value::from(
            row.try_get::<String, _>(name)
                .map_err(|e| text_backed_decode_error(col, e))?,
        ),
        // PK lift Pass A: FK columns dispatch on their target's PK
        // type (i64 / String / Uuid).
        SqlType::ForeignKey => match fk_target_pk_sql_type(col) {
            Some(SqlType::Text) => Value::from(row.try_get::<String, _>(name)?),
            Some(SqlType::Uuid) => Value::from(row.try_get::<Uuid, _>(name)?.to_string()),
            _ => Value::from(row.try_get::<i64, _>(name)?),
        },
        SqlType::Bytes => bytes_to_json(&row.try_get::<Vec<u8>, _>(name)?),
        SqlType::Decimal | SqlType::DecimalN(_) => {
            Value::from(row.try_get::<rust_decimal::Decimal, _>(name)?.to_string())
        }
        SqlType::BigDecimal => {
            Value::from(row.try_get::<bigdecimal::BigDecimal, _>(name)?.to_string())
        }
        SqlType::Geometry(_) | SqlType::Geography(_) => pg_geometry_geojson(row, name)?,
    })
}

/// Apply a column's declared `#[umbral(trim)]` / `#[umbral(lowercase)]`
/// normalization to a string value (gaps3 #34). `trim` runs first (so a
/// then-empty value falls into the empty/NULL branch), then `lowercase`.
/// No-op when neither flag is set. Only string columns ever carry these flags
/// (the derive rejects them elsewhere), so this is unreachable for non-strings.
fn normalize_str(col: &Column, s: &str) -> String {
    let trimmed = if col.trim { s.trim() } else { s };
    if col.lowercase {
        trimmed.to_lowercase()
    } else {
        trimmed.to_string()
    }
}

/// The JSON-path companion to [`normalize_str`]: returns a normalized owned
/// `String` value when the column declares trim/lowercase AND the incoming
/// JSON is a string, else `None` (the caller keeps the original borrow). A
/// non-string JSON value on a normalized column is left untouched — the type
/// mismatch surfaces later in `json_to_sea_value` as it would today.
fn normalize_json_for_col(col: &Column, v: &serde_json::Value) -> Option<serde_json::Value> {
    if !(col.trim || col.lowercase) {
        return None;
    }
    let s = v.as_str()?;
    Some(serde_json::Value::String(normalize_str(col, s)))
}

/// Convert one form-submitted string into a `SeaValue` ready for
/// binding. Handles the "empty + nullable" case explicitly so a blank
/// form field produces SQL NULL instead of an empty-string mismatch
/// for numeric columns. The rest of the conversion delegates to
/// [`json_to_sea_value`] by wrapping the value as `JsonValue::String`,
/// which already understands "true"/"false" booleans and RFC3339
/// timestamps the HTML form layer hands in.
fn form_str_to_sea_value(col: &Column, raw: &str) -> Result<SeaValue, WriteError> {
    // gaps3 #34: apply declared trim/lowercase before any parsing, so the
    // empty/NULL check below sees the post-trim value (a field that trims to
    // empty is treated as blank).
    let normalized = normalize_str(col, raw);
    let raw = normalized.as_str();
    if raw.is_empty() {
        if col.ty == SqlType::Boolean {
            // Unchecked checkbox = false, not NULL.
            return Ok(SeaValue::Bool(Some(false)));
        }
        if col.nullable {
            return Ok(null_for(col.ty));
        }
        return Err(WriteError::RequiredFieldMissing {
            field: col.name.clone(),
        });
    }
    // #116: JSON / Array columns must PARSE the form string so the
    // typed input becomes a real JsonValue::Object / Array / etc.
    // Pre-fix every form value was wrapped as JsonValue::String —
    // typing `{"k": 1}` into a JSON textarea stored the literal
    // text `"\"{\\\"k\\\": 1}\""` rather than the object.
    //
    // serde_json::from_str rejects unbalanced braces / missing
    // quotes / etc.; we surface that as a WriteError::Validator so
    // the admin's inline error renders "Not valid JSON: <reason>"
    // instead of either silently storing junk OR crashing the
    // write with a raw sqlx Protocol error downstream.
    if matches!(col.ty, SqlType::Json | SqlType::Array(_)) {
        let parsed: serde_json::Value =
            serde_json::from_str(raw).map_err(|e| WriteError::Validator {
                field: col.name.clone(),
                message: format!("Not valid JSON: {e}"),
            })?;
        return json_to_sea_value(col.ty, &parsed, col.nullable, &col.name, None);
    }
    if matches!(col.ty, SqlType::ForeignKey) {
        return match fk_target_pk_sql_type(col) {
            Some(SqlType::Text) => Ok(SeaValue::String(Some(raw.to_string()))),
            Some(SqlType::Uuid) => uuid::Uuid::parse_str(raw)
                .map(|v| SeaValue::Uuid(Some(v)))
                .map_err(|_| WriteError::TypeMismatch {
                    field: col.name.clone(),
                    expected: SqlType::Uuid,
                    got: raw.to_string(),
                }),
            _ => raw
                .parse::<i64>()
                .map(|v| SeaValue::BigInt(Some(v)))
                .map_err(|_| WriteError::TypeMismatch {
                    field: col.name.clone(),
                    expected: SqlType::BigInt,
                    got: raw.to_string(),
                }),
        };
    }
    let json = serde_json::Value::String(raw.to_string());
    // gaps7 #5 / CORE-4: validate FileField/ImageField storage key on form writes.
    crate::orm::write::validate_file_field_json(col, &json)?;
    // Masked columns: seal the plaintext form value before binding, so the
    // admin form-submit path encrypts at rest too (audit_2 core-orm C1).
    if let Some(sealed) = crate::orm::write::seal_masked_json(col, &json)? {
        return json_to_sea_value(col.ty, &sealed, col.nullable, &col.name, None);
    }
    json_to_sea_value(col.ty, &json, col.nullable, &col.name, None)
}

/// Hex-encode a byte slice, lowercase, no `0x` prefix. The
/// human-readable rendering for `SqlType::Bytes` columns when the
/// admin / debug tooling asks for a string form.
fn hex_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

/// Render bytes as a JSON array of u8 numbers. Symmetric with the
/// `json_to_sea_value` path that accepts the same shape on input.
fn bytes_to_json(bytes: &[u8]) -> serde_json::Value {
    serde_json::Value::Array(bytes.iter().map(|b| serde_json::Value::from(*b)).collect())
}

fn panic_array_unsupported(column: &str) -> ! {
    panic!(
        "DynQuerySet: column `{column}` is a Postgres-only Array; the \
         field/backend system check should have failed boot."
    )
}

fn panic_pg_only_unsupported(column: &str) -> ! {
    panic!(
        "DynQuerySet: column `{column}` is a Postgres-only network type \
         (Inet/Cidr/MacAddr); the field/backend system check should \
         have failed boot."
    )
}

/// Classify a sqlx error from an `insert_json` / `update_json`
/// SQL execution into a structured `WriteError`. Constraint
/// failures are body-aware (the original JSON value is threaded
/// into the message); unknown errors fall through to
/// `WriteError::Sqlx` and the REST layer renders them as a 500.
fn classify_or_sqlx(
    e: sqlx::Error,
    body: &serde_json::Map<String, serde_json::Value>,
) -> crate::orm::write::WriteError {
    if let Some(classified) = crate::orm::validation::classify_sql_error(&e, body) {
        return classified;
    }
    crate::orm::write::WriteError::Sqlx(e)
}

/// TaskFlow #436: the set of field names that already carry a
/// validation error, so the coercion loop can skip them instead of
/// reporting the same field twice. Flattens through `field_errors()`,
/// which recurses into `Multiple` and keys every field-bound variant.
fn errored_field_names(
    structural: &[crate::orm::write::WriteError],
    value_errors: &[crate::orm::write::WriteError],
) -> std::collections::HashSet<String> {
    structural
        .iter()
        .chain(value_errors.iter())
        .flat_map(|e| e.field_errors().into_keys())
        .collect()
}

/// TaskFlow #436: fold the structural (Phase-0: required / blank /
/// choices / FK / M2M) and value (Phase-1: numeric / format /
/// coercion) validation errors into one result.
///
/// - Empty everywhere → `None`; the write proceeds.
/// - A single value error, no structural error → returned BARE. This
///   preserves the long-standing single-error shape that callers and
///   tests match on directly (a lone numeric-bound `Validator`, a lone
///   `AmbiguousLocalTime` / `TypeMismatch` coercion error).
/// - Anything else (any structural error, or more than one error
///   total) → `WriteError::Multiple`, so every offending field shows
///   up in one response.
fn merge_write_errors(
    structural: Vec<crate::orm::write::WriteError>,
    value_errors: Vec<crate::orm::write::WriteError>,
) -> Option<crate::orm::write::WriteError> {
    use crate::orm::write::WriteError;
    if structural.is_empty() {
        return match value_errors.len() {
            0 => None,
            1 => Some(value_errors.into_iter().next().expect("len == 1")),
            _ => Some(WriteError::Multiple {
                errors: value_errors,
            }),
        };
    }
    let mut all = structural;
    all.extend(value_errors);
    Some(WriteError::Multiple { errors: all })
}

/// Convert a JSON PK-shaped value (number or string) into a
/// `sea_query::Value` usable as a junction-table binding. Returns
/// `None` for shapes we don't know how to bind (arrays, objects,
/// booleans) — those won't reach here because
/// `validate_m2m_relations` rejects them upstream.
fn json_pk_to_sea(v: &serde_json::Value) -> Option<sea_query::Value> {
    match v {
        serde_json::Value::Number(n) => n.as_i64().map(|i| sea_query::Value::BigInt(Some(i))),
        serde_json::Value::String(s) => Some(sea_query::Value::String(Some(s.clone()))),
        _ => None,
    }
}

/// Bind a JSON id value against the referenced PK column's *actual*
/// `SqlType`, not the JSON value's runtime shape. This is the M2M-junction
/// twin of the FK-column fix (gaps2 #42) and closes gaps4 #94: an admin form
/// or REST `PATCH` sends M2M child ids as JSON **strings** (`["5","6"]`), and
/// the shape-only [`json_pk_to_sea`] bound each as `Value::String` → a `text`
/// parameter. SQLite silently coerces `text`↔`bigint`, but Postgres rejects
/// it (`column "child_id" is of type bigint but expression is of type text`),
/// so every live M2M edit 500'd on Postgres.
///
/// With the referenced PK type in hand we route through
/// [`crate::orm::write::json_to_sea_value`], the same coercion the typed and
/// FK write paths use: a numeric-PK target coerces the string `"5"` →
/// `BigInt(5)`, a `Text` PK binds text, a `Uuid` PK parses + binds a UUID.
/// Falls back to the shape-only bind when the type can't be resolved (e.g. a
/// hand-built `ModelMeta` whose target model isn't registered).
fn json_id_to_sea_typed(v: &serde_json::Value, pk_ty: Option<SqlType>) -> Option<sea_query::Value> {
    match pk_ty {
        Some(ty) => crate::orm::write::json_to_sea_value(ty, v, false, "id", None).ok(),
        None => json_pk_to_sea(v),
    }
}

/// Read every M2M relation off its junction table and attach
/// the resulting `child_id` arrays to `out` under each relation's
/// field name. Called from `insert_json` / `update_json`'s read-
/// back path so the response JSON includes the relations the
/// caller just wrote (otherwise the `tags: [1, 2]` they POSTed
/// would never appear in the response, since `M2M<T>` is
/// `#[serde(skip)]` on the parent struct).
/// Normalize a select_related token: accept both `.` and `__` as
/// hop separators (gap2 #18), return the canonical dotted form
/// (`author.profile`). Mixed separators in one token are flattened
/// the same way (`author.profile__org` → `author.profile.org`).
///
/// Edge case: a column whose actual name contains `__` (rare; real
/// models don't do this) would alias to a dotted chain after this
/// pass and fail validation; the caller silently drops it, matching
/// the existing "unknown column" behaviour.
fn normalize_sr_token(name: &str) -> String {
    name.replace("__", ".")
}

/// Validate a dotted select_related chain (e.g. `"author.profile"`)
/// against the model graph. Each hop must be an FK on the prior
/// hop's target meta. Returns the per-hop target tables on success
/// (same length as `hops.len()`); returns `None` on any failure so
/// the caller can drop the token silently — same contract as the
/// pre-existing single-hop validation in `select_related_dyn`.
///
/// Empty chains, missing meta lookups, and non-FK columns all
/// return `None`.
fn validate_sr_chain(root_meta: &crate::migrate::ModelMeta, chain: &str) -> Option<Vec<String>> {
    let hops: Vec<&str> = chain.split('.').filter(|s| !s.is_empty()).collect();
    if hops.is_empty() {
        return None;
    }
    let registered = crate::migrate::registered_models();
    let mut targets: Vec<String> = Vec::with_capacity(hops.len());
    let mut current_table: String = root_meta.table.clone();
    let mut current_meta: Option<crate::migrate::ModelMeta> = None;
    for hop in &hops {
        let meta_ref: &crate::migrate::ModelMeta =
            if current_table == root_meta.table && current_meta.is_none() {
                root_meta
            } else {
                current_meta = registered
                    .iter()
                    .find(|m| m.table == current_table)
                    .cloned();
                current_meta.as_ref()?
            };
        let col = meta_ref.fields.iter().find(|c| &c.name == hop)?;
        let target = col.fk_target.clone()?;
        targets.push(target.clone());
        current_table = target;
    }
    Some(targets)
}

/// FK expansion for the dynamic-dispatch read path. For each name
/// in `sr_fields` (canonical dotted form — `select_related_dyn`
/// has already normalized + validated), collect the integer ids
/// across `rows`, run one batched `SELECT * FROM <target> WHERE id
/// IN (...)` per hop, and splice the resolved chain back where the
/// root FK id was. Query budget is `1 + len(hops)` per chain
/// regardless of how many parent rows came back. No N+1.
///
/// Mirrors the typed
/// `queryset::hydration::hydrate_select_related_nested` semantics:
/// per-hop fetch top-down, then bottom-up embed so the root rows
/// carry the full nested chain.
///
/// Caller has already validated that every name in `sr_fields`
/// resolves to an FK chain on `meta` (via `select_related_dyn` →
/// [`validate_sr_chain`]).
async fn hydrate_select_related_into(
    meta: &crate::migrate::ModelMeta,
    sr_fields: &[String],
    rows: &mut [serde_json::Map<String, serde_json::Value>],
) -> Result<(), sqlx::Error> {
    let pool = resolve_pool_dyn(meta, crate::db::RouteOp::Read);
    for chain in sr_fields {
        let hops: Vec<&str> = chain.split('.').filter(|s| !s.is_empty()).collect();
        if hops.is_empty() {
            continue;
        }
        let Some(targets) = validate_sr_chain(meta, chain) else {
            // select_related_dyn validates up front; if a chain
            // slipped through validation but fails here (e.g. an
            // unregistered intermediate model — only possible from
            // a direct internal caller), skip rather than crash.
            continue;
        };

        // gaps #112 / PK lift Pass A: walk the chain in PK-shape-
        // agnostic terms. Each hop's PK column name comes from the
        // target meta (could be `"id"` for integer-PK models, but
        // also `"codename"` for `permissions_permission`, etc.).
        // FK ids and PK lookups round-trip as `serde_json::Value`
        // so String / UUID / mixed-PK chains all hydrate without
        // the pre-fix `.as_i64()` silently dropping non-integer
        // links.
        let registered = crate::migrate::registered_models();
        let hop_target_pk: Vec<(String, SqlType)> = targets
            .iter()
            .filter_map(|t| {
                registered
                    .iter()
                    .find(|m| &m.table == t)
                    .and_then(|m| m.pk_column().map(|c| (c.name.clone(), c.ty)))
            })
            .collect();
        if hop_target_pk.len() != hops.len() {
            // A meta lookup failed mid-chain (only possible from
            // an unregistered intermediate model — unreachable in
            // practice). Skip the chain rather than crash.
            continue;
        }
        let hop_target_soft_delete: Vec<bool> = targets
            .iter()
            .map(|t| {
                registered
                    .iter()
                    .find(|m| &m.table == t)
                    .is_some_and(|m| m.soft_delete)
            })
            .collect();

        // Phase 1: per-hop fetch, top-down. levels[i] holds the
        // related-row JSON objects at depth i, BEFORE any nesting
        // is embedded.
        let first_field = hops[0];
        let mut ids: Vec<serde_json::Value> = Vec::with_capacity(rows.len());
        for row in rows.iter() {
            let Some(v) = row.get(first_field) else {
                continue;
            };
            if v.is_null() {
                continue;
            }
            ids.push(v.clone());
        }
        if ids.is_empty() {
            continue;
        }
        dedup_by_pk_key(&mut ids);
        let mut levels: Vec<Vec<serde_json::Value>> = Vec::with_capacity(hops.len());
        levels.push(
            crate::orm::queryset::hydration::fetch_related_as_json_by_pk_redacted(
                &targets[0],
                &hop_target_pk[0].0,
                hop_target_pk[0].1,
                hop_target_soft_delete[0],
                &ids,
                &pool,
            )
            .await?,
        );

        for hop_idx in 1..hops.len() {
            let hop_field = hops[hop_idx];
            let hop_target = &targets[hop_idx];
            let prev_lvl = &levels[hop_idx - 1];
            let mut next_ids: Vec<serde_json::Value> = prev_lvl
                .iter()
                .filter_map(|r| {
                    let v = r.as_object()?.get(hop_field)?;
                    if v.is_null() { None } else { Some(v.clone()) }
                })
                .collect();
            if next_ids.is_empty() {
                // Chain bottoms out (every prior-level row has
                // NULL for this hop). Subsequent hops would also
                // be empty; stop here. Earlier levels still embed
                // below.
                break;
            }
            dedup_by_pk_key(&mut next_ids);
            levels.push(
                crate::orm::queryset::hydration::fetch_related_as_json_by_pk_redacted(
                    hop_target,
                    &hop_target_pk[hop_idx].0,
                    hop_target_pk[hop_idx].1,
                    hop_target_soft_delete[hop_idx],
                    &next_ids,
                    &pool,
                )
                .await?,
            );
        }

        // Phase 2: bottom-up embed. For each level from second-
        // to-last down to first, splice the next level's matching
        // row into the corresponding hop slot. By the time we hit
        // level 0 its rows carry the full nested chain.
        if levels.len() > 1 {
            for i in (0..levels.len() - 1).rev() {
                let next_pk_col = &hop_target_pk[i + 1].0;
                let next_by_pk: HashMap<String, serde_json::Value> = levels[i + 1]
                    .iter()
                    .filter_map(|obj| {
                        let map = obj.as_object()?;
                        let pk_val = map.get(next_pk_col.as_str())?;
                        Some((pk_json_key(pk_val), obj.clone()))
                    })
                    .collect();
                let hop_field = hops[i + 1];
                for row in levels[i].iter_mut() {
                    let Some(map) = row.as_object_mut() else {
                        continue;
                    };
                    let Some(fk_val) = map.get(hop_field) else {
                        continue;
                    };
                    if fk_val.is_null() {
                        continue;
                    }
                    let key = pk_json_key(fk_val);
                    if let Some(next_json) = next_by_pk.get(&key) {
                        map.insert(hop_field.to_string(), next_json.clone());
                    }
                }
            }
        }

        // Phase 3: splice level-0 rows (now fully nested) into
        // the root rows. Rows pointing at an id that didn't
        // resolve (target row deleted between the parent fetch
        // and the IN-lookup — a race window) keep the raw FK
        // value; the alternative would be silently nulling the
        // field which hides a real referential-integrity issue.
        let first_pk_col = &hop_target_pk[0].0;
        let first_by_pk: HashMap<String, serde_json::Value> = levels
            .into_iter()
            .next()
            .unwrap_or_default()
            .into_iter()
            .filter_map(|obj| {
                let map = obj.as_object()?;
                let pk_val = map.get(first_pk_col.as_str())?;
                Some((pk_json_key(pk_val), obj.clone()))
            })
            .collect();
        for row in rows.iter_mut() {
            let Some(fk_val) = row.get(first_field) else {
                continue;
            };
            if fk_val.is_null() {
                continue;
            }
            let key = pk_json_key(fk_val);
            if let Some(resolved) = first_by_pk.get(&key) {
                row.insert(first_field.to_string(), resolved.clone());
            }
        }
    }
    Ok(())
}

/// Dedup a `Vec<serde_json::Value>` of PK values by stable string
/// key. `serde_json::Value` isn't `Hash`, so the standard
/// sort+dedup doesn't apply; the `pk_json_key` namespacing makes
/// every Number / String / other land in its own bucket.
fn dedup_by_pk_key(ids: &mut Vec<serde_json::Value>) {
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    ids.retain(|v| seen.insert(pk_json_key(v)));
}

/// Batched M2M echo across every row returned by `fetch_as_json`.
/// One `SELECT parent_id, child_id FROM <junction> WHERE parent_id
/// IN (...)` per registered M2M relation — query budget is
/// `count(meta.m2m_relations)` regardless of how many parent rows
/// came back. Replaces the per-row single-parent M2M echo in the
/// read loop (gap2 #16) which was a 1+N*M issuer.
///
/// Each row's `<relation>` key is inserted as an array of `child_id`
/// values (integers or strings, matching the junction column's
/// declared shape). Parents with no junction rows still get the key
/// — initialised to an empty array — so the response shape is
/// consistent regardless of link presence (same contract the
/// per-row helper already maintained).
async fn hydrate_m2m_batched(
    meta: &crate::migrate::ModelMeta,
    pk_name: &str,
    rows: &mut [serde_json::Map<String, serde_json::Value>],
) -> Result<(), sqlx::Error> {
    if meta.m2m_relations.is_empty() || rows.is_empty() {
        return Ok(());
    }

    // Initialise every row's relation arrays up front so parents
    // with zero junction rows still surface the field. Matches the
    // per-row helper's behaviour where the `SELECT` returning zero
    // rows produced `<rel>: []` rather than omitting the key.
    for row in rows.iter_mut() {
        for rel in &meta.m2m_relations {
            row.insert(rel.field_name.clone(), serde_json::Value::Array(Vec::new()));
        }
    }

    // Collect parent PKs once across all rows, deduped. Skip rows
    // missing the PK column or whose PK value isn't a shape the
    // junction can bind (numbers + strings; see `json_pk_to_sea`).
    let mut parent_sea_vals: Vec<sea_query::Value> = Vec::with_capacity(rows.len());
    let mut seen_keys: std::collections::HashSet<String> = std::collections::HashSet::new();
    for row in rows.iter() {
        let Some(pk_json) = row.get(pk_name) else {
            continue;
        };
        let Some(sea_val) = json_pk_to_sea(pk_json) else {
            continue;
        };
        let key = pk_json_key(pk_json);
        if seen_keys.insert(key) {
            parent_sea_vals.push(sea_val);
        }
    }
    if parent_sea_vals.is_empty() {
        return Ok(());
    }

    for rel in &meta.m2m_relations {
        let junction_table = format!("{}_{}", meta.table, rel.field_name);
        let mut sel = Query::select();
        sel.from(crate::db::router::schema_qualified_table(&junction_table));
        sel.column(Alias::new("parent_id"));
        sel.column(Alias::new("child_id"));

        let mut children_by_parent: HashMap<String, Vec<serde_json::Value>> = HashMap::new();
        match resolve_pool_dyn(meta, crate::db::RouteOp::Read) {
            DbPool::Sqlite(pool) => {
                sel.and_where(Expr::col(Alias::new("parent_id")).is_in(parent_sea_vals.clone()));
                let (sql, values) = sel.build_sqlx(SqliteQueryBuilder);
                let db_rows = sqlx::query_with(sqlx::AssertSqlSafe(sql.as_str()), values)
                    .fetch_all(&pool)
                    .await?;
                for r in &db_rows {
                    let parent = read_junction_id_sqlite(r, "parent_id")?;
                    let child = read_junction_id_sqlite(r, "child_id")?;
                    children_by_parent
                        .entry(pk_json_key(&parent))
                        .or_default()
                        .push(child);
                }
            }
            DbPool::Postgres(pool) => {
                let db_rows = if let Some(bind) =
                    crate::orm::queryset::hydration::PgAnyBind::from_sea_values(&parent_sea_vals)
                {
                    sel.and_where(crate::orm::queryset::hydration::pg_any_eq_expr(Alias::new(
                        "parent_id",
                    )));
                    let sql = sel.to_string(PostgresQueryBuilder);
                    bind.fetch_all(&pool, &sql).await?
                } else {
                    sel.and_where(
                        Expr::col(Alias::new("parent_id")).is_in(parent_sea_vals.clone()),
                    );
                    let (sql, values) = sel.build_sqlx(PostgresQueryBuilder);
                    sqlx::query_with(sqlx::AssertSqlSafe(sql), values)
                        .fetch_all(&pool)
                        .await?
                };
                for r in &db_rows {
                    let parent = read_junction_id_pg(r, "parent_id")?;
                    let child = read_junction_id_pg(r, "child_id")?;
                    children_by_parent
                        .entry(pk_json_key(&parent))
                        .or_default()
                        .push(child);
                }
            }
        }

        for row in rows.iter_mut() {
            let Some(pk_json) = row.get(pk_name) else {
                continue;
            };
            let key = pk_json_key(pk_json);
            if let Some(children) = children_by_parent.remove(&key) {
                row.insert(rel.field_name.clone(), serde_json::Value::Array(children));
            }
        }
    }
    Ok(())
}

/// Stable string key for a parent PK JSON value, used to group
/// junction rows under their owning parent in
/// [`hydrate_m2m_batched`]. Integers and strings get their own
/// disjoint namespaces (`n:42` vs `s:42`) so a numeric PK and a
/// string PK that stringify identically never collide.
fn pk_json_key(v: &serde_json::Value) -> String {
    match v {
        serde_json::Value::Number(n) => format!("n:{n}"),
        serde_json::Value::String(s) => format!("s:{s}"),
        other => format!("o:{other}"),
    }
}

/// Read a junction-table id column as JSON (number or string).
/// Junction columns are i64 for integer PKs and TEXT for string /
/// uuid PKs; we don't know at compile time which one a relation
/// uses, so try i64 first and fall back to String.
fn read_junction_id_sqlite(
    row: &sqlx::sqlite::SqliteRow,
    col: &str,
) -> Result<serde_json::Value, sqlx::Error> {
    if let Ok(i) = row.try_get::<i64, _>(col) {
        return Ok(serde_json::Value::Number(i.into()));
    }
    let s = row.try_get::<String, _>(col)?;
    Ok(serde_json::Value::String(s))
}

fn read_junction_id_pg(
    row: &sqlx::postgres::PgRow,
    col: &str,
) -> Result<serde_json::Value, sqlx::Error> {
    if let Ok(i) = row.try_get::<i64, _>(col) {
        return Ok(serde_json::Value::Number(i.into()));
    }
    let s = row.try_get::<String, _>(col)?;
    Ok(serde_json::Value::String(s))
}

/// Read the rows `clauses` selects, as the client-facing JSON image an audit row diffs
/// (gaps3 #54). The raw building block of [`audit_before_image`] and [`audit_after_image`],
/// which are its only callers: each decides what a FAILED read means (gaps8 #74).
async fn audit_snapshot(
    meta: &crate::migrate::ModelMeta,
    clauses: &[Condition],
) -> Result<Vec<serde_json::Map<String, serde_json::Value>>, sqlx::Error> {
    let mut qs = DynQuerySet::for_meta(meta);
    for c in clauses {
        qs = qs.filter_condition(c.clone());
    }
    qs.fetch_as_json().await.map_err(audit_read_error)
}

/// Transaction-bound sibling of [`audit_snapshot`] (gaps6 #16): reads the matched rows
/// through the open `tx`, so an audited write inside `on_tx()` snapshots its pre-image (and
/// re-reads its after-image) against the tx's own uncommitted state, which is the correct
/// image for a change made inside the tx.
async fn audit_snapshot_in_tx(
    meta: &crate::migrate::ModelMeta,
    clauses: &[Condition],
    tx: &mut crate::db::Transaction,
) -> Result<Vec<serde_json::Map<String, serde_json::Value>>, sqlx::Error> {
    let mut qs = DynQuerySet::for_meta(meta);
    for c in clauses {
        qs = qs.filter_condition(c.clone());
    }
    qs.fetch_all_json_in_tx(tx).await.map_err(audit_read_error)
}

/// A snapshot SELECT's [`DynError`] as the driver error it is. A plain read does not produce
/// a validator error; if one ever did, its text is kept (as `Protocol`) rather than dropped.
fn audit_read_error(e: DynError) -> sqlx::Error {
    match e {
        DynError::Sqlx(e) => e,
        DynError::Write(crate::orm::write::WriteError::Sqlx(e)) => e,
        DynError::Write(other) => sqlx::Error::Protocol(other.to_string()),
    }
}

/// The BEFORE image of an audited write: the rows it is about to change, read before it runs.
///
/// **Fails closed (gaps8 #74).** `audited` is a guarantee, so a write whose before-image
/// cannot be read is not made: the caller propagates this error before any statement runs,
/// and inside a transaction the transaction rolls back. This read used to end in
/// `unwrap_or_default()`, so a dropped connection or a missing column let the write through
/// with no audit row and nothing in the log. The error returned is the driver's own, so the
/// chain names the cause; it is also logged at ERROR with the table.
pub(crate) async fn audit_before_image(
    meta: &crate::migrate::ModelMeta,
    clauses: &[Condition],
) -> Result<Vec<serde_json::Map<String, serde_json::Value>>, sqlx::Error> {
    audit_snapshot(meta, clauses)
        .await
        .inspect_err(|e| log_before_image_refused(meta, e))
}

/// Transaction-bound [`audit_before_image`]: the caller's `?` rolls the transaction back.
pub(crate) async fn audit_before_image_in_tx(
    meta: &crate::migrate::ModelMeta,
    clauses: &[Condition],
    tx: &mut crate::db::Transaction,
) -> Result<Vec<serde_json::Map<String, serde_json::Value>>, sqlx::Error> {
    audit_snapshot_in_tx(meta, clauses, tx)
        .await
        .inspect_err(|e| log_before_image_refused(meta, e))
}

fn log_before_image_refused(meta: &crate::migrate::ModelMeta, e: &sqlx::Error) {
    tracing::error!(
        table = %meta.table,
        "umbral: audited write REFUSED: the before-image of the rows it would change could not \
         be read, and a write that cannot be recorded is not made: {e}",
    );
}

/// The AFTER image of an audited write that has ALREADY run.
pub(crate) enum AuditAfter {
    /// The rows as they are now (empty when the model has no primary key to re-read by, or
    /// nothing matched).
    Rows(Vec<serde_json::Map<String, serde_json::Value>>),
    /// The write happened but the rows could not be read back. Never diffed as an empty
    /// image, which would read as "this update wiped the row" (gaps8 #74).
    Unavailable,
}

/// Re-read the rows `pks` names BY PRIMARY KEY, after the write (re-running the caller's
/// filter would miss a row whose filtered column just changed). The write has already
/// happened, so a failed read cannot refuse it: it is logged at ERROR and reported as
/// [`AuditAfter::Unavailable`].
pub(crate) async fn audit_after_image(
    meta: &crate::migrate::ModelMeta,
    pks: &[serde_json::Value],
) -> AuditAfter {
    let Some(cond) = crate::orm::audit::pk_in_condition(meta, pks) else {
        return AuditAfter::Rows(Vec::new());
    };
    match audit_snapshot(meta, &[cond]).await {
        Ok(rows) => AuditAfter::Rows(rows),
        Err(e) => {
            log_after_image_unavailable(meta, &e);
            AuditAfter::Unavailable
        }
    }
}

/// Transaction-bound [`audit_after_image`].
pub(crate) async fn audit_after_image_in_tx(
    meta: &crate::migrate::ModelMeta,
    pks: &[serde_json::Value],
    tx: &mut crate::db::Transaction,
) -> AuditAfter {
    let Some(cond) = crate::orm::audit::pk_in_condition(meta, pks) else {
        return AuditAfter::Rows(Vec::new());
    };
    match audit_snapshot_in_tx(meta, &[cond], tx).await {
        Ok(rows) => AuditAfter::Rows(rows),
        Err(e) => {
            log_after_image_unavailable(meta, &e);
            AuditAfter::Unavailable
        }
    }
}

fn log_after_image_unavailable(meta: &crate::migrate::ModelMeta, e: &sqlx::Error) {
    tracing::error!(
        table = %meta.table,
        "umbral: the after-image of an audited write could not be read back (the write already \
         happened); its audit row is recorded as `_after_unavailable`: {e}",
    );
}

/// The primary-key values of the rows in an audit snapshot, for re-reading the AFTER image by
/// PK (not by the caller's filter, which the write may have changed).
fn audit_pks_of(
    meta: &crate::migrate::ModelMeta,
    rows: &[serde_json::Map<String, serde_json::Value>],
) -> Vec<serde_json::Value> {
    let Some(pk) = meta.pk_column() else {
        return Vec::new();
    };
    rows.iter()
        .filter_map(|r| r.get(&pk.name).cloned())
        .collect()
}

/// A primary-key value as the text `umbral_audit.row_pk` stores (what `audit::pk_of` produces
/// for the same row).
fn audit_pk_text(pk: &serde_json::Value) -> String {
    match pk {
        serde_json::Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

/// Pair the images of a write that has run: a CREATE has no before-image, anything else pairs
/// each before-row with its after-row by primary key.
#[allow(clippy::type_complexity)]
pub(crate) fn audit_after_pairs(
    meta: &crate::migrate::ModelMeta,
    action: &str,
    before: Vec<serde_json::Map<String, serde_json::Value>>,
    after: Vec<serde_json::Map<String, serde_json::Value>>,
) -> Vec<(
    String,
    Option<serde_json::Map<String, serde_json::Value>>,
    Option<serde_json::Map<String, serde_json::Value>>,
)> {
    if action == crate::orm::audit::CREATE {
        after
            .into_iter()
            .map(|a| (crate::orm::audit::pk_of(meta, &a), None, Some(a)))
            .collect()
    } else {
        audit_pairs(meta, before, after)
    }
}

/// The rows to record when the after-image is unavailable: each affected row's primary key and
/// (for an update) its before-image.
fn audit_unavailable_rows(
    meta: &crate::migrate::ModelMeta,
    action: &str,
    before: Vec<serde_json::Map<String, serde_json::Value>>,
    pks: &[serde_json::Value],
) -> Vec<(String, Option<serde_json::Map<String, serde_json::Value>>)> {
    if action == crate::orm::audit::CREATE {
        pks.iter().map(|p| (audit_pk_text(p), None)).collect()
    } else {
        before
            .into_iter()
            .map(|b| (crate::orm::audit::pk_of(meta, &b), Some(b)))
            .collect()
    }
}

/// Record the audit rows of a dynamic write that has ALREADY run (gaps8 #73 / #74).
///
/// `action` is `UPDATE` or `CREATE`; `pks` names the rows to re-read the after-image of;
/// `written` is the columns the write SET: a secret column among them is recorded as
/// `"changed"` with no value (gaps8 #31). If the after-image cannot be read back the write
/// still happened, so the rows say so (`"_after_unavailable": true`) instead of diffing an
/// empty image. Pool path; the transaction path is [`audit_record_after_in_tx`].
pub(crate) async fn audit_record_after(
    meta: &crate::migrate::ModelMeta,
    action: &str,
    before: Vec<serde_json::Map<String, serde_json::Value>>,
    pks: &[serde_json::Value],
    written: &[String],
) {
    match audit_after_image(meta, pks).await {
        AuditAfter::Rows(after) => {
            let pairs = audit_after_pairs(meta, action, before, after);
            let marked =
                crate::orm::audit::secret_columns_written(meta, written.iter().map(String::as_str));
            crate::orm::audit::record_many_marked(meta, action, pairs, &marked).await;
        }
        AuditAfter::Unavailable => {
            let rows = audit_unavailable_rows(meta, action, before, pks);
            crate::orm::audit::record_after_unavailable_many(meta, action, rows, written).await;
        }
    }
}

/// Transaction-bound [`audit_record_after`]: the after-image is read, and the audit rows are
/// inserted, through the caller's open transaction, so they commit or roll back with the write.
pub(crate) async fn audit_record_after_in_tx(
    meta: &crate::migrate::ModelMeta,
    action: &str,
    before: Vec<serde_json::Map<String, serde_json::Value>>,
    pks: &[serde_json::Value],
    written: &[String],
    tx: &mut crate::db::Transaction,
) {
    match audit_after_image_in_tx(meta, pks, tx).await {
        AuditAfter::Rows(after) => {
            let pairs = audit_after_pairs(meta, action, before, after);
            let marked =
                crate::orm::audit::secret_columns_written(meta, written.iter().map(String::as_str));
            crate::orm::audit::record_many_in_tx_marked(meta, action, pairs, &marked, tx).await;
        }
        AuditAfter::Unavailable => {
            let rows = audit_unavailable_rows(meta, action, before, pks);
            crate::orm::audit::record_after_unavailable_many_in_tx(meta, action, rows, written, tx)
                .await;
        }
    }
}

/// The `UPDATE` audit rows for a dynamic write whose before-image was read first (gaps8 #73 /
/// #80). `written` are the columns the write SET. Pool path; the transaction path is
/// [`audit_record_update_in_tx`].
pub(crate) async fn audit_record_update(
    meta: &crate::migrate::ModelMeta,
    before: Vec<serde_json::Map<String, serde_json::Value>>,
    written: &[String],
) {
    let pks = audit_pks_of(meta, &before);
    audit_record_after(meta, crate::orm::audit::UPDATE, before, &pks, written).await;
}

/// Transaction-bound [`audit_record_update`].
async fn audit_record_update_in_tx(
    meta: &crate::migrate::ModelMeta,
    before: Vec<serde_json::Map<String, serde_json::Value>>,
    written: &[String],
    tx: &mut crate::db::Transaction,
) {
    let pks = audit_pks_of(meta, &before);
    audit_record_after_in_tx(meta, crate::orm::audit::UPDATE, before, &pks, written, tx).await;
}

/// The primary key an [`InsertedPk`] reports, as the JSON value the audit helpers key on.
fn audit_inserted_pk(pk: &InsertedPk) -> Option<serde_json::Value> {
    match pk {
        InsertedPk::Int(i) => Some(serde_json::Value::from(*i)),
        InsertedPk::Text(s) => Some(serde_json::Value::String(s.clone())),
        InsertedPk::None => None,
    }
}

/// The `CREATE` audit row for a dynamic form insert (gaps8 #73 / #80): the after-image is read
/// back by the new row's primary key, so the audited row carries what the database stored.
async fn audit_record_create(
    meta: &crate::migrate::ModelMeta,
    pk: &serde_json::Value,
    written: &[String],
) {
    audit_record_after(
        meta,
        crate::orm::audit::CREATE,
        Vec::new(),
        std::slice::from_ref(pk),
        written,
    )
    .await;
}

/// Transaction-bound [`audit_record_create`].
async fn audit_record_create_in_tx(
    meta: &crate::migrate::ModelMeta,
    pk: &serde_json::Value,
    written: &[String],
    tx: &mut crate::db::Transaction,
) {
    audit_record_after_in_tx(
        meta,
        crate::orm::audit::CREATE,
        Vec::new(),
        std::slice::from_ref(pk),
        written,
        tx,
    )
    .await;
}

/// Pair each before-row with its after-row by primary key, for `record_many`.
#[allow(clippy::type_complexity)]
pub(crate) fn audit_pairs(
    meta: &crate::migrate::ModelMeta,
    before: Vec<serde_json::Map<String, serde_json::Value>>,
    after: Vec<serde_json::Map<String, serde_json::Value>>,
) -> Vec<(
    String,
    Option<serde_json::Map<String, serde_json::Value>>,
    Option<serde_json::Map<String, serde_json::Value>>,
)> {
    use crate::orm::audit;
    let mut by_pk: std::collections::HashMap<String, serde_json::Map<String, serde_json::Value>> =
        after
            .into_iter()
            .map(|r| (audit::pk_of(meta, &r), r))
            .collect();
    before
        .into_iter()
        .map(|b| {
            let pk = audit::pk_of(meta, &b);
            let a = by_pk.remove(&pk);
            (pk, Some(b), a)
        })
        .collect()
}

/// Decode every column `meta` declares off one returned row into a JSON
/// object — the DYNAMIC-path counterpart of the typed queryset's
/// `backend_sqlite::row_to_json` / `backend_pg::row_to_json`. Those decode
/// blind (iterate `row.columns()`, guess the type by fallible `try_get`
/// cascade) because the typed path has no `ModelMeta` in scope; here we DO
/// have `meta.fields`, so decode each by its declared `Column` instead —
/// same approach `fetch_as_json` already uses for a normal SELECT. Used by
/// `DynQuerySet::delete()`'s `RETURNING *` full-row post_delete payload
/// (gaps6 #14).
fn row_to_full_json<R>(
    meta: &ModelMeta,
    row: &R,
    decode: impl Fn(&R, &Column) -> Result<serde_json::Value, sqlx::Error>,
) -> Result<serde_json::Value, sqlx::Error> {
    let mut map = serde_json::Map::new();
    for col in &meta.fields {
        map.insert(col.name.clone(), decode(row, col)?);
    }
    Ok(serde_json::Value::Object(map))
}

/// Run `SELECT <pk> FROM <table> WHERE <conds>` to find every
/// row the dynamic UPDATE would touch. Returns each matched PK
/// as the raw JSON value the parent table holds — number for
/// integer PKs, string for UUID / String PKs. Used by
/// `update_json` so we know which junction-table parent_ids
/// to write to even when the body has no regular column changes.
async fn collect_parent_pks(
    meta: &crate::migrate::ModelMeta,
    pk_col: &crate::migrate::Column,
    where_clauses: &[Condition],
) -> Result<Vec<serde_json::Value>, crate::orm::write::WriteError> {
    let mut sel = Query::select();
    sel.from(crate::db::router::schema_qualified_table(&meta.table));
    sel.column(Alias::new(&pk_col.name));
    for cond in where_clauses {
        sel.cond_where(cond.clone());
    }
    match resolve_pool_dyn(meta, crate::db::RouteOp::Read) {
        DbPool::Sqlite(pool) => {
            let (sql, values) = sel.build_sqlx(SqliteQueryBuilder);
            let rows = sqlx::query_with(sqlx::AssertSqlSafe(sql.as_str()), values)
                .fetch_all(&pool)
                .await?;
            rows.iter()
                .map(|row| decode_to_json(row, pk_col))
                .collect::<Result<Vec<_>, _>>()
                .map_err(crate::orm::write::WriteError::Sqlx)
        }
        DbPool::Postgres(pool) => {
            let (sql, values) = sel.build_sqlx(PostgresQueryBuilder);
            let rows = sqlx::query_with(sqlx::AssertSqlSafe(sql), values)
                .fetch_all(&pool)
                .await?;
            rows.iter()
                .map(|row| decode_pg_to_json(row, pk_col))
                .collect::<Result<Vec<_>, _>>()
                .map_err(crate::orm::write::WriteError::Sqlx)
        }
    }
}

/// Transaction-aware sibling of [`collect_parent_pks`]: reads the matched
/// PKs on the open `tx` so a bulk update mid-transaction sees the rows the
/// same tx has touched. Used by `update_json_in_tx`.
async fn collect_parent_pks_in_tx(
    meta: &crate::migrate::ModelMeta,
    pk_col: &crate::migrate::Column,
    where_clauses: &[Condition],
    tx: &mut crate::db::Transaction,
) -> Result<Vec<serde_json::Value>, crate::orm::write::WriteError> {
    let mut sel = Query::select();
    sel.from(crate::db::router::schema_qualified_table(&meta.table));
    sel.column(Alias::new(&pk_col.name));
    for cond in where_clauses {
        sel.cond_where(cond.clone());
    }
    match tx.backend_name() {
        "sqlite" => {
            let (sql, values) = sel.build_sqlx(SqliteQueryBuilder);
            let inner = tx.as_sqlite_mut().expect("sqlite backend_name");
            let rows = sqlx::query_with(sqlx::AssertSqlSafe(sql.as_str()), values)
                .fetch_all(&mut **inner)
                .await?;
            rows.iter()
                .map(|row| decode_to_json(row, pk_col))
                .collect::<Result<Vec<_>, _>>()
                .map_err(crate::orm::write::WriteError::Sqlx)
        }
        _ => {
            let (sql, values) = sel.build_sqlx(PostgresQueryBuilder);
            let inner = tx.as_pg_mut().expect("postgres backend_name");
            let rows = sqlx::query_with(sqlx::AssertSqlSafe(sql), values)
                .fetch_all(&mut **inner)
                .await?;
            rows.iter()
                .map(|row| decode_pg_to_json(row, pk_col))
                .collect::<Result<Vec<_>, _>>()
                .map_err(crate::orm::write::WriteError::Sqlx)
        }
    }
}

/// Mirror each M2M field in `body` into its junction table for
/// the given parent PK. Validation has already confirmed array
/// shape + child existence, so this is a straight write —
/// `set_junction_dynamic` wipes any existing rows for the
/// parent and re-inserts the supplied ids inside a transaction.
///
/// `parent_pk_json` is the JSON value the parent row holds at
/// its PK column (read straight off the post-INSERT row). When
/// it's `None` or unparseable we silently skip — there's nothing
/// to anchor the junction to.
/// Phase -1 of the dynamic insert: strip `noform` columns and derive
/// any `#[umbral(slug_from = "...")]` columns. Returns `Some(owned)`
/// when either rule fired (the caller binds the owned copy) or `None`
/// when the body passes through untouched. Shared by `insert_json`
/// and `insert_json_in_tx` so the two paths can't drift on what they
/// strip / derive before validation runs.
/// True when `col` is a privileged column the caller has NOT authorized, so it
/// must be stripped from the untrusted JSON write body (audit_2 H3).
fn is_unauthorized_privileged(col: &crate::migrate::Column, allow_privileged: &[String]) -> bool {
    col.privileged && !allow_privileged.iter().any(|a| a == &col.name)
}

fn normalise_insert_body(
    meta: &crate::migrate::ModelMeta,
    body: &serde_json::Map<String, serde_json::Value>,
    allow_privileged: &[String],
) -> Option<serde_json::Map<String, serde_json::Value>> {
    let needs_owned = meta.fields.iter().any(|c| {
        c.noform
            || c.slug_from.is_some()
            || c.auto_uuid
            || is_unauthorized_privileged(c, allow_privileged)
    });
    if !needs_owned {
        return None;
    }
    let mut owned = body.clone();
    for col in &meta.fields {
        if col.noform || is_unauthorized_privileged(col, allow_privileged) {
            owned.remove(&col.name);
        }
    }
    crate::orm::write::apply_slug_from(&meta.fields, &mut owned, false);
    crate::orm::write::apply_auto_uuid(&meta.fields, &mut owned, false);
    Some(owned)
}

/// What an update that CHANGES a `noedit` column is told (gaps8 #104). The admin API words its
/// own refusal the same way, so a client sees one sentence on every surface.
const NOEDIT_UPDATE_REFUSED: &str = "This field cannot be changed after it is created.";

/// The value a write of `json` to `col` would store, in a form two of them can be compared in:
/// trimmed / lowercased as the column declares, then coerced to the column's type. `None` when it
/// cannot be coerced (the write path reports that error itself).
fn comparable_value(col: &Column, json: &serde_json::Value) -> Option<SeaValue> {
    let normalized = normalize_json_for_col(col, json);
    let json = normalized.as_ref().unwrap_or(json);
    crate::orm::write::json_to_sea_value(
        col.ty,
        json,
        col.nullable,
        &col.name,
        fk_target_pk_sql_type(col),
    )
    .ok()
}

/// True when writing `supplied` to `col` would leave it holding what `stored` already is, judged
/// after the same normalisation the write applies (`trim`, `lowercase`) and the same coercion to
/// the column's type, so `"  ADA "` is the stored `"ada"` and `5` is the stored `"5"`. This is
/// how an update tells "echoing the record back" from "changing a `noedit` column" (gaps8 #104).
/// A value that cannot be coerced is never "unchanged".
pub fn stored_value_unchanged(
    col: &Column,
    supplied: &serde_json::Value,
    stored: &serde_json::Value,
) -> bool {
    match (
        comparable_value(col, supplied),
        comparable_value(col, stored),
    ) {
        (Some(a), Some(b)) => a == b,
        _ => false,
    }
}

/// The `noedit` columns `body` names: the ones an update may only leave as they are.
fn noedit_named<'m>(
    meta: &'m crate::migrate::ModelMeta,
    body: &serde_json::Map<String, serde_json::Value>,
) -> Vec<&'m Column> {
    meta.fields
        .iter()
        .filter(|c| c.refuses_update() && body.contains_key(&c.name))
        .collect()
}

/// Settle the `noedit` columns of an update (gaps8 #104). `before` is the rows the update will
/// change. A named column whose value equals the stored one in every row is an echo and is
/// dropped from the body (a no-op); one that differs in any row is a refusal, by name, and the
/// whole write is refused with it. No rows to compare means nothing to protect: the update
/// changes nothing either, so the echoes are simply dropped.
fn settle_noedit(
    named: &[&Column],
    body: &serde_json::Map<String, serde_json::Value>,
    before: &[serde_json::Map<String, serde_json::Value>],
) -> Result<serde_json::Map<String, serde_json::Value>, crate::orm::write::WriteError> {
    let mut settled = body.clone();
    let mut refused: Vec<crate::orm::write::WriteError> = Vec::new();
    for col in named {
        let supplied = &body[&col.name];
        let changed = before.iter().any(|row| {
            let stored = row.get(&col.name).unwrap_or(&serde_json::Value::Null);
            !stored_value_unchanged(col, supplied, stored)
        });
        if changed {
            refused.push(crate::orm::write::WriteError::Validator {
                field: col.name.clone(),
                message: NOEDIT_UPDATE_REFUSED.to_string(),
            });
        } else {
            settled.remove(&col.name);
        }
    }
    match refused.len() {
        0 => Ok(settled),
        1 => Err(refused.remove(0)),
        _ => Err(crate::orm::write::WriteError::Multiple { errors: refused }),
    }
}

/// Update-path twin of [`normalise_insert_body`]: strip `noform` and
/// unauthorized-`privileged` columns, then derive `slug_from` with the update
/// guard. Shared by `update_json` and `update_json_in_tx` so both honour the
/// mass-assignment guard identically.
fn normalise_update_body(
    meta: &crate::migrate::ModelMeta,
    body: &serde_json::Map<String, serde_json::Value>,
    allow_privileged: &[String],
) -> Option<serde_json::Map<String, serde_json::Value>> {
    // gaps4 #5 (JSON path): a Masked column submitted EMPTY or as the
    // redaction marker means "leave the stored secret unchanged" — strip it
    // BEFORE validation so it neither trips `BlankNotAllowed` nor reaches
    // the seal (which would re-seal `""` / `"••••••"` over the ciphertext,
    // crypto-shredding the secret). The form update path guards this inline.
    let masked_no_change = |c: &crate::migrate::Column| {
        body.get(&c.name)
            .map(|v| crate::orm::write::is_masked_no_change(c, v))
            .unwrap_or(false)
    };
    let needs_owned = meta.fields.iter().any(|c| {
        c.noform
            || c.slug_from.is_some()
            || is_unauthorized_privileged(c, allow_privileged)
            || masked_no_change(c)
    });
    if !needs_owned {
        return None;
    }
    let mut owned = body.clone();
    for col in &meta.fields {
        if col.noform || is_unauthorized_privileged(col, allow_privileged) || masked_no_change(col)
        {
            owned.remove(&col.name);
        }
    }
    crate::orm::write::apply_slug_from(&meta.fields, &mut owned, true);
    Some(owned)
}

/// The prepared INSERT plus the PK shape the caller re-fetches by.
struct InsertPlan {
    q: sea_query::InsertStatement,
    pk_name: String,
    pk_ty: SqlType,
}

/// Phase 1 of the dynamic insert: coerce each JSON value to its
/// `SeaValue` (applying trim/lowercase, cleaner hooks and masked-field
/// sealing along the way) and assemble the `Query::insert()`.
/// Auto-increment integer PKs and absent-with-default columns are
/// omitted so the backend fills them; `auto_now` / `auto_now_add`
/// columns the body omitted are filled with `Utc::now()`. Shared by
/// `insert_json` and `insert_json_in_tx` so column handling is
/// identical on both paths; the methods differ only in which executor
/// runs the statement.
///
/// The pure-value validators (numeric min/max, text-format email/url/
/// slug) moved OUT to the collecting passes in `orm::validation`
/// (`validate_numeric_bounds` / `validate_text_format`) so a payload
/// with several bad fields reports them all at once (TaskFlow #436).
///
/// `skip` names the columns that already picked up a validation error
/// upstream (structural, numeric or format); their coercion is skipped
/// so one field is never reported twice. Per-column coercion / cleaner
/// / seal failures are ACCUMULATED into the returned `Vec` (that
/// column is left out of the statement) rather than aborting on the
/// first — the caller merges them with the upstream errors and returns
/// them together, never executing SQL when the vec is non-empty. The
/// outer `Err` is reserved for the structural "model has no PK"
/// invariant.
fn build_insert_plan(
    meta: &crate::migrate::ModelMeta,
    body: &serde_json::Map<String, serde_json::Value>,
    presealed: bool,
    skip: &std::collections::HashSet<String>,
) -> Result<(InsertPlan, Vec<crate::orm::write::WriteError>), crate::orm::write::WriteError> {
    use crate::orm::write::{WriteError, is_default_pk};

    let mut cols: Vec<&str> = Vec::new();
    let mut values: Vec<sea_query::SimpleExpr> = Vec::new();
    let mut errors: Vec<WriteError> = Vec::new();
    for col in &meta.fields {
        if col.primary_key {
            let supplied = body.get(&col.name);
            let is_sentinel = match supplied {
                None | Some(serde_json::Value::Null) => true,
                Some(v) => is_default_pk(col.ty, v),
            };
            if matches!(
                col.ty,
                SqlType::Integer | SqlType::BigInt | SqlType::SmallInt
            ) && is_sentinel
            {
                continue;
            }
        }
        // gaps3 #55: the author is server-owned. Stamped before the body is read,
        // so a REST POST cannot create a row attributed to another user by
        // putting their id in the payload.
        if col.auto_user_add || col.auto_user {
            cols.push(&col.name);
            values.push(crate::orm::write::user_for_column(col.ty).into());
            continue;
        }
        let Some(json) = body.get(&col.name) else {
            if col.auto_now_add || col.auto_now {
                let now_value = crate::orm::write::now_for_column(col.ty);
                cols.push(&col.name);
                values.push(now_value.into());
                continue;
            }
            continue;
        };
        if json.is_null() {
            continue;
        }
        // TaskFlow #436: this field already failed a collecting pass
        // (numeric / format / structural). Don't coerce it too — that
        // would report the same field twice.
        if skip.contains(&col.name) {
            continue;
        }
        // gaps3 #34: apply declared trim/lowercase to the incoming string
        // before masking / binding (dynamic write path only).
        let normalized_json = normalize_json_for_col(col, json);
        let json = normalized_json.as_ref().unwrap_or(json);
        // features #83: app-defined clean/validate hooks.
        let cleaned_json = match crate::orm::cleaners::apply(&meta.table, &col.name, json) {
            Ok(v) => v,
            Err(e) => {
                errors.push(e);
                continue;
            }
        };
        let json = cleaned_json.as_ref().unwrap_or(json);
        // Masked columns: seal the plaintext before binding (audit_2 core-orm C1).
        // gaps7 #5 / CORE-4: enforce FileField/ImageField storage-key guard.
        if let Err(e) = crate::orm::write::validate_file_field_json(col, json) {
            errors.push(e);
            continue;
        }
        // gaps4 #2: unless the values are already sealed (a backup RESTORE), in
        // which case sealing again double-encrypts and loses the plaintext.
        let sealed = if presealed {
            None
        } else {
            match crate::orm::write::seal_masked_json(col, json) {
                Ok(v) => v,
                Err(e) => {
                    errors.push(e);
                    continue;
                }
            }
        };
        let sea_value = match crate::orm::write::json_to_sea_value(
            col.ty,
            sealed.as_ref().unwrap_or(json),
            col.nullable,
            &col.name,
            fk_target_pk_sql_type(col),
        ) {
            Ok(v) => v,
            Err(e) => {
                errors.push(e);
                continue;
            }
        };
        cols.push(&col.name);
        values.push(crate::orm::write::bound_value_expr(col.ty, sea_value));
    }

    let pk_col = meta.fields.iter().find(|c| c.primary_key).ok_or_else(|| {
        WriteError::Sqlx(sqlx::Error::Protocol(
            "insert_json: model has no PK".to_string(),
        ))
    })?;
    let pk_name = pk_col.name.clone();
    let pk_ty = pk_col.ty;

    let mut q = Query::insert();
    q.into_table(crate::db::router::schema_qualified_table(&meta.table));
    q.columns(cols.iter().map(|c| Alias::new(*c)).collect::<Vec<_>>());
    q.values_panic(values);

    Ok((InsertPlan { q, pk_name, pk_ty }, errors))
}

/// Transaction-aware sibling of [`write_m2m_junctions`]: mirrors each
/// M2M field in `body` into its junction table on the passed `tx`, so
/// the junction rows commit / roll back with the parent INSERT.
async fn write_m2m_junctions_in_tx(
    meta: &crate::migrate::ModelMeta,
    parent_pk_json: Option<&serde_json::Value>,
    body: &serde_json::Map<String, serde_json::Value>,
    tx: &mut crate::db::Transaction,
) -> Result<(), crate::orm::write::WriteError> {
    if meta.m2m_relations.is_empty() {
        return Ok(());
    }
    // Bind the parent id against the parent's OWN PK type; a text/uuid-PK
    // parent's id must not bind as an integer, and an integer-PK parent's id
    // arriving as a string must bind BigInt (gaps4 #94).
    let parent_pk_ty = meta.pk_column().map(|c| c.ty);
    let Some(parent_pk_value) = parent_pk_json.and_then(|v| json_id_to_sea_typed(v, parent_pk_ty))
    else {
        return Ok(());
    };
    for rel in &meta.m2m_relations {
        let Some(value) = body.get(&rel.field_name) else {
            continue;
        };
        let Some(items) = value.as_array() else {
            continue;
        };
        // Resolve the CHILD PK type from the target model so a string id binds
        // against the junction's `child_id` column type (bigint on the common
        // integer-PK case) rather than TEXT — the gaps4 #94 fix.
        let child_pk_ty = crate::migrate::pk_meta_for_table(&rel.target_table).map(|(_, ty)| ty);
        let mut child_ids: Vec<sea_query::Value> = Vec::with_capacity(items.len());
        for item in items {
            if item.is_null() {
                continue;
            }
            if let Some(v) = json_id_to_sea_typed(item, child_pk_ty) {
                child_ids.push(v);
            }
        }
        let junction_table = format!("{}_{}", meta.table, rel.field_name);
        crate::orm::m2m::set_junction_dynamic_in_tx(
            &junction_table,
            parent_pk_value.clone(),
            child_ids,
            tx,
        )
        .await
        .map_err(crate::orm::write::WriteError::Sqlx)?;
    }
    Ok(())
}

/// Transaction-aware sibling of [`hydrate_m2m_into`]: read the just-
/// written junction rows back off the SAME `tx` so the response echoes
/// the M2M arrays the caller will see post-commit. Reading on the pool
/// here would miss the uncommitted junction writes.
async fn hydrate_m2m_into_tx(
    meta: &crate::migrate::ModelMeta,
    parent_pk_json: Option<&serde_json::Value>,
    out: &mut serde_json::Map<String, serde_json::Value>,
    tx: &mut crate::db::Transaction,
) -> Result<(), sqlx::Error> {
    if meta.m2m_relations.is_empty() {
        return Ok(());
    }
    let Some(parent_pk_value) = parent_pk_json.and_then(json_pk_to_sea) else {
        return Ok(());
    };
    for rel in &meta.m2m_relations {
        let junction_table = format!("{}_{}", meta.table, rel.field_name);
        let mut sel = Query::select();
        sel.from(crate::db::router::schema_qualified_table(&junction_table));
        sel.column(Alias::new("child_id"));
        sel.and_where(Expr::col(Alias::new("parent_id")).eq(parent_pk_value.clone()));
        let children: Vec<serde_json::Value> = match tx.backend_name() {
            "sqlite" => {
                let inner = tx.as_sqlite_mut().expect("sqlite backend_name");
                let (sql, values) = sel.build_sqlx(SqliteQueryBuilder);
                let rows = sqlx::query_with(sqlx::AssertSqlSafe(sql.as_str()), values)
                    .fetch_all(&mut **inner)
                    .await?;
                rows.iter()
                    .map(|r| {
                        r.try_get::<i64, _>("child_id")
                            .map(|i| serde_json::Value::Number(i.into()))
                            .or_else(|_| {
                                r.try_get::<String, _>("child_id")
                                    .map(serde_json::Value::String)
                            })
                    })
                    .collect::<Result<Vec<_>, _>>()?
            }
            _ => {
                let inner = tx.as_pg_mut().expect("postgres backend_name");
                let (sql, values) = sel.build_sqlx(PostgresQueryBuilder);
                let rows = sqlx::query_with(sqlx::AssertSqlSafe(sql), values)
                    .fetch_all(&mut **inner)
                    .await?;
                rows.iter()
                    .map(|r| {
                        r.try_get::<i64, _>("child_id")
                            .map(|i| serde_json::Value::Number(i.into()))
                            .or_else(|_| {
                                r.try_get::<String, _>("child_id")
                                    .map(serde_json::Value::String)
                            })
                    })
                    .collect::<Result<Vec<_>, _>>()?
            }
        };
        out.insert(rel.field_name.clone(), serde_json::Value::Array(children));
    }
    Ok(())
}

// =========================================================================
// CSV / tabular import (#61). Coerce string cells to the column's type and
// route each row through `insert_json`, so validators / auto_now /
// slug_from / FK-existence checks all apply. The CSV *parsing* lives in the
// CLI (the `csv` crate); this is the coerce-and-insert half, kept in core
// because the type coercion needs `ModelMeta` + `SqlType` + the dynamic
// write path.
// =========================================================================

/// Coerce one raw CSV cell to the `serde_json::Value` shape its column
/// expects, so downstream validation (`min`/`max`, choices) sees a typed
/// value rather than a string. An empty cell on a nullable column becomes
/// `null`. A value that doesn't parse for a numeric/bool column falls back
/// to the raw string, letting `insert_json` surface a clear per-row error
/// instead of silently dropping data. Text / Date / Time / Uuid / etc.
/// pass through as strings — `json_to_sea_value` parses each from there.
fn coerce_csv_cell(col: &Column, raw: &str) -> serde_json::Value {
    use serde_json::Value;
    if raw.is_empty() && col.nullable {
        return Value::Null;
    }
    // gaps3 #59 — resolve a FOREIGN KEY to its target's real primary-key type before
    // coercing. This used to take a bare `col.ty` and parse every `SqlType::ForeignKey`
    // as an `i64`, so importing a CSV whose FK points at a String-keyed target (a
    // permission keyed by codename, a country keyed by ISO code) turned a numeric-looking
    // value into a JSON number and bound it into a TEXT column. Every other type-driven
    // site in this file already goes through `fk_effective_type`; this one did not.
    let ty = crate::migrate::fk_effective_type(col);
    match ty {
        SqlType::SmallInt | SqlType::Integer | SqlType::BigInt | SqlType::ForeignKey => raw
            .parse::<i64>()
            .map(Value::from)
            .unwrap_or_else(|_| Value::String(raw.to_string())),
        SqlType::Real | SqlType::Double => raw
            .parse::<f64>()
            .ok()
            .and_then(serde_json::Number::from_f64)
            .map(Value::Number)
            .unwrap_or_else(|| Value::String(raw.to_string())),
        SqlType::Boolean => match raw.trim().to_ascii_lowercase().as_str() {
            "true" | "1" | "t" | "yes" | "y" => Value::Bool(true),
            "false" | "0" | "f" | "no" | "n" => Value::Bool(false),
            _ => Value::String(raw.to_string()),
        },
        SqlType::Json => {
            serde_json::from_str(raw).unwrap_or_else(|_| Value::String(raw.to_string()))
        }
        _ => Value::String(raw.to_string()),
    }
}

/// Outcome of [`import_table_rows`]: how many rows inserted, plus the
/// `(line, message)` of every row that failed. Best-effort — a bad row is
/// reported and skipped, never fatal — because messy real-world CSVs want
/// "tell me which rows are wrong," not an all-or-nothing abort. `line` is
/// 1-based over the file (the header is line 1, so the first data row is
/// line 2), matching what a spreadsheet shows.
#[derive(Debug, Default)]
pub struct CsvImportReport {
    pub inserted: usize,
    pub errors: Vec<(usize, String)>,
}

/// Insert tabular string rows into `meta`'s table. Each cell is coerced to
/// its column's type ([`coerce_csv_cell`]) and the row routes through the
/// dynamic write path ([`DynQuerySet::insert_json`]) so every per-row
/// framework behaviour (validators, `auto_now`, `slug_from`, FK existence,
/// soft-delete) applies exactly as it would for a REST POST.
///
/// `headers` names the column each cell maps to; a header that matches no
/// model field is ignored, so an extra CSV column (or a re-ordered export)
/// imports cleanly. Rows commit independently — there is no surrounding
/// transaction (the dynamic write path has none; see `orm_fixes.md` #2).
pub async fn import_table_rows(
    meta: &ModelMeta,
    headers: &[String],
    rows: &[Vec<String>],
) -> CsvImportReport {
    let col_for: HashMap<&str, &Column> =
        meta.fields.iter().map(|c| (c.name.as_str(), c)).collect();

    let mut report = CsvImportReport::default();
    for (i, row) in rows.iter().enumerate() {
        let mut obj = serde_json::Map::new();
        for (header, cell) in headers.iter().zip(row.iter()) {
            if let Some(col) = col_for.get(header.as_str()) {
                obj.insert(header.clone(), coerce_csv_cell(col, cell));
            }
        }
        match DynQuerySet::for_meta(meta).insert_json(&obj).await {
            Ok(_) => report.inserted += 1,
            Err(e) => report.errors.push((i + 2, e.to_string())),
        }
    }
    report
}

#[cfg(test)]
mod tests {
    use super::form_str_to_sea_value;
    use crate::migrate::Column;
    use crate::orm::{FkAction, SqlType};
    use sea_query::Value as SeaValue;

    fn col(name: &str, ty: SqlType, nullable: bool) -> Column {
        Column {
            name: name.to_string(),
            ty,
            primary_key: false,
            nullable,
            fk_target: None,
            noform: false,
            privileged: false,
            private: false,
            secret: false,
            db_constraint: true,
            noedit: false,
            nolink: false,
            auto_user_add: false,
            auto_user: false,
            is_string_repr: false,
            max_length: 0,
            choices: Vec::new(),
            choice_labels: Vec::new(),
            default: String::new(),
            is_multichoice: false,
            unique: false,
            on_delete: FkAction::NoAction,
            on_update: FkAction::NoAction,
            index: false,
            auto_now_add: false,
            auto_uuid: false,
            auto_now: false,
            trim: false,
            lowercase: false,
            case_insensitive: false,
            help: String::new(),
            example: String::new(),
            widget: None,
            supported_backends: Vec::new(),
            min: None,
            max: None,
            text_format: None,
            slug_from: None,
        }
    }

    #[test]
    fn form_fk_numeric_string_binds_as_bigint() {
        let mut plugin = col("plugin", SqlType::ForeignKey, false);
        plugin.fk_target = Some("plugin".to_string());

        let value = form_str_to_sea_value(&plugin, "1").expect("coerce FK id");

        assert_eq!(
            value,
            SeaValue::BigInt(Some(1)),
            "integer-backed FK form values must bind as bigint, not text"
        );
    }

    #[test]
    fn nullable_form_fk_blank_binds_as_null_bigint() {
        let mut parent = col("parent", SqlType::ForeignKey, true);
        parent.fk_target = Some("plugin_comment".to_string());

        let value = form_str_to_sea_value(&parent, "").expect("blank nullable FK");

        assert_eq!(
            value,
            SeaValue::BigInt(None),
            "blank nullable integer-backed FK should bind SQL NULL"
        );
    }

    // gaps4 #94: an admin form / REST PATCH sends M2M child ids as JSON
    // strings. Against an integer-PK child the junction's `child_id` is
    // `bigint`; the id MUST bind BigInt, not TEXT, or Postgres rejects the
    // junction write ("column child_id is of type bigint but expression is of
    // type text"). SQLite coerced it silently, hiding the bug until a live
    // Postgres M2M edit.
    #[test]
    fn m2m_child_id_string_binds_against_bigint_child_pk() {
        use serde_json::json;

        let as_string = super::json_id_to_sea_typed(&json!("5"), Some(SqlType::BigInt))
            .expect("string id coerces");
        assert_eq!(
            as_string,
            SeaValue::BigInt(Some(5)),
            "a stringified M2M child id must bind BigInt against an integer child PK"
        );

        let as_number =
            super::json_id_to_sea_typed(&json!(5), Some(SqlType::BigInt)).expect("numeric id");
        assert_eq!(as_number, SeaValue::BigInt(Some(5)));
    }

    #[test]
    fn m2m_child_id_binds_against_text_and_uuid_child_pk() {
        use serde_json::json;

        let text = super::json_id_to_sea_typed(&json!("rust"), Some(SqlType::Text))
            .expect("text-PK child id");
        assert_eq!(text, SeaValue::String(Some("rust".to_string())));

        let u = "550e8400-e29b-41d4-a716-446655440000";
        let uuid =
            super::json_id_to_sea_typed(&json!(u), Some(SqlType::Uuid)).expect("uuid-PK child id");
        assert_eq!(
            uuid,
            SeaValue::Uuid(Some(uuid::Uuid::parse_str(u).unwrap()))
        );
    }

    // Fallback: with no resolvable target type, keep the shape-only bind so a
    // hand-built ModelMeta (unregistered target) still writes as before.
    #[test]
    fn m2m_child_id_unresolved_type_falls_back_to_shape() {
        use serde_json::json;

        assert_eq!(
            super::json_id_to_sea_typed(&json!(7), None),
            Some(SeaValue::BigInt(Some(7)))
        );
        assert_eq!(
            super::json_id_to_sea_typed(&json!("7"), None),
            Some(SeaValue::String(Some("7".to_string())))
        );
    }
}

/// One alternative in [`DynQuerySet::search_or_in`]'s `OR` group.
#[derive(Debug, Clone, Copy)]
pub enum SearchMatch<'a> {
    /// `column IN (values)`.
    In {
        /// The column on this queryset's model.
        column: &'a str,
        /// The keys the term resolved to.
        values: &'a [String],
    },
    /// `scope_column = scope_value AND column IN (values)`: keys that only mean
    /// something together with another column (a record's primary keys, which
    /// are only unique within their own table).
    InWhere {
        /// The column the keys are matched in.
        column: &'a str,
        /// The keys the term resolved to.
        values: &'a [String],
        /// The column that scopes them.
        scope_column: &'a str,
        /// Its value.
        scope_value: &'a str,
    },
}

/// A form write, built but not run (gaps8 #115): the statement (`None` when
/// no column is written), the columns it writes, the client-supplied values
/// as JSON for the shared pre-write checks, and the values that did not parse.
struct FormPlan<Q> {
    stmt: Option<Q>,
    written: Vec<String>,
    checked: serde_json::Map<String, serde_json::Value>,
    coercion: Vec<WriteError>,
}

/// Which shape of pre-write check a form write gets.
#[derive(Clone, Copy)]
enum FormWrite {
    Create,
    Update,
}

/// Run any registered `orm::cleaners::apply` hook on a form column value.
/// Returns `Ok(None)` when no cleaner modified the value, `Ok(Some(new_raw))`
/// when a cleaner returned a replacement value, or `Err(WriteError)` when the
/// cleaner rejected the value.
fn apply_form_cleaner(
    table: &str,
    col: &crate::migrate::Column,
    raw: &str,
) -> Result<Option<String>, WriteError> {
    let json = form_value_for_checks(col, raw);
    let Some(cleaned) = crate::orm::cleaners::apply(table, &col.name, &json)? else {
        return Ok(None);
    };
    let next = match cleaned {
        serde_json::Value::Null => String::new(),
        serde_json::Value::String(s) => s,
        other => other.to_string(),
    };
    Ok(Some(next))
}

/// A form field's text as the JSON value the shared validators read (gaps8
/// #115): blank on a nullable column is null, a number on a numeric column is
/// a number (so bounds apply), anything else stays the text the client sent;
/// a value that does not parse is the coercion step's to refuse.
fn form_value_for_checks(col: &crate::migrate::Column, raw: &str) -> serde_json::Value {
    use serde_json::Value;
    if raw.is_empty() && col.nullable {
        return Value::Null;
    }
    let trimmed = raw.trim();
    match col.ty {
        // A foreign key's id is a number when it reads as one, as a JSON client
        // sends it; the existence check looks it up the same either way.
        SqlType::SmallInt | SqlType::Integer | SqlType::BigInt | SqlType::ForeignKey => {
            if let Ok(n) = trimmed.parse::<i64>() {
                return Value::from(n);
            }
        }
        SqlType::Real | SqlType::Double => {
            if let Some(n) = trimmed
                .parse::<f64>()
                .ok()
                .and_then(serde_json::Number::from_f64)
            {
                return Value::Number(n);
            }
        }
        _ => {}
    }
    Value::String(raw.to_string())
}
