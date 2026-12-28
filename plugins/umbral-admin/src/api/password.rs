//! Setting a password through the record endpoints.
//!
//! A model that configures `AdminModel::password_field("password_hash")` keeps a
//! password hash in a column the API never describes or returns. Its owner still
//! has to be able to set it, so the SPA sends a write-only `password` next to the
//! other fields of the record's `POST` or `PATCH`: one save, no separate
//! endpoint.
//!
//! - **The schema** lists one synthetic `password` field (`kind: "password"`,
//!   `write_only: true`) where the hash column would be. Its `required` is true
//!   only when the stored column is not nullable, and only a create ever requires
//!   it.
//! - **Writing.** `password` (a string) and an optional `password_confirm`, which
//!   must match when sent. An empty string is a `422` on `password`; an absent key
//!   leaves the password alone; a weak password is a `422` listing the policy's
//!   reasons (the same `umbral_auth::validate_password` the register and reset
//!   paths use). A create hashes it in the admin's insert path; a `PATCH` sets
//!   it after the other fields are saved, by the same argon2 hash.
//! - **It is never echoed.** Not in the record, not in the audit entry (which says
//!   only that the password changed), not in a log. The write plan that holds it
//!   has no `Debug`.
//! - **The answer** gains a top-level `password`: `{ "changed": true }`, and on
//!   the user model, after a change to an existing user, `sessions_revoked` and
//!   `tokens_revoked`: the number of sessions and bearer tokens that were ended,
//!   or `null` when the store cannot end them or the app turned revocation off
//!   for a change of one's own password (a client must then say they were NOT
//!   ended). Changing another user's password ends all of that user's sessions
//!   and tokens (an admin reset ignores the app's opt-out); changing your own
//!   keeps the session you are using.

use serde_json::{Map, Value, json};
use umbral::migrate::{Column, ModelMeta};
use umbral::orm::{DynQuerySet, Model};
use umbral::web::HeaderMap;
use umbral_auth::{PasswordContext, RevocationOutcome};

use super::error::ApiError;
use super::model::ModelCx;
use super::records::WritePlan;
use crate::config::AdminConfig;

/// What a body said about the password, taken out of it before the other keys
/// are translated.
pub(super) struct Said {
    password: Option<Value>,
    confirm: Option<Value>,
}

/// Take `password` and `password_confirm` out of `body`, if the model has a
/// password field. A model without one leaves both keys where they are, so they
/// meet the usual "unknown field" refusal (or a real column of that name).
pub(super) fn take(body: &mut Map<String, Value>, cfg: Option<&AdminConfig>) -> Option<Said> {
    cfg.and_then(|c| c.password_field.as_deref())?;
    Some(Said {
        password: body.remove("password"),
        confirm: body.remove("password_confirm"),
    })
}

/// Check what the body said and put the result in `plan`: a problem for each
/// thing wrong, or the password to write.
///
/// A create puts it in the form under the password column, which the template
/// admin's insert path hashes; a `PATCH` (`partial`) keeps it in the plan for
/// [`set`], after the other fields are saved. `existing` is the id of the record
/// being changed, so the strength check can compare the password with that user's
/// own username and email.
pub(super) async fn apply(
    plan: &mut WritePlan,
    meta: &ModelMeta,
    cfg: Option<&AdminConfig>,
    said: &Said,
    partial: bool,
    existing: Option<&str>,
) {
    let Some(pw_col) = cfg.and_then(|c| c.password_field.as_deref()) else {
        return;
    };
    match &said.password {
        None => {
            let required = meta
                .fields
                .iter()
                .find(|c| c.name == pw_col)
                .is_some_and(|c| !c.nullable && c.default.is_empty());
            if !partial && required {
                plan.reject("password", "This field is required.");
            }
            if said.confirm.is_some() {
                plan.reject("password_confirm", "Send `password` as well.");
            }
        }
        Some(Value::String(password)) => {
            let mut ok = true;
            if password.is_empty() {
                plan.reject("password", "This field may not be blank.");
                ok = false;
            }
            match &said.confirm {
                None | Some(Value::Null) => {}
                Some(Value::String(confirm)) if confirm == password => {}
                Some(Value::String(_)) => {
                    plan.reject("password_confirm", "The two passwords do not match.");
                    ok = false;
                }
                Some(_) => {
                    plan.reject("password_confirm", "Expected a string.");
                    ok = false;
                }
            }
            if ok {
                let (username, email) = identity(plan, meta, existing).await;
                let context = PasswordContext {
                    username: username.as_deref(),
                    email: email.as_deref(),
                };
                if let Err(reasons) = umbral_auth::validate_password(password, &context) {
                    for reason in reasons {
                        plan.reject("password", &reason);
                    }
                    ok = false;
                }
            }
            if ok {
                if !partial {
                    plan.form.insert(pw_col.to_string(), password.clone());
                    plan.form
                        .insert(format!("{pw_col}_confirm"), password.clone());
                }
                plan.password = Some(password.clone());
            }
        }
        Some(_) => plan.reject("password", "Expected a string."),
    }
}

/// The `username` and `email` the strength check compares a password with: what
/// the body sets, else (for a change to an existing record) what it holds now.
/// A model without those columns has none, and the check then has nothing to
/// compare against.
async fn identity(
    plan: &WritePlan,
    meta: &ModelMeta,
    existing: Option<&str>,
) -> (Option<String>, Option<String>) {
    let has = |name: &str| meta.fields.iter().any(|c| c.name == name);
    let mut username = plan.form.get("username").cloned();
    let mut email = plan.form.get("email").cloned();
    let missing: Vec<String> = [("username", &username), ("email", &email)]
        .into_iter()
        .filter(|(name, value)| value.is_none() && has(name))
        .map(|(name, _)| name.to_string())
        .collect();
    if let (Some(id), false, Some(pk)) = (
        existing,
        missing.is_empty(),
        meta.fields.iter().find(|c| c.primary_key),
    ) {
        match DynQuerySet::for_meta(meta)
            .select_cols(&missing)
            .filter_eq_string(&pk.name, id)
            .limit(1)
            .fetch_as_strings()
            .await
        {
            Ok(rows) => {
                if let Some(row) = rows.into_iter().next() {
                    username = username.or_else(|| row.get("username").cloned());
                    email = email.or_else(|| row.get("email").cloned());
                }
            }
            Err(e) => tracing::warn!(
                table = %meta.table,
                error = %e,
                "umbral-admin: api password: could not read the account's own username and \
                 email for the strength check"
            ),
        }
    }
    (username, email)
}

/// The answer's `password` for a record that was just created: there is nothing
/// to end on a new account.
pub(super) fn created() -> Value {
    json!({ "changed": true })
}

/// Prevent a non-superuser staff user from modifying or deleting a superuser
/// account (or resetting its password).
pub(super) async fn ensure_can_modify_user(
    cx: &ModelCx,
    pk: &Column,
    id: &str,
) -> Result<(), ApiError> {
    if cx.meta.table != <umbral_auth::AuthUser as Model>::TABLE || cx.user.is_superuser {
        return Ok(());
    }
    let rows = DynQuerySet::for_meta(&cx.meta)
        .select_cols(&["is_superuser".to_string()])
        .filter_eq_string(&pk.name, id)
        .limit(1)
        .fetch_as_json()
        .await
        .map_err(|e| {
            tracing::error!(
                table = %cx.meta.table,
                error = %e,
                "umbral-admin: api password: could not inspect target user's is_superuser flag"
            );
            ApiError::Internal
        })?;
    let Some(row) = rows.into_iter().next() else {
        return Err(ApiError::NotFound(format!(
            "There is no `{}` record `{id}`.",
            cx.meta.table
        )));
    };
    let target_is_superuser = match row.get("is_superuser") {
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_i64().unwrap_or(0) != 0,
        _ => false,
    };
    if target_is_superuser {
        return Err(ApiError::Forbidden(
            "Only a superuser may modify another superuser account.",
        ));
    }
    Ok(())
}

/// Set the password of an existing record to `plaintext` and say what happened
/// to the account's sessions and tokens. Hashes with `umbral_auth::hash_password_async`
/// (argon2), the call the admin's insert path makes for a create.
///
/// This runs after the other fields of the same `PATCH` were saved, so a failure
/// here (the database, or hashing) leaves those fields written; it is an error
/// the client sees as a `500`, never a half-reported success.
pub(super) async fn set(
    cx: &ModelCx,
    pk: &Column,
    id: &str,
    pw_col: &str,
    plaintext: &str,
    headers: &HeaderMap,
) -> Result<Value, ApiError> {
    ensure_can_modify_user(cx, pk, id).await?;
    let hash = umbral_auth::hash_password_async(plaintext)
        .await
        .map_err(|e| {
            tracing::error!(error = %e, "umbral-admin: api password: hashing failed");
            ApiError::Internal
        })?;
    let written = DynQuerySet::for_meta(&cx.meta)
        .filter_eq_string(&pk.name, id)
        .update_server_column(pw_col, &hash)
        .await
        .map_err(|e| {
            tracing::error!(
                table = %cx.meta.table,
                error = %e,
                "umbral-admin: api password: writing the hash failed"
            );
            ApiError::Internal
        })?;
    if written == 0 {
        return Err(ApiError::NotFound(format!(
            "There is no `{}` record `{id}`.",
            cx.meta.table
        )));
    }
    Ok(revoke_after_change(cx.user.id, &cx.meta.table, id, headers).await)
}

/// End the credentials of the account whose password just changed, and report it
/// as the answer's `password`. Only the user model has sessions and tokens; any
/// other model with a password field reports just `{ "changed": true }`.
///
/// Changing ANOTHER user's password ends everything that user holds and ignores
/// the app's opt-out (that opt-out is about people changing their own password);
/// changing your own keeps the session you are using and honours it.
pub(crate) async fn revoke_after_change(
    actor_id: i64,
    table: &str,
    target_id: &str,
    headers: &HeaderMap,
) -> Value {
    if table != <umbral_auth::AuthUser as Model>::TABLE {
        return created();
    }
    let Ok(target) = target_id.parse::<i64>() else {
        return created();
    };
    let revocation = if target == actor_id {
        let current = umbral_sessions::cookie_from_headers(headers);
        umbral_auth::revoke_credentials_after_password_change(
            target,
            None,
            current.as_deref(),
            true,
        )
        .await
    } else {
        umbral_auth::revoke_credentials_after_password_change(target, None, None, false).await
    };
    json!({
        "changed": true,
        "sessions_revoked": count(revocation.sessions),
        "tokens_revoked": count(revocation.tokens),
    })
}

/// How many were ended, or `null` when nothing was ended and a client must say
/// so: the store cannot, the app turned it off, or it failed (logged).
fn count(outcome: RevocationOutcome) -> Value {
    match outcome {
        RevocationOutcome::Revoked(n) => json!(n),
        _ => Value::Null,
    }
}

/// The synthetic `password` field the schema lists where the hash column is.
/// The column itself stays absent; this is how a client learns the record takes a
/// password at all.
pub(super) fn field_json(col: &Column) -> Value {
    json!({
        "name": "password",
        "label": "Password",
        "type": "text",
        "kind": "password",
        "widget": null,
        "takes_link": false,
        "nullable": col.nullable,
        "readonly": false,
        "readonly_on_create": false,
        "in_form": true,
        "required": !col.nullable && col.default.is_empty(),
        "write_only": true,
        "max_length": null,
        "help": "",
        "default": null,
        "choices": [],
        "multi": false,
        "relation": null,
        "primary_key": false,
        "unique": false,
        "sortable": false,
        "searchable": false,
        "filterable": false,
    })
}
