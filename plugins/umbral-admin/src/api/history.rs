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

use axum::extract::{Path, Query, State};
use serde_json::{Value, json};
use umbral::migrate::ModelMeta;
use umbral::web::{HeaderMap, Json};

use super::error::ApiError;
use super::labels::{in_prose, sentence_case};
use super::list::related_labels;
use super::model;
use crate::AdminState;
use crate::discovery::find_model;
use crate::models::{self, AdminAuditLog, Change};
use crate::pagination::Pagination;
use crate::permcheck::Action as Perm;

const DEFAULT_PAGE_SIZE: usize = 25;
const MAX_PAGE_SIZE: usize = 100;

pub(crate) async fn history(
    State(state): State<AdminState>,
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
    let words = Words::of(&state, &cx.meta, &table);
    let entries: Vec<Value> = rows
        .iter()
        .map(|row| {
            json!({
                "id": row.id,
                "action": row.action,
                "summary": words.sentence(&row.action, &row.diff_summary),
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

/// The words an entry is told in, taken from the model as it is now: its noun, the labels of its
/// columns and of the actions it can run.
pub(crate) struct Words {
    /// The model's singular label as it reads inside a sentence ("brand").
    noun: String,
    /// `(column, label in prose)`: the labels the lists and the audit sheet give the columns.
    columns: Vec<(String, String)>,
    /// `(action key, label)` of the actions this model configures.
    actions: Vec<(String, String)>,
    /// `(child table, plural label in prose)` of the inlines this model configures.
    inlines: Vec<(String, String)>,
}

impl Words {
    /// The words for a caller that has no running admin to ask (a plugin reading
    /// [`crate::models::AuditEntry`]): the model's noun as the caller names it, its columns'
    /// labels as the model declares them, and no configured actions or inlines, so an action reads
    /// as its key read as a label and an inline by its child model's label.
    pub(crate) fn standalone(model_label: &str, table: &str) -> Self {
        Self {
            noun: in_prose(model_label),
            columns: find_model(table)
                .map(|(_, meta)| {
                    meta.fields
                        .iter()
                        .map(|c| (c.name.clone(), in_prose(&sentence_case(&c.name))))
                        .collect()
                })
                .unwrap_or_default(),
            actions: Vec::new(),
            inlines: Vec::new(),
        }
    }

    fn of(state: &AdminState, meta: &ModelMeta, table: &str) -> Self {
        let cfg = state.config_for(table);
        Self {
            noun: in_prose(&state.registry.label_singular_for(meta)),
            columns: meta
                .fields
                .iter()
                .map(|c| (c.name.clone(), in_prose(&sentence_case(&c.name))))
                .collect(),
            actions: crate::config::resolve_actions(cfg, table)
                .iter()
                .map(|a| (a.key().to_string(), a.label.clone()))
                .collect(),
            inlines: cfg
                .map(|c| {
                    c.inlines
                        .iter()
                        .filter_map(|inline| {
                            let (_, child) = find_model(&inline.model)?;
                            Some((
                                inline.model.clone(),
                                in_prose(&state.registry.label_for(&child)),
                            ))
                        })
                        .collect()
                })
                .unwrap_or_default(),
        }
    }

    /// What happened to THIS record, as its own sheet says it: "created this brand", "changed
    /// name and slug", "ran Mark active". `stored` is the entry's `diff_summary`: the JSON a
    /// write records now, or the free-text sentence older versions wrote (which names the table,
    /// the id and "(via api)", and for a failed action the cause). That text is never shown; an
    /// older entry reads in the same words with the fields unknown.
    pub(crate) fn sentence(&self, action: &str, stored: &str) -> String {
        let noun = &self.noun;
        let change = Change::from_text(stored);
        match action {
            "create" => format!("created this {noun}"),
            "delete" => format!("deleted this {noun}"),
            "update" => match change {
                None => format!("changed this {noun}"),
                Some(change) => {
                    let mut parts: Vec<String> = change
                        .fields
                        .iter()
                        .map(|field| self.column_label(field))
                        .collect();
                    parts.extend(change.inlines.iter().map(|table| self.inline_label(table)));
                    if change.password {
                        parts.push("password".to_string());
                    }
                    if parts.is_empty() {
                        format!("saved this {noun} with no changes")
                    } else {
                        format!("changed {}", join_words(&parts))
                    }
                }
            },
            other => match other.strip_prefix("action:") {
                Some(key) => {
                    let label = self.action_label(key);
                    // An older failed run's text starts "action `key` on ... failed: why".
                    let failed = change
                        .as_ref()
                        .map_or_else(|| stored.starts_with("action `"), |c| c.failed);
                    if failed {
                        format!("tried to run {label}, but it failed")
                    } else {
                        format!("ran {label}")
                    }
                }
                None => format!("changed this {noun}"),
            },
        }
    }

    /// A column's label in prose; a column the model no longer has is named as it was recorded.
    fn column_label(&self, field: &str) -> String {
        match self.columns.iter().find(|(name, _)| name == field) {
            Some((_, label)) => label.clone(),
            None => in_prose(&sentence_case(field)),
        }
    }

    fn inline_label(&self, table: &str) -> String {
        match self.inlines.iter().find(|(name, _)| name == table) {
            Some((_, label)) => label.clone(),
            // Not configured here: the child model's own plural label, else its table read as one.
            None => match find_model(table) {
                Some((_, child)) => in_prose(&super::labels::model_label(&child.display)),
                None => in_prose(&sentence_case(table)),
            },
        }
    }

    /// An action's label as its model configures it, else its key read as a label.
    fn action_label(&self, key: &str) -> String {
        match self.actions.iter().find(|(name, _)| name == key) {
            Some((_, label)) => label.clone(),
            None => sentence_case(key),
        }
    }
}

/// `a`, `a and b`, `a, b and c`.
fn join_words(parts: &[String]) -> String {
    match parts {
        [] => String::new(),
        [only] => only.clone(),
        [init @ .., last] => format!("{} and {last}", init.join(", ")),
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    fn words() -> Words {
        Words {
            noun: "brand".to_string(),
            columns: vec![("payment_status".to_string(), "payment status".to_string())],
            actions: vec![("mark_active".to_string(), "Mark active".to_string())],
            inlines: vec![("ccomment".to_string(), "comments".to_string())],
        }
    }

    #[test]
    fn a_list_reads_as_prose() {
        let list =
            |parts: &[&str]| join_words(&parts.iter().map(|p| p.to_string()).collect::<Vec<_>>());
        assert_eq!(list(&["name"]), "name");
        assert_eq!(list(&["name", "slug"]), "name and slug");
        assert_eq!(list(&["name", "slug", "tags"]), "name, slug and tags");
    }

    #[test]
    fn what_an_update_changed_reads_as_one_list_of_fields_inlines_and_the_password() {
        let stored = Change {
            fields: vec!["payment_status".into(), "gone".into()],
            inlines: vec!["ccomment".into()],
            password: true,
            failed: false,
        }
        .to_text();
        assert_eq!(
            words().sentence("update", &stored),
            "changed payment status, gone, comments and password"
        );
    }

    #[test]
    fn an_update_that_changed_nothing_says_so_and_an_old_one_does_not_guess() {
        let w = words();
        assert_eq!(
            w.sentence("update", &Change::default().to_text()),
            "saved this brand with no changes"
        );
        assert_eq!(
            w.sentence(
                "update",
                "updated Brand #4 (via api; inlines ccomment +1 ~0 -0)"
            ),
            "changed this brand"
        );
    }

    #[test]
    fn an_action_reads_by_its_label_and_a_failed_one_by_that_it_failed() {
        let w = words();
        let failed = Change {
            failed: true,
            ..Default::default()
        }
        .to_text();
        assert_eq!(w.sentence("action:mark_active", "{}"), "ran Mark active");
        assert_eq!(
            w.sentence("action:mark_active", &failed),
            "tried to run Mark active, but it failed"
        );
        // Older entries: a failed run began "action `key` on ..." and carried the cause.
        assert_eq!(
            w.sentence(
                "action:mark_active",
                "action `mark_active` on brand failed: timeout"
            ),
            "tried to run Mark active, but it failed"
        );
        assert_eq!(
            w.sentence(
                "action:mark_active",
                "ran action `mark_active` on brand [\"4\"] (via api)"
            ),
            "ran Mark active"
        );
        // An action the model does not configure is its key read as a label.
        assert_eq!(w.sentence("action:send_digest", "{}"), "ran Send digest");
    }
}
