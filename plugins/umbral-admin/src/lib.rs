//! umbral-admin — the admin for umbral models: a single-page app over a JSON Data API.
//!
//! Register the [`AdminPlugin`] on `App::builder()` and every model the migration registry
//! knows about is browsable, editable and searchable by staff:
//!
//! - **the Data API**, under `<base>/api/` (records, schema, audit, search, the dashboard,
//!   system screens). It is the one surface the admin's own UI talks to, and a script or any
//!   other client can use it the same way;
//! - **the single-page admin** (React, built from `ui/` and embedded in the binary), served by
//!   [`AdminPlugin`] itself, with no static-file setup;
//! - **permanent redirects** from the old server-rendered admin's URLs (`<base>/<table>/…`,
//!   `<base>/custom-views/<path>/`) to the page that replaced them.
//!
//! ## Customizing per-model display
//!
//! Register an [`AdminModel`] for a model to control list columns, filter
//! facets, search, ordering, bulk actions, and readonly fields. See
//! [`AdminPlugin::register`] and the [`config`] module.
//!
//! ## Auth
//!
//! Every API route requires a session-backed staff user: without one it answers `401` in the
//! API's error envelope, which names the login screen. `POST <base>/api/login` verifies
//! credentials via [`umbral_auth::authenticate`] and creates a session via
//! [`umbral_sessions::login`]; the single-page admin's login screen is the client for it.
//!
//! ## What an input is
//!
//! The schema endpoint tells a client how to draw each field (its `editor` kind), decided from
//! the field's `SqlType` and flags, so the rules live in one place on the server.

#![allow(clippy::result_large_err)] // rich error enums; boxing every Result would be a wide API change

pub mod config;
pub mod defaults;
pub mod models;
pub mod registry;
mod views;
pub mod widgets;

mod api;
pub mod branding;
mod dashboard;
mod discovery;
mod error;
mod inlines;
mod legacy_redirect;
mod pagination;
mod permcheck;
mod rows;
mod spa;
mod urls;
mod util;
mod view;
mod write;
mod write_scope;

pub mod files;

pub(crate) use error::AdminError;
pub use files::{file_descriptor, resolve_preview_kind};

pub use branding::{
    AdminBranding, avatar_monogram, avatar_tint_class, resolve_user_avatars, sanitize_avatar_url,
};
pub use config::{
    Action, ActionInvocation, ActionResult, ActionScope, ActionVariant, AdminConfig, AdminContext,
    AdminModel, BadgeMap, BadgeSpec, FileOptions, InlineKind, InlineModel, ToastLevel, Tone,
};
pub use defaults::DefaultWidget;
pub use registry::{AdminRegistration, AdminRegistry, App as AdminApp};
// The states and status lines the default widgets use. Their own `use` line, not part of the
// long `widgets` list above, so it never collides with another change to that list.
pub use widgets::{CardState, StatusTone, WidgetStatus};
// The two builtin dashboard widgets — `Models by Plugin` (bar)
// and `Recent Signups` (feed). Used to be auto-prepended to the
// catalog; now exposed as public functions so the caller can
// register them at the position they want and resize via
// `.with_span(cols, rows)`. See `AdminPlugin::register_widget`
// for the wiring shape.
//
// Deprecated since 0.0.14 in favour of `defaults::models_by_plugin` and `defaults::recent_signups`
// (the dashboard now shows both on its own). Re-exported until they are removed, so the `use` itself
// must not warn.
#[allow(deprecated)]
pub use dashboard::{builtin_recent_users_widget, builtin_total_models_widget};
pub use permcheck::SUPERUSER_ONLY_PERMISSION;
pub use views::AdminView;

/// The configured admin base path (default `"/admin"`), without trailing slash.
///
/// To link INTO the admin use [`admin_model_url`] and [`admin_view_url`], which also know
/// where the single-page admin is mounted under it.
pub fn admin_base_path() -> String {
    branding::current().base_path
}
pub use urls::{admin_model_url, admin_system_url, admin_view_url};

/// The dashboard builder methods deprecated in 0.0.14 stay deprecated: calling one under
/// `#![deny(deprecated)]` must not compile. The first block is the control, so a typo in the
/// crate path cannot make the `compile_fail` blocks pass for the wrong reason.
///
/// ```
/// let _ = umbral_admin::AdminPlugin::default().restore_last_path(false);
/// ```
///
/// ```compile_fail
/// #![deny(deprecated)]
/// let _ = umbral_admin::AdminPlugin::default().dashboard_models_hidden();
/// ```
///
/// ```compile_fail
/// #![deny(deprecated)]
/// let _ = umbral_admin::AdminPlugin::default().dashboard_models_only(&["order"]);
/// ```
///
/// ```compile_fail
/// #![deny(deprecated)]
/// let _ = umbral_admin::AdminPlugin::default().dashboard_models_all();
/// ```
///
/// ```compile_fail
/// #![deny(deprecated)]
/// let _ = umbral_admin::AdminPlugin::default().dashboard_models_title("Data");
/// ```
///
/// ```compile_fail
/// #![deny(deprecated)]
/// let _ = umbral_admin::AdminPlugin::default().dashboard_models_subtitle("Tables");
/// ```
///
/// ```compile_fail
/// #![deny(deprecated)]
/// let _ = umbral_admin::AdminPlugin::default().restore_last_path(false);
/// ```
#[cfg(doctest)]
struct DeprecatedDashboardBuilders;
pub use widgets::{
    BarPayload, CardPayload, CatalogEntry, CatalogSection, ChartPoint, ColumnKind, DonutPayload,
    DonutSlice, FeedItem, FeedPayload, FilterOption, FilterSpec, HeatmapCell, HeatmapPayload,
    HeatmapRow, KpiPayload, LinePayload, ProgressItem, ProgressPayload, RadialPayload, RadialTrack,
    Series, Span, TableColumn, TablePayload, Widget, WidgetDataFn, WidgetFilter, WidgetFilterKind,
    WidgetInstance, WidgetKind, WidgetParams, WidgetPayload, WidgetSection, format_thousands,
    humanize_number,
};

use std::sync::Arc;

use umbral::prelude::*;

// =========================================================================
// Plugin struct
// =========================================================================

/// The plugin. Mounts every admin route under `/admin`.
///
/// Use [`AdminPlugin::register`] to attach an [`AdminModel`] before
/// passing the plugin to `App::builder().plugin(...)`.
///
/// ```ignore
/// use umbral_admin::{AdminPlugin, AdminModel, Action};
///
/// let admin = AdminPlugin::default()
///     .register(
///         AdminModel::new("post")
///             .list_display(&["title", "author", "published_at"])
///             .list_filter(&["published"])
///             .search_fields(&["title", "body"])
///             .ordering(&["-published_at"])
///             .readonly_fields(&["created_at"])
///             .actions(vec![Action::delete_selected()]),
///     );
///
/// App::builder()
///     .plugin(AuthPlugin::default())
///     .plugin(admin)
///     .build()?;
/// ```
/// **Deprecated since 0.0.14, and unused.** It configured the template dashboard's
/// "Models" cards section, which is removed; nothing reads it now.
///
/// How the dashboard rendered its "Models" cards section.
///
/// [`Self::All`] gave every registered model a card.
/// This works for a 5-20 model app but turns into a wall of 200
/// cards on a real-world enterprise install. Use [`Self::Only`]
/// to pick a curated subset, or [`Self::Hidden`] to drop the
/// section entirely (e.g. when the operator's primary view is
/// purely widget-driven).
#[deprecated(
    since = "0.0.14",
    note = "it configured the template dashboard, which is removed; nothing reads it"
)]
#[derive(Debug, Clone)]
pub enum DashboardModelsConfig {
    /// Show a card for every registered model.
    All,
    /// Hide the section entirely. The dashboard becomes:
    /// greeting → quick stats → widgets, no model grid.
    Hidden,
    /// Show only these tables, in the given order. Unknown
    /// table names are dropped silently (typo-safe; if a
    /// plugin you reference is unregistered the rest still
    /// render).
    Only(Vec<String>),
}

#[derive(Debug, Clone)]
pub struct AdminPlugin {
    registry: AdminRegistry,
    widget_catalog: Vec<Widget>,
    /// Explicit named sections (each with title + subtitle + widget
    /// list). Empty by default — back-compat for apps that only use
    /// the legacy `register_widget` call. When non-empty, the
    /// dashboard renders these sections first; any widgets in
    /// `widget_catalog` get an implicit final "Widgets" section.
    dashboard_sections: Vec<WidgetSection>,
    /// The default widgets (the "At a glance" section). `None`, the usual case, is the
    /// standard set ([`defaults::all`]); `Some(list)` is exactly that list, so an empty list is
    /// none of them. See [`AdminPlugin::default_widgets`].
    default_widgets: Option<Vec<DefaultWidget>>,
    branding: branding::AdminBranding,
    /// Gap 107: base URL prefix for every admin route. Default
    /// `/admin`. Override with `AdminPlugin::default().at("/myadmin")`.
    /// Always normalised to one leading slash, no trailing slash.
    base_path: String,
    /// Developer-registered custom views (widget pages at arbitrary paths).
    custom_views: Vec<AdminView>,
}

impl Default for AdminPlugin {
    fn default() -> Self {
        Self {
            registry: AdminRegistry::default(),
            widget_catalog: Vec::new(),
            dashboard_sections: Vec::new(),
            default_widgets: None,
            branding: branding::AdminBranding::default(),
            base_path: "/admin".to_string(),
            custom_views: Vec::new(),
        }
    }
}

impl AdminPlugin {
    /// Register an [`AdminModel`] for one model. Chainable.
    ///
    /// If two configs are registered for the same table the last one wins
    /// (a duplicate registration overwrites the earlier one).
    ///
    /// The plugin name defaults to `"admin"` for models registered before
    /// the plugin is installed into the app. From M7+ plugins will pass
    /// their own name via `Plugin::admin_register` on the registry.
    pub fn register(mut self, model: AdminModel) -> Self {
        self.registry.register("admin", model);
        self
    }

    /// Register many [`AdminModel`]s at once — the batch form of
    /// [`register`](Self::register). Lets each plugin export a
    /// `Vec<AdminModel>` (its admin surface, declared next to its models)
    /// and the app register them in one call instead of a `.register(...)`
    /// per model in `main.rs`.
    ///
    /// ```ignore
    /// // plugins/blog/src/lib.rs
    /// pub fn admin_models() -> Vec<umbral_admin::AdminModel> {
    ///     vec![post_admin(), comment_admin(), tag_admin()]
    /// }
    ///
    /// // main.rs
    /// AdminPlugin::default().register_many(blog::admin_models())
    /// ```
    pub fn register_many(mut self, models: impl IntoIterator<Item = AdminModel>) -> Self {
        for model in models {
            self = self.register(model);
        }
        self
    }

    /// Register an [`AdminModel`] for a specific plugin name.
    ///
    /// This is the method the `Plugin::routes` / `on_ready` pathway uses
    /// when a plugin contributes its own admin registrations. The sidebar
    /// groups models by the `plugin_name` supplied here.
    pub fn register_for(mut self, plugin_name: &str, model: AdminModel) -> Self {
        self.registry.register(plugin_name, model);
        self
    }

    /// Batch form of [`register_for`](Self::register_for) — register many
    /// models under one plugin name (the `Plugin`-pathway batch entry).
    pub fn register_for_many(
        mut self,
        plugin_name: &str,
        models: impl IntoIterator<Item = AdminModel>,
    ) -> Self {
        for model in models {
            self = self.register_for(plugin_name, model);
        }
        self
    }

    /// Register a dashboard widget. Chainable.
    ///
    /// # Example
    ///
    /// ```rust,ignore
    /// use umbral_admin::{AdminPlugin, Widget, WidgetKind, WidgetDataFn, WidgetPayload, KpiPayload, Span};
    ///
    /// AdminPlugin::default()
    ///     .register_widget(Widget {
    ///         key:          "total_posts",
    ///         title:        "Total Posts".to_string(),
    ///         kind:         WidgetKind::Kpi,
    ///         default_span: Span { cols: 3, rows: 1 },
    ///         permission:   None,
    ///         data:         WidgetDataFn::new(|_user| async move {
    ///             WidgetPayload::Kpi(KpiPayload {
    ///                 value: "0".to_string(),
    ///                 unit: None, delta: None, sparkline: None,
    ///             })
    ///         }),
    ///     });
    /// ```
    pub fn register_widget(mut self, widget: Widget) -> Self {
        self.widget_catalog.push(widget);
        self
    }

    /// Register a batch of dashboard widgets (e.g. `umbral_logs::admin_widgets()`).
    pub fn register_widgets(mut self, widgets: impl IntoIterator<Item = Widget>) -> Self {
        self.widget_catalog.extend(widgets);
        self
    }

    /// Replace the admin branding bundle (e.g. `AdminBranding::new("Acme").user_avatar_field("accounts", "avatar_url")`, gaps8 #29).
    pub fn branding(mut self, branding: AdminBranding) -> Self {
        self.branding = branding;
        self
    }

    /// Shorthand for [`AdminBranding::user_avatar_field`] directly on `AdminPlugin` (gaps8 #29).
    pub fn user_avatar_field(
        mut self,
        table: impl Into<String>,
        column: impl Into<String>,
    ) -> Self {
        self.branding.user_avatar_field = Some((table.into(), column.into()));
        self
    }

    /// Override the admin site title — shown in the browser tab,
    /// the sidebar header, and the login page.
    ///
    /// ```ignore
    /// AdminPlugin::default().site_title("Acme Backoffice")
    /// ```
    pub fn site_title(mut self, title: impl Into<String>) -> Self {
        self.branding.site_title = title.into();
        self
    }

    /// One-line description shown on the dashboard / login page
    /// underneath the site title.
    pub fn site_description(mut self, description: impl Into<String>) -> Self {
        self.branding.site_description = description.into();
        self
    }

    /// Show or hide the version string in the admin sidebar and on the login page
    /// (gaps3 #67).
    ///
    /// ```ignore
    /// AdminPlugin::default().show_version(false)
    /// ```
    ///
    /// On by default, showing umbral's own version. Turning it off is reasonable: an
    /// admin is a private surface, and telling every visitor which framework version you
    /// run is free reconnaissance for anyone matching it against a CVE list.
    /// The resolved branding, for tests. Not part of the stable surface.
    #[doc(hidden)]
    pub fn branding_for_tests(&self) -> &branding::AdminBranding {
        &self.branding
    }

    pub fn show_version(mut self, show: bool) -> Self {
        self.branding.version_label = if show {
            Some(
                self.branding
                    .version_label
                    .unwrap_or_else(crate::branding::umbral_version_label),
            )
        } else {
            None
        };
        self
    }

    /// Show YOUR version instead of umbral's (gaps3 #67).
    ///
    /// ```ignore
    /// AdminPlugin::default().version(concat!("MyShop v", env!("CARGO_PKG_VERSION")))
    /// ```
    ///
    /// The default advertises the framework — which is what the operator of a shop
    /// almost certainly does NOT want on their staff login page. Whose version an admin
    /// shows is a product decision, so it is yours to make. Implies `show_version(true)`.
    ///
    /// Prefer `env!("CARGO_PKG_VERSION")` over a literal: a hardcoded version is a lie
    /// waiting for the next release, which is exactly how the admin came to claim
    /// `v0.0.1` five releases after it stopped being true.
    pub fn version(mut self, label: impl Into<String>) -> Self {
        self.branding.version_label = Some(label.into());
        self
    }

    /// Override the brand primary color. Accepts any valid CSS color
    /// (`#5b5bd6`, `rgb(91 91 214)`, `hsl(240 60% 60%)`). The wrapper
    /// template emits a `<style>` that re-assigns `--primary` and
    /// `--primary-container` so every "primary"-tinted element across
    /// the admin picks it up automatically.
    pub fn brand_color(mut self, color: impl Into<String>) -> Self {
        self.branding.brand_color = color.into();
        self
    }

    /// Gap 107: mount the admin at a path other than the default
    /// `/admin`. Useful when a single domain hosts multiple umbral
    /// admins, or when the operations team enforces a different
    /// vanity URL. Accepts `"/myadmin"`, `"myadmin"`, or
    /// `"/myadmin/"` — all normalise to `"/myadmin"`.
    ///
    /// ```ignore
    /// AdminPlugin::default().at("/backoffice")
    /// // → routes mount at /backoffice/login, /backoffice/{table}/, ...
    /// ```
    ///
    /// Templates read the configured base via the `admin_base`
    /// Jinja global, so cross-page links resolve to the new path
    /// automatically. Handler-side redirects and `sanitise_next`
    /// also use the configured base.
    pub fn at(mut self, path: impl Into<String>) -> Self {
        let raw = path.into();
        let trimmed = raw.trim_matches('/');
        self.base_path = if trimmed.is_empty() {
            String::new()
        } else {
            format!("/{trimmed}")
        };
        self
    }

    /// The normalised admin base path. Public so plugin authors and
    /// the OpenAPI plugin can reference it.
    pub fn base_path(&self) -> &str {
        &self.base_path
    }

    /// **Deprecated since 0.0.14.** The single-page admin does not read this; it shaped only the
    /// template dashboard, which is removed in 0.0.14, so from then on the call changes nothing.
    ///
    /// Hide the dashboard's "Models" cards section entirely. Use
    /// when the operator's primary view is widget-driven and a
    /// long model grid would be noise (200-model enterprise
    /// installs, single-purpose admins, etc.).
    ///
    /// ```ignore
    /// AdminPlugin::default().dashboard_models_hidden()
    /// ```
    #[deprecated(
        since = "0.0.14",
        note = "the single-page admin does not read this: its sidebar lists every model the \
            viewer may view and its dashboard is made of widgets. Feature a model with \
            `dashboard_section` and `register_widget` (link to it with \
            `admin_model_url`), and hide one with permissions. It shaped only the \
            template dashboard, which is removed in 0.0.14"
    )]
    pub fn dashboard_models_hidden(self) -> Self {
        self
    }

    /// **Deprecated since 0.0.14.** The single-page admin does not read this; it shaped only the
    /// template dashboard, which is removed in 0.0.14, so from then on the call changes nothing.
    ///
    /// Show only a curated subset of models on the dashboard, in
    /// the given order. Unknown table names are dropped silently
    /// (typo-safe — if one plugin is unregistered the rest still
    /// render).
    ///
    /// ```ignore
    /// AdminPlugin::default().dashboard_models_only(&[
    ///     "product", "order", "customer",
    /// ])
    /// ```
    ///
    /// Type-safe alternative coming in a follow-up: a
    /// `models![Product, Order, Customer]` macro that resolves
    /// each type to its `Model::TABLE` so a rename in the
    /// struct doesn't require updating string references here.
    #[deprecated(
        since = "0.0.14",
        note = "the single-page admin does not read this: its sidebar lists every model the \
            viewer may view and its dashboard is made of widgets. Feature a model with \
            `dashboard_section` and `register_widget` (link to it with \
            `admin_model_url`), and hide one with permissions. It shaped only the \
            template dashboard, which is removed in 0.0.14"
    )]
    pub fn dashboard_models_only<S: Into<String> + Clone>(self, _tables: &[S]) -> Self {
        self
    }

    /// **Deprecated since 0.0.14.** The single-page admin does not read this; it shaped only the
    /// template dashboard, which is removed in 0.0.14, so from then on the call changes nothing.
    ///
    /// Explicit reset to the default — show every registered
    /// model. Useful when a wrapper builder has previously
    /// configured a subset / hidden and you want the full grid
    /// back.
    #[deprecated(
        since = "0.0.14",
        note = "the single-page admin does not read this: its sidebar lists every model the \
            viewer may view and its dashboard is made of widgets. Feature a model with \
            `dashboard_section` and `register_widget` (link to it with \
            `admin_model_url`), and hide one with permissions. It shaped only the \
            template dashboard, which is removed in 0.0.14"
    )]
    pub fn dashboard_models_all(self) -> Self {
        self
    }

    /// Choose which default widgets the dashboard shows, instead of the standard set.
    ///
    /// `AdminPlugin::default()` fills an "At a glance" section with every widget in
    /// [`defaults`]: models, users and signups, sessions, audit events, migrations, the
    /// database and stored files. Naming the ones you want replaces that set with exactly
    /// your list, so commenting a line out removes the widget:
    ///
    /// ```rust,ignore
    /// use umbral_admin::{AdminPlugin, defaults};
    ///
    /// AdminPlugin::default().default_widgets([
    ///     defaults::models(),
    ///     defaults::users(),
    ///     defaults::signups(),
    ///     // defaults::sessions(),
    ///     defaults::migrations(),
    /// ]);
    /// ```
    ///
    /// A widget whose source is missing (no audited model for the audit widgets, no
    /// `umbral-storage` for stored files) is left out; one you listed that way gets a warning
    /// at boot, so a typo does not pass quietly. Calling this again replaces the list.
    /// `default_widgets([])` is [`Self::no_default_widgets`].
    pub fn default_widgets(mut self, widgets: impl IntoIterator<Item = DefaultWidget>) -> Self {
        self.default_widgets = Some(widgets.into_iter().collect());
        self
    }

    /// Turn the default widgets off: no "At a glance" section. The dashboard shows only the
    /// sections and widgets you register.
    pub fn no_default_widgets(mut self) -> Self {
        self.default_widgets = Some(Vec::new());
        self
    }

    /// Append a named widget section to the dashboard. Sections
    /// render in registration order, each with its own heading
    /// + (optional) subtitle + widget grid:
    ///
    /// ```ignore
    /// AdminPlugin::default()
    ///   .dashboard_section(
    ///       WidgetSection::new("Sales overview")
    ///           .subtitle("Daily KPIs across the storefront")
    ///           .widget(shop_total_sales_widget())
    ///           .widget(shop_orders_widget()))
    ///   .dashboard_section(
    ///       WidgetSection::new("Engagement")
    ///           .widget(shop_new_customers_widget()))
    /// ```
    ///
    /// Widgets registered via the legacy `register_widget(...)`
    /// land in an implicit final section titled "Widgets" so
    /// pre-existing apps keep working without refactor.
    pub fn dashboard_section(mut self, section: WidgetSection) -> Self {
        self.dashboard_sections.push(section);
        self
    }

    /// Insert a section at a specific position in the dashboard.
    /// Useful when a wrapper builder appended sections earlier
    /// and you want a new one above them. `index` is clamped at
    /// the current section count, so `usize::MAX` is equivalent
    /// to [`Self::dashboard_section`].
    ///
    /// ```ignore
    /// AdminPlugin::default()
    ///   .dashboard_section(sales_section)
    ///   .dashboard_section(system_section)
    ///   // Slot a new section between the two:
    ///   .dashboard_section_at(1, alerts_section)
    /// ```
    pub fn dashboard_section_at(mut self, index: usize, section: WidgetSection) -> Self {
        let i = index.min(self.dashboard_sections.len());
        self.dashboard_sections.insert(i, section);
        self
    }

    /// **Deprecated since 0.0.14.** The single-page admin does not read this; it shaped only the
    /// template dashboard, which is removed in 0.0.14, so from then on the call changes nothing.
    ///
    /// Override the heading shown above the model-cards section.
    /// Default "Models". Pair with `dashboard_models_subtitle`
    /// for a one-line explainer.
    #[deprecated(
        since = "0.0.14",
        note = "the single-page admin does not read this. A dashboard heading is a section \
            title: use `WidgetSection::new(title).subtitle(..)` with `dashboard_section`. \
            It labelled only the template dashboard's model grid, which is removed in \
            0.0.14"
    )]
    pub fn dashboard_models_title(self, _title: impl Into<String>) -> Self {
        self
    }

    /// **Deprecated since 0.0.14.** The single-page admin does not read this; it shaped only the
    /// template dashboard, which is removed in 0.0.14, so from then on the call changes nothing.
    ///
    /// Optional one-line caption under the model-cards heading.
    #[deprecated(
        since = "0.0.14",
        note = "the single-page admin does not read this. A dashboard heading is a section \
            title: use `WidgetSection::new(title).subtitle(..)` with `dashboard_section`. \
            It labelled only the template dashboard's model grid, which is removed in \
            0.0.14"
    )]
    pub fn dashboard_models_subtitle(self, _subtitle: impl Into<String>) -> Self {
        self
    }

    /// **Deprecated since 0.0.14.** The single-page admin does not read this; it shaped only the
    /// template dashboard, which is removed in 0.0.14, so from then on the call changes nothing.
    ///
    /// Control whether the admin "restore where I left off" feature is
    /// active (default: **`true`** — on by default, opt out to disable).
    ///
    /// When enabled (`true`, the default):
    /// - `/admin/` 302-redirects to the last-visited changelist URL
    ///   stored in `admin_user_pref.preferences.last_path`.
    /// - The changelist handler writes `last_path` on every page visit.
    /// - The "Home" breadcrumb carries `?dashboard=1` so the dashboard
    ///   is reachable in one click (the escape hatch becomes a UI affordance).
    ///
    /// When disabled (`false`):
    /// - `/admin/` always renders the dashboard directly.
    /// - The changelist handler skips the `last_path` write — no dead
    ///   data accumulates in `admin_user_pref.preferences`.
    ///
    /// ```ignore
    /// AdminPlugin::default().restore_last_path(false)
    /// ```
    #[deprecated(
        since = "0.0.14",
        note = "the single-page admin does not read this and nothing replaces it. It \
            controlled only the template admin's redirect to the last visited list, which \
            is removed in 0.0.14"
    )]
    pub fn restore_last_path(self, _enabled: bool) -> Self {
        self
    }

    /// Register a custom admin view — a widget page mounted at
    /// `{admin_base}/{view.path}`. Chainable.
    ///
    /// ```ignore
    /// AdminPlugin::default().view(
    ///     AdminView::new("reports/sales", "Sales report")
    ///         .with_icon("bar-chart")
    ///         .section(WidgetSection::new("This month").widget(revenue_kpi())),
    /// )
    /// ```
    pub fn view(mut self, view: AdminView) -> Self {
        self.custom_views.push(view);
        self
    }

    /// Batch form of [`view`](Self::view).
    pub fn views(mut self, views: impl IntoIterator<Item = AdminView>) -> Self {
        self.custom_views.extend(views);
        self
    }

    /// gaps3 #7 — custom views whose path is safe to mount, with the rest
    /// dropped (and logged). Two views registered at the same path would
    /// make axum's router `panic!` on a route conflict at boot; rejecting
    /// the duplicate here turns that into a clear `tracing::error!` and
    /// keeps the rest of the admin serving (the rejected view is absent
    /// from the router AND the sidebar, both of which read this list).
    ///
    /// A view is a screen of the single-page admin at `<base>/views/<path>`
    /// (its sections come from `GET <base>/api/views/<path>`), while a model's
    /// screens live under `<base>/models/` — so a view can NOT collide with a
    /// model or shadow a changelist. That's why the only checks here are
    /// empty-path and duplicate-path.
    fn resolved_custom_views(&self) -> Vec<AdminView> {
        let mut seen: std::collections::HashSet<&str> = std::collections::HashSet::new();
        let mut out = Vec::with_capacity(self.custom_views.len());
        for v in &self.custom_views {
            let path = v.path();
            if path.is_empty() {
                tracing::error!(title = v.title(), "admin custom view rejected: empty path");
                continue;
            }
            if !seen.insert(path) {
                tracing::error!(path, "admin custom view rejected: duplicate path");
                continue;
            }
            out.push(v.clone());
        }
        out
    }
}

/// Shared state injected into every route via [`axum::extract::State`].
///
/// `Arc` makes the clone cheap; the registry is immutable after `build()`.
#[derive(Clone, Debug)]
struct AdminState {
    registry: Arc<AdminRegistry>,
    /// Flat widget catalog — every widget across all sections.
    /// Used by `GET /admin/api/dashboard/widgets/<key>/data` to
    /// look up by key without knowing which section owns it.
    widget_catalog: Arc<Vec<Widget>>,
    /// Dashboard sections in render order. Each carries its own
    /// title + subtitle + widgets. The implicit "Widgets" section
    /// (from legacy `register_widget(...)` calls) lives at the end.
    dashboard_sections: Arc<Vec<WidgetSection>>,
    /// Developer-registered custom views, for the page handler + sidebar.
    custom_views: Arc<Vec<AdminView>>,
    /// Gate map: widget key → view permission codename, for every widget
    /// that belongs to a `.with_permission()`-gated custom view.
    ///
    /// Built at `routes()` time from the custom-view registration list and
    /// checked by the dashboard data endpoint after the staff gate — if the
    /// widget's key is present, the requesting user must also hold the mapped
    /// codename, or the endpoint returns 403.
    ///
    /// Dashboard widgets and widgets in ungated views are NOT in this map,
    /// so the gate only applies to views that explicitly opt in via
    /// `.with_permission(...)`.
    widget_gates: Arc<std::collections::HashMap<String, String>>,
}

impl AdminState {
    fn config_for(&self, table: &str) -> Option<&AdminConfig> {
        self.registry.get(table).map(|r| &r.model)
    }
}

impl Plugin for AdminPlugin {
    fn name(&self) -> &'static str {
        "admin"
    }

    fn dependencies(&self) -> &'static [&'static str] {
        // Auth is required: login verifies credentials via umbral-auth.
        // Sessions is required: login creates sessions.
        &["auth", "sessions"]
    }

    fn models(&self) -> Vec<umbral::migrate::ModelMeta> {
        vec![
            umbral::migrate::ModelMeta::for_::<crate::models::AdminUserPref>(),
            umbral::migrate::ModelMeta::for_::<crate::models::AdminAuditLog>(),
        ]
    }

    fn routes(&self) -> Router {
        // Seal the developer-configured branding into the global so the API reads it from
        // one place. Subsequent attempts to set it are silent no-ops; the typical flow is
        // exactly one Plugin::routes() call per process.
        //
        // Gap 107: the configured `base_path` rides along with the branding so every
        // handler derives its URLs from it.
        let mut sealed_branding = self.branding.clone();
        sealed_branding.base_path = self.base_path.clone();
        let _ = branding::BRANDING.set(sealed_branding);

        // Final section list: developer-declared sections first
        // (preserving registration order), then an implicit
        // "Widgets" section at the end containing any legacy
        // `register_widget(...)` calls. Apps that exclusively
        // use the new `.dashboard_section(...)` API end up with
        // a clean sectioned dashboard; apps that only use the
        // legacy call see one un-sectioned grid like before;
        // mixed-mode apps see explicit sections first and a
        // catch-all at the bottom.
        let mut sections: Vec<WidgetSection> = self.dashboard_sections.clone();
        // The default widgets lead: an overview on top, the developer's own sections below.
        // `assemble` leaves out the ones whose source this app does not have, and returns
        // `None` when nothing is left, so there is never an empty heading.
        let explicit = self.default_widgets.is_some();
        let wanted = self.default_widgets.clone().unwrap_or_else(defaults::all);
        if let Some(section) = defaults::assemble(wanted, explicit) {
            sections.insert(0, section);
        }
        if !self.widget_catalog.is_empty() {
            sections
                .push(WidgetSection::new("Widgets").widgets(self.widget_catalog.iter().cloned()));
        }
        // Flat catalog — feeds the per-widget data API. Built by
        // flattening every section so a single lookup-by-key
        // works regardless of which section a widget lives in.
        let mut catalog: Vec<Widget> = sections
            .iter()
            .flat_map(|s| s.widgets.iter().cloned())
            .collect();

        // Custom-view widgets join the same flat catalog so the per-key
        // data endpoint resolves them unchanged. Keys are global → warn on dups.
        // The gate map is built alongside the catalog: for every widget in a
        // permission-gated view (`.with_permission(codename)`), record
        // `widget_key → codename` so the dashboard data endpoint can enforce the
        // same codename check on the API call, not just on the page load.
        // gaps3 #7: validate custom-view paths ONCE, up front. Everything
        // downstream (widget flatten, gate map, sidebar state, route mount)
        // reads this resolved list so a rejected view is absent everywhere.
        let resolved_views = self.resolved_custom_views();
        let mut seen_keys: std::collections::HashSet<&str> =
            catalog.iter().map(|w| w.key).collect();
        let mut widget_gates: std::collections::HashMap<String, String> =
            std::collections::HashMap::new();
        for v in &resolved_views {
            for w in v.sections().iter().flat_map(|s| s.widgets.iter()) {
                if !seen_keys.insert(w.key) {
                    tracing::warn!(
                        widget_key = w.key,
                        view = v.path(),
                        "duplicate widget key across dashboard/custom views; \
                         the data endpoint resolves the first match"
                    );
                }
                catalog.push(w.clone());
                // Only gated views contribute to the gate map.
                if let Some(perm) = v.permission() {
                    widget_gates.insert(w.key.to_string(), perm.to_string());
                }
            }
        }

        let state = AdminState {
            registry: Arc::new(self.registry.clone()),
            widget_catalog: Arc::new(catalog),
            dashboard_sections: Arc::new(sections),
            custom_views: Arc::new(resolved_views.clone()),
            widget_gates: Arc::new(widget_gates),
        };
        // The JSON Admin Data API the single-page admin consumes, mounted under `{base}/api/…`.
        let router = api::mount(Router::new(), &self.base_path);

        // The single-page admin (React + shadcn), embedded from `ui/dist` and served by the
        // admin itself (see `spa.rs`).
        let router = router.merge(spa::router::<AdminState>(&self.base_path));
        router
            .with_state(state)
            // The old server-rendered admin's URLs (`{base}/{table}/…`, `{base}/custom-views/…`)
            // answer with a permanent redirect to the page that replaced them (gaps8 #92). A
            // layer, so it sees the request before routing.
            .layer(axum::middleware::from_fn(legacy_redirect::redirect_legacy))
            // Every request that can change data runs as the signed-in user, from the
            // admin, so an audit row says who and where (gaps8 #82).
            .layer(axum::middleware::from_fn(write_scope::scope_writes))
    }

    fn route_paths(&self) -> Vec<umbral::routes::RouteSpec> {
        // Companion list to `routes()` — surfaced by the dev-mode default 404 page. Each
        // entry pairs a path pattern with the HTTP methods it accepts; keep in sync with
        // what `routes()` mounts. Mismatch is "stale route list," not a routing bug.
        use umbral::routes::RouteSpec;
        // The Admin Data API lists its own routes, next to where it mounts them.
        let mut specs = api::route_specs(&self.base_path);
        // The embedded SPA (`spa::router`): the redirect to the trailing slash (absent at the
        // root, where the shell is `/`), the shell, and the asset/client-route catch-all.
        let app_base = format!("{}{}", self.base_path, spa::SPA_PREFIX);
        let mut paths = Vec::new();
        if !app_base.is_empty() {
            paths.push(app_base.clone());
        }
        paths.push(format!("{app_base}/"));
        paths.push(format!("{app_base}/{{*path}}"));
        specs.extend(
            paths
                .into_iter()
                .map(|path| RouteSpec::new(path, vec!["GET"])),
        );
        specs
    }

    fn on_ready(
        &self,
        _ctx: &umbral::plugin::AppContext,
    ) -> Result<(), umbral::plugin::PluginError> {
        // Tables are produced by the migration engine off
        // `Self::models()` — same path as every other plugin's models.
        // No bootstrap DDL here.

        // CSRF posture (audit_2 admin #5). With `SecurityPlugin` mounted its middleware
        // verifies every mutation's token. Without it the API verifies the
        // `X-CSRF-Token` header against the cookie itself (`api::csrf`), and the
        // session cookie's `SameSite` attribute is the second defence. `SameSite=Lax`
        // (the default) already blocks the forged cross-site POST/PUT/DELETE that would
        // carry the session cookie. If an operator sets `SameSite=None` (e.g. to serve a
        // cross-origin SPA) that second defence is gone, and the only one left is the
        // token check, which a cross-origin client must also be able to satisfy. `on_ready`
        // runs in topological order and the admin depends on `sessions`, so the sealed
        // value is readable here. Warn loudly rather than fail (a cross-origin API with a
        // properly-mounted CSRF layer is a legitimate setup).
        if umbral_sessions::configured_same_site() == umbral_sessions::SameSite::None {
            tracing::warn!(
                "umbral-admin: the session cookie is SameSite=None, which removes the \
                 cross-site-request CSRF defense the admin's mutating routes rely on. \
                 Mount a CSRF middleware (umbral-security's SecurityPlugin) so admin \
                 create/update/delete/upload/prefs actions can't be forged cross-site, \
                 or keep the session cookie at SameSite=Lax/Strict for same-origin admin use."
            );
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn admin_model_defaults() {
        let m = AdminModel::new("post");
        assert_eq!(m.get_list_per_page(), 25);
        assert!(m.inlines.is_empty());
        assert!(m.label.is_none());
        assert!(m.icon.is_none());
    }

    #[test]
    fn admin_config_alias_compiles() {
        // The type alias must be identical to AdminModel at the Rust level.
        let _: AdminConfig = AdminModel::new("test");
    }
}

#[cfg(test)]
mod custom_view_wiring_tests {
    use super::*;
    use crate::views::AdminView;
    use crate::widgets::{
        KpiPayload, Widget, WidgetDataFn, WidgetKind, WidgetPayload, WidgetSection,
    };

    fn tiny_kpi(key: &'static str) -> Widget {
        Widget {
            key,
            title: "T".into(),
            kind: WidgetKind::Kpi,
            default_span: Default::default(),
            permission: None,
            data: WidgetDataFn::new(|_user| async {
                WidgetPayload::Kpi(KpiPayload {
                    value: "0".into(),
                    unit: None,
                    delta: None,
                    sparkline: None,
                })
            }),
            default_period: None,
            filters: Vec::new(),
        }
    }

    // gaps3 #7 — a DUPLICATE view path is dropped (logged), first wins: the views
    // endpoint finds a view by its path, so two views on one path would be ambiguous.
    #[test]
    fn resolved_custom_views_drops_duplicate_paths() {
        let plugin = AdminPlugin::default()
            .view(AdminView::new("reports/sales", "A"))
            .view(AdminView::new("reports/sales", "dup B")) // duplicate → dropped
            .view(AdminView::new("login", "a path that names a route is fine"))
            .view(AdminView::new("reports/ok", "C")); // valid, distinct

        let resolved = plugin.resolved_custom_views();
        let paths: Vec<&str> = resolved.iter().map(|v| v.path()).collect();
        assert_eq!(
            paths,
            vec!["reports/sales", "login", "reports/ok"],
            "only the exact duplicate is dropped (first wins); a view path never names a route"
        );

        // routes() still builds with the duplicate registration present.
        let _router = plugin.routes();
    }

    #[test]
    fn view_registers_and_flattens_widgets_into_catalog() {
        let plugin = AdminPlugin::default().view(
            AdminView::new("reports/sales", "Sales")
                .section(WidgetSection::new("S").widget(tiny_kpi("rpt_sales_total"))),
        );
        // The view is stored on the plugin.
        assert_eq!(plugin.custom_views.len(), 1);
        assert_eq!(plugin.custom_views[0].path(), "reports/sales");

        // The same flatten the `routes()` builder performs: a registered
        // view's widgets become reachable in the global key catalog so the
        // per-key data endpoint resolves them unchanged.
        let catalog_keys: Vec<&str> = plugin
            .custom_views
            .iter()
            .flat_map(|v| v.sections().iter())
            .flat_map(|s| s.widgets.iter())
            .map(|w| w.key)
            .collect();
        assert!(
            catalog_keys.contains(&"rpt_sales_total"),
            "the view's widget key should be flattenable into the catalog, got {catalog_keys:?}"
        );
    }
}
