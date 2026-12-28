//! Resolving the model a `/api/models/{table}/…` request is about.
//!
//! Every per-model endpoint starts the same way: authenticate the viewer,
//! find the model, and check the viewer may do what the endpoint does with it.
//! Doing that once, here, keeps the order of those checks (401, then 404, then
//! 403) identical across endpoints and keeps the permission decision on the
//! model's true owning plugin, which is also what the sidebar-independent
//! permission codenames (`<plugin>.<verb>_<table>`) are keyed on.

use std::collections::HashSet;

use umbral::migrate::ModelMeta;
use umbral::web::HeaderMap;

use super::error::ApiError;
use super::gate;
use super::labels::is_hidden_for;
use crate::config::AdminConfig;
use crate::discovery::{default_list_display, find_model};
use crate::permcheck::{Action, AdminPerms, viewer_codenames};

/// An authenticated viewer, the model they asked about, and what they may do
/// with it.
pub(crate) struct ModelCx {
    pub user: umbral_auth::AuthUser,
    /// The plugin that owns the model (the permission codename prefix).
    pub plugin: String,
    pub meta: ModelMeta,
    /// What the viewer may do with this model.
    pub perms: AdminPerms,
    /// The viewer's full permission set (`None` = everything allowed), kept so
    /// callers can answer permission questions about OTHER models (the
    /// related model behind a foreign key) without another query.
    pub codenames: Option<HashSet<String>>,
}

/// Authenticate, find `table`, and require `need`.
///
/// Errors, in order: 401/403 from the staff gate, 404 for an unknown model,
/// 403 when the viewer lacks `need` on it.
pub(crate) async fn resolve(
    headers: &HeaderMap,
    table: &str,
    need: Action,
) -> Result<ModelCx, ApiError> {
    resolve_any(headers, table, &[need]).await
}

/// Like [`resolve`], but the viewer needs ANY ONE of `need`: for an endpoint that
/// serves a form (the choices behind a relation field are wanted by whoever may
/// view, add or change the record, not only by whoever may view it).
pub(crate) async fn resolve_any(
    headers: &HeaderMap,
    table: &str,
    need: &[Action],
) -> Result<ModelCx, ApiError> {
    let user = gate::staff(headers).await?;
    let Some((plugin, meta)) = find_model(table) else {
        return Err(ApiError::NotFound(format!(
            "No model with table `{table}`."
        )));
    };
    let codenames = viewer_codenames(&user).await;
    let perms = AdminPerms::for_model(codenames.as_ref(), &plugin, &meta);
    let allowed = need.iter().any(|action| match action {
        Action::View => perms.can_view,
        Action::Add => perms.can_add,
        Action::Change => perms.can_change,
        Action::Delete => perms.can_delete,
    });
    if !allowed {
        return Err(ApiError::Forbidden(refusal(&meta, need)));
    }
    Ok(ModelCx {
        user,
        plugin,
        meta,
        perms,
        codenames,
    })
}

/// The sentence for a refused `need` on `meta`: the model's own reason when it has one, else the
/// plain "you do not have permission". One place, so the route that deletes a selection says what
/// the route that deletes one record says.
///
/// - gaps8 #91: when the MODEL refuses a create, say so. "You do not have permission" would be a
///   lie to the superuser who holds every permission.
/// - Likewise for a table the framework keeps a record in: say what it is.
pub(crate) fn refusal(meta: &ModelMeta, need: &[Action]) -> &'static str {
    if matches!(need, [Action::Add]) && !meta.admin_create {
        return crate::rows::NOT_CREATABLE;
    }
    if matches!(need, [Action::Add] | [Action::Change] | [Action::Delete])
        && crate::discovery::is_read_only_table(&meta.table)
    {
        return crate::rows::READ_ONLY_TABLE;
    }
    match need {
        [Action::View] => "You do not have permission to view this model.",
        [Action::Add] => "You do not have permission to add to this model.",
        [Action::Change] => "You do not have permission to change this model.",
        [Action::Delete] => "You do not have permission to delete from this model.",
        _ => "You do not have permission to use this model.",
    }
}

/// The columns the changelist shows, in order: the `AdminModel`'s
/// `list_display`, else the model's own declared list display, else every
/// column. Names that are not visible columns (a secret, or an M2M field that
/// is not a column at all) are dropped, so the schema and the list can never
/// advertise or return what a row cannot contain.
pub(crate) fn display_columns(meta: &ModelMeta, cfg: Option<&AdminConfig>) -> Vec<String> {
    let mut cols = match cfg {
        Some(c) if !c.list_display.is_empty() => c.list_display.clone(),
        _ => default_list_display(meta),
    };
    let password_field = cfg.and_then(|c| c.password_field.as_deref());
    cols.retain(|name| {
        meta.fields
            .iter()
            .any(|c| &c.name == name && !is_hidden_for(c, password_field))
    });
    cols
}

/// The fields offered as filters: the `AdminModel`'s `list_filter`, else the
/// model's own declared `#[umbral(list_filter)]` fields.
pub(crate) fn filter_fields(meta: &ModelMeta, cfg: Option<&AdminConfig>) -> Vec<String> {
    match cfg {
        Some(c) if !c.list_filter.is_empty() => c.list_filter.clone(),
        _ => meta.list_filter.clone(),
    }
}
