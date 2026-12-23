//! The label the sidebar shows for each model, as one lookup.
//!
//! The admin registry holds only the models a developer customised; the
//! sidebar's list is the registry's MERGE of a default registration for every
//! model plus those explicit ones (`AdminRegistry::apps`). Reading the explicit
//! entries alone (`registry.get(..)`) misreports every auto-discovered model, so
//! every endpoint that names a model to the client takes its label from here
//! and cannot disagree with the sidebar.

use std::collections::HashMap;

use crate::AdminState;

/// `table -> label`, exactly as the sidebar labels it. No permission filter is
/// applied: callers decide what the viewer may see, and use this only to name
/// a model they have already decided to show.
pub(crate) fn labels_by_table(
    state: &AdminState,
    user: &umbral_auth::AuthUser,
) -> HashMap<String, String> {
    state
        .registry
        .apps(user, None)
        .into_iter()
        .flat_map(|app| app.models)
        .map(|reg| (reg.model.table.clone(), reg.label))
        .collect()
}
