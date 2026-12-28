//! Query-string filter parser for `umbral-rest`.
//!
//! Parses query-string keys of the form `<field>` or `<field>__<lookup>`
//! into a `sea_query::Condition` that the list endpoint splices into
//! the DynQuerySet via `filter_condition(...)` before applying
//! pagination.
//!
//! ## Lookup grammar
//!
//! | Suffix         | SQL             | Available on                  |
//! |----------------|-----------------|-------------------------------|
//! | (none)         | `=`             | every type                    |
//! | `__ne`         | `<>`            | every type                    |
//! | `__gte`        | `>=`            | numeric, date, datetime       |
//! | `__lte`        | `<=`            | same                          |
//! | `__gt`         | `>`             | same                          |
//! | `__lt`         | `<`             | same                          |
//! | `__in`         | `IN (...)`      | every type (comma-split)      |
//! | `__contains`   | `LIKE %v%`      | strings                       |
//! | `__icontains`  | `UPPER(col) LIKE UPPER(%v%)` | strings     |
//! | `__startswith` | `LIKE v%`       | strings                       |
//! | `__isnull`     | `IS NULL` / `IS NOT NULL` | nullable columns |
//! | `__dwithin`    | `ST_DWithin(col, pt, m)`  | geometry/geography (`lon,lat,meters`) |
//! | `__bbox`       | `col && ST_MakeEnvelope`  | geometry/geography (`minx,miny,maxx,maxy`) |
//!
//! ## Why a `sea_query::Condition` and not raw SQL?
//!
//! Plugin code never writes raw SQL — every row-level read or write
//! goes through the ORM (see `CLAUDE.md → Plugins use the ORM`). The
//! filter parser builds `sea_query` predicates, the list handler hands
//! them to `DynQuerySet::filter_condition(...)`, and the ORM emits the
//! dialect-correct SQL at terminal time. Same code path renders on
//! SQLite and Postgres.
//!
//! ## Usage
//!
//! ```ignore
//! // In ResourceConfig (opt-in via .enable_filters()):
//! ResourceConfig::new("post").enable_filters()
//!
//! // In the list handler:
//! let filter = parse_filters(&params, &model.fields, cfg.filters_enabled)?;
//! let qs = DynQuerySet::for_meta(&model);
//! let qs = if let Some(cond) = filter.condition_clone() {
//!     qs.filter_condition(cond)
//! } else { qs };
//! let rows = qs.fetch_as_json().await?;
//! ```

use sea_query::{Alias, Condition, Expr, ExprTrait, Func, SimpleExpr};
use umbral::migrate::Column;
use umbral::orm::SqlType;

use crate::ApiError;

/// Query-string keys consumed elsewhere (pagination layer + the
/// free-text search handler + sparse fieldset + ordering), skipped
/// when scanning for filter keys so the parser doesn't reject them
/// as "unknown field".
const RESERVED_KEYS: &[&str] = &[
    "page",
    "page_size",
    "limit",
    "offset",
    "cursor",
    "search",
    "fields",
    "ordering",
    // `?include=fk1,fk2` — consumed by the include parser in
    // lib.rs::parse_include for FK expansion via select_related.
    // Skipped here so the filter parser doesn't mistake it for a
    // column name and reject as "unknown field".
    "include",
    // `?expand=field1,field2` (gaps4 #72) — consumed by
    // lib.rs::parse_expand for declared reverse-FK / M2M read-side
    // expansion. Same reasoning as `include` above.
    "expand",
    // `?format=csv` — consumed by the list handler to switch the
    // response serialization (feature #61); not a column filter.
    "format",
];

/// A parsed filter ready to splice into a DynQuerySet.
///
/// Holds a single `sea_query::Condition` with all per-key predicates
/// ANDed together. `None` means "no filter" (no WHERE clause is
/// produced by the queryset).
#[derive(Debug, Default)]
pub(crate) struct FilterClause {
    condition: Option<Condition>,
}

impl FilterClause {
    /// True when no filters were parsed (or filters are disabled on
    /// this resource).
    pub(crate) fn is_empty(&self) -> bool {
        self.condition.is_none()
    }

    /// Clone the inner condition (sea_query's Condition is Clone).
    /// Used by call sites that take `&FilterClause` and need the
    /// condition by value to hand into `DynQuerySet::filter_condition`.
    pub(crate) fn condition_clone(&self) -> Option<Condition> {
        self.condition.clone()
    }

    /// AND-merge an additional condition into this clause. Used by the
    /// list handler to splice the `?search=` predicate alongside the
    /// parsed `?field=` / `?field__lookup=` filter set without losing
    /// either layer.
    pub(crate) fn and(mut self, extra: Condition) -> Self {
        self.condition = Some(match self.condition.take() {
            Some(c) => c.add(extra),
            None => Condition::all().add(extra),
        });
        self
    }
}

// =========================================================================
// Public entry point
// =========================================================================

/// Parse `?ordering=<spec>` into a validated ordering directive list.
///
/// `spec` is a comma-separated sequence of field names, each optionally
/// prefixed with `-` for DESC (e.g. `ordering=-created_at,name`). Fields
/// that do not match a column on the model are **silently ignored** —
/// consistent with how `DynQuerySet::order_by_col` itself drops unknown
/// columns internally, so a stale or typo'd field name degrades to the
/// model's default ordering rather than 400-ing the caller.
///
/// Returns a `Vec<(column_name, descending)>` in declaration order.
/// An empty `raw` string or a spec made entirely of unknown fields
/// returns an empty vec (no ORDER BY applied).
#[allow(dead_code)] // exercised by filtering unit tests; handlers call parse_ordering_with_annotations
pub(crate) fn parse_ordering(raw: &str, columns: &[Column]) -> Vec<(String, bool)> {
    parse_ordering_with_annotations(raw, columns, &[])
}

/// Like [`parse_ordering`], but also permits ordering by declared
/// [`crate::Annotation`] aliases (e.g. `?ordering=-sold_today,name`, gaps8 #1).
pub(crate) fn parse_ordering_with_annotations(
    raw: &str,
    columns: &[Column],
    annotation_names: &[String],
) -> Vec<(String, bool)> {
    let mut out = Vec::new();
    for token in raw.split(',') {
        let token = token.trim();
        if token.is_empty() {
            continue;
        }
        let (col_name, desc) = if let Some(rest) = token.strip_prefix('-') {
            (rest, true)
        } else {
            (token, false)
        };
        // Validate against the model's actual columns or declared annotation
        // aliases; drop unknown names rather than interpolating raw input into
        // ORDER BY (SQL-injection guard).
        if columns.iter().any(|c| c.name == col_name)
            || annotation_names.iter().any(|a| a == col_name)
        {
            out.push((col_name.to_string(), desc));
        }
    }
    out
}

/// Parse every `key=value` pair in `params` that looks like a field
/// filter (`<field>` or `<field>__<lookup>`), validate the field
/// against the model's columns and the lookup against the column's
/// type, coerce the string value to a typed `sea_query` predicate,
/// and return a single `FilterClause` with all predicates ANDed
/// together.
///
/// Unknown field names, lookups that don't apply to the column type,
/// and malformed values all return `ApiError::BadInput(...)` with a
/// descriptive message.
///
/// Pagination keys (`page`, `page_size`, `limit`, `offset`) are
/// silently skipped so the caller doesn't have to pre-filter the map.
#[allow(dead_code)] // exercised by filtering unit tests; handlers call parse_filters_extended
pub(crate) fn parse_filters(
    params: &std::collections::HashMap<String, String>,
    columns: &[Column],
    filters_enabled: bool,
) -> Result<FilterClause, ApiError> {
    parse_filters_extended(
        params,
        columns,
        filters_enabled,
        &std::collections::HashSet::new(),
        &[],
        &[],
        "",
        "id",
        None,
        None,
    )
}

/// Extended filter parser (gaps8 #1) supporting:
/// 1. Standard `<column>` / `<column>__<lookup>` predicates,
/// 2. Skipping `custom_filter_keys` (handled by `ResourceConfig::custom_filter`),
/// 3. Filtering on declared `annotations` (`?sold_today__gte=100`, `?sold_today=0`),
/// 4. Correlated reverse-FK `EXISTS (...)` filters on declared `.embed(field, child_table)`
///    relations (`?listings__market=kilifi&listings__active=true` combines all
///    `listings__*` params into ONE `EXISTS` so one child row must satisfy all
///    predicates simultaneously).
#[allow(clippy::too_many_arguments)]
pub(crate) fn parse_filters_extended(
    params: &std::collections::HashMap<String, String>,
    columns: &[Column],
    filters_enabled: bool,
    custom_filter_keys: &std::collections::HashSet<String>,
    annotations: &[(String, SimpleExpr)],
    reverse_relations: &[(String, String)],
    parent_table: &str,
    parent_pk: &str,
    check_child_access: Option<&dyn Fn(&str) -> Result<(), ApiError>>,
    child_scopes: Option<&std::collections::HashMap<String, crate::ObjectScopeOutcome>>,
) -> Result<FilterClause, ApiError> {
    if !filters_enabled {
        return Ok(FilterClause::default());
    }

    // Collect and sort keys for deterministic ordering (helps tests).
    let mut keys: Vec<&str> = params.keys().map(|s| s.as_str()).collect();
    keys.sort_unstable();

    let mut cond = Condition::all();
    let mut any = false;
    // Group reverse-FK filters by embed field name so multiple params on the
    // same relation (`?listings__market=kilifi&listings__active=true`) share
    // ONE `EXISTS (SELECT 1 FROM child WHERE fk = parent.pk AND ...)`.
    let mut reverse_groups: std::collections::BTreeMap<String, Vec<(String, String)>> =
        std::collections::BTreeMap::new();

    for key in keys {
        if RESERVED_KEYS.contains(&key) || custom_filter_keys.contains(key) {
            continue;
        }
        let value = params[key].as_str();

        // Check declared reverse-FK embed prefixes (`<rel>__<child_key>`).
        if let Some((prefix, rest)) = key.split_once("__")
            && reverse_relations.iter().any(|(r, _)| r == prefix)
            && !rest.is_empty()
        {
            reverse_groups
                .entry(prefix.to_string())
                .or_default()
                .push((rest.to_string(), value.to_string()));
            continue;
        }

        // Split on `__<known_lookup>`. `title__icontains` → (title, icontains).
        let (field_name, lookup) = split_key(key);

        // Check declared annotations (`?sold_today__gte=100`, `?sold_today=0`).
        if let Some((_, ann_expr)) = annotations.iter().find(|(a, _)| a == field_name) {
            if value.is_empty() {
                return Err(ApiError::BadInput(format!(
                    "missing value for filter `{key}`"
                )));
            }
            let pred = build_annotation_predicate(field_name, ann_expr.clone(), lookup, value)?;
            cond = cond.add(pred);
            any = true;
            continue;
        }

        // Validate field exists on this model.
        let col = columns
            .iter()
            .find(|c| c.name == field_name)
            .ok_or_else(|| {
                ApiError::BadInput(format!(
                    "unknown field `{field_name}`; valid fields are: {}",
                    columns
                        .iter()
                        .map(|c| c.name.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                ))
            })?;

        // Reject empty values — they're almost always a caller mistake.
        if value.is_empty() && lookup != "isnull" {
            return Err(ApiError::BadInput(format!(
                "missing value for filter `{key}`"
            )));
        }

        validate_lookup(lookup, col)?;
        validate_choices(col, lookup, value)?;
        let predicate = build_predicate(col, lookup, value)?;
        cond = cond.add(predicate);
        any = true;
    }

    // Emit one correlated `EXISTS (SELECT 1 FROM <child> WHERE <child>.<fk> =
    // <parent>.<pk> AND ...)` per referenced reverse-FK embed relation.
    for (rel_field, child_params) in reverse_groups {
        let Some((_, child_table)) = reverse_relations.iter().find(|(r, _)| r == &rel_field) else {
            continue;
        };
        if let Some(check) = check_child_access {
            check(child_table)?;
        }
        let Some(child_meta) = umbral::migrate::model_meta_for_table(child_table) else {
            return Err(ApiError::BadInput(format!(
                "reverse relation `{rel_field}` targets unregistered table `{child_table}`"
            )));
        };
        let Some(fk_col) = child_meta
            .fields
            .iter()
            .find(|f| f.fk_target.as_deref() == Some(parent_table))
        else {
            return Err(ApiError::BadInput(format!(
                "table `{child_table}` has no foreign key pointing to `{parent_table}`"
            )));
        };
        // gaps8 #31: a child column that is never returned must not be filterable
        // through the relation either, or `?members__password_hash__startswith=zz`
        // reads the hidden value out of the PARENT list's row count, one prefix at a
        // time. This branch used to ask only `!secret && !private`, which skipped
        // the hard-denied NAME backstop (`password_hash` with no annotation) and
        // the developer's own `.hide(..)`. It now applies the same rule the main
        // path does: secret (annotation, `Masked`, hard-denied name), `private`,
        // and the configured hide list for the CHILD table.
        let child_visible: Vec<Column> = child_meta
            .fields
            .iter()
            .filter(|c| {
                !umbral::orm::is_secret_column(c)
                    && !c.private
                    && !crate::is_configured_hidden(child_table, &c.name)
            })
            .cloned()
            .collect();
        let mut sub = sea_query::Query::select();
        sub.expr(Expr::val(1))
            .from(Alias::new(child_table))
            .and_where(
                Expr::col((Alias::new(child_table), Alias::new(&fk_col.name)))
                    .equals((Alias::new(parent_table), Alias::new(parent_pk))),
            );
        if let Some(scopes) = child_scopes
            && let Some(scope) = scopes.get(child_table)
        {
            match scope {
                crate::ObjectScopeOutcome::Unconstrained => {}
                crate::ObjectScopeOutcome::Filter(c) => {
                    sub.cond_where(c.clone());
                }
                crate::ObjectScopeOutcome::DenyAll => {
                    sub.and_where(Expr::val(1).eq(0));
                }
            }
        }
        for (child_key, child_val) in child_params {
            let (cfield, clookup) = split_key(&child_key);
            let col = child_visible
                .iter()
                .find(|c| c.name == cfield)
                .ok_or_else(|| {
                    ApiError::BadInput(format!(
                        "unknown field `{cfield}` on related table `{child_table}`"
                    ))
                })?;
            if child_val.is_empty() && clookup != "isnull" {
                return Err(ApiError::BadInput(format!(
                    "missing value for filter `{rel_field}__{child_key}`"
                )));
            }
            validate_lookup(clookup, col)?;
            validate_choices(col, clookup, &child_val)?;
            let pred = build_predicate_for_table(Some(child_table), col, clookup, &child_val)?;
            sub.and_where(pred);
        }
        cond = cond.add(Expr::exists(sub));
        any = true;
    }

    Ok(FilterClause {
        condition: if any { Some(cond) } else { None },
    })
}

fn build_annotation_predicate(
    alias: &str,
    expr: SimpleExpr,
    lookup: &str,
    value: &str,
) -> Result<SimpleExpr, ApiError> {
    let sea_val: sea_query::Value = if let Ok(i) = value.parse::<i64>() {
        sea_query::Value::from(i)
    } else if let Ok(f) = value.parse::<f64>() {
        sea_query::Value::from(f)
    } else {
        return Err(ApiError::BadInput(format!(
            "annotation filter `{alias}` expects a numeric value, got `{value}`"
        )));
    };
    let e = Expr::expr(expr);
    match lookup {
        "eq" | "exact" => Ok(e.eq(sea_val)),
        "ne" => Ok(e.ne(sea_val)),
        "gt" => Ok(e.gt(sea_val)),
        "gte" => Ok(e.gte(sea_val)),
        "lt" => Ok(e.lt(sea_val)),
        "lte" => Ok(e.lte(sea_val)),
        other => Err(ApiError::BadInput(format!(
            "unsupported lookup `{other}` on annotation `{alias}` (supported: exact, ne, gt, gte, lt, lte)"
        ))),
    }
}

/// Like `build_predicate`, optionally qualifying column references with
/// `table` (used inside correlated `EXISTS` subqueries so column names shared
/// with the outer table — e.g. `active`, `id`, `status` — never become
/// ambiguous).
fn build_predicate_for_table(
    table: Option<&str>,
    col: &Column,
    lookup: &str,
    value: &str,
) -> Result<SimpleExpr, ApiError> {
    let Some(tbl) = table else {
        return build_predicate(col, lookup, value);
    };
    let col_expr = || Expr::col((Alias::new(tbl), Alias::new(&col.name)));
    match lookup {
        "isnull" => match value.to_ascii_lowercase().as_str() {
            "true" | "1" => Ok(col_expr().is_null()),
            "false" | "0" => Ok(col_expr().is_not_null()),
            _ => Err(ApiError::BadInput(format!(
                "invalid boolean `{value}` for `{}__isnull`",
                col.name
            ))),
        },
        "in" => {
            let mut vals = Vec::new();
            for part in value.split(',') {
                let p = part.trim();
                if p.is_empty() {
                    continue;
                }
                vals.push(coerce_value(col, p)?);
            }
            if vals.is_empty() {
                return Err(ApiError::BadInput(format!(
                    "empty `__in` list for `{}`",
                    col.name
                )));
            }
            Ok(col_expr().is_in(vals))
        }
        "contains" => {
            let escaped = umbral::orm::escape_like_literal(value);
            let pat = format!("%{escaped}%");
            Ok(col_expr().like(sea_query::LikeExpr::new(pat).escape('\\')))
        }
        "startswith" => {
            let escaped = umbral::orm::escape_like_literal(value);
            let pat = format!("{escaped}%");
            Ok(col_expr().like(sea_query::LikeExpr::new(pat).escape('\\')))
        }
        "icontains" => {
            let escaped = umbral::orm::escape_like_literal(&value.to_uppercase());
            let pat = format!("%{escaped}%");
            Ok(
                Expr::expr(Func::upper(col_expr()))
                    .like(sea_query::LikeExpr::new(pat).escape('\\')),
            )
        }
        other => {
            let v = coerce_value(col, value)?;
            match other {
                "eq" | "exact" => Ok(col_expr().eq(v)),
                "ne" => Ok(col_expr().ne(v)),
                "gt" => Ok(col_expr().gt(v)),
                "gte" => Ok(col_expr().gte(v)),
                "lt" => Ok(col_expr().lt(v)),
                "lte" => Ok(col_expr().lte(v)),
                _ => Err(ApiError::BadInput(format!("unsupported lookup `{other}`"))),
            }
        }
    }
}

/// Build the OR-condition for a `?search=<term>` query string against
/// every searchable column. Returns `None` when:
/// - `term` is empty;
/// - no columns are searchable (e.g. all integer with a non-numeric
///   term, or all blocked types);
/// - `restrict_to` is `Some` but no column in the model matches.
///
/// The shape per column type:
///
/// | type | predicate when term applies |
/// |---|---|
/// | `Text` | `UPPER(col) LIKE UPPER('%term%')` (icontains) |
/// | `SmallInt` / `Integer` / `BigInt` / `ForeignKey` | `col = term` when `term.parse::<i64>().is_ok()` |
/// | `Real` / `Double` | `col = term` when `term.parse::<f64>().is_ok()` |
/// | `Boolean` | `col = term` when `term` is `true` / `false` |
///
/// All other types (Date, Time, Uuid, Json, Bytes, Array, …) skip —
/// parsing them from a free-text term is ambiguous and rarely what
/// the user wants. Add explicit filter parameters for those.
///
/// When `restrict_to` is supplied, only columns whose name appears in
/// the slice participate. Use this to honour
/// `ResourceConfig::search_fields(...)` opt-in lists.
pub(crate) fn parse_search(
    term: &str,
    columns: &[Column],
    restrict_to: Option<&[String]>,
) -> Option<Condition> {
    let term = term.trim();
    if term.is_empty() {
        return None;
    }

    let as_int = term.parse::<i64>().ok();
    let as_float = term.parse::<f64>().ok();
    let as_bool = match term.to_ascii_lowercase().as_str() {
        "true" => Some(true),
        "false" => Some(false),
        _ => None,
    };

    let mut or = Condition::any();
    let mut any = false;

    for col in columns {
        if let Some(allow) = restrict_to
            && !allow.iter().any(|n| n == &col.name)
        {
            continue;
        }

        // Match on the column's effective type: a FK to a String/Uuid-PK
        // target resolves to that target type (review #4), so a FK-to-slug
        // column is searched as text (icontains) rather than coerced to int
        // and skipped.
        let predicate: Option<SimpleExpr> = match umbral::migrate::fk_effective_type(col) {
            SqlType::Text => {
                // Escape LIKE wildcards so `%`/`_` in the term match
                // literally, not as wildcards (ORM-1).
                let pattern =
                    format!("%{}%", umbral::orm::escape_like_literal(term)).to_uppercase();
                Some(
                    Expr::expr(Func::upper(Expr::col(Alias::new(&col.name))))
                        .like(sea_query::LikeExpr::new(pattern).escape('\\')),
                )
            }
            SqlType::SmallInt | SqlType::Integer | SqlType::BigInt | SqlType::ForeignKey => {
                as_int.map(|n| Expr::col(Alias::new(&col.name)).eq(n))
            }
            SqlType::Real | SqlType::Double => {
                as_float.map(|n| Expr::col(Alias::new(&col.name)).eq(n))
            }
            SqlType::Boolean => as_bool.map(|b| Expr::col(Alias::new(&col.name)).eq(b)),
            // Full-text search: the tsvector is the purpose-built,
            // GIN-indexed search column, so `?search=` runs word-aware FTS
            // on it — `col @@ websearch_to_tsquery($term)`, the same operator
            // `FullTextCol::matches_websearch` uses. Built as a native binary
            // expr (NOT cust_with_values) so its bound term orders correctly
            // when OR'd with the LIKE / eq predicates from other columns.
            // Postgres-only, which is correct — FullText can't exist on SQLite.
            SqlType::FullText => {
                let q = Func::cust(Alias::new("websearch_to_tsquery")).arg(term.to_string());
                Some(Expr::col(Alias::new(&col.name)).binary(sea_query::BinOper::Custom("@@"), q))
            }
            // Date / Time / Timestamptz / Uuid / Json / Bytes / Array /
            // network types: free-text matching is ambiguous; callers can
            // hit those with the typed `?col__eq=` filter.
            _ => None,
        };

        if let Some(p) = predicate {
            or = or.add(p);
            any = true;
        }
    }

    if any { Some(or) } else { None }
}

// =========================================================================
// Internal helpers
// =========================================================================

/// Split `field__lookup` at the LAST `__` that separates a known
/// lookup suffix. If no known suffix is found, the whole key is the
/// field name and the lookup is "eq".
fn split_key(key: &str) -> (&str, &str) {
    const LOOKUPS: &[&str] = &[
        "eq",
        "ne",
        "gte",
        "lte",
        "gt",
        "lt",
        "in",
        "contains",
        "icontains",
        "startswith",
        "isnull",
        // Spatial lookups for PostGIS geometry/geography columns.
        "dwithin",
        "bbox",
    ];

    let mut last = key.len();
    while let Some(pos) = key[..last].rfind("__") {
        let candidate = &key[pos + 2..last];
        if LOOKUPS.contains(&candidate) {
            return (&key[..pos], candidate);
        }
        last = pos;
    }
    (key, "eq")
}

fn is_range_lookup(lookup: &str) -> bool {
    matches!(lookup, "gte" | "lte" | "gt" | "lt")
}

/// The PostGIS spatial lookups. `dwithin` = "within N metres of a point";
/// `bbox` = "bounding box overlaps" (the GiST-accelerated `&&` operator).
fn is_spatial_lookup(lookup: &str) -> bool {
    matches!(lookup, "dwithin" | "bbox")
}

fn is_spatial_type(ty: SqlType) -> bool {
    matches!(ty, SqlType::Geometry(_) | SqlType::Geography(_))
}

/// The SRID declared for a spatial column, for building an input geometry that
/// matches it. Defaults to 4326 (WGS84) for a non-spatial column (unreachable).
fn spatial_srid(ty: SqlType) -> i32 {
    match ty {
        SqlType::Geometry(s) | SqlType::Geography(s) => s.srid,
        _ => 4326,
    }
}

/// Parse a comma-separated list of exactly `n` floats from a spatial filter
/// value (`dwithin=lon,lat,meters`, `bbox=minx,miny,maxx,maxy`).
fn parse_f64_csv(value: &str, n: usize, lookup: &str, shape: &str) -> Result<Vec<f64>, ApiError> {
    let parts: Vec<&str> = value.split(',').collect();
    if parts.len() != n {
        return Err(ApiError::BadInput(format!(
            "`{lookup}` expects {n} comma-separated numbers ({shape}); got `{value}`"
        )));
    }
    parts
        .iter()
        .map(|p| {
            p.trim().parse::<f64>().map_err(|_| {
                ApiError::BadInput(format!("`{lookup}`: `{p}` is not a number ({shape})"))
            })
        })
        .collect()
}

/// `<geom>__dwithin=<lon>,<lat>,<meters>` → `ST_DWithin(col::geography, point,
/// meters)`. The geography cast makes `meters` mean metres on both `geometry`
/// and `geography` columns — the useful web-filter semantics.
fn build_dwithin(col: &Column, value: &str) -> Result<SimpleExpr, ApiError> {
    let p = parse_f64_csv(value, 3, "dwithin", "lon,lat,meters")?;
    let srid = spatial_srid(col.ty);
    let sql = format!(
        "ST_DWithin(\"{}\"::geography, ST_SetSRID(ST_MakePoint($1, $2), {srid})::geography, $3)",
        col.name.replace('"', "\"\"")
    );
    Ok(Expr::cust_with_values(
        sql,
        [
            sea_query::Value::from(p[0]),
            sea_query::Value::from(p[1]),
            sea_query::Value::from(p[2]),
        ],
    ))
}

/// `<geom>__bbox=<minx>,<miny>,<maxx>,<maxy>` → `col && ST_MakeEnvelope(...)`,
/// the index-accelerated bounding-box overlap.
fn build_bbox(col: &Column, value: &str) -> Result<SimpleExpr, ApiError> {
    let p = parse_f64_csv(value, 4, "bbox", "minx,miny,maxx,maxy")?;
    let srid = spatial_srid(col.ty);
    let sql = format!(
        "\"{}\" && ST_MakeEnvelope($1, $2, $3, $4, {srid})",
        col.name.replace('"', "\"\"")
    );
    Ok(Expr::cust_with_values(
        sql,
        [
            sea_query::Value::from(p[0]),
            sea_query::Value::from(p[1]),
            sea_query::Value::from(p[2]),
            sea_query::Value::from(p[3]),
        ],
    ))
}

fn is_string_lookup(lookup: &str) -> bool {
    matches!(lookup, "contains" | "icontains" | "startswith")
}

fn is_numeric_or_temporal(ty: SqlType) -> bool {
    matches!(
        ty,
        SqlType::SmallInt
            | SqlType::Integer
            | SqlType::BigInt
            | SqlType::Real
            | SqlType::Double
            | SqlType::Date
            | SqlType::Timestamptz
            | SqlType::Timestamp
            | SqlType::Time
    )
}

fn is_string_type(ty: SqlType) -> bool {
    matches!(ty, SqlType::Text)
}

/// Public view of the lookups applicable to a column. Used by
/// `umbral-openapi` to emit per-column query parameters on list
/// endpoints — clients (Swagger UI, codegen, the umbral-playground)
/// can then discover what `?<field>__<lookup>=` keys are valid
/// without re-implementing the validation rules here.
///
/// Ordering: most-common first (eq, then range, then string-shape,
/// then set-membership, then nullability). Stable across calls so
/// the emitted OpenAPI parameter ordering is deterministic.
///
/// Skips columns the list handler can't filter on (no rule today, but
/// the function shape leaves room to add `noform`-style opt-outs).
pub fn applicable_lookups(col: &Column) -> Vec<&'static str> {
    let mut out: Vec<&'static str> = Vec::with_capacity(8);
    // eq + ne work for everything.
    out.push("eq");
    out.push("ne");
    if is_numeric_or_temporal(col.ty) {
        out.extend(["gte", "lte", "gt", "lt"]);
    }
    if is_string_type(col.ty) {
        out.extend(["contains", "icontains", "startswith"]);
    }
    // `__in` is universally accepted (CSV-split of any scalar type).
    out.push("in");
    if col.nullable {
        out.push("isnull");
    }
    out
}

/// Validate that `lookup` is applicable for `col`'s type. Returns
/// `BadInput` with a human-readable message on mismatch.
fn validate_lookup(lookup: &str, col: &Column) -> Result<(), ApiError> {
    if is_range_lookup(lookup) && !is_numeric_or_temporal(col.ty) {
        return Err(ApiError::BadInput(format!(
            "`{lookup}` is not available for field `{}` of type {:?}; it applies to numeric and date/datetime fields only",
            col.name, col.ty
        )));
    }
    if is_string_lookup(lookup) && !is_string_type(col.ty) {
        return Err(ApiError::BadInput(format!(
            "`{lookup}` is not available for field `{}` of type {:?}; it applies to text fields only",
            col.name, col.ty
        )));
    }
    if lookup == "isnull" && !col.nullable {
        return Err(ApiError::BadInput(format!(
            "`isnull` is not available for field `{}` because the column is NOT NULL",
            col.name
        )));
    }
    // Spatial lookups apply only to geometry/geography columns, and those
    // columns accept ONLY the spatial lookups (plus `isnull`) — a plain
    // `eq`/`gt`/… on a geometry is meaningless and would 400 in `coerce_value`
    // anyway, but this gives a clearer message.
    if is_spatial_lookup(lookup) && !is_spatial_type(col.ty) {
        return Err(ApiError::BadInput(format!(
            "`{lookup}` is a spatial lookup; field `{}` is not a geometry/geography column",
            col.name
        )));
    }
    if is_spatial_type(col.ty) && !is_spatial_lookup(lookup) && lookup != "isnull" {
        return Err(ApiError::BadInput(format!(
            "field `{}` is a spatial column; it supports only `dwithin`, `bbox`, and `isnull`",
            col.name
        )));
    }
    Ok(())
}

/// Validate that the supplied value matches one of the column's
/// declared `choices` when the column is a closed-set (enum) column.
/// The API is the source of truth — without this check, a typo like
/// `?status=pub` against an enum whose values are `draft|published|...`
/// silently returns zero rows instead of telling the caller the value
/// is wrong, leaving them debugging an empty list.
///
/// Skips when:
/// - the column has no `choices` (regular text/int columns);
/// - the column is `is_multichoice` — its stored values are CSV
///   subsets, so `__eq` / `__in` semantics differ and the per-value
///   check would over-reject;
/// - the lookup is a substring shape (`contains`, `icontains`,
///   `startswith`) where partial matches against a choice are
///   legitimate (`?status__startswith=pub` is a fuzzy search, not
///   an assertion of equality);
/// - the lookup is `isnull` — its value is a boolean, not a choice.
///
/// For `__in` the value is comma-separated; every CSV element gets
/// validated separately so the error message names exactly which
/// pieces failed.
fn validate_choices(col: &Column, lookup: &str, value: &str) -> Result<(), ApiError> {
    if col.choices.is_empty() || col.is_multichoice {
        return Ok(());
    }
    if matches!(lookup, "isnull" | "contains" | "icontains" | "startswith") {
        return Ok(());
    }

    // `__in` splits on `,`; everything else is a single value.
    let candidates: Vec<&str> = if lookup == "in" {
        value
            .split(',')
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .collect()
    } else {
        vec![value]
    };

    let invalid: Vec<&str> = candidates
        .iter()
        .filter(|v| !col.choices.iter().any(|c| c == *v))
        .copied()
        .collect();

    if invalid.is_empty() {
        return Ok(());
    }

    let allowed = col.choices.join(", ");
    let supplied = invalid.join(", ");
    let plural = if invalid.len() == 1 { "" } else { "s" };
    Err(ApiError::BadInput(format!(
        "value{plural} `{supplied}` not in the allowed choices for `{}`; valid values: {allowed}",
        col.name,
    )))
}

/// Build a typed `sea_query::SimpleExpr` predicate for one
/// (column, lookup, raw_value) triple. The expression carries its
/// bindings inline — the queryset binds them through `sea_query_sqlx`
/// at terminal time so the dialect choice (SqliteQueryBuilder vs
/// PostgresQueryBuilder) drives the placeholder rendering.
fn build_predicate(col: &Column, lookup: &str, value: &str) -> Result<SimpleExpr, ApiError> {
    let expr = Expr::col(Alias::new(&col.name));

    match lookup {
        "isnull" => {
            let is_null = parse_bool(value, &col.name)?;
            if is_null {
                Ok(expr.is_null())
            } else {
                Ok(expr.is_not_null())
            }
        }
        "in" => build_in_predicate(col, value),
        "dwithin" => build_dwithin(col, value),
        "bbox" => build_bbox(col, value),
        // The contains/icontains/startswith lookups treat `value` as a
        // literal substring, so LIKE wildcards (`%`, `_`) in it must be
        // escaped — otherwise `?name__contains=100%` over-matches (ORM-1).
        // Paired with `.escape('\\')`. `eq`/`ne`/etc. bind the value
        // directly and need no escaping.
        "contains" => {
            let pat = format!("%{}%", umbral::orm::escape_like_literal(value));
            Ok(expr.like(sea_query::LikeExpr::new(pat).escape('\\')))
        }
        "icontains" => {
            // `UPPER(col) LIKE UPPER(?)` — case-insensitive contains.
            // sea_query's `Expr::expr(...)` lets us nest UPPER around
            // the column.
            let pat = format!("%{}%", umbral::orm::escape_like_literal(value)).to_uppercase();
            Ok(
                Expr::expr(sea_query::Func::upper(Expr::col(Alias::new(&col.name))))
                    .like(sea_query::LikeExpr::new(pat).escape('\\')),
            )
        }
        "startswith" => {
            let pat = format!("{}%", umbral::orm::escape_like_literal(value));
            Ok(expr.like(sea_query::LikeExpr::new(pat).escape('\\')))
        }
        op => {
            let sea_value = coerce_value(col, value)?;
            match op {
                "eq" => Ok(expr.eq(sea_value)),
                "ne" => Ok(expr.ne(sea_value)),
                "gte" => Ok(expr.gte(sea_value)),
                "lte" => Ok(expr.lte(sea_value)),
                "gt" => Ok(expr.gt(sea_value)),
                "lt" => Ok(expr.lt(sea_value)),
                other => Err(ApiError::BadInput(format!("unknown lookup `{other}`"))),
            }
        }
    }
}

/// Build an `IN (?, ?, ...)` predicate from a comma-separated value.
/// Coerces every element through [`coerce_value`] so `Timestamptz`,
/// `Timestamp`, `Date`, `Time`, `Uuid`, integer, float, boolean, and
/// text columns all bind typed `sea_query::Value`s on Postgres & SQLite
/// (gaps6 #32).
fn build_in_predicate(col: &Column, value: &str) -> Result<SimpleExpr, ApiError> {
    let parts: Vec<&str> = value.split(',').map(|s| s.trim()).collect();
    if parts.is_empty() || (parts.len() == 1 && parts[0].is_empty()) {
        return Err(ApiError::BadInput(format!(
            "field `{}`: `in` lookup requires at least one value (comma-separated)",
            col.name
        )));
    }

    let expr = Expr::col(Alias::new(&col.name));
    let mut vals: Vec<sea_query::Value> = Vec::with_capacity(parts.len());
    for p in &parts {
        vals.push(coerce_value(col, p)?);
    }
    Ok(expr.is_in(vals))
}

/// Coerce a query-string value to the typed `sea_query::Value` the
/// predicate expects. The conversion validates the input shape (a
/// non-numeric string for an integer column returns a 400) and runs
/// the same dispatch as the ORM's `json_to_sea_value` would for the
/// equivalent JSON input.
fn coerce_value(col: &Column, value: &str) -> Result<sea_query::Value, ApiError> {
    // FK columns coerce by their target PK type (review #4): a FK to a
    // String/Uuid-PK target routes to the Text/Uuid arm below instead of
    // being parsed as an integer and 400'd.
    let v = match umbral::migrate::fk_effective_type(col) {
        SqlType::SmallInt | SqlType::Integer | SqlType::BigInt | SqlType::ForeignKey => {
            let n = value.parse::<i64>().map_err(|_| {
                ApiError::BadInput(format!(
                    "field `{}`: cannot parse `{value}` as integer",
                    col.name
                ))
            })?;
            sea_query::Value::BigInt(Some(n))
        }
        SqlType::Real | SqlType::Double => {
            let f = value.parse::<f64>().map_err(|_| {
                ApiError::BadInput(format!(
                    "field `{}`: cannot parse `{value}` as number",
                    col.name
                ))
            })?;
            sea_query::Value::Double(Some(f))
        }
        SqlType::Boolean => sea_query::Value::Bool(Some(parse_bool(value, &col.name)?)),
        SqlType::Date => {
            let d = value.parse::<chrono::NaiveDate>().map_err(|_| {
                ApiError::BadInput(format!(
                    "field `{}`: cannot parse `{value}` as ISO-8601 date (YYYY-MM-DD)",
                    col.name
                ))
            })?;
            sea_query::Value::ChronoDate(Some(d))
        }
        SqlType::Timestamptz => {
            let dt = chrono::DateTime::parse_from_rfc3339(value)
                .map_err(|_| {
                    ApiError::BadInput(format!(
                        "field `{}`: cannot parse `{value}` as RFC-3339 datetime",
                        col.name
                    ))
                })?
                .with_timezone(&chrono::Utc);
            sea_query::Value::ChronoDateTimeUtc(Some(dt))
        }
        // Naive TIMESTAMP (no time zone): bind as ChronoDateTime so Postgres
        // compares `timestamp without time zone` directly (gaps6 #32).
        SqlType::Timestamp => {
            let ndt = chrono::NaiveDateTime::parse_from_str(value, "%Y-%m-%dT%H:%M:%S%.f")
                .or_else(|_| chrono::NaiveDateTime::parse_from_str(value, "%Y-%m-%dT%H:%M:%S"))
                .or_else(|_| chrono::NaiveDateTime::parse_from_str(value, "%Y-%m-%dT%H:%M"))
                .or_else(|_| chrono::NaiveDateTime::parse_from_str(value, "%Y-%m-%d %H:%M:%S%.f"))
                .or_else(|_| chrono::NaiveDateTime::parse_from_str(value, "%Y-%m-%d %H:%M:%S"))
                .map_err(|_| {
                    ApiError::BadInput(format!(
                        "field `{}`: cannot parse `{value}` as a naive datetime",
                        col.name
                    ))
                })?;
            sea_query::Value::ChronoDateTime(Some(ndt))
        }
        SqlType::Time => {
            let t = value.parse::<chrono::NaiveTime>().map_err(|_| {
                ApiError::BadInput(format!(
                    "field `{}`: cannot parse `{value}` as HH:MM:SS time",
                    col.name
                ))
            })?;
            sea_query::Value::ChronoTime(Some(t))
        }
        SqlType::Uuid => {
            let u = uuid::Uuid::parse_str(value).map_err(|_| {
                ApiError::BadInput(format!(
                    "field `{}`: cannot parse `{value}` as UUID",
                    col.name
                ))
            })?;
            sea_query::Value::Uuid(Some(u))
        }
        SqlType::Text => sea_query::Value::String(Some(value.to_string())),
        SqlType::Json => sea_query::Value::String(Some(value.to_string())),
        SqlType::Array(_)
        | SqlType::Inet
        | SqlType::Cidr
        | SqlType::MacAddr
        // gaps2 #70: text-backed PG types aren't typed-filterable through
        // the REST query surface (no general operator semantics at v1).
        | SqlType::Xml
        | SqlType::Ltree
        | SqlType::Bit
        | SqlType::FullText
        | SqlType::Bytes
        | SqlType::Decimal
        | SqlType::BigDecimal
        | SqlType::DecimalN(_)
        // Spatial filters (dwithin / bbox) are a planned follow-on; a plain
        // equality/range filter on a geometry column is rejected for now.
        | SqlType::Geometry(_)
        | SqlType::Geography(_) => {
            return Err(ApiError::BadInput(format!(
                "field `{}`: filtering on {:?} columns is not supported",
                col.name, col.ty
            )));
        }
    };
    Ok(v)
}

/// Parse "true" / "1" → true, "false" / "0" → false. Everything else
/// is a 400.
fn parse_bool(value: &str, field_name: &str) -> Result<bool, ApiError> {
    match value {
        "true" | "1" => Ok(true),
        "false" | "0" => Ok(false),
        _ => Err(ApiError::BadInput(format!(
            "field `{field_name}`: cannot parse `{value}` as boolean; use `true`/`false`"
        ))),
    }
}

#[cfg(test)]
mod search {
    use super::*;

    fn col(name: &str, ty: SqlType) -> Column {
        Column {
            name: name.into(),
            ty,
            primary_key: false,
            nullable: false,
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
            on_delete: ::umbral::orm::FkAction::NoAction,
            on_update: ::umbral::orm::FkAction::NoAction,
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
            text_format: ::core::option::Option::None,
            slug_from: ::core::option::Option::None,
        }
    }

    fn columns() -> Vec<Column> {
        vec![
            col("id", SqlType::BigInt),
            col("title", SqlType::Text),
            col("body", SqlType::Text),
            col("author_id", SqlType::ForeignKey),
            col("published", SqlType::Boolean),
            col("score", SqlType::Double),
            col("created_at", SqlType::Timestamptz),
        ]
    }

    #[test]
    fn empty_term_returns_none() {
        assert!(parse_search("", &columns(), None).is_none());
        assert!(parse_search("   ", &columns(), None).is_none());
    }

    #[test]
    fn text_term_matches_text_columns_only() {
        let cond = parse_search("rust", &columns(), None);
        assert!(cond.is_some(), "Text columns should produce an OR clause");
        // No int/bool/float predicate should land — `rust` doesn't
        // parse as i64 / f64 / bool. The OR is non-empty thanks to
        // title + body Text columns.
    }

    #[test]
    fn numeric_term_matches_int_and_float_and_fk() {
        let cond = parse_search("42", &columns(), None);
        assert!(
            cond.is_some(),
            "term that parses as both int + float should produce a non-empty OR"
        );
    }

    #[test]
    fn boolean_term_matches_boolean_column() {
        let cond = parse_search("true", &columns(), None);
        assert!(
            cond.is_some(),
            "boolean column should join the OR for `true`"
        );
    }

    #[test]
    fn term_with_no_matching_column_returns_none() {
        // A model with only a Date column and a non-text non-numeric term.
        let cols = vec![col("when", SqlType::Date)];
        assert!(
            parse_search("hello", &cols, None).is_none(),
            "Date column doesn't match free-text terms"
        );
    }

    #[test]
    fn restrict_to_honoured_when_subset_present() {
        let allow = vec!["title".to_string()];
        let cond = parse_search("rust", &columns(), Some(&allow));
        assert!(cond.is_some(), "title is in the allow-list and is Text");
    }

    #[test]
    fn restrict_to_empty_subset_returns_none() {
        let allow: Vec<String> = Vec::new();
        assert!(
            parse_search("rust", &columns(), Some(&allow)).is_none(),
            "empty allow-list excludes every column"
        );
    }

    #[test]
    fn restrict_to_unknown_column_returns_none() {
        let allow = vec!["does_not_exist".to_string()];
        assert!(parse_search("rust", &columns(), Some(&allow)).is_none());
    }
}

#[cfg(test)]
mod choice_validation {
    use super::*;

    fn status_col() -> Column {
        Column {
            name: "status".into(),
            ty: SqlType::Text,
            primary_key: false,
            nullable: false,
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
            choices: vec!["draft".into(), "published".into(), "archived".into()],
            choice_labels: Vec::new(),
            default: String::new(),
            is_multichoice: false,
            unique: false,
            on_delete: ::umbral::orm::FkAction::NoAction,
            on_update: ::umbral::orm::FkAction::NoAction,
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
            text_format: ::core::option::Option::None,
            slug_from: ::core::option::Option::None,
        }
    }

    fn assert_bad_input(res: Result<(), ApiError>, msg_contains: &[&str]) {
        match res {
            Err(ApiError::BadInput(m)) => {
                for needle in msg_contains {
                    assert!(
                        m.contains(needle),
                        "expected error message to contain `{needle}`, got: {m}"
                    );
                }
            }
            other => panic!("expected BadInput, got: {other:?}"),
        }
    }

    #[test]
    fn eq_with_valid_choice_passes() {
        assert!(validate_choices(&status_col(), "eq", "published").is_ok());
    }

    #[test]
    fn eq_with_unknown_choice_rejects_with_allowed_list() {
        let res = validate_choices(&status_col(), "eq", "pub");
        assert_bad_input(res, &["pub", "status", "draft", "published", "archived"]);
    }

    #[test]
    fn in_with_one_invalid_csv_element_rejects_naming_only_that_one() {
        let res = validate_choices(&status_col(), "in", "draft,pub,archived");
        match res {
            Err(ApiError::BadInput(m)) => {
                // Mentions the invalid token and the column.
                assert!(m.contains("pub"), "missing invalid token in: {m}");
                assert!(m.contains("status"), "missing column name in: {m}");
                // Doesn't quote the valid CSV items as "supplied".
                let supplied_section = m.split("not in the allowed").next().unwrap_or("");
                assert!(
                    !supplied_section.contains("draft"),
                    "draft (valid) should not be listed as supplied: {m}"
                );
                assert!(
                    !supplied_section.contains("archived"),
                    "archived (valid) should not be listed as supplied: {m}"
                );
            }
            other => panic!("expected BadInput, got: {other:?}"),
        }
    }

    #[test]
    fn substring_lookups_skip_choices_check() {
        // contains/icontains/startswith are fuzzy searches; the value
        // is a substring, not an assertion of equality.
        for lookup in ["contains", "icontains", "startswith"] {
            assert!(
                validate_choices(&status_col(), lookup, "pub").is_ok(),
                "{lookup} should bypass choices validation"
            );
        }
    }

    #[test]
    fn isnull_skips_choices_check() {
        // isnull's value is a boolean — never a choice.
        assert!(validate_choices(&status_col(), "isnull", "true").is_ok());
    }

    #[test]
    fn column_with_no_choices_is_always_ok() {
        let mut col = status_col();
        col.choices.clear();
        assert!(validate_choices(&col, "eq", "anything").is_ok());
    }

    #[test]
    fn multichoice_column_skips_check() {
        let mut col = status_col();
        col.is_multichoice = true;
        // Multichoice values are CSV subsets — `__eq` against the
        // raw CSV doesn't map cleanly to a per-value check, so we
        // skip the validator and trust the user knows the CSV shape.
        assert!(validate_choices(&col, "eq", "draft,published").is_ok());
    }

    // --- spatial filters -------------------------------------------------

    /// A column of the given name/type, reusing `status_col`'s defaults.
    fn typed_col(name: &str, ty: SqlType) -> Column {
        let mut c = status_col();
        c.name = name.into();
        c.ty = ty;
        c.choices = Vec::new();
        c
    }

    fn geom_col() -> Column {
        typed_col(
            "location",
            SqlType::Geometry(umbral::orm::GeometrySpec {
                kind: umbral::orm::GeometryKind::Point,
                srid: 4326,
            }),
        )
    }

    fn render(pred: SimpleExpr) -> String {
        use sea_query::{PostgresQueryBuilder, Query};
        let (sql, _) = Query::select()
            .expr(sea_query::Expr::val(1))
            .and_where(pred)
            .build(PostgresQueryBuilder);
        sql
    }

    #[test]
    fn dwithin_builds_st_dwithin_with_srid_and_geography_cast() {
        let pred = build_predicate(&geom_col(), "dwithin", "36.8172,-1.2864,5000").unwrap();
        let sql = render(pred);
        assert!(sql.contains("ST_DWithin"), "got: {sql}");
        assert!(
            sql.contains("ST_SetSRID"),
            "must stamp the SRID; got: {sql}"
        );
        assert!(sql.contains("4326"), "must use the column SRID; got: {sql}");
        assert!(sql.contains("::geography"), "metres semantics; got: {sql}");
    }

    #[test]
    fn bbox_builds_make_envelope_overlap() {
        let pred = build_predicate(&geom_col(), "bbox", "36.6,-1.5,37.1,-1.1").unwrap();
        let sql = render(pred);
        assert!(sql.contains("ST_MakeEnvelope"), "got: {sql}");
        assert!(
            sql.contains("&&"),
            "bbox uses the overlap operator; got: {sql}"
        );
    }

    #[test]
    fn spatial_lookups_reject_wrong_arity_and_non_numbers() {
        assert!(build_predicate(&geom_col(), "dwithin", "36.8,-1.3").is_err());
        assert!(build_predicate(&geom_col(), "bbox", "a,b,c,d").is_err());
    }

    #[test]
    fn validate_lookup_gates_spatial_vs_scalar() {
        // A spatial lookup on a non-geometry column is rejected.
        assert!(validate_lookup("dwithin", &typed_col("age", SqlType::Integer)).is_err());
        // A scalar lookup on a geometry column is rejected (only spatial/isnull).
        assert!(validate_lookup("eq", &geom_col()).is_err());
        // The spatial lookups themselves are accepted on a geometry column.
        assert!(validate_lookup("dwithin", &geom_col()).is_ok());
        assert!(validate_lookup("bbox", &geom_col()).is_ok());
    }

    #[test]
    fn temporal_and_uuid_filters_bind_typed_sea_query_values_not_strings() {
        use sea_query::{PostgresQueryBuilder, Query};

        let cases = [
            (
                typed_col("created_at", SqlType::Timestamptz),
                "gte",
                "2026-03-01T00:00:00Z",
                "ChronoDateTimeUtc",
            ),
            (
                typed_col("created_at", SqlType::Timestamptz),
                "in",
                "2026-01-10T08:00:00Z,2026-06-20T18:00:00Z",
                "ChronoDateTimeUtc",
            ),
            (
                typed_col("due_date", SqlType::Date),
                "gte",
                "2026-03-01",
                "ChronoDate",
            ),
            (
                typed_col("alarm_time", SqlType::Time),
                "gt",
                "12:00:00",
                "ChronoTime",
            ),
            (
                typed_col("local_ts", SqlType::Timestamp),
                "lte",
                "2026-06-20T18:00:00",
                "ChronoDateTime",
            ),
            (
                typed_col("token_id", SqlType::Uuid),
                "eq",
                "11111111-1111-4111-8111-111111111111",
                "Uuid",
            ),
            (
                typed_col("token_id", SqlType::Uuid),
                "in",
                "11111111-1111-4111-8111-111111111111,22222222-2222-4222-8222-222222222222",
                "Uuid",
            ),
        ];

        for (col, lookup, raw, expected_variant) in cases {
            let pred = build_predicate(&col, lookup, raw)
                .unwrap_or_else(|e| panic!("build_predicate failed for {lookup}={raw}: {e:?}"));
            let mut sel = Query::select();
            sel.from(Alias::new("g6_event"))
                .column(Alias::new("id"))
                .and_where(pred);
            let (_sql, vals) = sel.build(PostgresQueryBuilder);
            assert!(!vals.0.is_empty(), "expected bound values for {lookup}");
            for bound in &vals.0 {
                let dbg = format!("{bound:?}");
                assert!(
                    dbg.starts_with(expected_variant),
                    "filter `{}__{lookup}` bound `{dbg}` instead of `{expected_variant}`",
                    col.name
                );
            }
        }
    }
}
