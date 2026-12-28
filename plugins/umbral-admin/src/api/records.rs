//! One record through the JSON API: `GET`, `POST`, `PATCH` and `DELETE` on
//! `<admin base>/api/models/{table}[/{id}]`.
//!
//! Reading is typed JSON: numbers stay numbers, booleans stay booleans, and
//! every related record is a link target `{ id, table, label }` the client can
//! open without guessing a URL.
//!
//! Writing is a second TRANSPORT onto the template admin's one write pipeline,
//! not a second implementation of it. A JSON body is turned into the same
//! `(field, value)` pairs the HTML form posts and handed to
//! `write::{create,update}_parent_and_inlines_pub`, so the readonly / `noform` /
//! `noedit` / privileged guards, `validate_form`, the atomic parent + inlines +
//! many-to-many transaction and the audit log are the template admin's own.
//! The two transports cannot diverge on what they accept or write.
//!
//! What differs, deliberately:
//!
//! - **Unknown and secret fields are rejected, not ignored.** A body that names
//!   a column the schema does not list is a client bug; saying nothing would
//!   let it believe the write landed. A secret column gets the same answer as a
//!   column that does not exist, so a response never confirms one is there.
//!   Fields the client may legitimately echo back (the primary key, readonly,
//!   framework-stamped columns) are skipped silently instead. A `noedit` column
//!   is the value a record is created with, so a create writes it, and an update
//!   that CHANGES one is refused by name (gaps8 #104): dropping it quietly would
//!   be the same silent drop an unknown field is refused for. Naming it with the
//!   value it already holds is an echo and is accepted.
//! - **PATCH is partial.** A key that is absent keeps its value. The form path
//!   treats an absent checkbox as "unchecked" and an absent many-to-many field
//!   as "nothing selected"; neither reading is right for JSON, so only the
//!   fields and relations the body names are validated and written.
//! - **References are checked.** A foreign key or many-to-many id that names no
//!   row is a field error, not a database failure.
//! - **Inline rows** (a child model's rows edited on the parent) travel in the
//!   same document and write; see [`super::inline_rows`].

use std::collections::{BTreeMap, HashMap, HashSet};

use axum::body::Bytes;
use axum::extract::{Path, State};
use serde_json::{Map, Value, json};
use umbral::migrate::{Column, M2MRelation, ModelMeta};
use umbral::orm::write::WriteError;
use umbral::orm::{DynError, DynQuerySet, SqlType};
use umbral::web::{HeaderMap, IntoResponse, Json, Response, StatusCode};

use super::error::ApiError;
use super::list::{link_foreign_keys, related_labels};
use super::model::{self, ModelCx};
use super::{actions, csrf, inline_rows, labels, password, uploads};
use crate::AdminState;
use crate::config::{Action, AdminConfig};
use crate::discovery::{discover_models, find_model, pk_column};
use crate::error::AdminError;
use crate::models::Change;
use crate::permcheck::{Action as Perm, AdminPerms};
use crate::rows::{WriteMode, readonly_set};
use crate::util::{is_unique_violation, parse_unique_violation_column};
use crate::view::{input_kind, validate_form_in};
use crate::write;

/// `GET /api/models/{table}/{id}`.
pub(crate) async fn detail(
    State(state): State<AdminState>,
    headers: HeaderMap,
    Path((table, id)): Path<(String, String)>,
) -> Result<Json<Value>, ApiError> {
    let cx = model::resolve(&headers, &table, Perm::View).await?;
    let pk = primary_key(&cx.meta)?;
    Ok(Json(document(&state, &cx, pk, &id).await?))
}

/// `POST /api/models/{table}`: create a record, answering `201` with it.
pub(crate) async fn create(
    State(state): State<AdminState>,
    headers: HeaderMap,
    Path(table): Path<String>,
    body: Bytes,
) -> Result<Response, ApiError> {
    csrf::verify(&headers)?;
    let cx = model::resolve(&headers, &table, Perm::Add).await?;
    let cfg = state.config_for(&table);
    let pk = primary_key(&cx.meta)?;
    let incoming = uploads::read(&headers, body, &cx.meta, cfg).await?;
    let mut body = incoming.json;
    let inline_body = body.remove("inlines");
    let said = password::take(&mut body, cfg);
    let cleared = cleared_files(&cx.meta, &body);
    let mut plan = prepare(&cx.meta, cfg, &body, false, said.as_ref(), None).await?;
    let checked = uploads::attach(
        &cx.meta,
        cfg,
        WriteMode::Create,
        incoming.files,
        &cleared,
        |field, message| plan.reject(field, message),
    );
    for file in &checked {
        if plan.links.contains_key(&file.field) {
            plan.reject(&file.field, "Send a file or a link, not both.");
        }
    }
    // A link counts as a value for a required file field, as an upload does.
    let uploaded: HashSet<String> = checked
        .iter()
        .map(|f| f.field.clone())
        .chain(plan.links.keys().cloned())
        .collect();
    uploads::require_files(&cx.meta, cfg, &uploaded, |field, message| {
        plan.reject(field, message)
    });
    if let Some(rows) = &inline_body {
        inline_rows::prepare(&state, &cx, cfg, rows, None, &mut plan).await?;
    }
    let mut plan = finish(plan)?;
    // Files are stored only once nothing in the request is refused, so a 422
    // leaves no orphan behind, and removed again if the write itself fails.
    let stored = uploads::store(checked, &cx.user.id.to_string()).await?;
    plan.attach_files(&stored);
    plan.attach_links();

    let id = match write::create_parent_and_inlines_pub(
        &cx.meta,
        &plan.form,
        cfg,
        &plan.multi,
        &cx.user,
    )
    .await
    {
        Ok(id) => id,
        Err(e) => {
            uploads::discard(&stored).await;
            return Err(write_failure(e));
        }
    };
    audit(&cx, "create", &id, &Change::default()).await;

    let mut document = present(&state, &cx, pk, &id).await?;
    if plan.password.is_some() {
        add_to_answer(&mut document, "password", password::created());
    }
    if !stored.is_empty() {
        add_to_answer(
            &mut document,
            "uploaded",
            uploaded_json(&stored, cx.user.id),
        );
    }
    Ok((StatusCode::CREATED, Json(document)).into_response())
}

/// `PATCH /api/models/{table}/{id}`: change the fields (and relations) the
/// body names, answering `200` with the record as it now is.
pub(crate) async fn update(
    State(state): State<AdminState>,
    headers: HeaderMap,
    Path((table, id)): Path<(String, String)>,
    body: Bytes,
) -> Result<Json<Value>, ApiError> {
    csrf::verify(&headers)?;
    let cx = model::resolve(&headers, &table, Perm::Change).await?;
    let cfg = state.config_for(&table);
    let pk = primary_key(&cx.meta)?;
    let incoming = uploads::read(&headers, body, &cx.meta, cfg).await?;
    let mut body = incoming.json;
    let inline_body = body.remove("inlines");
    let said = password::take(&mut body, cfg);
    // A missing record is a 404 whatever the body says.
    if !exists(&cx.meta, pk, &id).await? {
        return Err(not_found(&table, &id));
    }
    password::ensure_can_modify_user(&cx, pk, &id).await?;
    let cleared = cleared_files(&cx.meta, &body);
    let mut plan = prepare(&cx.meta, cfg, &body, true, said.as_ref(), Some(id.as_str())).await?;
    refuse_changed_noedit(&cx.meta, pk, &id, &body, &mut plan).await?;
    let checked = uploads::attach(
        &cx.meta,
        cfg,
        WriteMode::Update,
        incoming.files,
        &cleared,
        |field, message| plan.reject(field, message),
    );
    for file in &checked {
        if plan.links.contains_key(&file.field) {
            plan.reject(&file.field, "Send a file or a link, not both.");
        }
    }
    if let Some(rows) = &inline_body {
        inline_rows::prepare(&state, &cx, cfg, rows, Some(id.as_str()), &mut plan).await?;
    }
    let mut plan = finish(plan)?;

    // The files this update replaces or removes are read BEFORE it writes, and
    // deleted only once the record has saved.
    let touched: Vec<String> = cx
        .meta
        .fields
        .iter()
        .filter(|c| uploads::is_file_column(c))
        .filter(|c| {
            plan.form.contains_key(&c.name)
                || plan.links.contains_key(&c.name)
                || checked.iter().any(|f| f.field == c.name)
        })
        .map(|c| c.name.clone())
        .collect();
    // What this save changes, read before it writes: a field the body names with the value the
    // record already holds is not a change.
    let change = update_change(&cx, pk, &id, &body, &plan, &touched).await?;
    let before = uploads::current_keys(&cx.meta, pk, &id, &touched).await;
    let stored = uploads::store(checked, &cx.user.id.to_string()).await?;
    plan.attach_files(&stored);
    plan.attach_links();

    // A body that names nothing writable changes nothing and is not audited.
    let saved_fields =
        !plan.form.is_empty() || !plan.named_m2m.is_empty() || !plan.inline_changes.is_empty();
    if saved_fields {
        // The save path replaces EVERY many-to-many relation of the model it is
        // given (an absent field means "nothing selected" to a form). Giving it
        // only the relations this body names is what makes PATCH partial.
        let mut write_meta = cx.meta.clone();
        write_meta
            .m2m_relations
            .retain(|rel| plan.named_m2m.contains(&rel.field_name));
        if let Err(e) = write::update_parent_and_inlines_pub(
            &write_meta,
            pk,
            &id,
            &plan.form,
            cfg,
            &plan.multi,
            &cx.user,
        )
        .await
        {
            uploads::discard(&stored).await;
            return Err(write_failure(e));
        }
        audit(&cx, "update", &id, &change).await;
    }
    // The password goes last, after the fields it was sent with are saved (see
    // `password::set`). The audit entry says it changed, never to what.
    let password_outcome = match (
        plan.password.as_deref(),
        cfg.and_then(|c| c.password_field.as_deref()),
    ) {
        (Some(plaintext), Some(pw_col)) => {
            let outcome = password::set(&cx, pk, &id, pw_col, plaintext, &headers).await?;
            if !saved_fields {
                audit(&cx, "update", &id, &change).await;
            }
            Some(outcome)
        }
        _ => None,
    };
    // The record has saved: the files it let go of can go.
    let released: Vec<String> = before
        .into_iter()
        .map(|(_, key)| key)
        .filter(|key| !stored.iter().any(|f| &f.key == key))
        .collect();
    uploads::release(&released).await;

    let mut document = present(&state, &cx, pk, &id).await?;
    if let Some(outcome) = password_outcome {
        add_to_answer(&mut document, "password", outcome);
    }
    if !stored.is_empty() {
        add_to_answer(
            &mut document,
            "uploaded",
            uploaded_json(&stored, cx.user.id),
        );
    }
    Ok(Json(document))
}

/// Put `value` in the answer under `key`, beside the record.
fn add_to_answer(document: &mut Value, key: &str, value: Value) {
    if let Some(object) = document.as_object_mut() {
        object.insert(key.to_string(), value);
    }
}

/// The files a write just stored, by field, with the dimensions of the images.
fn uploaded_json(stored: &[uploads::Stored], viewer: i64) -> Value {
    let mut by_field = Map::new();
    for file in stored {
        by_field.insert(file.field.clone(), uploads::stored_descriptor(file, viewer));
    }
    Value::Object(by_field)
}

/// The file fields a body sets to `null`: removals.
fn cleared_files(meta: &ModelMeta, body: &Map<String, Value>) -> HashSet<String> {
    meta.fields
        .iter()
        .filter(|c| uploads::is_file_column(c))
        .filter(|c| body.get(&c.name).is_some_and(Value::is_null))
        .map(|c| c.name.clone())
        .collect()
}

/// `DELETE /api/models/{table}/{id}`: `204` when the record is gone.
///
/// A soft-delete model moves the record to the trash instead (the same
/// behaviour as every other delete in the framework).
pub(crate) async fn delete(
    headers: HeaderMap,
    Path((table, id)): Path<(String, String)>,
) -> Result<Response, ApiError> {
    csrf::verify(&headers)?;
    let cx = model::resolve(&headers, &table, Perm::Delete).await?;
    let pk = primary_key(&cx.meta)?;
    password::ensure_can_modify_user(&cx, pk, &id).await?;

    let removed = DynQuerySet::for_meta(&cx.meta)
        .filter_eq_string(&pk.name, &id)
        .delete()
        .await
        .map_err(delete_failure)?;
    if removed == 0 {
        return Err(not_found(&table, &id));
    }
    audit(&cx, "delete", &id, &Change::default()).await;
    Ok(StatusCode::NO_CONTENT.into_response())
}

// ---------------------------------------------------------------------------
// The record document
// ---------------------------------------------------------------------------

/// What a write answers with: the full record document when the viewer may
/// view the model, otherwise just enough to say what was written. A user who
/// may add or change a record but not view it must not be able to read it back
/// through the response to their own write.
async fn present(
    state: &AdminState,
    cx: &ModelCx,
    pk: &Column,
    id: &str,
) -> Result<Value, ApiError> {
    if cx.perms.can_view {
        return document(state, cx, pk, id).await;
    }
    Ok(json!({
        "table": cx.meta.table,
        "pk": pk.name,
        "id": typed_id(pk, id),
        "perms": perms_json(&cx.perms),
    }))
}

/// The record `id` of `cx.meta` with everything a screen needs to render it:
///
/// - `record`: typed values, every secret and private column absent, every
///   foreign key a link target;
/// - `link`, `label`: how the record names itself as a link target;
/// - `m2m`: each many-to-many relation's selection as link targets;
/// - `inlines`: the child rows edited on this record, see [`inline_rows`];
/// - `reverse`: the admin models that point at this record, with a count;
/// - `perms` and `row_actions`: what the viewer may do with it.
async fn document(
    state: &AdminState,
    cx: &ModelCx,
    pk: &Column,
    id: &str,
) -> Result<Value, ApiError> {
    let meta = &cx.meta;
    let password_field = state
        .config_for(&meta.table)
        .and_then(|c| c.password_field.as_deref());
    let visible: Vec<String> = meta
        .fields
        .iter()
        .filter(|c| !labels::is_hidden_for(c, password_field))
        .map(|c| c.name.clone())
        .collect();
    let mut row = DynQuerySet::for_meta(meta)
        .select_cols(&visible)
        .filter_eq_string(&pk.name, id)
        .limit(1)
        .fetch_as_json()
        .await
        .map_err(|e| internal("record", &meta.table, e))?
        .pop()
        .ok_or_else(|| not_found(&meta.table, id))?;

    // The label is read from the raw row, before its foreign keys become links.
    let pk_value = row.get(&pk.name).cloned().unwrap_or(Value::Null);
    let key = labels::value_key(&pk_value).unwrap_or_else(|| id.to_string());
    let label =
        labels::label_for_row_for(meta, &row, password_field).unwrap_or_else(|| key.clone());

    for col in &meta.fields {
        if labels::is_hidden_for(col, password_field) {
            continue;
        }
        if let (SqlType::ForeignKey, Some(target)) = (col.ty, col.fk_target.as_deref()) {
            link_foreign_keys(cx, std::slice::from_mut(&mut row), &col.name, target).await;
        }
    }

    uploads::describe_in_place_for(
        meta,
        std::slice::from_mut(&mut row),
        cx.user.id,
        password_field,
    )
    .await;

    let mut m2m = Map::new();
    for rel in &meta.m2m_relations {
        m2m.insert(
            rel.field_name.clone(),
            Value::Array(m2m_links(cx, pk, &key, rel).await?),
        );
    }

    let configured: &[Action] = state
        .config_for(&meta.table)
        .map(|c| c.actions.as_slice())
        .unwrap_or(&[]);
    let effective = crate::config::effective_actions(configured, meta.soft_delete, false);
    let catalog = actions::catalog(&cx.user, &cx.perms, &effective, false).await;

    Ok(json!({
        "table": meta.table,
        "pk": pk.name,
        "soft_delete": meta.soft_delete,
        "label": label,
        "link": { "id": pk_value, "table": meta.table, "label": label },
        "record": Value::Object(row),
        "m2m": m2m,
        "inlines": inline_rows::section(state, cx, &key).await?,
        "reverse": reverse_relations(state, cx, &key).await,
        "perms": perms_json(&cx.perms),
        "row_actions": catalog.row_keys,
    }))
}

fn perms_json(perms: &AdminPerms) -> Value {
    json!({
        "view": perms.can_view,
        "add": perms.can_add,
        "change": perms.can_change,
        "delete": perms.can_delete,
    })
}

/// The current selection of one many-to-many relation, as link targets.
///
/// Labels follow the same rule as foreign keys: only revealed when the viewer
/// may view the related model.
async fn m2m_links(
    cx: &ModelCx,
    pk: &Column,
    pk_value: &str,
    rel: &M2MRelation,
) -> Result<Vec<Value>, ApiError> {
    let meta = &cx.meta;
    let Some((_, target)) = find_model(&rel.target_table) else {
        tracing::warn!(
            table = %meta.table,
            field = %rel.field_name,
            target = %rel.target_table,
            "umbral-admin: api record: many-to-many target is not a registered model"
        );
        return Ok(Vec::new());
    };
    let child_pk = primary_key(&target)?;
    let parent = umbral::orm::write::json_to_sea_value(
        pk.ty,
        &Value::String(pk_value.to_string()),
        false,
        &pk.name,
        None,
    )
    .map_err(|e| internal("m2m parent key", &meta.table, e))?;
    let junction = format!("{}_{}", meta.table, rel.field_name);
    let mut ids = umbral::orm::load_junction_selection(
        &junction,
        parent,
        child_pk.ty,
        Some(meta.name.as_str()),
    )
    .await
    .map_err(|e| internal("m2m selection", &meta.table, e))?;
    ids.sort_by(|a, b| match (a.parse::<i64>(), b.parse::<i64>()) {
        (Ok(x), Ok(y)) => x.cmp(&y),
        _ => a.cmp(b),
    });
    let by_id = related_labels(cx, &rel.target_table, &ids).await;
    Ok(ids
        .iter()
        .map(|id| {
            json!({
                "id": typed_id(child_pk, id),
                "table": rel.target_table,
                "label": by_id.get(id),
            })
        })
        .collect())
}

/// The admin models with a foreign key to this record, each with how many
/// records of it point here. Only models the viewer could open themselves are
/// listed, so the section never names a model the sidebar hides. (Every
/// discovered model is in the admin: the registry holds only the EXPLICIT
/// registrations that customise one, so it is not a membership test.)
async fn reverse_relations(state: &AdminState, cx: &ModelCx, pk_value: &str) -> Vec<Value> {
    let discovered = discover_models();
    let mut related: Vec<(String, &ModelMeta, &str)> = Vec::new();
    for (owner, child) in &discovered {
        if !AdminPerms::for_viewer(cx.codenames.as_ref(), owner, &child.table).can_view {
            continue;
        }
        for col in &child.fields {
            let child_pw = state
                .config_for(&child.table)
                .and_then(|c| c.password_field.as_deref());
            if matches!(col.ty, SqlType::ForeignKey)
                && col.fk_target.as_deref() == Some(cx.meta.table.as_str())
                && !labels::is_hidden_for(col, child_pw)
            {
                related.push((state.registry.label_for(child), child, col.name.as_str()));
            }
        }
    }
    related.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.2.cmp(b.2)));

    let counted = related.into_iter().map(|(label, child, field)| async move {
        let count = match DynQuerySet::for_meta(child)
            .filter_eq_string(field, pk_value)
            .count()
            .await
        {
            Ok(n) => json!(n),
            Err(e) => {
                tracing::warn!(
                    table = %child.table,
                    field,
                    error = %e,
                    "umbral-admin: api record: reverse-relation count failed"
                );
                Value::Null
            }
        };
        json!({ "table": child.table, "label": label, "field": field, "count": count })
    });
    futures_util::future::join_all(counted).await
}

/// A primary-key value in its true JSON shape: a number for an integer key, a
/// string otherwise.
pub(super) fn typed_id(pk: &Column, raw: &str) -> Value {
    if matches!(
        pk.ty,
        SqlType::SmallInt | SqlType::Integer | SqlType::BigInt
    ) && let Ok(n) = raw.parse::<i64>()
    {
        return json!(n);
    }
    Value::String(raw.to_string())
}

// ---------------------------------------------------------------------------
// From a JSON body to the write pipeline
// ---------------------------------------------------------------------------

/// A request body, translated into what the form pipeline takes.
#[derive(Default)]
pub(super) struct WritePlan {
    /// Scalar and foreign-key columns, as the strings the form pipeline parses.
    pub(super) form: HashMap<String, String>,
    /// Every non-column pair the save path reads: `m2m_<field>` (one per
    /// selected related id) and the `inline-<table>-<i>-<field>` formset pairs.
    pub(super) multi: Vec<(String, String)>,
    /// The many-to-many relations the body names, with the ids it selects.
    pub(super) named_m2m: HashSet<String>,
    m2m_ids: BTreeMap<String, Vec<String>>,
    /// The child tables of the inline rows the body writes, for the log entry. Empty
    /// when the body writes no inline row.
    pub(super) inline_changes: Vec<String>,
    /// The `noedit` columns an UPDATE body names, to be compared with the stored record.
    noedit: Vec<String>,
    /// Everything wrong with the body so far, by field.
    pub(super) errors: BTreeMap<String, Vec<String>>,
    /// The password the body sets, checked and not yet hashed. Never logged and
    /// never in the audit entry: this type has no `Debug` on purpose.
    pub(super) password: Option<String>,
    /// The file fields this write uploaded a file to, for the audit entry.
    uploaded: Vec<String>,
    /// The links this body gives to file fields, by field. Written like an upload is:
    /// after the form check, which has no input for a file column.
    pub(super) links: HashMap<String, String>,
}

impl WritePlan {
    /// Point each file field the body gave a link to at that link.
    fn attach_links(&mut self) {
        for (field, link) in &self.links {
            self.form.insert(field.clone(), link.clone());
        }
    }

    /// Point each uploaded file's column at the key it was stored under.
    fn attach_files(&mut self, stored: &[uploads::Stored]) {
        for file in stored {
            self.form.insert(file.field.clone(), file.key.clone());
            self.uploaded.push(file.field.clone());
        }
    }

    pub(super) fn reject(&mut self, field: &str, message: &str) {
        self.errors
            .entry(field.to_string())
            .or_default()
            .push(message.to_string());
    }
}

/// Translate `body` for `meta`, deciding per key whether it is written,
/// silently skipped (a client echoing a record back) or refused. `mode` is
/// whether the body creates a record or changes one: a `noedit` column is
/// written by the first and, in the second, set aside in `plan.noedit` until
/// the stored value can be read ([`refuse_changed_noedit`]).
fn plan(
    meta: &ModelMeta,
    cfg: Option<&AdminConfig>,
    body: &Map<String, Value>,
    mode: WriteMode,
) -> WritePlan {
    let readonly = readonly_set(meta, cfg, mode);
    let password_field = cfg.and_then(|c| c.password_field.as_deref());
    let mut plan = WritePlan::default();
    for (name, value) in body {
        if let Some(rel) = meta.m2m_relations.iter().find(|r| &r.field_name == name) {
            match relation_ids(value) {
                Some(ids) => {
                    plan.named_m2m.insert(name.clone());
                    plan.multi
                        .extend(ids.iter().map(|id| (format!("m2m_{name}"), id.clone())));
                    plan.m2m_ids.insert(rel.field_name.clone(), ids);
                }
                None => plan.reject(name, "Expected a list of ids."),
            }
            continue;
        }
        let Some(col) = meta.fields.iter().find(|c| &c.name == name) else {
            plan.reject(name, "Unknown field.");
            continue;
        };
        // The same words as for a column that does not exist: a response must
        // not confirm that a secret column is there.
        if labels::is_hidden_for(col, password_field) {
            plan.reject(name, "Unknown field.");
            continue;
        }
        if server_managed(col) {
            continue;
        }
        // gaps8 #104: supplied once, read-only afterwards. Whether this is a change is
        // decided against the stored record, which `plan` does not have.
        if matches!(mode, WriteMode::Update) && col.refuses_update() {
            // A file column keeps its own contract (below): the descriptor a read returned is
            // not a value to write, it means "unchanged" and the write path ignores it, so
            // there is nothing to judge, and comparing that object with the stored key would
            // call every echoed record a change. `null` (removes the file) and a bare key
            // are values, so they are judged against the stored record like any other column;
            // so is a link, by the text it stands for ([`uploads::stands_for`]).
            let echoed_descriptor =
                uploads::is_file_column(col) && uploads::is_echoed_descriptor(value);
            if !echoed_descriptor {
                plan.noedit.push(name.clone());
            }
            continue;
        }
        if readonly.contains(name) {
            continue;
        }
        // A file reaches a column by being uploaded in this request, or as an
        // `https://` link (a bare string, or `{ "url": ... }`, which is also the
        // shape a stored link is read as). Never by naming a key: a client must
        // not point a record at somebody else's file. `null` removes the file; the
        // descriptor of a stored file a read returned, sent back with the rest of
        // the record, means "unchanged". So does the descriptor of a stored value that
        // is neither a key nor a link (`kind: "invalid"`, a row written before the
        // column was a file field): saving the rest of such a record must not fail on a
        // value the person did not touch. Writing a new one is refused like any other.
        if uploads::is_file_column(col) {
            match value {
                Value::Null if col.nullable => {
                    plan.form.insert(name.clone(), String::new());
                }
                Value::Null => plan.reject(name, "This file is required, so it cannot be removed."),
                echoed if uploads::is_echoed_descriptor(echoed) => {}
                Value::Object(link) if link.get("url").is_some_and(Value::is_string) => {
                    let text = link.get("url").and_then(Value::as_str).unwrap_or_default();
                    take_link(&mut plan, col, text);
                }
                Value::String(text) => take_link(&mut plan, col, text),
                _ => plan.reject(name, refused_file_message(col)),
            }
            continue;
        }
        match form_string(col, value) {
            Ok(text) => {
                plan.form.insert(name.clone(), text);
            }
            Err(message) => plan.reject(name, &message),
        }
    }
    plan
}

/// What a refused value for a file field says: what the field does take. A client
/// cannot name a stored key, and a field that turned links off does not offer one.
fn refused_file_message(col: &Column) -> &'static str {
    if col.nolink {
        "Upload a file, or send null to remove it."
    } else {
        "Upload a file, send an https link, or send null to remove it."
    }
}

/// A string given to a file field: a link someone typed, or a key someone named (which
/// is refused). A bad link is refused in the sentence the admin's form shows.
fn take_link(plan: &mut WritePlan, col: &Column, text: &str) {
    if !umbral::orm::FileField::looks_like_link(text) {
        plan.reject(&col.name, refused_file_message(col));
        return;
    }
    if let Some(problem) = umbral::orm::FileField::link_problem(text) {
        plan.reject(&col.name, problem);
        return;
    }
    plan.links.insert(col.name.clone(), text.to_string());
}

/// What a body gives a file column of an INLINE row, as the text to write: `Some(text)`
/// to write (a link, or the empty string that clears the column), `None` for "unchanged"
/// (the descriptor a read returned), `Err` with the sentence to show when it is refused.
///
/// The same rules as a file column on the record itself ([`plan`]): a client may send a
/// link or `null`, never name a key, and a value that is neither is refused. (The form
/// path the row is written through already refuses a malformed key and a bad link, but
/// it takes any well-formed key, so a row could be pointed at somebody else's file.)
/// An inline row has no stored value to compare at this point, so whether a link may go
/// into a column that turned links off is left to the write itself: the form write
/// (`check_form_write`) refuses it with "This field does not take a link." unless the row
/// already holds exactly that link, which is what lets a client echo a stored link back
/// as text. The link object a read returned (`kind: "link"`) means "unchanged" on such a
/// column: it writes nothing, so it cannot give the column a value.
///
/// `null` on a column that is not nullable has two meanings. On a row that already exists it
/// is an attempt to remove the file it holds, which is refused: "This file is required, so it
/// cannot be removed." On a NEW row there is nothing to remove, so it is the same as leaving
/// the column out (`Some("")`), which the row's own required-file check then refuses with
/// "This file is required." (one sentence, said once).
pub(super) fn file_text(
    col: &Column,
    value: &Value,
    is_new_row: bool,
) -> Result<Option<String>, String> {
    let text = match value {
        Value::Null if col.nullable || is_new_row => return Ok(Some(String::new())),
        Value::Null => return Err("This file is required, so it cannot be removed.".to_string()),
        echoed if uploads::is_echoed_descriptor(echoed) => return Ok(None),
        Value::Object(link)
            if col.nolink && link.get("kind").and_then(Value::as_str) == Some("link") =>
        {
            return Ok(None);
        }
        Value::Object(link) if link.get("url").is_some_and(Value::is_string) => {
            link.get("url").and_then(Value::as_str).unwrap_or_default()
        }
        // The form's blank file input: nothing given, which the row's own checks then
        // judge (a required file is still required).
        Value::String(text) if text.is_empty() => return Ok(Some(String::new())),
        Value::String(text) => text.as_str(),
        _ => return Err(refused_file_message(col).to_string()),
    };
    if !umbral::orm::FileField::looks_like_link(text) {
        return Err(refused_file_message(col).to_string());
    }
    if let Some(problem) = umbral::orm::FileField::link_problem(text) {
        return Err(problem.to_string());
    }
    Ok(Some(text.to_string()))
}

/// A link written to a column marked `#[umbral(nolink)]` is refused, unless it is the
/// link the record already holds (a client echoing the record back). Decided here, before
/// anything is written, so the refusal names the field in the admin's own sentence; the
/// form write then judges the same value again (`check_form_write` runs
/// `validate_file_values` with the stored rows, as `update_json` does), so a caller that
/// does not come through here is held to the same rule.
async fn refuse_links_where_not_taken(
    meta: &ModelMeta,
    plan: &mut WritePlan,
    existing: Option<&str>,
) -> Result<(), ApiError> {
    let opted_out: Vec<String> = meta
        .fields
        .iter()
        .filter(|c| c.nolink && plan.links.contains_key(&c.name))
        .map(|c| c.name.clone())
        .collect();
    if opted_out.is_empty() {
        return Ok(());
    }
    let held = match existing {
        Some(id) => uploads::current_keys(meta, primary_key(meta)?, id, &opted_out).await,
        None => Vec::new(),
    };
    for field in opted_out {
        let unchanged = held
            .iter()
            .any(|(name, value)| name == &field && plan.links.get(&field) == Some(value));
        if !unchanged {
            plan.links.remove(&field);
            plan.reject(&field, NO_LINK_TAKEN);
        }
    }
    Ok(())
}

/// Columns the server owns: a client echoing a record back may send them, and
/// they are skipped rather than written.
pub(super) fn server_managed(col: &Column) -> bool {
    col.is_server_managed()
}

/// What a `noedit` column that an update tries to change is told (gaps8 #104).
pub(super) const NOEDIT_CHANGED: &str = "This field cannot be changed after it is created.";

/// What a link for a column marked `#[umbral(nolink)]` is told, in the words the ORM uses
/// when it refuses the same value.
pub(super) const NO_LINK_TAKEN: &str = "This field does not take a link.";

/// The names of the columns in `named` whose supplied value differs from what record `id` of
/// `meta` stores: the `noedit` columns of an update (gaps8 #104), and the links an inline row
/// gives a column that turned links off. One keyed read, for those columns only. A record that is
/// not there has nothing to protect; the caller's own existence check answers for it.
pub(super) async fn changed_noedit(
    meta: &ModelMeta,
    pk: &Column,
    id: &str,
    named: &[(&Column, &Value)],
) -> Result<Vec<String>, ApiError> {
    if named.is_empty() {
        return Ok(Vec::new());
    }
    let cols: Vec<String> = named.iter().map(|(c, _)| c.name.clone()).collect();
    let stored = DynQuerySet::for_meta(meta)
        .select_cols(&cols)
        .filter_eq_string(&pk.name, id)
        .limit(1)
        .fetch_as_json()
        .await
        .map_err(|e| internal("noedit check", &meta.table, e))?
        .pop();
    let Some(stored) = stored else {
        return Ok(Vec::new());
    };
    Ok(named
        .iter()
        .filter(|(col, supplied)| {
            let held = stored.get(&col.name).unwrap_or(&Value::Null);
            !umbral::orm::stored_value_unchanged(col, supplied, held)
        })
        .map(|(col, _)| col.name.clone())
        .collect())
}

/// Refuse, by name, each `noedit` column of an update that really changes the record
/// (gaps8 #104). An echo of the stored value is accepted and written nowhere.
async fn refuse_changed_noedit(
    meta: &ModelMeta,
    pk: &Column,
    id: &str,
    body: &Map<String, Value>,
    plan: &mut WritePlan,
) -> Result<(), ApiError> {
    let named: Vec<(&Column, &Value)> = plan
        .noedit
        .iter()
        .filter_map(|name| {
            let col = meta.fields.iter().find(|c| &c.name == name)?;
            let supplied = body.get(name)?;
            // A link a read returned is an object; the stored column holds its text.
            Some((
                col,
                if uploads::is_file_column(col) {
                    uploads::stands_for(supplied)
                } else {
                    supplied
                },
            ))
        })
        .collect();
    for name in changed_noedit(meta, pk, id, &named).await? {
        plan.reject(&name, NOEDIT_CHANGED);
    }
    Ok(())
}

/// One JSON value as the string the form pipeline parses for `col`.
pub(super) fn form_string(col: &Column, value: &Value) -> Result<String, String> {
    // A JSON or array column takes any JSON value; the pipeline parses it back.
    if matches!(col.ty, SqlType::Json | SqlType::Array(_)) {
        return Ok(match value {
            Value::Null => String::new(),
            other => other.to_string(),
        });
    }
    match value {
        Value::Null => Ok(String::new()),
        Value::String(text) => Ok(text.clone()),
        Value::Bool(flag) => Ok(flag.to_string()),
        Value::Number(number) => Ok(number.to_string()),
        // A client that echoes a record back sends a foreign key as the link
        // target it read.
        Value::Object(link) if matches!(col.ty, SqlType::ForeignKey) => link
            .get("id")
            .and_then(scalar_id)
            .ok_or_else(|| "Expected an id, or a record link with an `id`.".to_string()),
        _ => Err("Expected a single value.".to_string()),
    }
}

/// An id from a string, a number, or a record link `{ id, .. }`.
pub(super) fn scalar_id(value: &Value) -> Option<String> {
    match value {
        Value::String(text) if !text.is_empty() => Some(text.clone()),
        Value::Number(number) => Some(number.to_string()),
        Value::Object(link) => link.get("id").and_then(|inner| match inner {
            Value::Object(_) => None,
            other => scalar_id(other),
        }),
        _ => None,
    }
}

/// The ids a many-to-many value selects: a list of ids or of record links.
fn relation_ids(value: &Value) -> Option<Vec<String>> {
    let Value::Array(items) = value else {
        return None;
    };
    let mut ids: Vec<String> = items.iter().map(scalar_id).collect::<Option<_>>()?;
    let mut seen = HashSet::new();
    ids.retain(|id| seen.insert(id.clone()));
    Some(ids)
}

/// Translate `body`, then validate it exactly like the form does, collecting
/// every problem into the plan so the client can show them all at once. Only a
/// server failure is an `Err` here; [`finish`] turns the collected problems
/// into the 422, after the inline rows have added theirs.
///
/// `partial` (PATCH) reports only the fields the body names: the form check
/// calls an absent required field an error, which is right for a create and
/// wrong for an update that never mentioned it.
async fn prepare(
    meta: &ModelMeta,
    cfg: Option<&AdminConfig>,
    body: &Map<String, Value>,
    partial: bool,
    said: Option<&password::Said>,
    existing: Option<&str>,
) -> Result<WritePlan, ApiError> {
    let mode = if partial {
        WriteMode::Update
    } else {
        WriteMode::Create
    };
    let mut plan = plan(meta, cfg, body, mode);
    refuse_links_where_not_taken(meta, &mut plan, existing).await?;
    if let Some(said) = said {
        password::apply(&mut plan, meta, cfg, said, partial, existing).await;
    }

    let mut problems = validate_form_in(meta, &plan.form, cfg, mode);
    // A JSON client sends an instant as RFC 3339 (`…Z`, `…+03:00`), which the
    // write path parses correctly; the form check only knows the
    // `datetime-local` shape a browser input emits.
    problems.retain(|name, _| !is_rfc3339_instant(meta, name, &plan.form));
    if partial {
        problems.retain(|name, _| plan.form.contains_key(name));
    }
    for (name, message) in problems {
        plan.reject(&name, &message);
    }

    check_references(meta, &mut plan).await?;
    Ok(plan)
}

/// The plan if nothing is wrong with it, else the 422 naming everything.
fn finish(mut plan: WritePlan) -> Result<WritePlan, ApiError> {
    if plan.errors.is_empty() {
        return Ok(plan);
    }
    Err(ApiError::Validation {
        fields: std::mem::take(&mut plan.errors),
        non_field: Vec::new(),
    })
}

pub(super) fn is_rfc3339_instant(
    meta: &ModelMeta,
    field: &str,
    form: &HashMap<String, String>,
) -> bool {
    let is_datetime_field = meta
        .fields
        .iter()
        .any(|c| c.name == field && input_kind(c) == "datetime-local");
    is_datetime_field
        && form
            .get(field)
            .is_some_and(|v| chrono::DateTime::parse_from_rfc3339(v.trim()).is_ok())
}

/// Every foreign key and many-to-many id the body names must be a row that
/// exists; otherwise it is a field error rather than a failed write.
async fn check_references(meta: &ModelMeta, plan: &mut WritePlan) -> Result<(), ApiError> {
    for (field, message) in dangling_foreign_keys(meta, &plan.form, None).await? {
        plan.reject(&field, &message);
    }
    for rel in &meta.m2m_relations {
        let Some(ids) = plan.m2m_ids.get(&rel.field_name).cloned() else {
            continue;
        };
        for id in missing_ids(&rel.target_table, &ids).await? {
            plan.reject(
                &rel.field_name,
                &format!(
                    "Referenced {} row with id={id} not found.",
                    rel.target_table
                ),
            );
        }
    }
    Ok(())
}

/// `(field, message)` for every foreign key in `form` that names no row, except
/// `skip` (an inline's link back to its parent, which the server sets).
pub(super) async fn dangling_foreign_keys(
    meta: &ModelMeta,
    form: &HashMap<String, String>,
    skip: Option<&str>,
) -> Result<Vec<(String, String)>, ApiError> {
    let mut problems = Vec::new();
    for col in &meta.fields {
        let Some(target) = col.fk_target.as_deref() else {
            continue;
        };
        if !matches!(col.ty, SqlType::ForeignKey) || skip == Some(col.name.as_str()) {
            continue;
        }
        let Some(raw) = form.get(&col.name).map(|v| v.trim().to_string()) else {
            continue;
        };
        if raw.is_empty() {
            continue;
        }
        for id in missing_ids(target, std::slice::from_ref(&raw)).await? {
            problems.push((
                col.name.clone(),
                format!("Referenced {target} row with id={id} not found."),
            ));
        }
    }
    Ok(problems)
}

/// The members of `ids` that are not rows of `target`.
async fn missing_ids(target: &str, ids: &[String]) -> Result<Vec<String>, ApiError> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    // A target the registry does not know cannot be checked here; the database
    // constraint is the authority for it.
    let Some((_, related)) = find_model(target) else {
        return Ok(Vec::new());
    };
    let Some(related_pk) = pk_column(&related) else {
        return Ok(Vec::new());
    };
    let found = DynQuerySet::for_meta(&related)
        .select_cols(std::slice::from_ref(&related_pk.name))
        .filter_in_strings(&related_pk.name, ids)
        .fetch_as_strings()
        .await
        .map_err(|e| internal("reference check", target, e))?;
    let have: HashSet<String> = found
        .into_iter()
        .filter_map(|mut row| row.remove(&related_pk.name))
        .collect();
    Ok(ids
        .iter()
        .filter(|id| !have.contains(*id))
        .cloned()
        .collect())
}

// ---------------------------------------------------------------------------
// Small helpers
// ---------------------------------------------------------------------------

pub(super) fn json_object(body: &Bytes) -> Result<Map<String, Value>, ApiError> {
    match serde_json::from_slice::<Value>(body) {
        Ok(Value::Object(map)) => Ok(map),
        Ok(_) => Err(ApiError::BadRequest(
            "The request body must be a JSON object.".to_string(),
        )),
        Err(e) => {
            tracing::warn!(error = %e, "umbral-admin: api record: malformed JSON body");
            Err(ApiError::BadRequest(
                "The request body must be a JSON object.".to_string(),
            ))
        }
    }
}

fn primary_key(meta: &ModelMeta) -> Result<&Column, ApiError> {
    pk_column(meta).ok_or_else(|| {
        tracing::error!(table = %meta.table, "umbral-admin: api record: model has no primary key");
        ApiError::Internal
    })
}

fn not_found(table: &str, id: &str) -> ApiError {
    ApiError::NotFound(format!("No `{table}` record with id `{id}`."))
}

fn internal(what: &str, table: &str, e: impl std::fmt::Display) -> ApiError {
    tracing::error!(table, error = %e, "umbral-admin: api record: {what} failed");
    ApiError::Internal
}

async fn exists(meta: &ModelMeta, pk: &Column, id: &str) -> Result<bool, ApiError> {
    let n = DynQuerySet::for_meta(meta)
        .filter_eq_string(&pk.name, id)
        .count()
        .await
        .map_err(|e| internal("existence check", &meta.table, e))?;
    Ok(n > 0)
}

/// Write the log entry for a mutation. Unlike the template admin's create (which has no id to
/// name), the entry always carries the record's id. What it says about the change is
/// [`Change`]; the sentence is composed when History is read.
async fn audit(cx: &ModelCx, verb: &str, id: &str, change: &Change) {
    crate::models::log(
        cx.user.id,
        verb,
        &cx.meta.table,
        Some(id.to_string()),
        &change.to_text(),
    )
    .await;
}

/// What an update changes, for its log entry: the columns the body names whose value differs
/// from the stored record (one keyed read, the same comparison a `noedit` column gets), the file
/// columns it acts on, the relations it names, the inline tables it saves, and whether it sets a
/// password. Columns come in the model's order, then relations by name.
async fn update_change(
    cx: &ModelCx,
    pk: &Column,
    id: &str,
    body: &Map<String, Value>,
    plan: &WritePlan,
    files: &[String],
) -> Result<Change, ApiError> {
    let named: Vec<(&Column, &Value)> = cx
        .meta
        .fields
        .iter()
        .filter(|c| plan.form.contains_key(&c.name) && !uploads::is_file_column(c))
        .filter_map(|c| Some((c, body.get(&c.name)?)))
        .collect();
    let mut changed: HashSet<String> = changed_noedit(&cx.meta, pk, id, &named)
        .await?
        .into_iter()
        .collect();
    changed.extend(files.iter().cloned());
    changed.extend(plan.named_m2m.iter().cloned());
    let mut fields: Vec<String> = cx
        .meta
        .fields
        .iter()
        .filter(|c| changed.contains(&c.name))
        .map(|c| c.name.clone())
        .collect();
    let mut relations: Vec<String> = changed
        .into_iter()
        .filter(|name| !fields.contains(name))
        .collect();
    relations.sort();
    fields.extend(relations);
    Ok(Change {
        fields,
        inlines: plan.inline_changes.clone(),
        password: plan.password.is_some(),
        failed: false,
    })
}

/// A failed create or update, as the client should see it: constraint
/// failures belong to a field (or to the form), everything else is ours.
fn write_failure(e: AdminError) -> ApiError {
    match e {
        AdminError::Write(we) => {
            let fields = we.field_errors();
            let non_field = we.non_field_errors();
            if fields.is_empty() && non_field.is_empty() {
                tracing::error!(error = %we, "umbral-admin: api record: write failed");
                return ApiError::Internal;
            }
            ApiError::Validation { fields, non_field }
        }
        AdminError::Sqlx(err) => {
            let message = err.to_string();
            if let Some(column) = parse_unique_violation_column(&message) {
                let mut fields = BTreeMap::new();
                fields.insert(column, vec![crate::util::UNIQUE_VALUE.to_string()]);
                return ApiError::Validation {
                    fields,
                    non_field: Vec::new(),
                };
            }
            if is_unique_violation(&message) {
                return ApiError::Validation {
                    fields: BTreeMap::new(),
                    non_field: vec![crate::util::UNIQUE_ONE_OF.to_string()],
                };
            }
            tracing::error!(error = %err, "umbral-admin: api record: database error on write");
            ApiError::Internal
        }
        // The inline-row diagnostic and the password-confirm message.
        AdminError::BadInput(message) => ApiError::Validation {
            fields: BTreeMap::new(),
            non_field: vec![message],
        },
        // The shared save path's own refusal (a child-model permission, or an
        // inline that cannot delete): the API's pre-checks answer first, this
        // is the backstop.
        AdminError::Forbidden(message) => ApiError::Forbidden(message),
    }
}

/// A failed delete. A record that other records still reference is a conflict
/// the client can explain, not a server error.
pub(super) fn delete_failure(e: DynError) -> ApiError {
    match e {
        DynError::Write(WriteError::ForeignKeyViolation { .. }) => referenced(),
        DynError::Sqlx(err) if is_foreign_key_violation(&err.to_string()) => referenced(),
        other => write_failure(AdminError::from(other)),
    }
}

fn referenced() -> ApiError {
    ApiError::Conflict(
        "This record is referenced by other records and cannot be deleted.".to_string(),
    )
}

fn is_foreign_key_violation(message: &str) -> bool {
    message.contains("FOREIGN KEY constraint failed")
        || message.contains("violates foreign key constraint")
}
