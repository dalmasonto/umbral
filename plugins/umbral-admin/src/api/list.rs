//! `GET <admin base>/api/models/{table}` — the changelist as JSON.
//!
//! One response carries everything the data table renders: the columns, the
//! page of rows as typed JSON, the filter facets, the pager and the actions
//! each row offers. It is a stateless read: the query string is the whole
//! request, nothing is redirected and no preference is written.
//!
//! Parameters are the template admin's (`pagination::parse_list_params`):
//! `search` (or `q`), `sort`, `order=asc|desc`, `page`, `page_size` (clamped to
//! 1..=200), plus `trash=1` for a soft-delete model; and the filters, one
//! `filter_<field>[]=<value>` per value (canonical: every value is verbatim),
//! or `filter_<field>=a,b` (a comma list, kept for older callers); see
//! `pagination::parse_column_filters`.
//!
//! A part of the query the admin cannot honour is a `422` naming it, never
//! dropped: a filter on a field that is unknown or not exposed (the two read the
//! same, so a hidden column cannot be probed), a `sort` that is not a sortable
//! column, or a `search` on a model with nothing searchable. A dropped filter
//! would widen what "everything the list matches" means.
//!
//! Search, filtering and sorting only ever touch queryable columns: a secret,
//! private or masked column is silently excluded (see `rows::is_queryable_col`),
//! so none of them can be used as a blind extraction oracle.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use axum::extract::{Path, RawQuery, State};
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
use crate::pagination::{Pagination, parse_column_filters, parse_list_params};
use crate::permcheck::{Action as Perm, AdminPerms};
use crate::rows::{QueryRefusal, effective_search_fields_owned, is_queryable_col, list_queryset};
use crate::view::{editor_kind, sql_type_name};

/// A facet lists at most this many distinct values; a column with more (a
/// near-unique text column used as a filter) reports `truncated: true`.
const FACET_VALUE_CAP: usize = 200;

pub(crate) async fn list(
    State(state): State<AdminState>,
    headers: HeaderMap,
    Path(table): Path<String>,
    RawQuery(raw_query): RawQuery,
) -> Result<Json<Value>, ApiError> {
    let cx = model::resolve(&headers, &table, Perm::View).await?;
    let meta = &cx.meta;
    let cfg = state.config_for(&table);
    let pk = pk_column(meta).ok_or_else(|| {
        tracing::error!(table = %table, "umbral-admin: api list: model has no primary key");
        ApiError::Internal
    })?;

    // The query as ordered pairs: a filter may repeat a key, which a map would
    // collapse to its last value.
    let pairs: Vec<(String, String)> =
        serde_urlencoded::from_str(raw_query.as_deref().unwrap_or("")).map_err(|e| {
            tracing::warn!(error = %e, "umbral-admin: api list: malformed query string");
            ApiError::BadRequest("The query string is malformed.".to_string())
        })?;
    let params: HashMap<String, String> = pairs.iter().cloned().collect();
    let filters = parse_column_filters(&pairs);
    let (search, _, sort_col, sort_order, page, page_size) = parse_list_params(&params, cfg, pk);
    // Only a soft-delete model has a trash view; the flag is ignored otherwise.
    let trash = meta.soft_delete && params.get("trash").is_some_and(|v| v == "1");

    // Refuse what cannot be honoured, all of it at once, before reading a row.
    let mut refused = BTreeMap::new();
    if !sort_col.is_empty() && !is_sortable(meta, cfg, &sort_col) {
        refused.insert("sort".to_string(), vec![UNKNOWN_FIELD.to_string()]);
    }
    let counting = match list_queryset(meta, search.as_deref(), cfg, &filters, trash) {
        Ok(qs) => Some(qs),
        Err(refusal) => {
            refused.extend(refusal_fields(refusal, |f| format!("filter_{f}"), "search"));
            None
        }
    };
    let Some(counting) = counting.filter(|_| refused.is_empty()) else {
        return Err(ApiError::Validation {
            fields: refused,
            non_field: Vec::new(),
        });
    };
    let total = counting
        .count()
        .await
        .map_err(|e| internal("count", &table, e))? as usize;
    let pager = Pagination::new(total, page, page_size);

    let display = model::display_columns(meta, cfg);
    let mut select = display.clone();
    if !select.contains(&pk.name) {
        select.push(pk.name.clone());
    }
    let order = effective_order(meta, cfg, pk, &sort_col, &sort_order);

    let mut rows: Vec<Map<String, Value>> = {
        // Validated above, so this cannot be refused.
        let mut qs = list_queryset(meta, search.as_deref(), cfg, &filters, trash)
            .map_err(|_| ApiError::Internal)?
            .select_cols(&select);
        for (col, descending) in &order {
            qs = qs.order_by_col(col, *descending);
        }
        qs.limit(pager.page_size as u64)
            .offset(pager.offset() as u64)
            .fetch_as_json()
            .await
            .map_err(|e| internal("rows", &table, e))?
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

    let password_field = cfg.and_then(|c| c.password_field.as_deref());
    // A file cell is its descriptor, one `media_file` lookup for the whole page.
    super::uploads::describe_in_place_for(meta, &mut rows, cx.user.id, password_field).await;

    let columns: Vec<Value> = display
        .iter()
        .filter_map(|name| meta.fields.iter().find(|c| &c.name == name))
        .map(|col| column_json(col, cfg))
        .collect();

    let mut facets = Vec::new();
    for field in model::filter_fields(meta, cfg) {
        if let Some(facet) = facet_json(meta, cfg, &field).await {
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
        "searchable": !effective_search_fields_owned(cfg, meta).is_empty(),
    })))
}

/// The one message for a filter or sort field that cannot be used, whether the
/// field does not exist or exists and is hidden.
pub(super) const UNKNOWN_FIELD: &str = "Unknown field.";

/// A column the list may be sorted by.
fn is_sortable(meta: &ModelMeta, cfg: Option<&AdminConfig>, name: &str) -> bool {
    let password_field = cfg.and_then(|c| c.password_field.as_deref());
    meta.fields
        .iter()
        .any(|c| c.name == name && is_queryable_col(c) && !labels::is_hidden_for(c, password_field))
}

/// The `422` fields for a refused list query: one entry per refused filter, keyed
/// by `filter_key(field)`, and one for a search that cannot be honoured, keyed
/// `search_key`. Shared with the action runner's `all_matching`, which resolves
/// rows through the same query.
pub(super) fn refusal_fields(
    refusal: QueryRefusal,
    filter_key: impl Fn(&str) -> String,
    search_key: &str,
) -> BTreeMap<String, Vec<String>> {
    let mut fields = BTreeMap::new();
    match refusal {
        QueryRefusal::Filters(names) => {
            for name in names {
                fields.insert(filter_key(&name), vec![UNKNOWN_FIELD.to_string()]);
            }
        }
        QueryRefusal::NotSearchable => {
            fields.insert(
                search_key.to_string(),
                vec!["This list cannot be searched.".to_string()],
            );
        }
    }
    fields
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
    let sortable = |name: &str| is_sortable(meta, cfg, name);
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
        "label": labels::sentence_case(&col.name),
        "type": sql_type_name(col.ty),
        "kind": editor_kind(col),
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
async fn facet_json(meta: &ModelMeta, cfg: Option<&AdminConfig>, field: &str) -> Option<Value> {
    let label = labels::sentence_case(field);
    if let Some(rel) = meta.m2m_relations.iter().find(|r| r.field_name == field) {
        return Some(json!({
            "field": field,
            "label": label,
            "type": "m2m",
            "relation": { "kind": "m2m", "table": rel.target_table },
        }));
    }
    let password_field = cfg.and_then(|c| c.password_field.as_deref());
    let col = meta.fields.iter().find(|c| {
        c.name == field && is_queryable_col(c) && !labels::is_hidden_for(c, password_field)
    })?;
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
