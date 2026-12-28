//! `GET <admin base>/api/models/{table}/{field}/options` and `…/options/resolve`:
//! the choices behind a relation field.
//!
//! A foreign-key or many-to-many selector must not load the related table into
//! the form, so it asks on demand: a page of `{ value, label }` matching a
//! search, and, for a value already chosen, the label of a few ids.
//!
//! - **`value`** is typed like the target's key (a number for an integer key, a
//!   string otherwise), so a client sends back exactly what it was given.
//! - **`label`** is the target's own label (the same one a record link carries),
//!   never a secret or private column.
//! - **Matching** runs in SQL over the target's searchable columns only, so a
//!   secret column cannot be probed; a search on a target with nothing
//!   searchable is refused like a list's is.
//! - **Who may ask:** the viewer must be able to use the model the field is on
//!   (`view`, `add` or `change`: someone who may only add a record still has to
//!   fill its selectors) AND may view the TARGET model. Without that there are
//!   no options at all: a `403`, which a client draws as a restricted field.
//! - **`ids`** (`resolve`) is a multi-value parameter spelled like a list filter:
//!   `ids[]=a&ids[]=b` (canonical, each value verbatim, so a key containing a
//!   comma is exact), a repeated `ids=`, or one `ids=a,b` comma list.

use axum::extract::{Path, RawQuery, State};
use serde_json::{Value, json};
use umbral::migrate::{Column, ModelMeta};
use umbral::orm::{DynQuerySet, SqlType};
use umbral::web::{HeaderMap, Json};

use super::error::ApiError;
use super::labels::{self, is_hidden_column};
use super::model::{self, ModelCx};
use super::records::typed_id;
use crate::AdminState;
use crate::config::AdminConfig;
use crate::discovery::{find_model, pk_column};
use crate::pagination::multi_values;
use crate::permcheck::{Action as Perm, AdminPerms};
use crate::rows::{effective_search_fields_owned, is_queryable_col};

const DEFAULT_PAGE_SIZE: usize = 20;
const MAX_PAGE_SIZE: usize = 100;
/// `resolve` names at most this many ids at a time.
const MAX_RESOLVE_IDS: usize = 200;

/// A relation's target, as far as this request is concerned.
struct Target {
    meta: ModelMeta,
    /// The target's primary key column.
    pk: Column,
}

/// `GET …/{field}/options?search=&page=&page_size=`
pub(crate) async fn options(
    State(state): State<AdminState>,
    headers: HeaderMap,
    Path((table, field)): Path<(String, String)>,
    RawQuery(raw_query): RawQuery,
) -> Result<Json<Value>, ApiError> {
    let (_cx, target) = open(&headers, &table, &field).await?;
    let pairs = query_pairs(raw_query.as_deref())?;
    let first = |name: &str| {
        pairs
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.trim().to_string())
    };
    let search = first("search").unwrap_or_default();
    let page = first("page")
        .and_then(|p| p.parse::<usize>().ok())
        .unwrap_or(1)
        .max(1);
    let page_size = first("page_size")
        .and_then(|p| p.parse::<usize>().ok())
        .unwrap_or(DEFAULT_PAGE_SIZE)
        .clamp(1, MAX_PAGE_SIZE);

    let cfg = state.config_for(&target.meta.table);
    let mut qs = DynQuerySet::for_meta(&target.meta);
    if !search.is_empty() {
        let restrict = effective_search_fields_owned(cfg, &target.meta);
        if restrict.is_empty() {
            return Err(refused("search", "This list cannot be searched."));
        }
        qs = qs.search(&restrict, &search);
    }
    qs = qs.select_cols(&visible_columns(&target.meta, cfg));
    for (col, descending) in option_order(&target, cfg) {
        qs = qs.order_by_col(&col, descending);
    }
    // One row more than the page, to know whether there is another page without
    // counting the whole table.
    let mut rows = qs
        .limit(page_size as u64 + 1)
        .offset(((page - 1) * page_size) as u64)
        .fetch_as_json()
        .await
        .map_err(|e| internal("options", &target.meta.table, e))?;
    let has_more = rows.len() > page_size;
    rows.truncate(page_size);

    Ok(Json(json!({
        "items": items(&target, &rows),
        "page": page,
        "page_size": page_size,
        "has_more": has_more,
    })))
}

/// `GET …/{field}/options/resolve?ids[]=…`: the labels of ids already chosen.
/// An id that names no row is left out of the answer.
pub(crate) async fn resolve(
    State(state): State<AdminState>,
    headers: HeaderMap,
    Path((table, field)): Path<(String, String)>,
    RawQuery(raw_query): RawQuery,
) -> Result<Json<Value>, ApiError> {
    let (_cx, target) = open(&headers, &table, &field).await?;
    let pairs = query_pairs(raw_query.as_deref())?;
    let ids = multi_values(&pairs, "ids");
    if ids.is_empty() {
        return Err(refused("ids", "Send at least one id."));
    }
    if ids.len() > MAX_RESOLVE_IDS {
        return Err(refused(
            "ids",
            &format!("Send at most {MAX_RESOLVE_IDS} ids at a time."),
        ));
    }

    let cfg = state.config_for(&target.meta.table);
    let rows = DynQuerySet::for_meta(&target.meta)
        .select_cols(&visible_columns(&target.meta, cfg))
        .filter_in_strings(&target.pk.name, &ids)
        .fetch_as_json()
        .await
        .map_err(|e| internal("resolve", &target.meta.table, e))?;
    Ok(Json(json!({ "items": items(&target, &rows) })))
}

/// Authenticate, find the model and the relation field on it, and check the
/// viewer may use both ends. Order: 401, 404 (model, field, target), 403.
async fn open(
    headers: &HeaderMap,
    table: &str,
    field: &str,
) -> Result<(ModelCx, Target), ApiError> {
    let cx = model::resolve_any(headers, table, &[Perm::View, Perm::Add, Perm::Change]).await?;
    let not_a_relation =
        || ApiError::NotFound(format!("`{table}` has no relation field `{field}`."));
    let target_table = relation_target(&cx.meta, field).ok_or_else(not_a_relation)?;
    let (plugin, meta) = find_model(&target_table).ok_or_else(not_a_relation)?;
    let pk = pk_column(&meta).cloned().ok_or_else(|| {
        tracing::error!(table = %meta.table, "umbral-admin: api options: target has no primary key");
        ApiError::Internal
    })?;
    if !AdminPerms::for_viewer(cx.codenames.as_ref(), &plugin, &meta.table).can_view {
        return Err(ApiError::Forbidden(
            "You do not have permission to view the related model.",
        ));
    }
    Ok((cx, Target { meta, pk }))
}

/// The table a relation field points at: a foreign key's target, or a
/// many-to-many relation's. `None` for any other field, including one the API
/// never exposes.
fn relation_target(meta: &ModelMeta, field: &str) -> Option<String> {
    if let Some(col) = meta.fields.iter().find(|c| c.name == field) {
        if is_hidden_column(col) || !matches!(col.ty, SqlType::ForeignKey) {
            return None;
        }
        return col.fk_target.clone();
    }
    meta.m2m_relations
        .iter()
        .find(|r| r.field_name == field)
        .map(|r| r.target_table.clone())
}

/// The columns it is safe to read for a label: everything but a secret,
/// private or configured `password_field` column.
fn visible_columns(meta: &ModelMeta, cfg: Option<&AdminConfig>) -> Vec<String> {
    let password_field = cfg.and_then(|c| c.password_field.as_deref());
    meta.fields
        .iter()
        .filter(|c| !labels::is_hidden_for(c, password_field))
        .map(|c| c.name.clone())
        .collect()
}

/// Newest first, or the target's configured ordering; always ending with the
/// primary key so a page boundary never reshuffles ties.
fn option_order(target: &Target, cfg: Option<&AdminConfig>) -> Vec<(String, bool)> {
    let mut order: Vec<(String, bool)> = Vec::new();
    if let Some(cfg) = cfg {
        for spec in &cfg.ordering {
            let (name, descending) = match spec.strip_prefix('-') {
                Some(n) => (n, true),
                None => (spec.as_str(), false),
            };
            let usable = target
                .meta
                .fields
                .iter()
                .any(|c| c.name == name && is_queryable_col(c));
            if usable {
                order.push((name.to_string(), descending));
            }
        }
    }
    if order.is_empty() {
        order.push((target.pk.name.clone(), true));
    } else if !order.iter().any(|(c, _)| *c == target.pk.name) {
        order.push((target.pk.name.clone(), false));
    }
    order
}

/// `{ value, label }` for each row.
fn items(target: &Target, rows: &[serde_json::Map<String, Value>]) -> Vec<Value> {
    rows.iter()
        .filter_map(|row| {
            let raw = row.get(&target.pk.name).and_then(labels::value_key)?;
            let label = labels::label_for_row(&target.meta, row).unwrap_or_else(|| raw.clone());
            Some(json!({ "value": typed_id(&target.pk, &raw), "label": label }))
        })
        .collect()
}

fn query_pairs(raw: Option<&str>) -> Result<Vec<(String, String)>, ApiError> {
    serde_urlencoded::from_str(raw.unwrap_or("")).map_err(|e| {
        tracing::warn!(error = %e, "umbral-admin: api options: malformed query string");
        ApiError::BadRequest("The query string is malformed.".to_string())
    })
}

fn refused(param: &str, message: &str) -> ApiError {
    let mut fields = std::collections::BTreeMap::new();
    fields.insert(param.to_string(), vec![message.to_string()]);
    ApiError::Validation {
        fields,
        non_field: Vec::new(),
    }
}

fn internal(what: &str, table: &str, e: impl std::fmt::Display) -> ApiError {
    tracing::error!(table, error = %e, "umbral-admin: api options: {what} failed");
    ApiError::Internal
}
