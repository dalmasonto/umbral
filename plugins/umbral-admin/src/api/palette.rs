//! `GET <admin base>/api/search?q=` — find records across every model the
//! viewer may open, for the command palette and the Search page.
//!
//! One answer, `{ "results": [...], "truncated": bool }`, where each result is
//! `{ table, id, label, model_label }`: enough to draw a row and to open the
//! record (`<base>/<table>/<id>`). At most [`MAX_RESULTS`] are returned, and
//! `truncated` says there were more, so the palette can offer "see all results".
//!
//! What may be searched, and shown, is decided exactly as it is for a list's
//! `search` box and the template admin's palette: only a model the viewer may
//! view contributes (a model they may not view is not named, not even as an
//! empty group), only the model's declared `search_fields` are searched, only
//! queryable columns are read (a secret, private or masked column is never
//! fetched, so it can neither match nor reach a label), and the audit trails are
//! not models, so they never appear. A model with no searchable column is
//! skipped, never searched on every column.
//!
//! Results are spread fairly across models, not taken model by model: a query
//! that matches many rows of the first model alphabetically must not push every
//! other model out of an eight-result list.
//!
//! The template admin's own palette route (`<base>/api/palette/search`, an HTML
//! fragment) stays until the flip; this is the JSON the single-page admin calls
//! instead, on its own path so the two can coexist.

use std::collections::HashMap;

use axum::Router;
use axum::extract::{Query, State};
use axum::routing::get;
use serde_json::{Value, json};
use umbral::migrate::ModelMeta;
use umbral::orm::{DynQuerySet, SqlType};
use umbral::routes::RouteSpec;
use umbral::web::{HeaderMap, Json};

use super::error::ApiError;
use super::{gate, labels};
use crate::AdminState;
use crate::discovery::{browsable_models, pk_column};
use crate::permcheck::{AdminPerms, viewer_codenames};

/// The most results one answer carries.
const MAX_RESULTS: usize = 8;

/// A query shorter than this (in characters, not bytes) answers no results: a
/// single letter matches nearly everything and is not a search.
const MIN_QUERY_CHARS: usize = 2;

/// Mount the search route under `<base>/api/`.
pub(crate) fn mount(router: Router<AdminState>, base: &str) -> Router<AdminState> {
    router.route(&format!("{base}/api/search"), get(search))
}

/// This module's routes for the dev-mode route list (the companion of [`mount`]).
/// The path is `/api/search`, not `/api/palette/search`: that one is the template
/// admin's HTML fragment and both are mounted until the flip.
pub(crate) fn route_specs(base: &str) -> Vec<RouteSpec> {
    vec![RouteSpec::new(format!("{base}/api/search"), vec!["GET"])]
}

/// `GET search?q=`, see the module documentation.
pub(crate) async fn search(
    State(state): State<AdminState>,
    headers: HeaderMap,
    Query(params): Query<HashMap<String, String>>,
) -> Result<Json<Value>, ApiError> {
    let user = gate::staff(&headers).await?;
    let term = params.get("q").map(|q| q.trim()).unwrap_or("");
    if term.chars().count() < MIN_QUERY_CHARS {
        return Ok(Json(json!({ "results": [], "truncated": false })));
    }
    let codenames = viewer_codenames(&user).await;

    // A stable order, so the same query reads the same on every call.
    let mut models = browsable_models();
    models.sort_by(|a, b| (&a.0, &a.1.table).cmp(&(&b.0, &b.1.table)));

    let mut per_model: Vec<Vec<Value>> = Vec::new();
    for (owner, meta) in models {
        if !AdminPerms::for_viewer(codenames.as_ref(), &owner, &meta.table).can_view {
            continue;
        }
        let fields =
            crate::rows::effective_search_fields_owned(state.config_for(&meta.table), &meta);
        // An empty list would mean "every column" to `DynQuerySet::search`, which
        // is exactly what a model with nothing searchable must not get.
        if fields.is_empty() {
            continue;
        }
        // `DynQuerySet::search` adds NO predicate when none of the columns can
        // hold the term (a word against numeric-only fields), which leaves the
        // query unfiltered: every row would be a "match". Skip such a model here
        // instead of listing it.
        // TODO(gaps8 #70): the proper fix lives in `DynQuerySet::search`
        // (`crates/umbral-core/src/orm/dynamic.rs`), which should match nothing.
        if !term_can_match(&meta, &fields, term) {
            continue;
        }
        let Some(pk) = pk_column(&meta) else {
            continue;
        };
        // Only queryable columns are ever read, so a hidden one cannot reach a
        // label, whatever the model's `str` template names.
        let columns: Vec<String> = meta
            .fields
            .iter()
            .filter(|c| c.primary_key || crate::rows::is_queryable_col(c))
            .map(|c| c.name.clone())
            .collect();
        // One more than the cap, so a model with more hits than fit is noticed.
        let rows = match DynQuerySet::for_meta(&meta)
            .select_cols(&columns)
            .search(&fields, term)
            .order_by_col(&pk.name, false)
            .limit(MAX_RESULTS as u64 + 1)
            .fetch_as_json()
            .await
        {
            Ok(rows) => rows,
            Err(e) => {
                tracing::warn!(
                    table = %meta.table,
                    error = %e,
                    "umbral-admin: api search: a model's search failed and is left out"
                );
                continue;
            }
        };
        let model_label = state.registry.label_for(&meta);
        let hits: Vec<Value> = rows
            .iter()
            .filter_map(|row| {
                let id = row.get(&pk.name).and_then(labels::value_key)?;
                let label = labels::label_for_row(&meta, row)
                    .map(|l| l.trim().to_string())
                    .filter(|l| !l.is_empty())
                    .unwrap_or_else(|| format!("#{id}"));
                Some(json!({
                    "table": meta.table,
                    "id": id,
                    "label": label,
                    "model_label": model_label,
                }))
            })
            .collect();
        if !hits.is_empty() {
            per_model.push(hits);
        }
    }

    let found: usize = per_model.iter().map(Vec::len).sum();
    let results = interleave(&per_model, MAX_RESULTS);
    Ok(Json(json!({
        "truncated": found > results.len(),
        "results": results,
    })))
}

/// Whether `term` can match at least one of `fields` of `meta`, by the same
/// rules `DynQuerySet::search` applies per column type: text always, an integer
/// or key column only for a term that is an integer, a float column for a float,
/// a boolean for `true` / `false`, and nothing else.
fn term_can_match(meta: &ModelMeta, fields: &[String], term: &str) -> bool {
    let as_int = term.parse::<i64>().is_ok();
    let as_float = term.parse::<f64>().is_ok();
    let as_bool = matches!(term.to_ascii_lowercase().as_str(), "true" | "false");
    meta.fields
        .iter()
        .filter(|c| fields.iter().any(|f| f == &c.name))
        .any(|c| match c.ty {
            SqlType::Text => true,
            SqlType::SmallInt | SqlType::Integer | SqlType::BigInt | SqlType::ForeignKey => as_int,
            SqlType::Real | SqlType::Double => as_float,
            SqlType::Boolean => as_bool,
            _ => false,
        })
}

/// Up to `max` hits, taken one per model in turn (the first of each, then the
/// second of each, and so on), so no model can use up the whole list.
fn interleave(per_model: &[Vec<Value>], max: usize) -> Vec<Value> {
    let mut results = Vec::with_capacity(max);
    let mut round = 0;
    while results.len() < max {
        let mut took = false;
        for hits in per_model {
            if results.len() >= max {
                break;
            }
            if let Some(hit) = hits.get(round) {
                results.push(hit.clone());
                took = true;
            }
        }
        if !took {
            break;
        }
        round += 1;
    }
    results
}

#[cfg(test)]
mod tests {
    use super::*;
    use umbral::migrate::Column;

    fn column(name: &str, ty: SqlType) -> Column {
        Column {
            name: name.to_string(),
            ty,
            ..Column::default()
        }
    }

    fn model(columns: Vec<Column>) -> ModelMeta {
        ModelMeta {
            fields: columns,
            ..ModelMeta::default()
        }
    }

    fn names(fields: &[&str]) -> Vec<String> {
        fields.iter().map(|f| f.to_string()).collect()
    }

    #[test]
    fn a_text_column_can_match_any_term() {
        let m = model(vec![column("name", SqlType::Text)]);
        assert!(term_can_match(&m, &names(&["name"]), "lovelace"));
        assert!(term_can_match(&m, &names(&["name"]), "42"));
    }

    #[test]
    fn a_number_column_can_match_only_a_number() {
        let m = model(vec![
            column("code", SqlType::BigInt),
            column("ratio", SqlType::Double),
        ]);
        assert!(!term_can_match(&m, &names(&["code"]), "lovelace"));
        assert!(term_can_match(&m, &names(&["code"]), "424242"));
        assert!(!term_can_match(&m, &names(&["code"]), "4.5"));
        assert!(term_can_match(&m, &names(&["ratio"]), "4.5"));
        assert!(!term_can_match(&m, &names(&["ratio"]), "word"));
    }

    #[test]
    fn a_boolean_column_can_match_only_true_or_false() {
        let m = model(vec![column("live", SqlType::Boolean)]);
        assert!(term_can_match(&m, &names(&["live"]), "TRUE"));
        assert!(!term_can_match(&m, &names(&["live"]), "yes"));
    }

    #[test]
    fn only_the_searched_columns_count() {
        // The model HAS a text column, but the search is restricted to the
        // number: a word cannot match it.
        let m = model(vec![
            column("name", SqlType::Text),
            column("code", SqlType::BigInt),
        ]);
        assert!(!term_can_match(&m, &names(&["code"]), "lovelace"));
        assert!(term_can_match(&m, &names(&["code", "name"]), "lovelace"));
        // No searched column at all matches nothing.
        assert!(!term_can_match(&m, &[], "lovelace"));
    }

    fn hits(table: &str, n: usize) -> Vec<Value> {
        (1..=n)
            .map(|i| json!({ "table": table, "id": i.to_string() }))
            .collect()
    }

    fn labels_of(results: &[Value]) -> Vec<String> {
        results
            .iter()
            .map(|r| {
                format!(
                    "{}:{}",
                    r["table"].as_str().unwrap(),
                    r["id"].as_str().unwrap()
                )
            })
            .collect()
    }

    #[test]
    fn hits_are_taken_one_model_at_a_time_in_turn() {
        let per_model = vec![hits("a", 3), hits("b", 3)];
        assert_eq!(
            labels_of(&interleave(&per_model, 8)),
            vec!["a:1", "b:1", "a:2", "b:2", "a:3", "b:3"]
        );
    }

    #[test]
    fn the_first_model_cannot_use_up_the_list() {
        let per_model = vec![hits("a", 9), hits("b", 9), hits("c", 1)];
        let tables: Vec<String> = interleave(&per_model, 8)
            .iter()
            .map(|r| r["table"].as_str().unwrap().to_string())
            .collect();
        assert_eq!(tables.len(), 8);
        for table in ["a", "b", "c"] {
            assert!(
                tables.iter().any(|t| t == table),
                "{table} missing: {tables:?}"
            );
        }
    }

    #[test]
    fn a_short_list_is_returned_whole_and_an_empty_one_is_empty() {
        assert_eq!(interleave(&[hits("a", 2)], 8).len(), 2);
        assert!(interleave(&[], 8).is_empty());
        assert!(interleave(&[hits("a", 5)], 0).is_empty());
    }

    #[test]
    fn the_cap_is_exact() {
        let per_model = vec![hits("a", 20), hits("b", 20)];
        assert_eq!(interleave(&per_model, MAX_RESULTS).len(), MAX_RESULTS);
    }
}
