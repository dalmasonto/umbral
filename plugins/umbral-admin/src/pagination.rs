//! List-view pagination + URL-param parsing + ORDER BY builder.
//!
//! `ListParams` is the parsed shape every list / fragment / changelist
//! handler consumes. `Pagination` is the template-facing footer
//! context. The order-by helpers split into two: phase 1 uses the
//! config's static `ordering`; phase 2 layers an interactive
//! click-to-sort on top.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use serde::Serialize;
use umbral::migrate::Column;

use crate::config::AdminConfig;
use crate::q;
use crate::rows::{ColumnFilter, split_comma_list};

/// Parsed query parameters for list views.
///
/// `(search, active_filters, sort_col, sort_order, page, page_size)`.
/// `active_filters` is a `Vec<(field, value)>` because the dialog can
/// commit one selection per declared `list_filter` column; the rendered
/// SQL ANDs them. The vec stays sorted by field name so URLs and the
/// active-filter chip row render deterministically across requests.
pub(crate) type ListParams = (
    Option<String>,
    Vec<(String, String)>,
    String,
    String,
    usize,
    usize,
);

/// Parse the common query params for any list-like view.
///
/// URL shape is `?filter_<field>=<value>` per active filter — repeated for
/// every dropdown the user committed in the dialog. The phase-2
/// `?filter=field=value` single-filter shape is still accepted for
/// backward compat with old bookmarks; when both are present, the named
/// `filter_<field>=` entries win. `page_size` is clamped to `[1, 200]`.
pub(crate) fn parse_list_params(
    params: &HashMap<String, String>,
    cfg: Option<&AdminConfig>,
    pk: &Column,
) -> ListParams {
    // Accept both `search=` (phase 2) and `q=` (phase 1 backward compat).
    let search_term = params
        .get("search")
        .filter(|s| !s.is_empty())
        .or_else(|| params.get("q").filter(|s| !s.is_empty()))
        .cloned();
    let active_filters = parse_active_filters(params);
    let sort_col = params.get("sort").cloned().unwrap_or_default();
    let sort_order = params
        .get("order")
        .map(|o| {
            if o == "desc" {
                "desc".to_string()
            } else {
                "asc".to_string()
            }
        })
        .unwrap_or_else(|| "asc".to_string());
    let page = params
        .get("page")
        .and_then(|p| p.parse::<usize>().ok())
        .unwrap_or(1);
    let default_page_size = cfg.map(|c| c.list_per_page).unwrap_or(25);
    let page_size = params
        .get("page_size")
        .and_then(|p| p.parse::<usize>().ok())
        .unwrap_or(default_page_size)
        .clamp(1, 200);

    let _ = pk; // pk is used for default ordering at the call-site, not here
    (
        search_term,
        active_filters,
        sort_col,
        sort_order,
        page,
        page_size,
    )
}

/// Pull every `filter_<field>=<value>` (or the legacy `?filter=field=value`)
/// out of `params` and return them sorted by field. Empty values are
/// skipped. Split out from [`parse_list_params`] so the parser is
/// testable without having to construct a [`Column`].
fn parse_active_filters(params: &HashMap<String, String>) -> Vec<(String, String)> {
    let mut active: Vec<(String, String)> = params
        .iter()
        .filter_map(|(k, v)| {
            k.strip_prefix("filter_")
                .filter(|_| !v.is_empty())
                .map(|field| (field.to_string(), v.clone()))
        })
        .collect();
    // Legacy single-filter fallback (`?filter=field=value`). Only kicks
    // in when no named filter was supplied so the canonical shape wins.
    if active.is_empty() {
        if let Some(s) = params.get("filter").filter(|s| !s.is_empty()) {
            let mut parts = s.splitn(2, '=');
            if let (Some(field), Some(value)) = (parts.next(), parts.next()) {
                active.push((field.to_string(), value.to_string()));
            }
        }
    }
    active.sort_by(|a, b| a.0.cmp(&b.0));
    active
}

/// Every list filter in a query string, as lists of values.
///
/// Three spellings, so any one value can always be named exactly:
///   - `filter_<field>[]=<value>`, once per value: canonical, always taken
///     verbatim (a comma is part of the value, for one value or many);
///   - `filter_<field>=<value>` repeated: also verbatim, value by value;
///   - a single `filter_<field>=a,b`: a comma list ("a or b"), kept for callers
///     that predate the other two.
///
/// Empty values are dropped, a value named twice is one value, and the result is
/// sorted by field so it is deterministic. The legacy `?filter=field=value` is a
/// last resort, used only when nothing named was given. Takes ordered pairs
/// (not a map) because a repeated key is the whole point.
pub(crate) fn parse_column_filters(pairs: &[(String, String)]) -> Vec<ColumnFilter> {
    let mut verbatim: BTreeMap<&str, Vec<String>> = BTreeMap::new();
    let mut plain: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for (key, value) in pairs {
        let Some(field) = key.strip_prefix("filter_") else {
            continue;
        };
        if value.is_empty() {
            continue;
        }
        match field.strip_suffix("[]") {
            Some(name) if !name.is_empty() => {
                verbatim.entry(name).or_default().push(value.clone());
            }
            Some(_) => {}
            None if !field.is_empty() => plain.entry(field).or_default().push(value),
            None => {}
        }
    }

    let mut fields: BTreeSet<&str> = verbatim.keys().copied().collect();
    fields.extend(plain.keys().copied());
    let mut out = Vec::new();
    for field in fields {
        let values = combine(
            verbatim.remove(field).unwrap_or_default(),
            plain.get(field).map(Vec::as_slice).unwrap_or(&[]),
        );
        if !values.is_empty() {
            out.push(ColumnFilter::new(field, values));
        }
    }

    if out.is_empty() {
        if let Some((_, legacy)) = pairs.iter().find(|(k, v)| k == "filter" && !v.is_empty()) {
            if let Some((field, value)) = legacy.split_once('=') {
                let filter = ColumnFilter::from_comma_list(field, value);
                if !filter.values.is_empty() {
                    out.push(filter);
                }
            }
        }
    }
    out
}

/// The values of ONE multi-value parameter: `name[]` ones first (verbatim), then
/// the plain `name` ones: verbatim when it appears twice or more, a comma list
/// when it appears once. A value named twice is one value. One function for every
/// multi-value parameter, so they all spell the same way.
fn combine(mut values: Vec<String>, plain: &[&str]) -> Vec<String> {
    match plain {
        [] => {}
        [only] => values.extend(split_comma_list(only)),
        several => values.extend(several.iter().map(|v| v.to_string())),
    }
    let mut seen = HashSet::new();
    values.retain(|v| seen.insert(v.clone()));
    values
}

/// The values of the multi-value parameter `name` in a query string, spelled like
/// a list filter: `name[]` (verbatim) first, then the plain `name` (verbatim when it
/// appears twice or more, a comma list when it appears once); see [`combine`].
pub(crate) fn multi_values(pairs: &[(String, String)], name: &str) -> Vec<String> {
    let bracketed = format!("{name}[]");
    let verbatim: Vec<String> = pairs
        .iter()
        .filter(|(k, v)| *k == bracketed && !v.is_empty())
        .map(|(_, v)| v.clone())
        .collect();
    let plain: Vec<&str> = pairs
        .iter()
        .filter(|(k, v)| k == name && !v.is_empty())
        .map(|(_, v)| v.as_str())
        .collect();
    combine(verbatim, &plain)
}

/// Phase 1 ORDER BY clause: honour the model's configured `ordering`,
/// fall back to `pk ASC`. A leading `-` flips a column to `DESC`.
pub(crate) fn build_order_clause(cfg: Option<&AdminConfig>, pk: &Column) -> String {
    let ordering = cfg.map(|c| c.ordering.as_slice()).unwrap_or(&[]);
    if ordering.is_empty() {
        return format!("\"{}\" ASC", q(&pk.name));
    }
    ordering
        .iter()
        .map(|s| {
            if let Some(col) = s.strip_prefix('-') {
                format!("\"{}\" DESC", q(col))
            } else {
                format!("\"{}\" ASC", q(s))
            }
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// Phase 2 ORDER BY: interactive column-header click wins over the
/// configured ordering, falling back to phase 1 when no `?sort=` is set.
pub(crate) fn build_order_clause_phase2(
    cfg: Option<&AdminConfig>,
    pk: &Column,
    sort_col: &str,
    sort_order: &str,
) -> String {
    if !sort_col.is_empty() {
        let dir = if sort_order == "desc" { "DESC" } else { "ASC" };
        return format!("\"{}\" {}", q(sort_col), dir);
    }
    build_order_clause(cfg, pk)
}

/// Template-facing pagination footer context.
#[derive(Debug, Clone, Serialize)]
pub(crate) struct Pagination {
    pub page: usize,
    pub page_size: usize,
    pub total: usize,
    pub total_pages: usize,
}

impl Pagination {
    pub fn new(total: usize, page: usize, page_size: usize) -> Self {
        let page_size = page_size.max(1);
        let total_pages = total.div_ceil(page_size).max(1);
        let page = page.max(1).min(total_pages);
        Self {
            page,
            page_size,
            total,
            total_pages,
        }
    }

    pub fn offset(&self) -> usize {
        (self.page - 1) * self.page_size
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(pairs: &[(&str, &str)]) -> HashMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    #[test]
    fn collects_every_filter_underscore_param_sorted_by_field() {
        let filters = parse_active_filters(&p(&[
            ("filter_status", "published"),
            ("filter_author", "alice"),
            ("filter_tag", "rust"),
        ]));
        assert_eq!(
            filters,
            vec![
                ("author".into(), "alice".into()),
                ("status".into(), "published".into()),
                ("tag".into(), "rust".into()),
            ]
        );
    }

    #[test]
    fn skips_empty_filter_values() {
        let filters =
            parse_active_filters(&p(&[("filter_status", ""), ("filter_author", "alice")]));
        assert_eq!(filters, vec![("author".into(), "alice".into())]);
    }

    #[test]
    fn falls_back_to_legacy_single_filter_when_no_named_params() {
        let filters = parse_active_filters(&p(&[("filter", "status=archived")]));
        assert_eq!(filters, vec![("status".into(), "archived".into())]);
    }

    #[test]
    fn named_filters_win_over_legacy_single_form() {
        let filters = parse_active_filters(&p(&[
            ("filter", "status=archived"),
            ("filter_status", "published"),
        ]));
        // The named form is canonical; the legacy `?filter=` is only a
        // last-resort fallback when there is no `filter_<field>=` at all.
        assert_eq!(filters, vec![("status".into(), "published".into())]);
    }

    #[test]
    fn empty_params_yield_empty_filter_list() {
        assert!(parse_active_filters(&HashMap::new()).is_empty());
    }

    fn pairs(raw: &[(&str, &str)]) -> Vec<(String, String)> {
        raw.iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    /// One row of the table: what it checks, the query pairs, the expected filters.
    type Case<'a> = (&'a str, Vec<(&'a str, &'a str)>, Vec<ColumnFilter>);

    fn filter(field: &str, values: &[&str]) -> ColumnFilter {
        ColumnFilter::new(field, values.iter().map(|v| v.to_string()).collect())
    }

    /// The three spellings, and what each does with a comma.
    #[test]
    fn column_filters_read_the_three_spellings() {
        let cases: Vec<Case> = vec![
            (
                "one plain value",
                vec![("filter_status", "live")],
                vec![filter("status", &["live"])],
            ),
            (
                "a single plain value with commas is a comma list",
                vec![("filter_status", "live, draft")],
                vec![filter("status", &["live", "draft"])],
            ),
            (
                "a plain parameter repeated is verbatim, commas and all",
                vec![("filter_team", "east,01"), ("filter_team", "west")],
                vec![filter("team", &["east,01", "west"])],
            ),
            (
                "one bracketed value is verbatim, a comma is part of it",
                vec![("filter_team[]", "east,01")],
                vec![filter("team", &["east,01"])],
            ),
            (
                "several bracketed values",
                vec![("filter_team[]", "a"), ("filter_team[]", "b,c")],
                vec![filter("team", &["a", "b,c"])],
            ),
            (
                "bracketed values come first, then a plain comma list",
                vec![("filter_team", "b,c"), ("filter_team[]", "a")],
                vec![filter("team", &["a", "b", "c"])],
            ),
            (
                "a value named twice is one value",
                vec![("filter_x[]", "a"), ("filter_x[]", "a")],
                vec![filter("x", &["a"])],
            ),
            (
                "empty values name nothing",
                vec![("filter_x[]", ""), ("filter_y", "")],
                vec![],
            ),
            (
                "sorted by field",
                vec![("filter_z", "1"), ("filter_a[]", "2")],
                vec![filter("a", &["2"]), filter("z", &["1"])],
            ),
            (
                "other parameters, and a bare prefix, are ignored",
                vec![("search", "x"), ("filter_", "y"), ("filter_[]", "z")],
                vec![],
            ),
            (
                "the legacy single filter is the last resort",
                vec![("filter", "status=archived")],
                vec![filter("status", &["archived"])],
            ),
            (
                "named filters win over the legacy one",
                vec![("filter", "status=archived"), ("filter_status[]", "live")],
                vec![filter("status", &["live"])],
            ),
        ];
        for (what, input, expected) in cases {
            assert_eq!(parse_column_filters(&pairs(&input)), expected, "{what}");
        }
    }
}
