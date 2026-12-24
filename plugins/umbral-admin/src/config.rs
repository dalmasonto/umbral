//! Per-model admin customization bundles.
//!
//! [`AdminModel`] is the admin's equivalent of `umbral_rest::ResourceConfig`.
//! One config per registered model. Build via [`AdminModel::new`] + chainable
//! methods, then register with [`crate::AdminPlugin::register`]:
//!
//! ```ignore
//! use umbral_admin::{AdminPlugin, AdminModel, Action};
//!
//! AdminPlugin::default()
//!     .register(
//!         AdminModel::new("post")
//!             .list_display(&["title", "author", "published_at"])
//!             .list_filter(&["published", "author"])
//!             .search_fields(&["title", "body"])
//!             .ordering(&["-published_at", "title"])
//!             .readonly_fields(&["created_at", "id"])
//!             .actions(vec![Action::delete_selected()]),
//!     )
//! ```

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use umbral::db::DbPool;

// =========================================================================
// Action result / invocation types
// =========================================================================

/// Severity level for toast notifications.
#[derive(Debug, Clone)]
pub enum ToastLevel {
    Info,
    Success,
    Warning,
    Error,
}

impl ToastLevel {
    pub fn as_str(&self) -> &'static str {
        match self {
            ToastLevel::Info => "info",
            ToastLevel::Success => "success",
            ToastLevel::Warning => "warning",
            ToastLevel::Error => "error",
        }
    }
}

/// The result an action handler returns to the admin runtime.
///
/// The action runner answers with one JSON object per variant (`POST
/// <base>/api/models/{table}/actions/{key}`):
/// - `Toast` → `{"kind": "toast", "level", "message"}`
/// - `RefreshTable` → `{"kind": "refresh"}`
/// - `OpenRecord` → `{"kind": "open_record", "table", "id"}` (the id is a string,
///   so any primary-key type works)
/// - `OpenSheet` → the same object; deprecated, see below
/// - `Download` → the bytes, as a `Content-Disposition: attachment` response
/// - `Redirect` → `{"kind": "redirect", "url"}`, only for a same-origin path
#[derive(Debug, Clone)]
pub enum ActionResult {
    Toast {
        message: String,
        level: ToastLevel,
    },
    RefreshTable,
    /// Open one record. The id is a string, so an integer, `String` or `Uuid`
    /// primary key all work.
    OpenRecord {
        table: String,
        id: String,
    },
    /// Open one record by an integer id.
    ///
    /// Deprecated: an `i64` cannot name a record of a model with a `String` or
    /// `Uuid` primary key, and umbral supports those. Use [`ActionResult::OpenRecord`];
    /// this variant keeps working and is answered exactly as before.
    #[deprecated(note = "use OpenRecord; i64 can't express String/UUID primary keys")]
    OpenSheet {
        table: String,
        id: i64,
    },
    Download {
        filename: String,
        content_type: String,
        bytes: Vec<u8>,
    },
    Redirect {
        url: String,
    },
}

/// Visual variant for an action button.
#[derive(Debug, Clone)]
pub enum ActionVariant {
    Default,
    Danger,
}

/// Which surfaces an action appears on.
#[derive(Debug, Clone, PartialEq)]
pub enum ActionScope {
    Row,
    Bulk,
    Both,
}

/// Context available to action handlers.
#[derive(Debug, Clone)]
pub struct ActionInvocation {
    /// Selected primary keys as raw strings (matches the model's actual PK
    /// type — i64, String, or Uuid — without forcing a parse to i64).
    pub ids: Vec<String>,
    /// Username of the currently-logged-in staff user.
    pub username: String,
    /// SQL table the action was invoked on.
    pub table: String,
    /// Ambient backend-aware pool — match on the `DbPool` variants
    /// (`Sqlite` / `Postgres`) for any escape-hatch raw SQL. New code
    /// should prefer the ORM (`Model::objects()` / `DynQuerySet`)
    /// instead of pulling the pool out at all.
    pub pool: DbPool,
}

/// Backwards-compatible context type used by phase 1/2 code paths.
#[derive(Debug, Clone)]
pub struct AdminContext {
    pub username: String,
    pub table: String,
}

pub(crate) type ActionFuture =
    Pin<Box<dyn Future<Output = Result<ActionResult, String>> + Send + 'static>>;

pub(crate) type ActionHandlerFn =
    Arc<dyn Fn(ActionInvocation) -> ActionFuture + Send + Sync + 'static>;

/// A row or bulk admin action.
///
/// Build with [`Action::new`]; chain `.danger()`, `.scope()`, `.confirm()`,
/// `.permission()` to configure. Use [`Action::delete_selected`] for the
/// built-in bulk-delete.
#[derive(Clone)]
pub struct Action {
    pub(crate) key: String,
    /// Display label shown in tooltips / overflow menus.
    pub(crate) label: String,
    /// Lucide icon name (e.g. "send", "trash-2").
    pub(crate) icon: String,
    pub(crate) variant: ActionVariant,
    pub(crate) scope: ActionScope,
    /// If `Some`, a confirm dialog is shown before firing.
    pub(crate) confirm: Option<String>,
    /// Permission codename to check. `None` = any staff user may invoke.
    /// When `Some(codename)`, the action handler only runs if the acting
    /// user holds that codename (directly or via group), or is a superuser.
    /// No-op when `umbral-permissions` is not installed (gaps2 #79).
    pub(crate) permission: Option<String>,
    pub(crate) handler: ActionHandlerFn,
}

impl std::fmt::Debug for Action {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Action")
            .field("key", &self.key)
            .field("label", &self.label)
            .field("icon", &self.icon)
            .finish()
    }
}

impl Action {
    /// Create a new action.
    ///
    /// `key` must be ASCII lowercase/digits/underscores/hyphens.
    pub fn new<F, Fut>(
        key: impl Into<String>,
        label: impl Into<String>,
        icon: impl Into<String>,
        f: F,
    ) -> Self
    where
        F: Fn(ActionInvocation) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<ActionResult, String>> + Send + 'static,
    {
        let key = key.into();
        assert!(
            !key.is_empty() && key.chars().all(is_action_key_char),
            "Action::new: key {key:?} must be ASCII [a-z0-9_-]"
        );
        Action {
            key,
            label: label.into(),
            icon: icon.into(),
            variant: ActionVariant::Default,
            scope: ActionScope::Both,
            confirm: None,
            permission: None,
            handler: Arc::new(move |inv| Box::pin(f(inv))),
        }
    }

    /// Mark this action as danger variant (red styling).
    pub fn danger(mut self) -> Self {
        self.variant = ActionVariant::Danger;
        self
    }

    /// Restrict this action to row-only or bulk-only scope.
    pub fn scope(mut self, scope: ActionScope) -> Self {
        self.scope = scope;
        self
    }

    /// Require a confirm dialog before firing. `message` is shown in the dialog.
    pub fn confirm(mut self, message: impl Into<String>) -> Self {
        self.confirm = Some(message.into());
        self
    }

    /// Require a permission codename before this action can run (gaps2 #79).
    ///
    /// When set, the admin checks that the acting user holds `codename`
    /// (directly or via a group) before invoking the handler. Superusers
    /// bypass the check. If `umbral-permissions` is not installed, the check
    /// is a no-op and any staff user can run the action.
    ///
    /// `codename` should be the full composite key your permissions plugin
    /// uses, e.g. `"blog.publish_post"`.
    pub fn permission(mut self, codename: impl Into<String>) -> Self {
        self.permission = Some(codename.into());
        self
    }

    /// Built-in bulk-delete. The built-in "Delete selected" action.
    pub fn delete_selected() -> Self {
        Self::new(
            "delete_selected",
            "Delete selected",
            "trash-2",
            |inv| async move {
                if inv.ids.is_empty() {
                    return Ok(ActionResult::Toast {
                        message: "No rows selected.".to_string(),
                        level: ToastLevel::Info,
                    });
                }
                let Some((_, meta)) = crate::discovery::find_model(&inv.table) else {
                    return Err(format!("unknown table `{}`", inv.table));
                };
                let pk_name = crate::discovery::pk_column(&meta)
                    .map(|c| c.name.clone())
                    .unwrap_or_else(|| "id".to_string());
                match umbral::orm::DynQuerySet::for_meta(&meta)
                    .filter_in_strings(&pk_name, &inv.ids)
                    .delete()
                    .await
                {
                    Ok(deleted) => Ok(ActionResult::Toast {
                        message: format!("Deleted {deleted} row(s)."),
                        level: ToastLevel::Success,
                    }),
                    Err(e) => {
                        tracing::error!(error = %e, "admin: delete_selected failed");
                        Err("database error during delete".to_string())
                    }
                }
            },
        )
        .danger()
        .scope(ActionScope::Bulk)
        .confirm("This will permanently delete the selected rows. Continue?")
    }

    /// Built-in "Restore selected" for soft-delete models (gaps2 #35).
    ///
    /// Clears `deleted_at` for the selected rows via
    /// [`DynQuerySet::restore`], moving them back out of the trash into
    /// the live changelist. Auto-injected for `soft_delete` models (see
    /// [`effective_actions`]); a non-soft-delete model never sees it.
    pub fn restore_selected() -> Self {
        Self::new(
            "restore_selected",
            "Restore selected",
            "archive-restore",
            |inv| async move {
                if inv.ids.is_empty() {
                    return Ok(ActionResult::Toast {
                        message: "No rows selected.".to_string(),
                        level: ToastLevel::Info,
                    });
                }
                let Some((_, meta)) = crate::discovery::find_model(&inv.table) else {
                    return Err(format!("unknown table `{}`", inv.table));
                };
                let pk_name = crate::discovery::pk_column(&meta)
                    .map(|c| c.name.clone())
                    .unwrap_or_else(|| "id".to_string());
                // `with_deleted()` so the PK filter can address the
                // trashed rows; `restore()` then clears `deleted_at`.
                match umbral::orm::DynQuerySet::for_meta(&meta)
                    .with_deleted()
                    .filter_in_strings(&pk_name, &inv.ids)
                    .restore()
                    .await
                {
                    Ok(restored) => Ok(ActionResult::Toast {
                        message: format!("Restored {restored} row(s)."),
                        level: ToastLevel::Success,
                    }),
                    Err(e) => {
                        tracing::error!(error = %e, "admin: restore_selected failed");
                        Err("database error during restore".to_string())
                    }
                }
            },
        )
        .scope(ActionScope::Bulk)
    }

    /// Built-in "Delete permanently" for soft-delete models (gaps2 #35).
    ///
    /// Issues a real `DELETE` via [`DynQuerySet::hard_delete`], bypassing
    /// the soft-delete stamp so the row leaves the table entirely (gone
    /// even from `with_deleted()`). Behind a confirm interstitial.
    /// Auto-injected for `soft_delete` models; a non-soft-delete model
    /// never sees it (its `delete_selected` already deletes for real).
    pub fn delete_permanently() -> Self {
        Self::new(
            "delete_permanently",
            "Delete permanently",
            "trash-2",
            |inv| async move {
                if inv.ids.is_empty() {
                    return Ok(ActionResult::Toast {
                        message: "No rows selected.".to_string(),
                        level: ToastLevel::Info,
                    });
                }
                let Some((_, meta)) = crate::discovery::find_model(&inv.table) else {
                    return Err(format!("unknown table `{}`", inv.table));
                };
                let pk_name = crate::discovery::pk_column(&meta)
                    .map(|c| c.name.clone())
                    .unwrap_or_else(|| "id".to_string());
                match umbral::orm::DynQuerySet::for_meta(&meta)
                    .hard_delete()
                    .with_deleted()
                    .filter_in_strings(&pk_name, &inv.ids)
                    .delete()
                    .await
                {
                    Ok(deleted) => Ok(ActionResult::Toast {
                        message: format!("Permanently deleted {deleted} row(s)."),
                        level: ToastLevel::Success,
                    }),
                    Err(e) => {
                        tracing::error!(error = %e, "admin: delete_permanently failed");
                        Err("database error during permanent delete".to_string())
                    }
                }
            },
        )
        .danger()
        .scope(ActionScope::Bulk)
        .confirm(
            "This will PERMANENTLY delete the selected rows. They cannot be restored. Continue?",
        )
    }

    /// The action key (URL-safe identifier).
    pub fn key(&self) -> &str {
        &self.key
    }
}

/// Compute the effective bulk-action set for a changelist render or
/// action dispatch (gaps2 #35).
///
/// For a soft-delete model, the admin auto-injects the trash workflow
/// actions on top of whatever the developer configured:
///   - In the LIVE view (`trash == false`): nothing extra — the
///     developer's `delete_selected` already soft-deletes (moves rows
///     to trash) because `DynQuerySet::delete` honours `soft_delete`.
///   - In the TRASH view (`trash == true`): the per-row edit/delete
///     affordances don't apply, so we surface **Restore selected** and
///     **Delete permanently** instead. The developer's own actions are
///     dropped in trash view to keep the action set unambiguous.
///
/// A non-soft-delete model returns its configured actions unchanged, so
/// existing installs see zero behavioural difference.
pub(crate) fn effective_actions(
    configured: &[Action],
    soft_delete: bool,
    trash: bool,
) -> Vec<Action> {
    if !soft_delete {
        return configured.to_vec();
    }
    if trash {
        vec![Action::restore_selected(), Action::delete_permanently()]
    } else {
        configured.to_vec()
    }
}

/// Resolve the dispatchable action set for `table` (gaps2 #35).
///
/// The developer's configured actions, plus — for a `soft_delete`
/// model — the built-in trash actions (`restore_selected`,
/// `delete_permanently`). The built-ins are appended only when not
/// already present so a developer who lists them explicitly doesn't get
/// duplicates. A non-soft-delete model returns its configured set
/// verbatim.
pub(crate) fn resolve_actions(
    cfg: Option<&AdminConfig>,
    table: &str,
) -> Vec<crate::config::Action> {
    let mut actions: Vec<crate::config::Action> =
        cfg.map(|c| c.actions.clone()).unwrap_or_default();
    let soft_delete = crate::discovery::find_model(table)
        .map(|(_, meta)| meta.soft_delete)
        .unwrap_or(false);
    if soft_delete {
        for builtin in [
            crate::config::Action::restore_selected(),
            crate::config::Action::delete_permanently(),
        ] {
            if !actions.iter().any(|a| a.key() == builtin.key()) {
                actions.push(builtin);
            }
        }
    }
    actions
}

fn is_action_key_char(c: char) -> bool {
    c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_'
}

// =========================================================================
// InlineModel (phase 2 stub)
// =========================================================================

/// How an inline's children are laid out on the parent change form.
///
/// `Tabular` (the default) renders the children as a `<table>` — one
/// column per displayed field, one row per child, a tabular layout.
/// `Stacked` renders each child as a vertical sub-form, a stacked
/// layout, which reads better when a child has many fields.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum InlineKind {
    /// Children as table rows (default).
    #[default]
    Tabular,
    /// Each child as a vertical sub-form.
    Stacked,
}

impl InlineKind {
    /// The lowercase template tag (`"tabular"` / `"stacked"`) the form
    /// template branches on.
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            InlineKind::Tabular => "tabular",
            InlineKind::Stacked => "stacked",
        }
    }
}

/// Data shape for a related-model inline editor.
///
/// Declare it on a parent [`AdminModel`] via [`AdminModel::inlines`] to
/// edit a child model's reverse-FK rows right on the parent's change
/// form — add new children, edit existing ones, and delete them, all
/// saved **atomically** with the parent (one transaction; any child
/// failure rolls the whole save back).
///
/// The minimal form — `InlineModel { model, fk_field, list_display }` —
/// still constructs because the remaining fields carry [`Default`]
/// values (`kind: Tabular`, `extra: 1`, `can_delete: true`,
/// `readonly_fields: []`). Prefer the [`InlineModel::new`] constructor
/// for the common case.
#[derive(Debug, Clone)]
pub struct InlineModel {
    /// Child SQL table name (the model whose rows are edited inline).
    pub model: String,
    /// FK column on the child that points back at the parent table.
    pub fk_field: String,
    /// Child columns to surface as editable fields / table columns.
    pub list_display: Vec<String>,
    /// Tabular (default) vs stacked layout.
    pub kind: InlineKind,
    /// Number of blank "add a child" rows to render (default 1).
    pub extra: usize,
    /// Whether each child row carries a DELETE checkbox (default true).
    pub can_delete: bool,
    /// Child columns rendered read-only (never written back).
    pub readonly_fields: Vec<String>,
}

impl Default for InlineModel {
    fn default() -> Self {
        Self {
            model: String::new(),
            fk_field: String::new(),
            list_display: Vec::new(),
            kind: InlineKind::Tabular,
            extra: 1,
            can_delete: true,
            readonly_fields: Vec::new(),
        }
    }
}

impl InlineModel {
    /// Build an inline for `model` (the child table) whose `fk_field`
    /// column points back at the parent, surfacing `list_display` as
    /// the editable columns. Other knobs default
    /// (`Tabular` / `extra = 1` / `can_delete = true`).
    pub fn new(
        model: impl Into<String>,
        fk_field: impl Into<String>,
        list_display: &[&str],
    ) -> Self {
        Self {
            model: model.into(),
            fk_field: fk_field.into(),
            list_display: list_display.iter().map(|s| s.to_string()).collect(),
            ..Default::default()
        }
    }

    /// Set the layout (tabular vs stacked). Chainable.
    pub fn kind(mut self, kind: InlineKind) -> Self {
        self.kind = kind;
        self
    }

    /// Set how many blank add-rows to render. Chainable.
    pub fn extra(mut self, extra: usize) -> Self {
        self.extra = extra;
        self
    }

    /// Toggle the per-row DELETE checkbox. Chainable.
    pub fn can_delete(mut self, can_delete: bool) -> Self {
        self.can_delete = can_delete;
        self
    }

    /// Mark child columns read-only on the inline. Chainable.
    pub fn readonly_fields(mut self, fields: &[&str]) -> Self {
        self.readonly_fields = fields.iter().map(|s| s.to_string()).collect();
        self
    }
}

// =========================================================================
// Semantic badges (gaps8 #27)
// =========================================================================

/// Fixed semantic tone vocabulary for admin status badges (gaps8 #27).
///
/// Bound to theme-aware semantic tokens rather than raw hex colors so every
/// badge preserves WCAG-AA contrast across Light, Dark, and custom customer
/// themes with zero manual overrides.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Tone {
    Primary,
    Success,
    Warning,
    Info,
    Destructive,
    Accent,
    Muted,
}

impl Tone {
    /// Parse a tone name string (case-insensitive), matching `#[derive(Choices)]`
    /// `tone = "..."` metadata.
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "primary" => Some(Self::Primary),
            "success" => Some(Self::Success),
            "warning" => Some(Self::Warning),
            "info" => Some(Self::Info),
            "destructive" => Some(Self::Destructive),
            "accent" => Some(Self::Accent),
            "muted" => Some(Self::Muted),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Primary => "primary",
            Self::Success => "success",
            Self::Warning => "warning",
            Self::Info => "info",
            Self::Destructive => "destructive",
            Self::Accent => "accent",
            Self::Muted => "muted",
        }
    }

    /// Theme-aware Tailwind/token CSS classes for a semantic pill badge.
    pub fn css_classes(self) -> &'static str {
        match self {
            Self::Primary => "bg-primary-container/15 text-primary border border-primary/25",
            Self::Success => {
                "bg-emerald-500/15 text-emerald-700 dark:text-emerald-300 border border-emerald-500/30"
            }
            Self::Warning => {
                "bg-amber-500/15 text-amber-800 dark:text-amber-300 border border-amber-500/30"
            }
            Self::Info => "bg-sky-500/15 text-sky-700 dark:text-sky-300 border border-sky-500/30",
            Self::Destructive => "bg-error/15 text-error border border-error/30",
            Self::Accent => {
                "bg-violet-500/15 text-violet-700 dark:text-violet-300 border border-violet-500/30"
            }
            Self::Muted => {
                "bg-surface-container-highest text-on-surface-variant border border-outline-variant"
            }
        }
    }
}

/// Visual rendering spec for one badge value (label + semantic tone + optional
/// Lucide icon name).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct BadgeSpec {
    pub label: String,
    pub tone: Tone,
    pub icon: Option<String>,
}

/// Per-field mapping from raw DB string values (e.g. `"active"`, `"true"`,
/// `"false"`) to [`BadgeSpec`]s (gaps8 #27). Attach to an [`AdminModel`] via
/// [`AdminModel::field_badge`].
#[derive(Debug, Clone, Default)]
pub struct BadgeMap {
    entries: std::collections::HashMap<String, BadgeSpec>,
}

impl BadgeMap {
    /// Start an empty value → badge map.
    pub fn new() -> Self {
        Self::default()
    }

    /// Shorthand starter for boolean columns — chain `.when_true(...)` and
    /// `.when_false(...)`.
    pub fn bool() -> Self {
        Self::default()
    }

    /// Register a badge for an exact raw string value.
    pub fn when(
        mut self,
        raw_value: impl Into<String>,
        label: impl Into<String>,
        tone: Tone,
        icon: Option<&str>,
    ) -> Self {
        self.entries.insert(
            raw_value.into(),
            BadgeSpec {
                label: label.into(),
                tone,
                icon: icon.filter(|s| !s.is_empty()).map(str::to_string),
            },
        );
        self
    }

    /// Register the badge rendered when a boolean field is truthy (`"true"` / `"1"`).
    pub fn when_true(self, label: impl Into<String>, tone: Tone, icon: &str) -> Self {
        let label = label.into();
        let icon_opt = (!icon.is_empty()).then_some(icon);
        self.when("true", label.clone(), tone, icon_opt)
            .when("1", label, tone, icon_opt)
    }

    /// Register the badge rendered when a boolean field is falsy (`"false"` / `"0"`).
    pub fn when_false(self, label: impl Into<String>, tone: Tone, icon: &str) -> Self {
        let label = label.into();
        let icon_opt = (!icon.is_empty()).then_some(icon);
        self.when("false", label.clone(), tone, icon_opt)
            .when("0", label, tone, icon_opt)
    }

    /// Look up the badge spec for one raw cell value.
    pub fn resolve(&self, raw_value: &str) -> Option<&BadgeSpec> {
        self.entries.get(raw_value)
    }

    pub fn entries(&self) -> &std::collections::HashMap<String, BadgeSpec> {
        &self.entries
    }
}

/// Build the merged template-facing `field_badges` JSON map for one model
/// (`col_name -> raw_value -> { label, tone, icon, classes }`), combining
/// `#[derive(Choices)]` `ModelMeta::choice_badges` with any runtime overrides
/// declared via `AdminModel::field_badge(...)` (gaps8 #27).
pub(crate) fn build_field_badges_json(
    model: &umbral::migrate::ModelMeta,
    cfg: Option<&AdminConfig>,
) -> serde_json::Value {
    let mut by_col: serde_json::Map<String, serde_json::Value> = serde_json::Map::new();

    // 1. Model-level `#[derive(Choices)]` tones/icons.
    for (col_name, tones, icons) in &model.choice_badges {
        let Some(col) = model.fields.iter().find(|c| &c.name == col_name) else {
            continue;
        };
        let mut val_map = serde_json::Map::new();
        for (i, raw_val) in col.choices.iter().enumerate() {
            let tone_str = tones.get(i).map(String::as_str).unwrap_or("");
            let icon_str = icons.get(i).map(String::as_str).unwrap_or("");
            if tone_str.is_empty() && icon_str.is_empty() {
                continue;
            }
            let tone = Tone::parse(tone_str).unwrap_or(Tone::Muted);
            let label = col
                .choice_labels
                .get(i)
                .cloned()
                .unwrap_or_else(|| raw_val.clone());
            val_map.insert(
                raw_val.clone(),
                serde_json::json!({
                    "label": label,
                    "tone": tone.as_str(),
                    "icon": if icon_str.is_empty() { serde_json::Value::Null } else { serde_json::json!(icon_str) },
                    "classes": tone.css_classes(),
                }),
            );
        }
        if !val_map.is_empty() {
            by_col.insert(col_name.clone(), serde_json::Value::Object(val_map));
        }
    }

    // 2. Runtime `AdminModel::field_badge(...)` overrides (win per value).
    if let Some(cfg) = cfg {
        for (col_name, badge_map) in &cfg.field_badges {
            let entry = by_col
                .entry(col_name.clone())
                .or_insert_with(|| serde_json::Value::Object(serde_json::Map::new()));
            if let Some(val_map) = entry.as_object_mut() {
                for (raw_val, spec) in badge_map.entries() {
                    val_map.insert(
                        raw_val.clone(),
                        serde_json::json!({
                            "label": spec.label,
                            "tone": spec.tone.as_str(),
                            "icon": spec.icon,
                            "classes": spec.tone.css_classes(),
                        }),
                    );
                }
            }
        }
    }

    serde_json::Value::Object(by_col)
}

// =========================================================================
// AdminModel
// =========================================================================

/// Per-model admin customization. Build via [`Self::new`] + chainable methods.
#[derive(Clone, Debug)]
pub struct AdminModel {
    pub(crate) table: String,
    pub(crate) list_display: Vec<String>,
    pub(crate) list_filter: Vec<String>,
    pub(crate) search_fields: Vec<String>,
    pub(crate) ordering: Vec<String>,
    pub(crate) actions: Vec<Action>,
    pub(crate) readonly_fields: Vec<String>,
    pub(crate) list_per_page: usize,
    pub(crate) inlines: Vec<InlineModel>,
    pub(crate) label: Option<String>,
    /// What ONE record is called ("User"), when the developer says so. See [`AdminModel::label_singular`].
    pub(crate) label_singular: Option<String>,
    pub(crate) icon: Option<String>,
    /// Fields that support double-click inline edit in the DataTable.
    pub(crate) inline_edit_fields: Vec<String>,
    /// Optional per-column CSS widths rendered as `<col style="width: ...">`.
    /// Each entry is `(column_name, css_width)` e.g. `("title", "40%")`.
    pub(crate) column_widths: Vec<(String, String)>,
    /// When set, this column carries an argon2 password hash and should
    /// never be rendered as a plain input. The admin will:
    /// - Hide the column on edit forms (implicitly noform for the column).
    /// - Show a "Change password" button on the edit sheet that opens
    ///   a dedicated dialog.
    /// - On create forms, render a "Password" + "Confirm password" pair
    ///   that hashes the value on save.
    pub(crate) password_field: Option<String>,
    /// Per-field semantic badge overrides (gaps8 #27).
    pub(crate) field_badges: std::collections::HashMap<String, BadgeMap>,
    /// What each file or image field accepts (`file_field(..)`).
    pub(crate) file_fields: std::collections::HashMap<String, FileOptions>,
}

/// What one file or image field accepts: the largest upload and the types let
/// through. Anything left unset keeps its default (10 MiB; for an image field the
/// image types, for a file field anything).
///
/// ```ignore
/// AdminModel::new("profile").file_field(
///     "avatar",
///     FileOptions::new().max_size(2 * 1024 * 1024).accept(&["image/png", "image/jpeg"]),
/// )
/// ```
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FileOptions {
    pub(crate) max_size: Option<u64>,
    pub(crate) accept: Option<Vec<String>>,
}

impl FileOptions {
    /// Defaults for everything; chain the setters below.
    pub fn new() -> Self {
        Self::default()
    }

    /// The largest upload, in bytes.
    pub fn max_size(mut self, bytes: u64) -> Self {
        self.max_size = Some(bytes);
        self
    }

    /// The MIME types let through: exact (`image/png`) or a family
    /// (`image/*`). An empty list accepts anything.
    pub fn accept(mut self, types: &[&str]) -> Self {
        self.accept = Some(types.iter().map(|t| (*t).to_string()).collect());
        self
    }
}

/// Names of sensitive columns that are always read-only by default.
/// Any column whose name matches one of these patterns is added to
/// `readonly_fields` automatically even if not explicitly listed.
/// Pattern: exact match OR prefix match for `secret`.
pub(crate) fn is_sensitive_column(name: &str) -> bool {
    matches!(name, "password_hash" | "password" | "salt") || name.starts_with("secret")
}

impl AdminModel {
    pub fn new(table: impl Into<String>) -> Self {
        Self {
            table: table.into(),
            list_display: Vec::new(),
            list_filter: Vec::new(),
            search_fields: Vec::new(),
            ordering: Vec::new(),
            actions: Vec::new(),
            readonly_fields: Vec::new(),
            list_per_page: 25,
            inlines: Vec::new(),
            label: None,
            label_singular: None,
            icon: None,
            inline_edit_fields: Vec::new(),
            column_widths: Vec::new(),
            password_field: None,
            field_badges: std::collections::HashMap::new(),
            file_fields: std::collections::HashMap::new(),
        }
    }

    /// Set the limits of one file or image field: the largest upload and the
    /// types let through. The single-page admin enforces them on a record's
    /// `POST` and `PATCH` and reports them in the schema, so a form can say them
    /// before anything is sent.
    pub fn file_field(mut self, field: impl Into<String>, options: FileOptions) -> Self {
        self.file_fields.insert(field.into(), options);
        self
    }

    /// The options set for `field` with [`AdminModel::file_field`], if any.
    pub(crate) fn file_options(&self, field: &str) -> Option<&FileOptions> {
        self.file_fields.get(field)
    }

    /// Attach a semantic badge map to `field` (for booleans, status strings,
    /// or overriding `#[derive(Choices)]` tones/icons, gaps8 #27).
    pub fn field_badge(mut self, field: impl Into<String>, map: BadgeMap) -> Self {
        self.field_badges.insert(field.into(), map);
        self
    }

    /// Inspect configured per-field badge overrides.
    pub fn get_field_badges(&self) -> &std::collections::HashMap<String, BadgeMap> {
        &self.field_badges
    }

    pub fn list_display(mut self, fields: &[&str]) -> Self {
        self.list_display = fields.iter().map(|s| s.to_string()).collect();
        self
    }

    pub fn list_filter(mut self, fields: &[&str]) -> Self {
        self.list_filter = fields.iter().map(|s| s.to_string()).collect();
        self
    }

    pub fn search_fields(mut self, fields: &[&str]) -> Self {
        self.search_fields = fields.iter().map(|s| s.to_string()).collect();
        self
    }

    pub fn ordering(mut self, fields: &[&str]) -> Self {
        self.ordering = fields.iter().map(|s| s.to_string()).collect();
        self
    }

    pub fn actions(mut self, actions: Vec<Action>) -> Self {
        self.actions = actions;
        self
    }

    pub fn readonly_fields(mut self, fields: &[&str]) -> Self {
        self.readonly_fields = fields.iter().map(|s| s.to_string()).collect();
        self
    }

    /// Set per-column CSS widths for the DataTable `<colgroup>`.
    ///
    /// Each entry is `(column_name, css_width)`.  The width is rendered as
    /// `<col style="width: {css_width}">` so you can use any valid CSS value:
    /// `"40%"`, `"120px"`, `"10rem"`, etc.
    ///
    /// # Example
    /// ```rust,ignore
    /// AdminModel::new("post")
    ///     .column_widths(&[("title", "40%"), ("author", "120px")])
    /// ```
    pub fn column_widths(mut self, widths: &[(&str, &str)]) -> Self {
        self.column_widths = widths
            .iter()
            .map(|(col, w)| (col.to_string(), w.to_string()))
            .collect();
        self
    }

    /// Return the merged readonly set: explicit `readonly_fields` plus any
    /// columns whose names match the built-in sensitive defaults
    /// (`password_hash`, `password`, `salt`, `secret*`).
    pub fn effective_readonly_fields<'a>(&'a self, all_columns: &[&'a str]) -> Vec<&'a str> {
        let mut set: std::collections::HashSet<&str> =
            self.readonly_fields.iter().map(|s| s.as_str()).collect();
        for col in all_columns {
            if is_sensitive_column(col) {
                set.insert(col);
            }
        }
        set.into_iter().collect()
    }

    pub fn list_per_page(mut self, n: usize) -> Self {
        self.list_per_page = n;
        self
    }

    pub fn inlines(mut self, inlines: Vec<InlineModel>) -> Self {
        self.inlines = inlines;
        self
    }

    /// What the sidebar and the model's pages call the model, in the plural
    /// ("Users"). Without [`Self::label_singular`], one record of it is called the
    /// singular of this word ("User"), so the two cannot disagree.
    pub fn label(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }

    /// What ONE record is called ("User"): the "New user" button, "Created the
    /// user.", "Delete the user". Optional: with only [`Self::label`] set it is that
    /// plural's singular, and with neither it is the model's display name.
    pub fn label_singular(mut self, label: impl Into<String>) -> Self {
        self.label_singular = Some(label.into());
        self
    }

    pub fn icon(mut self, icon: impl Into<String>) -> Self {
        self.icon = Some(icon.into());
        self
    }

    /// Enable double-click inline cell edit for these columns in the DataTable.
    pub fn inline_edit_fields(mut self, fields: &[&str]) -> Self {
        self.inline_edit_fields = fields.iter().map(|s| s.to_string()).collect();
        self
    }

    /// Mark `column` as carrying an argon2 password hash.
    ///
    /// The admin will never render this column as a plain text input.
    /// Instead:
    /// - Create forms receive a "Password" + "Confirm password" pair that
    ///   hashes the value before writing.
    /// - Edit forms show a "Change password" button that opens a dedicated
    ///   dialog (separate request).
    ///
    /// Set this on `AuthUser` or any model that carries a password column:
    ///
    /// ```ignore
    /// AdminModel::new("auth_user").password_field("password_hash")
    /// ```
    pub fn password_field(mut self, column: impl Into<String>) -> Self {
        self.password_field = Some(column.into());
        self
    }

    pub fn table(&self) -> &str {
        &self.table
    }

    pub fn get_list_per_page(&self) -> usize {
        self.list_per_page
    }

    /// Expose `column_widths` as a slice for use in templates and tests.
    pub fn get_column_widths(&self) -> &[(String, String)] {
        &self.column_widths
    }
}

// =========================================================================
// Backwards-compat alias
// =========================================================================

pub type AdminConfig = AdminModel;
