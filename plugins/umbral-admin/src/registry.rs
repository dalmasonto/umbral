//! `AdminRegistry` — per-plugin grouping of registered models.
//!
//! The registry records which plugin owns each model so the sidebar
//! nav can be built as a tree: `plugin → [model, model, ...]`.
//!
//! # Usage
//!
//! [`AdminPlugin::register`] calls [`AdminRegistry::register`] internally,
//! passing `Plugin::name()` as the plugin identifier. The rendered shell
//! calls [`AdminRegistry::apps`] to get the sorted, permission-filtered
//! sidebar tree.
//!
//! # Auto-discovery
//!
//! [`AdminRegistry::apps`] synthesises a default [`AdminRegistration`] for
//! every model in the global model registry that does NOT have an explicit
//! registration. The label comes from `ModelMeta::display` (which reflects
//! `Model::DISPLAY`) and the icon from `ModelMeta::icon` (`Model::ICON`).
//! Explicit registrations override the synthesised defaults — same table
//! name means the explicit entry wins.
//!
//! # Permission gating
//!
//! Today, [`AdminRegistry::apps`] passes every entry through for any staff
//! user — matching the current baseline behaviour. When `umbral-permissions`
//! lands (gap 33), add a `view_<table>` permission check per entry and
//! filter out models the viewer may not see.

use std::collections::{HashMap, HashSet};

use umbral_auth::AuthUser;

use crate::AdminModel;
use crate::api::labels::{model_label, model_label_singular, singularize_label};

/// One registered model entry: the display config plus metadata.
#[derive(Debug, Clone)]
pub struct AdminRegistration {
    /// The per-model admin configuration.
    pub model: AdminModel,
    /// The name of the plugin that registered this model
    /// (`Plugin::name()`).
    pub plugin: String,
    /// Human-readable label shown in the sidebar. Defaults to the model's
    /// display name as a plural in sentence case (`CouponCategory` is
    /// "Coupon categories"); `AdminModel::label(..)` overrides it.
    pub label: String,
    /// Lucide icon name shown in the sidebar. Defaults to `"table"`.
    pub icon: Option<String>,
}

/// One plugin's group in the sidebar tree.
#[derive(Debug, Clone)]
pub struct App {
    /// The plugin name used as the group header.
    pub plugin: String,
    /// Display label for the group: the plugin's own title
    /// ([`umbral::migrate::plugin_title`]), the same words the System plugins page uses.
    pub label: String,
    /// Models in this group, sorted by label.
    pub models: Vec<AdminRegistration>,
}

/// Central registry that maps `table_name → AdminRegistration`.
///
/// One instance lives inside [`crate::AdminPlugin`] and is Arc-shared
/// into every route handler via [`crate::AdminState`].
#[derive(Debug, Default, Clone)]
pub struct AdminRegistry {
    // table_name -> AdminRegistration
    entries: HashMap<String, AdminRegistration>,
}

impl AdminRegistry {
    /// Register an [`AdminModel`] under the given plugin name.
    ///
    /// If a model with the same table was already registered, the new
    /// registration wins (last-write-wins; a duplicate registration
    /// overwrites the earlier one).
    pub fn register(&mut self, plugin: &str, model: AdminModel) {
        if crate::discovery::is_trail_table(&model.table) {
            tracing::warn!(
                table = %model.table,
                "umbral-admin: this table is an audit trail, not a model the admin serves, so its \
                 registration is ignored. Staff read the audit log at System → Audit log and a \
                 record's changes in its History; nothing can edit or delete a trail through the \
                 admin."
            );
            return;
        }
        if crate::discovery::is_own_state_table(&model.table) {
            tracing::warn!(
                table = %model.table,
                "umbral-admin: this table holds the admin's own state (each person's theme, \
                 density, hidden columns and dashboard layout), not a model the admin serves, so \
                 its registration is ignored. People change those in the admin's own controls."
            );
            return;
        }
        let label = model.label.clone().unwrap_or_else(|| {
            // Default: title-case the table name (replace `_` with space).
            titlecase(&model.table)
        });
        let icon = model.icon.clone();
        let table = model.table.clone();
        self.entries.insert(
            table,
            AdminRegistration {
                model,
                plugin: plugin.to_string(),
                label,
                icon,
            },
        );
    }

    /// Build the sidebar tree for the given viewer.
    ///
    /// Walks the full model registry and synthesises a default
    /// [`AdminRegistration`] for every model not explicitly registered.
    /// Explicit registrations override the synthesised defaults (same
    /// table name = explicit wins).
    ///
    /// Ordering: plugins sorted alphabetically with the implicit `"app"`
    /// bucket rendered last; models within each group sorted by label.
    ///
    /// # Permission filtering
    ///
    /// When `viewer_codenames` is `Some(set)`, a model is included in the
    /// sidebar only if the set contains `"<plugin>.view_<table>"`. This
    /// mirrors the gate on the model's own list (`AdminPerms::can_view`).
    ///
    /// `None` means "no filtering" — used when `PermissionsPlugin` is not
    /// installed (staff-only baseline) or when the viewer is a superuser
    /// (who holds every permission implicitly). Both cases preserve the
    /// pre-#75 / pre-#83 behaviour: all models visible to every staff user.
    pub fn apps(&self, _viewer: &AuthUser, viewer_codenames: Option<&HashSet<String>>) -> Vec<App> {
        // Build the merged map: start with synthesised defaults for every
        // model in the global registry, then overlay explicit registrations.
        let mut merged: HashMap<String, AdminRegistration> = HashMap::new();
        // What each discovered model would be called with no explicit label, so
        // an explicit registration that sets none is named the same way.
        let mut defaults: HashMap<String, String> = HashMap::new();

        // Walk every plugin known to the migration registry.
        for plugin_name in umbral::migrate::registered_plugins() {
            for meta in umbral::migrate::models_for_plugin(&plugin_name) {
                if crate::discovery::is_unserved_table(&meta.table) {
                    continue;
                }
                let label = model_label(&meta.display);
                let icon = meta.icon.clone();
                let table = meta.table.clone();
                defaults.insert(table.clone(), label.clone());
                let reg = AdminRegistration {
                    model: AdminModel::new(&table),
                    plugin: plugin_name.clone(),
                    label,
                    icon: Some(icon),
                };
                merged.insert(table, reg);
            }
        }
        // Also pick up models registered via `.model::<T>()` (the implicit
        // `"app"` plugin). These land in `registered_models()` but may not
        // appear in `registered_plugins()` if `"app"` contributed zero models
        // via a Plugin impl.
        for meta in umbral::migrate::registered_models() {
            if !merged.contains_key(&meta.table)
                && !crate::discovery::is_unserved_table(&meta.table)
            {
                let label = model_label(&meta.display);
                let icon = meta.icon.clone();
                let table = meta.table.clone();
                defaults.insert(table.clone(), label.clone());
                let reg = AdminRegistration {
                    model: AdminModel::new(&table),
                    plugin: "app".to_string(),
                    label,
                    icon: Some(icon),
                };
                merged.insert(table, reg);
            }
        }
        // Overlay explicit registrations — they always win.
        for (table, explicit) in &self.entries {
            let mut reg = explicit.clone();
            // Registering a model to configure it is not naming it: with no
            // `label(..)` it is called what a discovered model is called.
            if explicit.model.label.is_none()
                && let Some(default) = defaults.get(table)
            {
                reg.label = default.clone();
            }
            merged.insert(table.clone(), reg);
        }

        // Permission gate — filter out models the viewer may not see.
        //
        // When `viewer_codenames` is `Some`, keep only entries whose
        // `"<plugin>.view_<table>"` codename is in the set. When `None`
        // (superuser / no PermissionsPlugin), every model passes through.
        let merged_filtered: Vec<AdminRegistration> = merged
            .into_values()
            .filter(|reg| match viewer_codenames {
                None => true,
                Some(codenames) => {
                    let required = format!("{}.view_{}", reg.plugin, reg.model.table);
                    codenames.contains(&required)
                }
            })
            .collect();

        // Group by plugin, sort, and produce the tree.
        let mut by_plugin: HashMap<String, Vec<AdminRegistration>> = HashMap::new();
        for reg in merged_filtered {
            by_plugin.entry(reg.plugin.clone()).or_default().push(reg);
        }
        let mut apps: Vec<App> = by_plugin
            .into_iter()
            .map(|(plugin, mut models)| {
                models.sort_by(|a, b| a.label.cmp(&b.label));
                let label = umbral::migrate::plugin_title(&plugin);
                App {
                    plugin,
                    label,
                    models,
                }
            })
            .collect();
        // Named plugins alphabetically first; the implicit "app" bucket last.
        apps.sort_by(|a, b| match (a.plugin.as_str(), b.plugin.as_str()) {
            ("app", "app") => std::cmp::Ordering::Equal,
            ("app", _) => std::cmp::Ordering::Greater,
            (_, "app") => std::cmp::Ordering::Less,
            _ => a.plugin.cmp(&b.plugin),
        });
        apps
    }

    /// Look up the registration for a table by name.
    ///
    /// This holds only the EXPLICIT registrations (the ones that customise a
    /// model). It is not a membership test: every discovered model is in the
    /// admin, see [`Self::apps`]. Use [`Self::label_for`] for a label.
    pub fn get(&self, table: &str) -> Option<&AdminRegistration> {
        self.entries.get(table)
    }

    /// The sidebar label of `meta`: an explicit registration's label, else the
    /// default [`Self::apps`] synthesises from the model's display name. The one
    /// place a label is decided, so no endpoint can name a model differently
    /// from the sidebar.
    pub(crate) fn label_for(&self, meta: &umbral::migrate::ModelMeta) -> String {
        match self.entries.get(&meta.table) {
            Some(reg) if reg.model.label.is_some() => reg.label.clone(),
            _ => model_label(&meta.display),
        }
    }

    /// What ONE record of `meta` is called ("User"), from the same registration as
    /// [`Self::label_for`], so the plural and the singular always come from one
    /// source: the developer's `label_singular(..)`; else the singular of the
    /// plural they declared with `label(..)` ("Users" is "User"); else the model's
    /// display name in sentence case. It is never derived from the table name.
    pub(crate) fn label_singular_for(&self, meta: &umbral::migrate::ModelMeta) -> String {
        let Some(reg) = self.entries.get(&meta.table) else {
            return model_label_singular(&meta.display);
        };
        if let Some(singular) = &reg.model.label_singular {
            return singular.clone();
        }
        if reg.model.label.is_some() {
            return singularize_label(&reg.label);
        }
        model_label_singular(&meta.display)
    }

    /// Iterate all registrations. Used when building the legacy
    /// `configs` slice that the existing routing code depends on.
    pub fn all(&self) -> impl Iterator<Item = &AdminRegistration> {
        self.entries.values()
    }
}

/// Titlecase a string: replace `_` with space, capitalise the first
/// character of each word (split on `_` and space).
fn titlecase(s: &str) -> String {
    if s.is_empty() {
        return String::new();
    }
    s.split('_')
        .map(|word| {
            let mut c = word.chars();
            match c.next() {
                None => String::new(),
                Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}
