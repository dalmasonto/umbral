//! The record write core: one transaction for a parent row, its inline children
//! and its M2M selections.
//!
//! The JSON API's `POST` and `PATCH` on `/api/models/{table}` call it. Reading the
//! rows back, validating the form and authorizing the write are the callers' job;
//! what lives here is only the part that must be atomic.

use std::collections::HashMap;

use crate::error::AdminError;
use crate::rows::{insert_row_in_tx, update_row_in_tx};

/// gaps4 #14: apply the form's M2M selections on an EXISTING transaction, so
/// they commit or roll back with the parent + inline writes as one unit. The
/// admin change form used to save the parent in a tx, commit, then write M2M in
/// a second tx — a failure there left the parent updated but the relations not,
/// an observable partial write with no clean rollback.
pub(crate) async fn apply_m2m_selections_in_tx(
    parent: &umbral::migrate::ModelMeta,
    parent_pk_str: &str,
    multi_form: &[(String, String)],
    tx: &mut umbral::db::Transaction,
) -> Result<(), sqlx::Error> {
    if parent.m2m_relations.is_empty() {
        return Ok(());
    }
    let Some(parent_pk_col) = parent.fields.iter().find(|c| c.primary_key) else {
        return Ok(());
    };
    // Parse the parent PK once — same value binds against every
    // junction's `parent_id` column for this row.
    let parent_value = match umbral::orm::write::json_to_sea_value(
        parent_pk_col.ty,
        &serde_json::Value::String(parent_pk_str.to_string()),
        false,
        &parent_pk_col.name,
        None,
    ) {
        Ok(v) => v,
        Err(_) => return Ok(()),
    };
    for rel in &parent.m2m_relations {
        let field_key = format!("m2m_{}", rel.field_name);
        let raw_child_values: Vec<&str> = multi_form
            .iter()
            .filter_map(|(k, v)| {
                if k == &field_key {
                    Some(v.as_str())
                } else {
                    None
                }
            })
            .filter(|v| !v.is_empty())
            .collect();
        // Look up the child's PK column to dispatch the bind type.
        let Some(target) = umbral::migrate::registered_models()
            .into_iter()
            .find(|m| m.table == rel.target_table)
        else {
            continue;
        };
        let Some(child_pk_col) = target.fields.iter().find(|c| c.primary_key) else {
            continue;
        };
        let mut child_values = Vec::with_capacity(raw_child_values.len());
        for raw in raw_child_values {
            match umbral::orm::write::json_to_sea_value(
                child_pk_col.ty,
                &serde_json::Value::String(raw.to_string()),
                false,
                &child_pk_col.name,
                None,
            ) {
                Ok(v) => child_values.push(v),
                Err(_) => continue,
            }
        }
        let junction_table = format!("{}_{}", parent.table, rel.field_name);
        umbral::orm::set_junction_dynamic_in_tx(
            &junction_table,
            parent_value.clone(),
            child_values,
            tx,
        )
        .await?;
    }
    Ok(())
}

/// INSERT a parent row plus its inline children and M2M selections in one
/// transaction: the write path of the JSON API's `POST /api/models/{table}`.
/// A thin call, no logic of its own.
pub(crate) async fn create_parent_and_inlines_pub(
    model: &umbral::migrate::ModelMeta,
    form: &HashMap<String, String>,
    cfg: Option<&crate::config::AdminConfig>,
    multi_form: &[(String, String)],
    actor: &umbral_auth::AuthUser,
) -> Result<String, AdminError> {
    save_parent_and_inlines(model, None, form, cfg, multi_form, actor).await
}

/// The UPDATE sibling of [`create_parent_and_inlines_pub`]: the write path of the
/// JSON API's `PATCH /api/models/{table}/{id}`, the same atomic parent + inlines +
/// M2M save as an INSERT. A thin call, no logic of its own.
pub(crate) async fn update_parent_and_inlines_pub(
    model: &umbral::migrate::ModelMeta,
    pk: &umbral::migrate::Column,
    pk_value: &str,
    form: &HashMap<String, String>,
    cfg: Option<&crate::config::AdminConfig>,
    multi_form: &[(String, String)],
    actor: &umbral_auth::AuthUser,
) -> Result<String, AdminError> {
    save_parent_and_inlines(model, Some((pk, pk_value)), form, cfg, multi_form, actor).await
}

/// Save a parent row plus all its inline children atomically.
///
/// `existing_pk` is `Some((pk_col, pk_value))` for an UPDATE, `None` for
/// an INSERT. Opens one transaction, writes the parent, sets the FK on
/// each inline child to the (possibly just-allocated) parent PK, then
/// commits. On any error the transaction is dropped — rolling back the
/// parent write together with every child write. Returns the parent PK
/// as a string on success.
pub(crate) async fn save_parent_and_inlines(
    model: &umbral::migrate::ModelMeta,
    existing_pk: Option<(&umbral::migrate::Column, &str)>,
    form: &HashMap<String, String>,
    cfg: Option<&crate::config::AdminConfig>,
    multi_form: &[(String, String)],
    actor: &umbral_auth::AuthUser,
) -> Result<String, AdminError> {
    // Whether the inline rows may be written is decided BEFORE the transaction
    // opens (see `authorize_rows`): a refusal then costs no rollback, and the
    // permission lookup never runs while a write lock is held.
    crate::inlines::authorize_rows(model, cfg, multi_form, actor).await?;
    // A superuser may write `#[umbral(privileged)]` columns; everyone else is
    // default-denied them (audit_2 H3).
    let authorize_privileged = actor.is_superuser;
    let mut tx = umbral::db::begin().await.map_err(AdminError::Sqlx)?;

    let parent_pk = match existing_pk {
        Some((pk, pk_value)) => {
            update_row_in_tx(
                &mut tx,
                model,
                pk,
                pk_value,
                form,
                cfg,
                authorize_privileged,
            )
            .await?;
            pk_value.to_string()
        }
        None => insert_row_in_tx(&mut tx, model, form, cfg, authorize_privileged).await?,
    };

    crate::inlines::save_inlines_in_tx(&mut tx, model, &parent_pk, cfg, multi_form).await?;

    // gaps4 #14: M2M selections join the SAME transaction as the parent + inline
    // writes, so a junction failure rolls the whole save back instead of leaving
    // the parent persisted with its relations half-written.
    apply_m2m_selections_in_tx(model, &parent_pk, multi_form, &mut tx)
        .await
        .map_err(AdminError::Sqlx)?;

    tx.commit().await.map_err(AdminError::Sqlx)?;
    Ok(parent_pk)
}
