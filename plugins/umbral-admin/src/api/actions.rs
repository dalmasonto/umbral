//! The actions catalog: what a viewer may do to a model's rows, as data.
//!
//! The catalog lists the built-in row actions (`view`, `edit`, `delete`) beside
//! the developer's custom actions, so the client renders them uniformly. `delete`
//! is offered for a row and for a selection (`scope: "both"`), so a model with no
//! actions of its own still has one bulk action; a model that lists
//! `Action::delete_selected()` already has a bulk delete, and keeps `delete` at
//! `row`. Each
//! descriptor is
//! `{ key, label, icon, variant, scope, confirm, requires_confirm, permission, builtin }`.
//! `requires_confirm` is the server's decision that a client must ask before running
//! the action: true for every `danger` action and every action with a `confirm` text.
//! `confirm` stays the developer's own wording (or null); a client supplies its own
//! words when there are none, so a `danger` action can never run unasked.
//! Everything is filtered by the viewer's permissions on the server: an action
//! they could not run is simply absent.

use serde_json::{Value, json};

use crate::config::{Action, ActionScope, ActionVariant};
use crate::permcheck::{self, AdminPerms};

/// The viewer's permitted actions for one model.
pub(crate) struct Catalog {
    /// Every permitted action, built-ins first.
    pub descriptors: Vec<Value>,
    /// The keys of the permitted actions that apply to a single row (every
    /// built-in, plus custom actions scoped `row` or `both`), in catalog order.
    /// The same list applies to every row: permissions here are per model.
    pub row_keys: Vec<String>,
}

/// Whether the viewer may run `action` against this model.
///
/// This is the same decision the template admin's dispatcher makes inline
/// (any action needs `change` on the model; the destructive built-ins also
/// need `delete`; an action's own `permission` codename must be held), written
/// once so the catalog never offers what the runner would refuse.
pub(crate) async fn permitted(
    user: &umbral_auth::AuthUser,
    perms: &AdminPerms,
    action: &Action,
) -> bool {
    if !perms.can_change {
        return false;
    }
    if matches!(action.key(), "delete_selected" | "delete_permanently") && !perms.can_delete {
        return false;
    }
    match action.permission.as_deref() {
        Some(codename) => permcheck::has_codename(user, codename).await,
        None => true,
    }
}

fn builtin(
    key: &str,
    label: &str,
    icon: &str,
    scope: &str,
    danger: bool,
    confirm: Option<&str>,
) -> Value {
    json!({
        "key": key,
        "label": label,
        "icon": icon,
        "variant": if danger { "danger" } else { "default" },
        "scope": scope,
        "confirm": confirm,
        "requires_confirm": danger || confirm.is_some(),
        "permission": null,
        "builtin": true,
    })
}

fn descriptor(action: &Action) -> Value {
    json!({
        "key": action.key,
        "label": action.label,
        "icon": action.icon,
        "variant": match action.variant {
            ActionVariant::Danger => "danger",
            ActionVariant::Default => "default",
        },
        "scope": match action.scope {
            ActionScope::Row => "row",
            ActionScope::Bulk => "bulk",
            ActionScope::Both => "both",
        },
        "confirm": action.confirm,
        "requires_confirm": matches!(action.variant, ActionVariant::Danger)
            || action.confirm.is_some(),
        "permission": action.permission,
        "builtin": false,
    })
}

/// Build the viewer's catalog. `trash` is the soft-delete trash view, where
/// editing and deleting a row do not apply, so only `view` is offered as a
/// built-in there.
pub(crate) async fn catalog(
    user: &umbral_auth::AuthUser,
    perms: &AdminPerms,
    actions: &[Action],
    trash: bool,
) -> Catalog {
    let mut descriptors = Vec::new();
    if perms.can_view {
        descriptors.push(builtin("view", "View", "eye", "row", false, None));
    }
    if perms.can_change && !trash {
        descriptors.push(builtin("edit", "Edit", "pencil", "row", false, None));
    }
    if perms.can_delete && !trash {
        descriptors.push(builtin(
            "delete",
            "Delete",
            "trash-2",
            // One record from its row, or a whole selection from the table: the
            // run endpoint already takes either. A model that lists the
            // framework's own bulk delete has one in the bar already.
            if actions.iter().any(|a| a.key() == "delete_selected") {
                "row"
            } else {
                "both"
            },
            true,
            Some("Delete this record? This cannot be undone."),
        ));
    }
    let mut row_keys: Vec<String> = descriptors
        .iter()
        .filter_map(|d| d["key"].as_str().map(str::to_string))
        .collect();

    for action in actions {
        if !permitted(user, perms, action).await {
            continue;
        }
        descriptors.push(descriptor(action));
        if !matches!(action.scope, ActionScope::Bulk) {
            row_keys.push(action.key().to_string());
        }
    }
    Catalog {
        descriptors,
        row_keys,
    }
}
