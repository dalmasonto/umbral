//! Inline child rows in the JSON API.
//!
//! An `AdminModel` can declare inlines: a child model's rows (those whose
//! foreign key points at the record), edited on the parent. Over JSON they
//! travel inside the parent's own document and write:
//!
//! - **read**: `inlines: [{ model, fk_field, label, label_singular, kind,
//!   extra, can_delete, readonly_fields, perms, fields, rows }]`. `fields` are
//!   full schema entries, the same shape as `GET …/schema`, so a client renders
//!   a child row with the same field renderers as the parent and never needs
//!   the child's own schema (which a viewer who may edit an inline need not be
//!   allowed to fetch). `GET …/schema` carries the same descriptors without
//!   `rows`, for the create form.
//! - **write**: `{ "inlines": { "<child table>": [ { "id"?, <field>…, "_delete"? } ] } }`
//!   in the parent's `POST` / `PATCH`. A row with an `id` is updated (only the
//!   columns it names), a row without one is inserted, `_delete: true` deletes.
//!
//! Writing is a second transport onto the template admin's
//! `save_parent_and_inlines`: this module translates the rows into the
//! `inline-<table>-<i>-<field>` pairs that function parses, so the parent and
//! every row are saved in ONE transaction and a failure rolls back all of it.
//! What this module adds, because a client of an API cannot be trusted the way
//! a rendered form can:
//!
//! - **Ownership.** A row id must belong to THIS record. A client that names
//!   another record's row is refused on that row; it never updates or deletes it.
//! - **A closed write surface.** The primary key, the foreign key back to the
//!   parent and read-only columns are ignored (a client may echo a row back);
//!   a secret column or one the inline does not list is refused by name.
//! - **Child permissions.** An insert needs `add` on the child, an update
//!   `change`, a delete `delete`, on top of the parent's own. One missing
//!   permission refuses the whole request before anything is written.
//! - **Per-row errors**, keyed `inlines.<table>.<index>.<field>` (and
//!   `inlines.<table>.<index>` for a problem with the row itself), where
//!   `<index>` is the row's position in the array the client sent.
//! - **A bound**: at most [`ROW_CAP`] rows per inline per request.

use std::collections::{HashMap, HashSet};

use serde_json::{Value, json};
use umbral::migrate::{Column, ModelMeta};
use umbral::orm::{DynQuerySet, SqlType};

use super::error::ApiError;
use super::list::link_foreign_keys;
use super::model::ModelCx;
use super::records::{
    NO_LINK_TAKEN, NOEDIT_CHANGED, WritePlan, changed_noedit, dangling_foreign_keys, file_text,
    form_string, is_rfc3339_instant, scalar_id, server_managed,
};
use super::{labels, schema, uploads};
use crate::AdminState;
use crate::config::{AdminConfig, InlineModel};
use crate::discovery::{find_model, pk_column};
use crate::inlines::{child_form_fields, validate_inline};
use crate::permcheck::AdminPerms;
use crate::rows::{WriteMode, readonly_set};
use crate::view::validate_form_in;

/// The most rows one inline accepts, or returns, in a single request.
pub(super) const ROW_CAP: usize = 500;

/// A configured inline whose child model exists and points back at this model.
struct Resolved<'a> {
    inline: &'a InlineModel,
    child: ModelMeta,
    /// What the viewer may do with the CHILD model.
    perms: AdminPerms,
    /// The child columns the inline edits, in order: the template's own list
    /// (the key and the foreign key back to the parent are excluded, and the
    /// inline's `list_display` whitelists), minus anything a client may never see.
    columns: Vec<String>,
    /// The child model's configured `password_field`, if any.
    password_field: Option<&'a str>,
}

impl Resolved<'_> {
    /// Columns a row may not write: the child's own read-only set plus the
    /// inline's `readonly_fields`. The same set the save path skips. A NEW row is a
    /// create, so a `noedit` column is writable on it; an existing row is not.
    fn readonly(&self, mode: WriteMode) -> Vec<String> {
        let mut skip = readonly_set(&self.child, None, mode);
        for field in &self.inline.readonly_fields {
            if !skip.contains(field) {
                skip.push(field.clone());
            }
        }
        skip
    }
}

fn resolve<'a>(
    state: &'a AdminState,
    cx: &ModelCx,
    cfg: Option<&'a AdminConfig>,
) -> Vec<Resolved<'a>> {
    let Some(cfg) = cfg else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for inline in &cfg.inlines {
        let Some((owner, child)) = find_model(&inline.model) else {
            continue;
        };
        if validate_inline(&cx.meta, &child, inline).is_none() {
            continue;
        }
        let child_pw = state
            .config_for(&child.table)
            .and_then(|c| c.password_field.as_deref());
        let perms = AdminPerms::for_model(cx.codenames.as_ref(), &owner, &child);
        let columns = child_form_fields(&child, inline, None)
            .into_iter()
            .map(|field| field.name)
            .filter(|name| {
                child
                    .fields
                    .iter()
                    .any(|c| &c.name == name && !labels::is_hidden_for(c, child_pw))
            })
            .collect();
        out.push(Resolved {
            inline,
            child,
            perms,
            columns,
            password_field: child_pw,
        });
    }
    out
}

// ---------------------------------------------------------------------------
// Reading
// ---------------------------------------------------------------------------

/// How one inline is described, without its rows. A viewer who may not view
/// the child model is not told the inline exists.
fn descriptor(state: &AdminState, r: &Resolved<'_>) -> Value {
    let child = &r.child;
    let readonly = r.readonly(WriteMode::Update);
    let readonly_on_create = r.readonly(WriteMode::Create);
    let fields: Vec<Value> = r
        .columns
        .iter()
        .filter_map(|name| child.fields.iter().find(|c| &c.name == name))
        .map(|col| schema::field_json(col, &readonly, &readonly_on_create, &[], &[], None))
        .collect();
    // `label_for` is the one function every other surface names a model with
    // (sidebar, reverse relations, search), so an inline heading reads the same
    // plural ("Comments") whether or not the child carries its own registration.
    json!({
        "model": child.table,
        "fk_field": r.inline.fk_field,
        "label": state.registry.label_for(child),
        "label_singular": state.registry.label_singular_for(child),
        "kind": r.inline.kind.as_str(),
        "extra": r.inline.extra,
        "can_delete": r.inline.can_delete,
        "readonly_fields": r.inline.readonly_fields,
        "perms": {
            "add": r.perms.can_add,
            "change": r.perms.can_change,
            "delete": r.perms.can_delete,
        },
        "fields": fields,
    })
}

/// The inline descriptors for `GET …/schema` (no rows).
pub(super) fn describe(state: &AdminState, cx: &ModelCx) -> Vec<Value> {
    resolve(state, cx, state.config_for(&cx.meta.table))
        .iter()
        .filter(|r| r.perms.can_view)
        .map(|r| descriptor(state, r))
        .collect()
}

/// The inlines of one record for its document: each descriptor plus the
/// child's rows (at most [`ROW_CAP`]; `truncated` says when there were more).
pub(super) async fn section(
    state: &AdminState,
    cx: &ModelCx,
    parent_pk: &str,
) -> Result<Vec<Value>, ApiError> {
    let mut out = Vec::new();
    for r in resolve(state, cx, state.config_for(&cx.meta.table)) {
        if !r.perms.can_view {
            continue;
        }
        let (rows, truncated) = rows(cx, &r, parent_pk).await?;
        let mut entry = descriptor(state, &r);
        entry["rows"] = Value::Array(rows);
        entry["truncated"] = json!(truncated);
        out.push(entry);
    }
    Ok(out)
}

async fn rows(
    cx: &ModelCx,
    r: &Resolved<'_>,
    parent_pk: &str,
) -> Result<(Vec<Value>, bool), ApiError> {
    let child_pk = pk_column(&r.child).ok_or_else(|| {
        tracing::error!(table = %r.child.table, "umbral-admin: api inline: child has no primary key");
        ApiError::Internal
    })?;
    let mut select = vec![child_pk.name.clone()];
    select.extend(r.columns.iter().cloned());
    let mut rows = DynQuerySet::for_meta(&r.child)
        .select_cols(&select)
        .filter_eq_string(&r.inline.fk_field, parent_pk)
        .order_by_col(&child_pk.name, false)
        .limit(ROW_CAP as u64 + 1)
        .fetch_as_json()
        .await
        .map_err(|e| {
            tracing::error!(table = %r.child.table, error = %e, "umbral-admin: api inline: rows failed");
            ApiError::Internal
        })?;
    let truncated = rows.len() > ROW_CAP;
    rows.truncate(ROW_CAP);
    // A file column is described the way it is on the record itself (a descriptor, a
    // link, or an invalid value as stored), so the value a client sends back is the same
    // shape it read and the write can tell it from a new one.
    uploads::describe_in_place_for(&r.child, &mut rows, cx.user.id, r.password_field).await;
    // A foreign key inside a row is a link target, exactly as on the parent.
    for col in r
        .child
        .fields
        .iter()
        .filter(|c| r.columns.contains(&c.name))
    {
        if let (SqlType::ForeignKey, Some(target)) = (col.ty, col.fk_target.as_deref()) {
            link_foreign_keys(cx, &mut rows, &col.name, target).await;
        }
    }
    Ok((rows.into_iter().map(Value::Object).collect(), truncated))
}

// ---------------------------------------------------------------------------
// Writing
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq)]
enum Intent {
    Insert,
    Update,
    Delete,
}

/// One row of the request, understood.
struct Row {
    /// Its position in the array the client sent (the formset index, and the
    /// index in every error key).
    index: usize,
    id: Option<String>,
    intent: Intent,
    values: HashMap<String, String>,
    /// The `noedit` columns an EXISTING row names, with what it says they are, to be compared
    /// with the stored row (gaps8 #104).
    noedit: Vec<(String, Value)>,
    /// The links an EXISTING row gives a column that turned links off, to be compared with
    /// the stored row: the link it already holds, sent back as text, is not a new link.
    nolink: Vec<(String, Value)>,
}

struct Work<'r, 'c> {
    r: &'r Resolved<'c>,
    /// The length of the array the client sent (the formset's `TOTAL`).
    total: usize,
    rows: Vec<Row>,
}

fn key(table: &str, index: usize, field: Option<&str>) -> String {
    match field {
        Some(field) => format!("inlines.{table}.{index}.{field}"),
        None => format!("inlines.{table}.{index}"),
    }
}

/// Translate the body's `inlines` into formset pairs on `plan`, collecting
/// every problem with it (and refusing outright on a missing permission).
///
/// `parent_pk` is `Some` when updating an existing record: row ids are then
/// checked against it. On a create there is no record yet, so any row `id` is
/// an error.
pub(super) async fn prepare(
    state: &AdminState,
    cx: &ModelCx,
    cfg: Option<&AdminConfig>,
    value: &Value,
    parent_pk: Option<&str>,
    plan: &mut WritePlan,
) -> Result<(), ApiError> {
    let Value::Object(by_inline) = value else {
        plan.reject("inlines", "Expected an object keyed by inline model.");
        return Ok(());
    };
    let resolved = resolve(state, cx, cfg);

    // 1. The shape of the request.
    let mut work: Vec<Work> = Vec::new();
    for (name, rows_value) in by_inline {
        let list_key = format!("inlines.{name}");
        let Some(r) = resolved.iter().find(|r| &r.child.table == name) else {
            plan.reject(&list_key, "Unknown inline.");
            continue;
        };
        let Value::Array(items) = rows_value else {
            plan.reject(&list_key, "Expected a list of rows.");
            continue;
        };
        if items.len() > ROW_CAP {
            plan.reject(
                &list_key,
                &format!("At most {ROW_CAP} rows may be sent per request."),
            );
            continue;
        }
        let rows = items
            .iter()
            .enumerate()
            .filter_map(|(index, item)| parse_row(r, index, item, plan))
            .collect();
        work.push(Work {
            r,
            total: items.len(),
            rows,
        });
    }

    // 2. Permissions on the child, before anything else is said about the
    //    body: a user who may not do this learns nothing about its contents.
    for w in &work {
        for row in &w.rows {
            let (allowed, refusal) = match row.intent {
                Intent::Insert => (
                    w.r.perms.can_add,
                    // gaps8 #91: when the child MODEL refuses a create, say so; a
                    // superuser holds every permission, so "no permission" would be untrue.
                    if w.r.child.admin_create {
                        "You do not have permission to add rows to this inline."
                    } else {
                        crate::rows::NOT_CREATABLE
                    },
                ),
                Intent::Update => (
                    w.r.perms.can_change,
                    "You do not have permission to change rows of this inline.",
                ),
                Intent::Delete => (
                    w.r.perms.can_delete,
                    "You do not have permission to delete rows of this inline.",
                ),
            };
            if !allowed {
                return Err(ApiError::Forbidden(refusal));
            }
        }
    }

    // 3. Every named row id must belong to this record BEFORE reading stored
    //    `noedit`/`nolink` values or validating rows (gaps9 #41).
    let mut skipped_by_work: Vec<HashSet<usize>> = Vec::with_capacity(work.len());
    for w in &work {
        skipped_by_work.push(check_ownership(w, parent_pk, plan).await?);
    }

    // 4. Every owned/new row's own values, validated like the parent's.
    for (w, skipped) in work.iter().zip(skipped_by_work.iter()) {
        validate_rows(w, skipped, plan).await?;
    }

    // 5. The formset pairs the save path parses.
    for w in &work {
        emit(w, plan);
    }
    Ok(())
}

/// Understand one array item, or record why it cannot be. `None` for an item
/// that is refused or that is a blank extra row (skipped, as in the template).
fn parse_row(r: &Resolved<'_>, index: usize, item: &Value, plan: &mut WritePlan) -> Option<Row> {
    let table = r.child.table.as_str();
    let row_key = key(table, index, None);
    let Value::Object(map) = item else {
        plan.reject(&row_key, "Expected an object.");
        return None;
    };

    let id = match map.get("id") {
        None | Some(Value::Null) => None,
        Some(other) => match scalar_id(other) {
            Some(id) => Some(id),
            None => {
                plan.reject(&row_key, "The row id must be a string or a number.");
                return None;
            }
        },
    };
    let delete = matches!(map.get("_delete"), Some(Value::Bool(true)));
    if delete {
        if id.is_none() {
            plan.reject(&row_key, "Only an existing row can be deleted.");
            return None;
        }
        if !r.inline.can_delete {
            plan.reject(&row_key, "Rows of this inline cannot be deleted.");
            return None;
        }
        return Some(Row {
            index,
            id,
            intent: Intent::Delete,
            values: HashMap::new(),
            noedit: Vec::new(),
            nolink: Vec::new(),
        });
    }

    let readonly = r.readonly(if id.is_none() {
        WriteMode::Create
    } else {
        WriteMode::Update
    });
    let mut values = HashMap::new();
    let mut noedit: Vec<(String, Value)> = Vec::new();
    let mut nolink: Vec<(String, Value)> = Vec::new();
    for (name, value) in map {
        if name == "id" || name == "_delete" {
            continue;
        }
        let field_key = key(table, index, Some(name.as_str()));
        let Some(col) = r.child.fields.iter().find(|c| &c.name == name) else {
            plan.reject(&field_key, "Unknown field.");
            continue;
        };
        // The same words as for a column that does not exist: a response must
        // not confirm that a secret column is there.
        if labels::is_hidden_for(col, r.password_field) {
            plan.reject(&field_key, "Unknown field.");
            continue;
        }
        // gaps8 #104: a `noedit` column is read-only once the row exists. Whether an existing
        // row's value is a CHANGE is decided against the stored row (`validate_rows`). (A new
        // row is a create, where it is writable.)
        if id.is_some() && col.refuses_update() && name != &r.inline.fk_field {
            // A file column's echoed descriptor is not a value to judge, and a link a read
            // returned is compared by its text, as it is on the record itself.
            if uploads::is_file_column(col) {
                if !uploads::is_echoed_descriptor(value) {
                    noedit.push((name.clone(), uploads::stands_for(value).clone()));
                }
            } else {
                noedit.push((name.clone(), value.clone()));
            }
            continue;
        }
        // Echoed back by a client, never written: the key, the link back to
        // the parent (the server sets it), and anything read-only.
        if col.primary_key
            || name == &r.inline.fk_field
            || server_managed(col)
            || readonly.contains(name)
        {
            continue;
        }
        if !r.columns.contains(name) {
            plan.reject(&field_key, "Unknown field.");
            continue;
        }
        // A file column takes the same values here as on the record itself: a link,
        // `null`, or the descriptor a read returned (unchanged). Never a bare key: the
        // form path below refuses a malformed key and a bad link, but it takes any
        // well-formed key, which would point this row at somebody else's stored file.
        if uploads::is_file_column(col) {
            match file_text(col, value, id.is_none()) {
                Ok(Some(text)) => {
                    // A link for a column that turned links off: a new row takes none, and
                    // an existing row takes only the link it already holds, which
                    // `validate_rows` finds out from the stored row.
                    if col.nolink && umbral::orm::FileField::looks_like_link(&text) {
                        if id.is_none() {
                            plan.reject(&field_key, NO_LINK_TAKEN);
                            continue;
                        }
                        nolink.push((name.clone(), Value::String(text.clone())));
                    }
                    values.insert(name.clone(), text);
                }
                Ok(None) => {}
                Err(message) => plan.reject(&field_key, &message),
            }
            continue;
        }
        match form_string(col, value) {
            Ok(text) => {
                values.insert(name.clone(), text);
            }
            Err(message) => plan.reject(&field_key, &message),
        }
    }

    match id {
        // A new row with nothing in it is the form's blank "extra" row.
        None if values.values().all(|v| v.trim().is_empty()) => None,
        None => Some(Row {
            index,
            id: None,
            intent: Intent::Insert,
            values,
            noedit: Vec::new(),
            nolink: Vec::new(),
        }),
        Some(_) => Some(Row {
            index,
            id,
            intent: Intent::Update,
            values,
            noedit,
            nolink,
        }),
    }
}

/// Validate each insert/update row with the form's own rules, skipping rows
/// that failed ownership verification (`skip_indices`).
async fn validate_rows(
    w: &Work<'_, '_>,
    skip_indices: &HashSet<usize>,
    plan: &mut WritePlan,
) -> Result<(), ApiError> {
    let child = &w.r.child;
    for row in w
        .rows
        .iter()
        .filter(|row| row.intent != Intent::Delete && !skip_indices.contains(&row.index))
    {
        let mode = if row.intent == Intent::Insert {
            WriteMode::Create
        } else {
            WriteMode::Update
        };
        let mut problems = validate_form_in(child, &row.values, None, mode);
        // The link back to the parent is set by the server, not sent.
        problems.remove(&w.r.inline.fk_field);
        problems.retain(|name, _| !is_rfc3339_instant(child, name, &row.values));
        if row.intent == Intent::Update {
            // An update changes only what it names.
            problems.retain(|name, _| row.values.contains_key(name));
        }
        for (field, message) in problems {
            plan.reject(
                &key(&child.table, row.index, Some(field.as_str())),
                &message,
            );
        }
        // `validate_form_in` leaves file and image columns alone (a record's own edit may keep
        // the file it has by omitting the column), but a NEW row has no file to keep: one that
        // leaves a required file column empty is refused on that column, by name, here, rather
        // than failing in the write as one anonymous "validation error".
        if row.intent == Intent::Insert {
            let readonly = w.r.readonly(WriteMode::Create);
            for col in &child.fields {
                if required_file(col)
                    && col.name != w.r.inline.fk_field
                    && !readonly.contains(&col.name)
                    && row
                        .values
                        .get(&col.name)
                        .is_none_or(|v| v.trim().is_empty())
                {
                    plan.reject(
                        &key(&child.table, row.index, Some(col.name.as_str())),
                        "This file is required.",
                    );
                }
            }
        }
        for (field, message) in
            dangling_foreign_keys(child, &row.values, Some(w.r.inline.fk_field.as_str())).await?
        {
            plan.reject(
                &key(&child.table, row.index, Some(field.as_str())),
                &message,
            );
        }
        // gaps8 #104: an existing row that CHANGES a `noedit` column is refused by name.
        if let (Some(id), Some(child_pk)) = (row.id.as_deref(), pk_column(child)) {
            let named: Vec<(&Column, &Value)> = row
                .noedit
                .iter()
                .filter_map(|(name, value)| {
                    Some((child.fields.iter().find(|c| &c.name == name)?, value))
                })
                .collect();
            for name in changed_noedit(child, child_pk, id, &named).await? {
                plan.reject(
                    &key(&child.table, row.index, Some(name.as_str())),
                    NOEDIT_CHANGED,
                );
            }
            // A link a column that turned links off already holds, sent back as text, is not
            // a new link; any other link is.
            let links: Vec<(&Column, &Value)> = row
                .nolink
                .iter()
                .filter_map(|(name, value)| {
                    Some((child.fields.iter().find(|c| &c.name == name)?, value))
                })
                .collect();
            for name in changed_noedit(child, child_pk, id, &links).await? {
                plan.reject(
                    &key(&child.table, row.index, Some(name.as_str())),
                    NO_LINK_TAKEN,
                );
            }
        }
    }
    Ok(())
}

/// A file or image column a row cannot be saved without: not nullable, no default, and not
/// one the server fills in.
fn required_file(col: &Column) -> bool {
    uploads::is_file_column(col)
        && !col.nullable
        && col.default.is_empty()
        && !col.primary_key
        && !server_managed(col)
}

/// A row id the client names must be a row of THIS record, once.
/// Returns the row indices that failed ownership checks so validation skips them.
async fn check_ownership(
    w: &Work<'_, '_>,
    parent_pk: Option<&str>,
    plan: &mut WritePlan,
) -> Result<HashSet<usize>, ApiError> {
    let mut failed = HashSet::new();
    let named: Vec<(usize, &str)> = w
        .rows
        .iter()
        .filter_map(|row| row.id.as_deref().map(|id| (row.index, id)))
        .collect();
    if named.is_empty() {
        return Ok(failed);
    }
    let table = w.r.child.table.as_str();
    let Some(parent) = parent_pk else {
        for (index, _) in &named {
            plan.reject(
                &key(table, *index, None),
                "A new record cannot refer to existing rows.",
            );
            failed.insert(*index);
        }
        return Ok(failed);
    };
    let child_pk = pk_column(&w.r.child).ok_or(ApiError::Internal)?;
    let ids: Vec<String> = named.iter().map(|(_, id)| (*id).to_string()).collect();
    let found = DynQuerySet::for_meta(&w.r.child)
        .select_cols(std::slice::from_ref(&child_pk.name))
        .filter_in_strings(&child_pk.name, &ids)
        .filter_eq_string(&w.r.inline.fk_field, parent)
        .fetch_as_strings()
        .await
        .map_err(|e| {
            tracing::error!(table, error = %e, "umbral-admin: api inline: ownership check failed");
            ApiError::Internal
        })?;
    let owned: HashSet<String> = found
        .into_iter()
        .filter_map(|mut row| row.remove(&child_pk.name))
        .collect();
    let mut seen = HashSet::new();
    for (index, id) in named {
        if !owned.contains(id) {
            plan.reject(
                &key(table, index, None),
                "This record has no row with that id.",
            );
            failed.insert(index);
        } else if !seen.insert(id) {
            plan.reject(
                &key(table, index, None),
                "This row is listed more than once.",
            );
        }
    }
    Ok(failed)
}

/// Write the rows as the formset pairs `save_inlines_in_tx` parses, and note
/// what they do for the audit entry.
fn emit(w: &Work<'_, '_>, plan: &mut WritePlan) {
    let table = w.r.child.table.as_str();
    plan.multi
        .push((format!("inline-{table}-TOTAL"), w.total.to_string()));
    let (mut inserts, mut updates, mut deletes) = (0, 0, 0);
    for row in &w.rows {
        let i = row.index;
        if let Some(id) = &row.id {
            plan.multi
                .push((format!("inline-{table}-{i}-id"), id.clone()));
        }
        match row.intent {
            Intent::Insert => inserts += 1,
            Intent::Update => updates += 1,
            Intent::Delete => {
                deletes += 1;
                plan.multi
                    .push((format!("inline-{table}-{i}-DELETE"), "on".to_string()));
            }
        }
        for (field, value) in &row.values {
            plan.multi
                .push((format!("inline-{table}-{i}-{field}"), value.clone()));
        }
    }
    if inserts + updates + deletes > 0 {
        plan.inline_changes.push(table.to_string());
    }
}
