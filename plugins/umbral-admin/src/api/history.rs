//! `GET <admin base>/api/models/{table}/{id}/history`: one record's trail.
//!
//! Every write the admin makes (`create`, `update`, `delete`, and
//! `action:<key>`) is recorded in the admin's own audit table. This reads that
//! trail for ONE record, newest first and paged, for the record sheet's History
//! block.
//!
//! The rule is the template admin's History page's (WEB-7): whoever may `view`
//! the model may read its records' history. The admin has no object-level
//! permission hook, so "may view the model" is the whole rule. An entry names its
//! actor as a record link (`{ id, table, label }`); the `label` is filled in only
//! for a viewer who may view users, so a history can never reveal a name the
//! sidebar hides.
//!
//! History is keyed by `(table, id)` in the trail, not by the existence of the
//! row, so the history of a record that has since been deleted still reads; that
//! is exactly when someone asks for it. The audit tables themselves are not
//! models here: `models/umbral_audit/…` and `models/admin_audit_log/…` are a 404.

use std::collections::HashMap;

use axum::extract::{Path, Query};
use serde_json::{Value, json};
use umbral::web::{HeaderMap, Json};

use super::error::ApiError;
use super::list::related_labels;
use super::model;
use crate::models::{self, AdminAuditLog};
use crate::pagination::Pagination;
use crate::permcheck::Action as Perm;

const DEFAULT_PAGE_SIZE: usize = 25;
const MAX_PAGE_SIZE: usize = 100;

pub(crate) async fn history(
    headers: HeaderMap,
    Path((table, id)): Path<(String, String)>,
    Query(params): Query<HashMap<String, String>>,
) -> Result<Json<Value>, ApiError> {
    let cx = model::resolve(&headers, &table, Perm::View).await?;

    let page = params
        .get("page")
        .and_then(|p| p.parse::<usize>().ok())
        .unwrap_or(1);
    let page_size = params
        .get("page_size")
        .and_then(|p| p.parse::<usize>().ok())
        .unwrap_or(DEFAULT_PAGE_SIZE)
        .clamp(1, MAX_PAGE_SIZE);

    let total = models::audit_count(&table, &id)
        .await
        .map_err(|e| internal("count", &table, e))? as usize;
    let pager = Pagination::new(total, page, page_size);
    let rows = models::audit_page(&table, &id, pager.page_size as u64, pager.offset() as u64)
        .await
        .map_err(|e| internal("entries", &table, e))?;

    let actors = actor_labels(&cx, &rows).await;
    let entries: Vec<Value> = rows
        .iter()
        .map(|row| {
            json!({
                "id": row.id,
                "action": row.action,
                "summary": row.diff_summary,
                "at": row.created_at.to_rfc3339(),
                "actor": {
                    "id": row.actor_user_id,
                    "table": "auth_user",
                    "label": actors.get(&row.actor_user_id.to_string()),
                },
            })
        })
        .collect();

    Ok(Json(json!({
        "table": table,
        "id": id,
        "entries": entries,
        "page": pager,
    })))
}

/// `actor id -> username` for the actors on this page, empty when the viewer may
/// not view users (the entry then carries the id and a null label).
async fn actor_labels(cx: &model::ModelCx, rows: &[AdminAuditLog]) -> HashMap<String, String> {
    let mut ids: Vec<String> = rows.iter().map(|r| r.actor_user_id.to_string()).collect();
    ids.sort();
    ids.dedup();
    if ids.is_empty() {
        return HashMap::new();
    }
    related_labels(cx, "auth_user", &ids).await
}

fn internal(what: &str, table: &str, e: impl std::fmt::Display) -> ApiError {
    tracing::error!(table, error = %e, "umbral-admin: api history: {what} failed");
    ApiError::Internal
}
