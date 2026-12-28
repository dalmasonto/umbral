//! `GET <admin base>/api/search?q=` — find records across every model the
//! viewer may open, for the command palette and the Search page.
//!
//! One answer, `{ "results": [...], "truncated": bool }`, where each result is
//! `{ table, id, label, model_label }`: enough to draw a row and to open the
//! record (`<base>/models/<table>/<id>`). At most [`MAX_RESULTS`] are returned, and
//! `truncated` says there were more, so the palette can offer "see all results".
//!
//! What may be searched, and shown, is decided exactly as it is for a list's
//! `search` box: only a model the viewer may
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

use std::collections::HashMap;

use axum::Router;
use axum::extract::{Query, State};
use axum::routing::get;
use serde_json::{Value, json};
use umbral::orm::DynQuerySet;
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
        let cfg = state.config_for(&meta.table);
        let password_field = cfg.and_then(|c| c.password_field.as_deref());
        let fields = crate::rows::effective_search_fields_owned(cfg, &meta);
        // An empty list would mean "every column" to `DynQuerySet::search`, which
        // is exactly what a model with nothing searchable must not get.
        if fields.is_empty() {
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
            .filter(|c| {
                c.primary_key
                    || (crate::rows::is_queryable_col_for(c, password_field)
                        && !labels::is_hidden_for(c, password_field))
            })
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
                let label = labels::label_for_row_for(&meta, row, password_field)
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
