//! Admin **inlines**: edit a child model's reverse-FK rows
//! directly on the parent's change form (add new / edit existing /
//! delete), saved atomically with the parent.
//!
//! This module owns three things:
//!
//!   1. **Render data** ([`InlineView`] / [`InlineRow`]) — the structured
//!      list fed into `admin/form.html`. Built by [`build_inline_views`],
//!      which resolves each declared inline's child [`ModelMeta`], builds
//!      the child's editable [`FormField`]s (excluding the FK and PK),
//!      fetches existing children (on edit), and pads with `extra` blank
//!      rows.
//!   2. **Parsing** ([`parse_inline_rows`]) — pull a single inline's
//!      submitted rows out of the flat `(field, value)` body using the
//!      formset naming scheme `inline-<child_table>-<i>-<field>`.
//!   3. **Atomic save** ([`save_inlines_in_tx`]) — for each inline, walk
//!      its parsed rows and INSERT / UPDATE / DELETE each child through
//!      the transaction-aware `DynQuerySet::*_in_tx` terminals, so the
//!      whole parent + children save commits or rolls back as one unit.
//!
//! ## Formset naming scheme
//!
//! For an inline whose child table is `<name>`:
//!
//! ```text
//! inline-<name>-TOTAL          = number of rows rendered (management count)
//! inline-<name>-<i>-id         = child PK ("" for a new row)
//! inline-<name>-<i>-<field>    = a child field value
//! inline-<name>-<i>-DELETE     = present ("on") to delete an existing child
//! ```
//!
//! `<i>` runs `0..TOTAL`. A row with no `id` and every field blank is a
//! skipped "extra" row (no write). A row with an `id` + `DELETE` is
//! deleted; with an `id` and no `DELETE` is updated; with no `id` and at
//! least one non-blank field is inserted with its FK set to the parent.

use std::collections::HashMap;

use umbral::migrate::{Column, ModelMeta};
use umbral::orm::{DynQuerySet, SqlType};

use crate::config::{AdminConfig, InlineModel};
use crate::error::AdminError;
use crate::rows::WriteMode;
use crate::view::{FormField, form_fields_in};

/// Build the editable child fields for an inline: the same
/// [`form_fields_in`] list the standalone child form would render,
/// minus the FK column (set to the parent automatically) and any field
/// not on the inline's `list_display` (when one is configured).
pub(crate) fn child_form_fields(
    child: &ModelMeta,
    inline: &InlineModel,
    prefill: Option<&HashMap<String, String>>,
) -> Vec<FormField> {
    // form_fields_in already drops the PK, noform, auto_now/_add, and
    // the password field. We additionally drop the FK column and honour
    // the inline's readonly_fields + list_display whitelist.
    let mut fields = form_fields_in(child, prefill, None, WriteMode::Update);
    fields.retain(|f| f.name != inline.fk_field);
    if !inline.list_display.is_empty() {
        fields.retain(|f| inline.list_display.iter().any(|d| d == &f.name));
    }
    for f in &mut fields {
        if inline.readonly_fields.iter().any(|r| r == &f.name) {
            f.readonly = true;
        }
    }
    fields
}

/// Validate that `fk_field` exists on the child and points at the
/// parent table. Returns the resolved FK [`Column`] on success, or `None`
/// (with a `tracing::warn!`) when the declaration is bogus — the caller
/// skips that inline rather than 500-ing.
pub(crate) fn validate_inline<'c>(
    parent: &ModelMeta,
    child: &'c ModelMeta,
    inline: &InlineModel,
) -> Option<&'c Column> {
    let fk = child.fields.iter().find(|c| c.name == inline.fk_field);
    let Some(fk) = fk else {
        tracing::warn!(
            parent = %parent.table,
            child = %child.table,
            fk_field = %inline.fk_field,
            "admin inline: declared fk_field is not a column on the child; skipping inline"
        );
        return None;
    };
    if !matches!(fk.ty, SqlType::ForeignKey) {
        tracing::warn!(
            parent = %parent.table,
            child = %child.table,
            fk_field = %inline.fk_field,
            "admin inline: fk_field is not a ForeignKey column; skipping inline"
        );
        return None;
    }
    // fk_target is the table the FK points at. Tolerate a None target
    // (older metadata) but warn on an explicit mismatch.
    if let Some(target) = &fk.fk_target {
        if target != &parent.table {
            tracing::warn!(
                parent = %parent.table,
                child = %child.table,
                fk_field = %inline.fk_field,
                fk_target = %target,
                "admin inline: fk_field points at a different table than the parent; skipping inline"
            );
            return None;
        }
    }
    Some(fk)
}

/// A single parsed child row from the submitted body.
#[derive(Debug)]
pub(crate) struct ParsedInlineRow {
    /// Child PK; empty for a new row.
    pub id: String,
    /// Whether the DELETE checkbox was set.
    pub delete: bool,
    /// `field → value` for this row (FK excluded; it's set on save).
    pub values: HashMap<String, String>,
}

impl ParsedInlineRow {
    /// True when this is an unsubmitted "extra" row — no id and every
    /// value blank. Such rows are skipped entirely on save.
    fn is_blank(&self) -> bool {
        self.id.is_empty() && self.values.values().all(|v| v.is_empty())
    }
}

/// Pull one inline's rows out of the flat `(field, value)` body, keyed
/// by the formset naming scheme. `inline_name` is the child table.
pub(crate) fn parse_inline_rows(
    inline_name: &str,
    pairs: &[(String, String)],
) -> Vec<ParsedInlineRow> {
    let total_key = format!("inline-{inline_name}-TOTAL");
    let total: usize = pairs
        .iter()
        .find(|(k, _)| k == &total_key)
        .and_then(|(_, v)| v.parse().ok())
        .unwrap_or(0);

    // Last-wins map for quick lookup of `inline-<name>-<i>-<field>`.
    let prefix = format!("inline-{inline_name}-");
    let mut by_key: HashMap<&str, &str> = HashMap::new();
    for (k, v) in pairs {
        if k.starts_with(&prefix) {
            by_key.insert(k.as_str(), v.as_str());
        }
    }

    let mut rows = Vec::with_capacity(total);
    for i in 0..total {
        let id_key = format!("inline-{inline_name}-{i}-id");
        let delete_key = format!("inline-{inline_name}-{i}-DELETE");
        let id = by_key
            .get(id_key.as_str())
            .map(|s| s.to_string())
            .unwrap_or_default();
        let delete = by_key
            .get(delete_key.as_str())
            .map(|v| matches!(*v, "on" | "true" | "1"))
            .unwrap_or(false);
        let field_prefix = format!("inline-{inline_name}-{i}-");
        let mut values = HashMap::new();
        for (k, v) in &by_key {
            if let Some(rest) = k.strip_prefix(field_prefix.as_str()) {
                // Skip the structural keys.
                if rest == "id" || rest == "DELETE" {
                    continue;
                }
                values.insert(rest.to_string(), v.to_string());
            }
        }
        rows.push(ParsedInlineRow { id, delete, values });
    }
    rows
}

/// Persist every declared inline's children inside `tx`, with the FK set
/// to `parent_pk`. Any error propagates so the caller drops the tx
/// (rolling back the parent write too). Returns the child table name of
/// the first row that failed, for a friendly form-level message.
///
/// On a child write error the returned [`AdminError`] is wrapped with a
/// `BadInput` describing which inline/row failed (best-effort), so the
/// re-rendered form can surface it.
pub(crate) async fn save_inlines_in_tx(
    tx: &mut umbral::db::Transaction,
    parent: &ModelMeta,
    parent_pk: &str,
    cfg: Option<&AdminConfig>,
    pairs: &[(String, String)],
) -> Result<(), AdminError> {
    let Some(cfg) = cfg else { return Ok(()) };
    for inline in &cfg.inlines {
        let Some((_, child)) = crate::discovery::find_model(&inline.model) else {
            continue;
        };
        if validate_inline(parent, &child, inline).is_none() {
            continue;
        }
        let Some(child_pk_col) = child.fields.iter().find(|c| c.primary_key) else {
            continue;
        };
        // gaps7 #8 / ADMIN-1: combine the child model's full mass-assignment
        // skip-set (`noform`, `sensitive`, `model-readonly`, `auto_now*`, etc.)
        // with `inline.readonly_fields` so crafted inline POSTs cannot write
        // protected child columns.
        // A NEW row is a create, so a `noedit` column is writable on it; an
        // existing row is not (gaps8 #87), hence one skip-set per intent.
        let skip_for = |mode: crate::rows::WriteMode| -> Vec<String> {
            let mut skip: Vec<String> = crate::rows::readonly_set(&child, None, mode);
            for field in &inline.readonly_fields {
                if !skip.contains(field) {
                    skip.push(field.clone());
                }
            }
            skip
        };
        let skip_create = skip_for(crate::rows::WriteMode::Create);
        let skip_update = skip_for(crate::rows::WriteMode::Update);

        let parsed = parse_inline_rows(&child.table, pairs);
        for (idx, row) in parsed.iter().enumerate() {
            // Delete: existing row + DELETE checked. The row id is client input,
            // so the statement also pins the row to THIS parent: without that, an
            // id belonging to another record's child would be deleted through
            // this one.
            if row.delete && !row.id.is_empty() {
                DynQuerySet::for_meta(&child)
                    .filter_eq_string(&child_pk_col.name, &row.id)
                    .filter_eq_string(&inline.fk_field, parent_pk)
                    .delete_in_tx(tx)
                    .await
                    .map_err(|e| inline_err(&child.table, idx, e))?;
                continue;
            }
            // Blank extra row: nothing to do.
            if row.is_blank() {
                continue;
            }
            // Build the child form with the FK forced to the parent.
            let mut form = row.values.clone();
            form.insert(inline.fk_field.clone(), parent_pk.to_string());

            if row.id.is_empty() {
                // gaps8 #91: a child model that opted out of creation is not
                // created through its parent either.
                if !child.admin_create {
                    return Err(AdminError::Forbidden(crate::rows::NOT_CREATABLE));
                }
                // Insert a new child.
                DynQuerySet::for_meta(&child)
                    .insert_form_in_tx(tx, &form, &skip_create)
                    .await
                    .map_err(|e| inline_err(&child.table, idx, e))?;
            } else {
                // Update an existing child, of THIS parent only (see the delete
                // above): an id from another record's child matches nothing.
                DynQuerySet::for_meta(&child)
                    .filter_eq_string(&child_pk_col.name, &row.id)
                    .filter_eq_string(&inline.fk_field, parent_pk)
                    .update_form_in_tx(tx, &form, &skip_update)
                    .await
                    .map_err(|e| inline_err(&child.table, idx, e))?;
            }
        }
    }
    Ok(())
}

/// Check that `actor` may do what the posted inline rows ask, BEFORE any
/// transaction is opened.
///
/// A row is a write to a DIFFERENT model, so the child's own permission applies
/// to it (insert -> `add`, update -> `change`, delete -> `delete`), on top of the
/// parent's. An inline declared `can_delete(false)` never deletes, whatever the
/// posted form says: the form is client input. One refusal refuses the whole
/// save, and because it happens before the transaction exists nothing was
/// written and nothing needs rolling back.
///
/// It must not run inside the transaction: it reads the viewer's permissions
/// through the pool, and a nested pool acquisition while the transaction's
/// connection holds the write lock can deadlock a small pool under concurrency.
pub(crate) async fn authorize_rows(
    parent: &ModelMeta,
    cfg: Option<&AdminConfig>,
    pairs: &[(String, String)],
    actor: &umbral_auth::AuthUser,
) -> Result<(), AdminError> {
    let Some(cfg) = cfg else { return Ok(()) };
    // Nothing posted for any inline: no permission lookup at all.
    let any_rows = pairs
        .iter()
        .any(|(k, _)| k.starts_with("inline-") && k.ends_with("-TOTAL"));
    if cfg.inlines.is_empty() || !any_rows {
        return Ok(());
    }
    // `None` = every codename is allowed (a superuser, or no PermissionsPlugin).
    let codenames = crate::permcheck::viewer_codenames(actor).await;
    for inline in &cfg.inlines {
        let Some((owner, child)) = crate::discovery::find_model(&inline.model) else {
            continue;
        };
        if validate_inline(parent, &child, inline).is_none() {
            continue;
        }
        let perms = crate::permcheck::AdminPerms::for_model(codenames.as_ref(), &owner, &child);
        for row in parse_inline_rows(&child.table, pairs) {
            if row.delete && !row.id.is_empty() {
                if !inline.can_delete {
                    return Err(AdminError::Forbidden(
                        "Rows of this inline cannot be deleted.",
                    ));
                }
                if !perms.can_delete {
                    return Err(AdminError::Forbidden(
                        "You do not have permission to delete rows of this inline.",
                    ));
                }
            } else if row.is_blank() {
                continue;
            } else if row.id.is_empty() {
                if !perms.can_add {
                    return Err(AdminError::Forbidden(
                        "You do not have permission to add rows to this inline.",
                    ));
                }
            } else if !perms.can_change {
                return Err(AdminError::Forbidden(
                    "You do not have permission to change rows of this inline.",
                ));
            }
        }
    }
    Ok(())
}

/// A child write that failed, as the error the API reports for that row: every problem
/// keyed `inlines.<child table>.<row>.<field>`, in a sentence a person can read, so the
/// editor draws it on the row and the field it belongs to.
///
/// The ORM's own text (`umbral::orm::write: 1 validation error(s)`, the driver's
/// `UNIQUE constraint failed: ...`) is never put in a response: a problem that belongs to a
/// field is keyed on it, one that belongs to the row is named by the row, and anything that
/// is our fault (a database error nobody expected) stays an `AdminError::Sqlx`, which the
/// API answers as a logged 500 with no detail.
fn inline_err(child_table: &str, row_idx: usize, e: umbral::orm::DynError) -> AdminError {
    use umbral::orm::{DynError, WriteError};
    let path = format!("inlines.{child_table}.{row_idx}");
    let row = format!(
        "{} row {}",
        crate::api::labels::sentence_case(child_table),
        row_idx + 1
    );
    match e {
        DynError::Write(w) if w.is_validation() => {
            let mut errors: Vec<WriteError> = Vec::new();
            for (field, messages) in w.field_errors_prefixed(&path) {
                for message in messages {
                    errors.push(WriteError::Validator {
                        field: field.clone(),
                        message,
                    });
                }
            }
            for message in w.non_field_errors() {
                errors.push(WriteError::Validator {
                    field: String::new(),
                    message: format!("{row}: {message}"),
                });
            }
            AdminError::Write(WriteError::Multiple { errors })
        }
        DynError::Write(other) => AdminError::Write(other),
        DynError::Sqlx(err) => {
            let message = err.to_string();
            if let Some(column) = crate::util::parse_unique_violation_column(&message) {
                return AdminError::Write(WriteError::Validator {
                    field: format!("{path}.{column}"),
                    message: format!("A record with this `{column}` already exists."),
                });
            }
            if crate::util::is_unique_violation(&message) {
                return AdminError::Write(WriteError::Validator {
                    field: String::new(),
                    message: format!("{row}: A record with one of these values already exists."),
                });
            }
            AdminError::Sqlx(err)
        }
    }
}
