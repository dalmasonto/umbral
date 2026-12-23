//! `GET <admin base>/api/models/{table}` — the changelist as JSON.
//!
//! One response carries everything the data table renders: the columns, the
//! page of rows as typed JSON, the filter facets, the pager and the actions
//! each row offers. It is a stateless read: the query string is the whole
//! request, nothing is redirected and no preference is written.
//!
//! Parameters are the template admin's (`pagination::parse_list_params`):
//! `search` (or `q`), `filter_<field>=a,b`, `sort`, `order=asc|desc`, `page`,
//! `page_size` (clamped to 1..=200), plus `trash=1` for a soft-delete model.
//!
//! Search, filtering and sorting only ever touch queryable columns: a secret,
//! private or masked column is silently excluded (see `rows::is_queryable_col`),
//! so none of them can be used as a blind extraction oracle.

use std::collections::{BTreeSet, HashMap};

use axum::extract::{Path, Query, State};
use serde_json::{Map, Value, json};
use umbral::migrate::{Column, ModelMeta};
use umbral::orm::{DynQuerySet, SqlType};
use umbral::web::{HeaderMap, Json};

use super::error::ApiError;
use super::model::ModelCx;
use super::{actions, labels, model};
use crate::AdminState;
use crate::config::{Action, AdminConfig};
use crate::discovery::{find_model, pk_column};
use crate::pagination::{Pagination, parse_list_params};
use crate::permcheck::{Action as Perm, AdminPerms};
use crate::rows::{is_queryable_col, list_queryset};
use crate::view::{input_kind, sql_type_name};

/// A facet lists at most this many distinct values; a column with more (a
/// near-unique text column used as a filter) reports `truncated: true`.
const FACET_VALUE_CAP: usize = 200;

pub(crate) async fn list(
    State(state): State<AdminState>,
    headers: HeaderMap,
    Path(table): Path<String>,
    Query(params): Query<HashMap<String, String>>,
) -> Result<Json<Value>, ApiError> {
    let cx = model::resolve(&headers, &table, Perm::View).await?;
    let meta = &cx.meta;
    let cfg = state.config_for(&table);
    let pk = pk_column(meta).ok_or_else(|| {
        tracing::error!(table = %table, "umbral-admin: api list: model has no primary key");
        ApiError::Internal
    })?;

    let (search, filters, sort_col, sort_order, page, page_size) =
        parse_list_params(&params, cfg, pk);
    // Only a soft-delete model has a trash view; the flag is ignored otherwise.
    let trash = meta.soft_delete && params.get("trash").is_some_and(|v| v == "1");

    let total = match list_queryset(meta, search.as_deref(), cfg, &filters, trash) {
        Some(qs) => qs.count().await.map_err(|e| internal("count", &table, e))? as usize,
        None => 0,
    };
    let pager = Pagination::new(total, page, page_size);

    let display = model::display_columns(meta, cfg);
    let mut select = display.clone();
    if !select.contains(&pk.name) {
        select.push(pk.name.clone());
    }
    let order = effective_order(meta, cfg, pk, &sort_col, &sort_order);

    let mut rows: Vec<Map<String, Value>> =
        match list_queryset(meta, search.as_deref(), cfg, &filters, trash) {
            None => Vec::new(),
            Some(mut qs) => {
                qs = qs.select_cols(&select);
                for (col, descending) in &order {
                    qs = qs.order_by_col(col, *descending);
                }
                qs.limit(pager.page_size as u64)
                    .offset(pager.offset() as u64)
                    .fetch_as_json()
                    .await
                    .map_err(|e| internal("rows", &table, e))?
            }
        };

    // A foreign-key cell becomes a link target: `{ id, table, label }`.
    for name in &display {
        let Some(col) = meta.fields.iter().find(|c| &c.name == name) else {
            continue;
        };
        if let (SqlType::ForeignKey, Some(target)) = (col.ty, col.fk_target.as_deref()) {
            link_foreign_keys(&cx, &mut rows, &col.name, target).await;
        }
    }

    let columns: Vec<Value> = display
        .iter()
        .filter_map(|name| meta.fields.iter().find(|c| &c.name == name))
        .map(|col| column_json(col, cfg))
        .collect();

    let mut facets = Vec::new();
    for field in model::filter_fields(meta, cfg) {
        if let Some(facet) = facet_json(meta, &field).await {
            facets.push(facet);
        }
    }

    let configured: &[Action] = cfg.map(|c| c.actions.as_slice()).unwrap_or(&[]);
    let effective = crate::config::effective_actions(configured, meta.soft_delete, trash);
    let catalog = actions::catalog(&cx.user, &cx.perms, &effective, trash).await;
    let mut row_actions = Map::new();
    for row in &rows {
        if let Some(id) = row.get(&pk.name).and_then(labels::value_key) {
            row_actions.insert(id, json!(catalog.row_keys));
        }
    }

    Ok(Json(json!({
        "columns": columns,
        "rows": rows.into_iter().map(Value::Object).collect::<Vec<_>>(),
        "facets": facets,
        "page": pager,
        "row_actions": row_actions,
        "trash": trash,
        "soft_delete": meta.soft_delete,
    })))
}

fn internal(what: &str, table: &str, e: impl std::fmt::Display) -> ApiError {
    tracing::error!(table, error = %e, "umbral-admin: api list: {what} failed");
    ApiError::Internal
}

/// The ORDER BY for this request: the clicked column if it is sortable, else
/// the `AdminModel`'s configured ordering, always ending with the primary key
/// so pagination is stable when the sort key has ties.
fn effective_order(
    meta: &ModelMeta,
    cfg: Option<&AdminConfig>,
    pk: &Column,
    sort_col: &str,
    sort_order: &str,
) -> Vec<(String, bool)> {
    let sortable = |name: &str| {
        meta.fields
            .iter()
            .any(|c| c.name == name && is_queryable_col(c))
    };
    let mut order: Vec<(String, bool)> = Vec::new();
    if !sort_col.is_empty() && sortable(sort_col) {
        order.push((sort_col.to_string(), sort_order == "desc"));
    } else if let Some(c) = cfg {
        for spec in &c.ordering {
            let (name, descending) = match spec.strip_prefix('-') {
                Some(n) => (n, true),
                None => (spec.as_str(), false),
            };
            if sortable(name) {
                order.push((name.to_string(), descending));
            }
        }
    }
    if !order.iter().any(|(c, _)| c == &pk.name) {
        order.push((pk.name.clone(), false));
    }
    order
}

fn column_json(col: &Column, cfg: Option<&AdminConfig>) -> Value {
    let numeric = matches!(
        col.ty,
        SqlType::SmallInt
            | SqlType::Integer
            | SqlType::BigInt
            | SqlType::Real
            | SqlType::Double
            | SqlType::Decimal
            | SqlType::BigDecimal
            | SqlType::DecimalN(_)
    );
    let width = cfg.and_then(|c| {
        c.get_column_widths()
            .iter()
            .find(|(name, _)| name == &col.name)
            .map(|(_, w)| w.clone())
    });
    json!({
        "key": col.name,
        "label": labels::humanize(&col.name),
        "type": sql_type_name(col.ty),
        "kind": input_kind(col),
        "sortable": is_queryable_col(col),
        "align": if numeric { "right" } else { "left" },
        "width": width,
    })
}

/// Replace each row's raw foreign-key value in `field` with a link target
/// `{ id, table, label }`. A NULL stays NULL.
///
/// Labels come from ONE `WHERE pk IN (...)` query per foreign-key column per
/// page, never one query per row. A label is only revealed when the viewer may
/// view the related model; otherwise the cell still carries `id` and `table`
/// but a `null` label, so the list cannot leak a name the sidebar would hide.
pub(super) async fn link_foreign_keys(
    cx: &ModelCx,
    rows: &mut [Map<String, Value>],
    field: &str,
    target: &str,
) {
    let ids: Vec<String> = rows
        .iter()
        .filter_map(|row| row.get(field).and_then(labels::value_key))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    if ids.is_empty() {
        return;
    }
    let by_id = related_labels(cx, target, &ids).await;
    for row in rows.iter_mut() {
        let Some(raw) = row.get(field).cloned() else {
            continue;
        };
        let Some(key) = labels::value_key(&raw) else {
            continue;
        };
        row.insert(
            field.to_string(),
            json!({ "id": raw, "table": target, "label": by_id.get(&key) }),
        );
    }
}

/// `related pk -> label` for `ids`, or empty when the viewer may not view the
/// related model or the lookup fails (logged: the cell then shows its id).
pub(super) async fn related_labels(
    cx: &ModelCx,
    target: &str,
    ids: &[String],
) -> HashMap<String, String> {
    let Some((plugin, related)) = find_model(target) else {
        return HashMap::new();
    };
    if !AdminPerms::for_viewer(cx.codenames.as_ref(), &plugin, target).can_view {
        return HashMap::new();
    }
    let Some(related_pk) = pk_column(&related) else {
        return HashMap::new();
    };
    let fetched = DynQuerySet::for_meta(&related)
        .filter_in_strings(&related_pk.name, ids)
        .fetch_as_json()
        .await;
    match fetched {
        Ok(found) => found
            .iter()
            .filter_map(|row| {
                let key = row.get(&related_pk.name).and_then(labels::value_key)?;
                let label = labels::label_for_row(&related, row)?;
                Some((key, label))
            })
            .collect(),
        Err(e) => {
            tracing::warn!(
                target,
                error = %e,
                "umbral-admin: api list: foreign-key label lookup failed"
            );
            HashMap::new()
        }
    }
}

/// One filter facet, or `None` for a `list_filter` entry that is not a
/// filterable field (unknown, or a column the API must not filter on).
///
/// A foreign key or many-to-many facet carries its `relation` so the client
/// fetches options on demand instead of loading the related table here.
async fn facet_json(meta: &ModelMeta, field: &str) -> Option<Value> {
    let label = labels::humanize(field);
    if let Some(rel) = meta.m2m_relations.iter().find(|r| r.field_name == field) {
        return Some(json!({
            "field": field,
            "label": label,
            "type": "m2m",
            "relation": { "kind": "m2m", "table": rel.target_table },
        }));
    }
    let col = meta
        .fields
        .iter()
        .find(|c| c.name == field && is_queryable_col(c))?;
    if matches!(col.ty, SqlType::ForeignKey) {
        return Some(json!({
            "field": field,
            "label": label,
            "type": "fk",
            "relation": { "kind": "fk", "table": col.fk_target },
        }));
    }
    let (values, truncated) = match DynQuerySet::for_meta(meta)
        .fetch_distinct_strings(field)
        .await
    {
        Ok(mut values) => {
            let truncated = values.len() > FACET_VALUE_CAP;
            values.truncate(FACET_VALUE_CAP);
            (json!(values), truncated)
        }
        Err(e) => {
            // The list is still useful without this facet's values; report
            // them as unavailable (`null`) rather than as an empty set.
            tracing::warn!(
                table = %meta.table,
                field,
                error = %e,
                "umbral-admin: api list: facet values failed to load"
            );
            (Value::Null, false)
        }
    };
    Some(json!({
        "field": field,
        "label": label,
        "type": sql_type_name(col.ty),
        "values": values,
        "truncated": truncated,
    }))
}
