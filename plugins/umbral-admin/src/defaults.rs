//! The default dashboard widgets: what the admin shows before anyone has configured a
//! dashboard, so it is never empty.
//!
//! `AdminPlugin::default()` puts all of them in one "At a glance" section. A developer
//! who wants fewer lists the ones they want, and commenting a line out removes that
//! widget:
//!
//! ```rust,ignore
//! use umbral_admin::{AdminPlugin, defaults};
//!
//! AdminPlugin::default().default_widgets([
//!     defaults::models(),
//!     defaults::users(),
//!     defaults::signups(),
//!     // defaults::sessions(),
//!     defaults::migrations(),
//! ]);
//!
//! AdminPlugin::default().no_default_widgets(); // none of them
//! ```
//!
//! Each constructor returns a [`DefaultWidget`]: a [`Widget`] plus the source it reads
//! from. A widget is only put on the dashboard when its source exists, so an app with
//! no audited model has no audit widgets, and one without `umbral-storage` has no
//! stored-files card. The check runs once at boot, when the model registry is full.
//!
//! Every number comes from the ORM or the model registry, never from raw SQL, and every
//! widget respects [`Widget::permission`]: a viewer who may not read a source does not see
//! the widget that reads it. A source that cannot be read is said so (a muted dash and
//! "Could not be read") and logged with its cause, never shown as a quiet zero.
//!
//! Days are UTC days. See `arch.md` and `documentation/docs/v0.0.1/admin/default-widgets.mdx`.

use std::collections::{BTreeMap, HashMap, HashSet};

use chrono::{
    DateTime, Duration, NaiveDate, NaiveDateTime, NaiveTime, SecondsFormat, TimeZone, Utc,
};
use serde_json::{Value, json};
use umbral::migrate::{MigrationStatus, ModelMeta};
use umbral::orm::audit::AUDIT_TABLE;
use umbral::orm::{DynQuerySet, typed_timestamp_window};
use umbral_auth::{AuthUser, auth_user};

use crate::discovery::{browsable_models, discover_models, find_model};
use crate::permcheck::{AdminPerms, viewable_tables, viewer_codenames};
#[cfg(test)]
use crate::widgets::WidgetStatus;
use crate::widgets::{
    BarPayload, CardPayload, CardState, ChartPoint, ColumnKind, FeedItem, FeedPayload, LinePayload,
    RadialPayload, Series, StatusTone, TableColumn, TablePayload, Widget, WidgetDataFn, WidgetKind,
    WidgetPayload, WidgetSection, format_thousands,
};

/// The heading of the section the defaults sit in. No subtitle: how to turn the widgets
/// off belongs in the docs, not on the staff's screen.
pub const SECTION_TITLE: &str = "At a glance";

/// The most rows a widget reads to draw a trend. A site with more signups than this in the
/// window still draws, from the newest of them, and logs that it did.
const SCAN_LIMIT: u64 = 100_000;

/// How many rows a list widget shows.
const LIST_ROWS: u64 = 6;

// Who may see a widget that reads one model: `view` on it, spelled the way the permissions
// plugin spells it (`<owner>.view_<table>`). `codenames_follow_the_permissions_convention`
// pins each to the real owner and table.
const VIEW_USERS: &str = "auth.view_auth_user";
const VIEW_SESSIONS: &str = "sessions.view_session";
const VIEW_AUDIT: &str = "app.view_umbral_audit";
const VIEW_FILES: &str = "storage.view_media_file";

const USER_TABLE: &str = "auth_user";
const SESSION_TABLE: &str = "session";
const FILE_TABLE: &str = "media_file";

// =========================================================================
// Source
// =========================================================================

/// What a default widget reads from, so the dashboard can tell whether it has anything to
/// show.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// Always there: the model registry, the migration ledger, the database pool.
    Always,
    /// A registered model with this SQL table. The audit trail is one: core registers
    /// `umbral_audit` exactly when some model is `#[umbral(audited)]`.
    Table(&'static str),
}

impl Source {
    /// Whether `tables` (the SQL tables of every registered model) satisfy this source.
    pub fn met_by(&self, tables: &HashSet<String>) -> bool {
        match self {
            Source::Always => true,
            Source::Table(table) => tables.contains(*table),
        }
    }

    /// Whether the running app has this source. `false` before the registry is built.
    pub fn is_present(&self) -> bool {
        self.met_by(&registered_tables())
    }
}

/// The SQL table of every registered model; empty until `App::build` has filled the
/// registry.
fn registered_tables() -> HashSet<String> {
    if !umbral::migrate::is_initialised() {
        return HashSet::new();
    }
    discover_models()
        .into_iter()
        .map(|(_, m)| m.table)
        .collect()
}

// =========================================================================
// DefaultWidget
// =========================================================================

/// Which line of the section a widget sits on, so the widgets present can share it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Row {
    /// Four figures.
    Figures,
    /// Charts.
    Charts,
    /// Two lists.
    Lists,
    /// Quiet facts.
    Facts,
}

const ROWS: [Row; 4] = [Row::Figures, Row::Charts, Row::Lists, Row::Facts];

/// A default widget: a [`Widget`] together with the source it needs.
///
/// Build one with the constructors in this module ([`models`], [`signups`], ...). Turn it
/// into a plain [`Widget`] with [`DefaultWidget::into_widget`] to register it yourself.
#[derive(Debug, Clone)]
pub struct DefaultWidget {
    widget: Widget,
    source: Source,
    row: Row,
    /// How much of its row it asks for, against the others on it: a chart that wants twice
    /// the width of its neighbours says 2.
    weight: u8,
    /// The developer fixed this widget's size, so its row is left as declared.
    pinned: bool,
}

impl DefaultWidget {
    fn new(widget: Widget, source: Source, row: Row, weight: u8) -> Self {
        Self {
            widget,
            source,
            row,
            weight,
            pinned: false,
        }
    }

    /// The widget's key, as the catalog and the data endpoint name it.
    pub fn key(&self) -> &'static str {
        self.widget.key
    }

    /// What it reads from.
    pub fn source(&self) -> Source {
        self.source
    }

    /// The widget itself.
    pub fn widget(&self) -> &Widget {
        &self.widget
    }

    /// Whether its source exists in the running app.
    pub fn is_available(&self) -> bool {
        self.source.is_present()
    }

    /// Fix this widget's size. The dashboard stops sharing out the width of its row, so
    /// every widget on that row keeps the size it was declared with.
    pub fn with_span(mut self, cols: u8, rows: u8) -> Self {
        self.widget = self.widget.with_span(cols, rows);
        self.pinned = true;
        self
    }

    /// Drop the source requirement and get the plain [`Widget`], to register it with
    /// `AdminPlugin::register_widget` or in a section of your own.
    pub fn into_widget(self) -> Widget {
        self.widget
    }
}

impl From<DefaultWidget> for Widget {
    fn from(default: DefaultWidget) -> Self {
        default.widget
    }
}

// =========================================================================
// The section
// =========================================================================

/// The section for the defaults in `list`, or `None` when none of them has a source.
///
/// `explicit` says the developer named these widgets (`.default_widgets([..])`): one whose
/// source is missing then gets a warning at boot, because they asked for it. From the
/// standard set it is skipped quietly, because nobody did.
pub(crate) fn assemble(list: Vec<DefaultWidget>, explicit: bool) -> Option<WidgetSection> {
    assemble_with(list, explicit, &registered_tables())
}

fn assemble_with(
    list: Vec<DefaultWidget>,
    explicit: bool,
    tables: &HashSet<String>,
) -> Option<WidgetSection> {
    let mut seen: HashSet<&'static str> = HashSet::new();
    let mut present: Vec<DefaultWidget> = Vec::new();
    for default in list {
        if !seen.insert(default.key()) {
            tracing::warn!(
                widget = default.key(),
                "umbral-admin: a default widget is listed twice; keeping the first"
            );
            continue;
        }
        if default.source.met_by(tables) {
            present.push(default);
        } else if explicit {
            tracing::warn!(
                widget = default.key(),
                needs = ?default.source,
                "umbral-admin: default widget listed but its source is missing; leaving it out"
            );
        } else {
            tracing::debug!(
                widget = default.key(),
                needs = ?default.source,
                "umbral-admin: default widget skipped, its source is missing"
            );
        }
    }
    if present.is_empty() {
        return None;
    }
    share_out_rows(&mut present);

    Some(WidgetSection::new(SECTION_TITLE).widgets(present.into_iter().map(|d| d.widget)))
}

/// Give each row's widgets the whole 12 columns between them, in proportion to their weights,
/// so a section with a missing source has no hole in it: three cards on a row are 4 wide each,
/// two are 6, one is 12. A row with a widget whose size the developer fixed is left as it is.
fn share_out_rows(widgets: &mut [DefaultWidget]) {
    for row in ROWS {
        let on_row: Vec<usize> = widgets
            .iter()
            .enumerate()
            .filter(|(_, w)| w.row == row)
            .map(|(i, _)| i)
            .collect();
        if on_row.is_empty() || on_row.iter().any(|i| widgets[*i].pinned) {
            continue;
        }
        let weights: Vec<u8> = on_row.iter().map(|i| widgets[*i].weight).collect();
        for (i, cols) in on_row.iter().zip(spread(&weights)) {
            widgets[*i].widget.default_span.cols = cols;
        }
    }
}

/// Divide 12 columns between `weights`, in proportion, handing what is left over to the
/// heaviest first. The result always sums to 12 (and is empty for no weight).
fn spread(weights: &[u8]) -> Vec<u8> {
    let total: u32 = weights.iter().map(|w| u32::from(*w)).sum();
    if total == 0 {
        return Vec::new();
    }
    let mut cols: Vec<u32> = weights.iter().map(|w| 12 * u32::from(*w) / total).collect();
    let left = 12 - cols.iter().sum::<u32>();
    let mut heaviest_first: Vec<usize> = (0..weights.len()).collect();
    heaviest_first.sort_by_key(|i| std::cmp::Reverse(weights[*i]));
    for i in heaviest_first.into_iter().cycle().take(left as usize) {
        cols[i] += 1;
    }
    cols.into_iter().map(|c| c as u8).collect()
}

// =========================================================================
// The constructors
// =========================================================================

/// Every default widget, in the order the section draws them: four figures, three charts,
/// two lists, three facts. What `AdminPlugin::default()` shows.
pub fn all() -> Vec<DefaultWidget> {
    vec![
        models(),
        users(),
        sessions(),
        audit_today(),
        signups(),
        models_by_plugin(),
        migrations(),
        recent_signups(),
        recent_changes(),
        active_staff(),
        database(),
        storage_files(),
    ]
}

/// `Models`: how many models the viewer can open, and across how many plugins. Opens the schema.
pub fn models() -> DefaultWidget {
    DefaultWidget::new(
        Widget::new(
            "default_models",
            "Models",
            WidgetKind::Card,
            WidgetDataFn::new(|user| async move {
                let models = viewable_models(&user).await;
                let owners: HashSet<&str> =
                    models.iter().map(|(owner, _)| owner.as_str()).collect();
                WidgetPayload::Card(with_href(
                    CardPayload::new(format_thousands(models.len() as f64))
                        .icon("database")
                        .subtitle(models_caption(models.len(), owners.len())),
                    system_href(&user, "schema", false),
                ))
            }),
        ),
        Source::Always,
        Row::Figures,
        1,
    )
}

/// `Users`: how many accounts there are, how many joined in the last 30 days compared with
/// the 30 before, and the last fortnight as a sparkline. Opens the user list.
pub fn users() -> DefaultWidget {
    DefaultWidget::new(
        Widget::new(
            "default_users",
            "Users",
            WidgetKind::Card,
            WidgetDataFn::new(|_user| async move {
                match users_card().await {
                    Ok(payload) => payload,
                    Err(e) => unreadable("default_users", "users", e),
                }
            }),
        )
        .with_permission(VIEW_USERS),
        Source::Table(USER_TABLE),
        Row::Figures,
        1,
    )
}

/// `Signed in now`: the sessions that have not expired. A session store that keeps no
/// countable record (a cookie store) says so rather than showing zero. Opens the session list.
pub fn sessions() -> DefaultWidget {
    DefaultWidget::new(
        Widget::new(
            "default_sessions",
            "Signed in now",
            WidgetKind::Card,
            WidgetDataFn::new(|_user| async move {
                let list = crate::urls::admin_model_url(SESSION_TABLE, None);
                match umbral_sessions::active_store().active_count().await {
                    Ok(Some(live)) => WidgetPayload::Card(
                        CardPayload::new(format_thousands(live as f64))
                            .icon("monitor-smartphone")
                            .subtitle("Active sessions")
                            .href(list),
                    ),
                    Ok(None) => WidgetPayload::Card(
                        CardPayload::new("—")
                            .icon("monitor-smartphone")
                            .state(CardState::Uncountable)
                            .href(list),
                    ),
                    Err(e) => unreadable("default_sessions", "monitor-smartphone", e),
                }
            }),
        )
        .with_permission(VIEW_SESSIONS),
        Source::Table(SESSION_TABLE),
        Row::Figures,
        1,
    )
}

/// `Changes today`: audit events since midnight UTC, with the week as a sparkline. Counts only
/// the tables the viewer may see into, the same rule the audit log applies. Opens the audit log.
pub fn audit_today() -> DefaultWidget {
    DefaultWidget::new(
        Widget::new(
            "default_audit_today",
            "Changes today",
            WidgetKind::Card,
            WidgetDataFn::new(|user| async move {
                match audit_today_card(&user).await {
                    Ok(payload) => payload,
                    Err(e) => unreadable("default_audit_today", "scroll-text", e),
                }
            }),
        )
        .with_permission(VIEW_AUDIT),
        Source::Table(AUDIT_TABLE),
        Row::Figures,
        1,
    )
}

/// `Signups`: new users per day over 7, 30 or 90 days, empty days drawn as zero, as an area.
pub fn signups() -> DefaultWidget {
    DefaultWidget::new(
        Widget::new(
            "default_signups",
            "Signups",
            WidgetKind::Line,
            WidgetDataFn::with_params(|_user, params| async move {
                let days = params.period_days().unwrap_or(30).clamp(1, 366);
                let points = match signup_points(days).await {
                    Ok(points) => points,
                    Err(e) => {
                        tracing::warn!(
                            widget = "default_signups",
                            error = %e,
                            "umbral-admin: a default widget could not read its source"
                        );
                        Vec::new()
                    }
                };
                WidgetPayload::Line(
                    LinePayload {
                        series: vec![Series {
                            name: "New users per day".to_string(),
                            points,
                        }],
                        x_type: "date".to_string(),
                        ..Default::default()
                    }
                    .area(),
                )
            }),
        )
        .with_span(6, 2)
        .with_default_period("30d")
        .with_permission(VIEW_USERS),
        Source::Table(USER_TABLE),
        Row::Charts,
        2,
    )
}

/// `Models by plugin`: how the models the viewer can open divide between plugins, as horizontal
/// bars. A superuser's footer link opens the plugins screen.
pub fn models_by_plugin() -> DefaultWidget {
    DefaultWidget::new(
        Widget::new(
            "default_models_by_plugin",
            "Models by plugin",
            WidgetKind::Bar,
            WidgetDataFn::new(|user| async move {
                let models = viewable_models(&user).await;
                // A bar is labelled the way the plugins screen and the sidebar name the plugin: by
                // its title ("Auth"), not its key ("auth").
                let points = plugin_points(models.iter().map(|(owner, _)| owner.as_str()))
                    .into_iter()
                    .map(|point| ChartPoint {
                        x: umbral::migrate::plugin_title(&point.x),
                        ..point
                    })
                    .collect();
                let mut bars = BarPayload {
                    series: vec![Series {
                        name: "models".to_string(),
                        points,
                    }],
                    x_type: "plugin".to_string(),
                    ..Default::default()
                }
                .horizontal();
                if let Some(url) = system_href(&user, "plugins", true) {
                    bars = bars.view_all_url(url).view_all_label("Open plugins");
                }
                WidgetPayload::Bar(bars)
            }),
        )
        .with_span(3, 2),
        Source::Always,
        Row::Charts,
        1,
    )
}

/// `Migrations`: how many are applied, and whether any are waiting. Superusers only, like the
/// system screens it sits beside; it opens the databases screen.
pub fn migrations() -> DefaultWidget {
    DefaultWidget::new(
        Widget::new(
            "default_migrations",
            "Migrations",
            WidgetKind::Radial,
            WidgetDataFn::new(|user| async move {
                let gauge = match umbral::migrate::drift_report().await {
                    Ok(report) => {
                        let count = |wanted: &[MigrationStatus]| {
                            report
                                .entries
                                .iter()
                                .filter(|e| wanted.contains(&e.status))
                                .count()
                        };
                        migration_gauge(
                            count(&[MigrationStatus::Applied]),
                            count(&[MigrationStatus::Pending, MigrationStatus::OutOfOrder]),
                            count(&[MigrationStatus::AppliedButMissing]),
                        )
                    }
                    Err(e) => {
                        tracing::warn!(
                            widget = "default_migrations",
                            error = %e,
                            "umbral-admin: a default widget could not read its source"
                        );
                        RadialPayload::single("Could not be read", 0.0)
                            .status(StatusTone::Error, "Could not be read")
                    }
                };
                WidgetPayload::Radial(match system_href(&user, "databases", true) {
                    Some(url) => gauge.view_all_url(url).view_all_label("Open databases"),
                    None => gauge,
                })
            }),
        )
        .with_span(3, 2)
        .superuser_only(),
        Source::Always,
        Row::Charts,
        1,
    )
}

/// `Recent signups`: the newest accounts, newest first. Footer link: "View all users".
pub fn recent_signups() -> DefaultWidget {
    DefaultWidget::new(
        Widget::new(
            "default_recent_signups",
            "Recent signups",
            WidgetKind::Table,
            WidgetDataFn::new(|_user| async move {
                let rows = match recent_signup_rows().await {
                    Ok(rows) => rows,
                    Err(e) => {
                        tracing::warn!(
                            widget = "default_recent_signups",
                            error = %e,
                            "umbral-admin: a default widget could not read its source"
                        );
                        Vec::new()
                    }
                };
                WidgetPayload::Table(
                    TablePayload::new(
                        vec![
                            TableColumn::new("username", "User"),
                            TableColumn::new("email", "Email"),
                            // A time: the table never wraps or cuts it.
                            TableColumn::new("joined", "Joined").kind(ColumnKind::Date),
                        ],
                        rows,
                    )
                    .view_all_url(crate::urls::admin_model_url(USER_TABLE, None))
                    .view_all_label("View all users"),
                )
            }),
        )
        .with_span(6, 3)
        .with_permission(VIEW_USERS),
        Source::Table(USER_TABLE),
        Row::Lists,
        1,
    )
}

/// `Recent changes`: the newest audit events, each linked to the record it changed. An event
/// with nobody behind it (a job, the CLI) has an empty actor, which the client words "No user".
/// Footer link: "Open audit log".
pub fn recent_changes() -> DefaultWidget {
    DefaultWidget::new(
        Widget::new(
            "default_recent_changes",
            "Recent changes",
            WidgetKind::Feed,
            WidgetDataFn::new(|user| async move {
                let items = match recent_change_items(&user).await {
                    Ok(items) => items,
                    Err(e) => {
                        tracing::warn!(
                            widget = "default_recent_changes",
                            error = %e,
                            "umbral-admin: a default widget could not read its source"
                        );
                        Vec::new()
                    }
                };
                WidgetPayload::Feed(
                    FeedPayload::new(items)
                        .view_all_url(crate::urls::admin_system_url("audit"))
                        .view_all_label("Open audit log"),
                )
            }),
        )
        .with_span(6, 3)
        .with_permission(VIEW_AUDIT),
        Source::Table(AUDIT_TABLE),
        Row::Lists,
        1,
    )
}

/// `Staff`: accounts that can sign in to the admin, and how many did this week. Opens the user
/// list filtered to staff.
pub fn active_staff() -> DefaultWidget {
    DefaultWidget::new(
        Widget::new(
            "default_active_staff",
            "Staff",
            WidgetKind::Card,
            WidgetDataFn::new(|_user| async move {
                match staff_card().await {
                    Ok(payload) => payload,
                    Err(e) => unreadable("default_active_staff", "shield-check", e),
                }
            }),
        )
        .with_span(4, 1)
        .with_permission(VIEW_USERS),
        Source::Table(USER_TABLE),
        Row::Facts,
        1,
    )
}

/// `Database`: which backend the app runs on and its version. Superusers only; opens the
/// databases screen.
pub fn database() -> DefaultWidget {
    DefaultWidget::new(
        Widget::new(
            "default_database",
            "Database",
            WidgetKind::Card,
            WidgetDataFn::new(|user| async move {
                let pool = umbral::db::pool_dispatched();
                let backend = backend_label(pool.backend_name());
                let href = system_href(&user, "databases", true);
                match pool.server_version().await {
                    Ok(version) => WidgetPayload::Card(with_href(
                        CardPayload::new(format!("{backend} {}", short_version(&version)))
                            .icon("server")
                            .subtitle("The default database"),
                        href,
                    )),
                    Err(e) => {
                        tracing::warn!(
                            widget = "default_database",
                            error = %e,
                            "umbral-admin: a default widget could not read its source"
                        );
                        WidgetPayload::Card(with_href(
                            CardPayload::new(backend)
                                .icon("server")
                                .state(CardState::Unreadable),
                            href,
                        ))
                    }
                }
            }),
        )
        .with_span(4, 1)
        .superuser_only(),
        Source::Always,
        Row::Facts,
        1,
    )
}

/// `Stored files`: how many files `umbral-storage` is tracking, and how many arrived this week.
/// Opens the file list.
pub fn storage_files() -> DefaultWidget {
    DefaultWidget::new(
        Widget::new(
            "default_storage_files",
            "Stored files",
            WidgetKind::Card,
            WidgetDataFn::new(|_user| async move {
                match storage_card().await {
                    Ok(payload) => payload,
                    Err(e) => unreadable("default_storage_files", "hard-drive", e),
                }
            }),
        )
        .with_span(4, 1)
        .with_permission(VIEW_FILES),
        Source::Table(FILE_TABLE),
        Row::Facts,
        1,
    )
}

// =========================================================================
// Reading the sources
// =========================================================================

/// A card that says its source could not be read, and logs why. Same height as a healthy card, so
/// nothing on the dashboard jumps; the client words the state.
fn unreadable(widget: &'static str, icon: &str, cause: impl std::fmt::Display) -> WidgetPayload {
    tracing::warn!(
        widget,
        error = %cause,
        "umbral-admin: a default widget could not read its source"
    );
    WidgetPayload::Card(
        CardPayload::new("—")
            .icon(icon)
            .state(CardState::Unreadable),
    )
}

/// The admin URL of a system screen for `viewer`, or `None` when it is not theirs to open
/// (`superuser_only` screens). A link a viewer cannot follow is not given, rather than given
/// and refused.
fn system_href(viewer: &AuthUser, page: &str, superuser_only: bool) -> Option<String> {
    (!superuser_only || viewer.is_superuser).then(|| crate::urls::admin_system_url(page))
}

fn with_href(card: CardPayload, href: Option<String>) -> CardPayload {
    match href {
        Some(url) => card.href(url),
        None => card,
    }
}

/// The registered models this viewer may open, each with the plugin that owns it. The sidebar's list,
/// so a count here never names a model the sidebar would not show.
async fn viewable_models(user: &AuthUser) -> Vec<(String, ModelMeta)> {
    let codenames = viewer_codenames(user).await;
    browsable_models()
        .into_iter()
        .filter(|(owner, meta)| {
            AdminPerms::for_viewer(codenames.as_ref(), owner, &meta.table).can_view
        })
        .collect()
}

async fn users_card() -> Result<WidgetPayload, sqlx::Error> {
    let now = Utc::now();
    let total = AuthUser::objects().count().await?;
    let recent = AuthUser::objects()
        .filter(auth_user::DATE_JOINED.gte(now - Duration::days(30)))
        .count()
        .await?;
    let before = AuthUser::objects()
        .filter(
            auth_user::DATE_JOINED.gte(now - Duration::days(60))
                & auth_user::DATE_JOINED.lt(now - Duration::days(30)),
        )
        .count()
        .await?;
    let today = now.date_naive();
    let times = signup_times(day_start(today - Duration::days(13))).await?;
    let trail: Vec<f64> = bucket_days(&times, today, 14)
        .into_iter()
        .map(|(_, joined)| joined as f64)
        .collect();
    Ok(WidgetPayload::Card(
        CardPayload::new(format_thousands(total as f64))
            .icon("users")
            .subtitle(users_caption(recent))
            .growth(recent as f64, before as f64)
            .delta_label("vs previous 30 days")
            .sparkline(trail)
            .href(crate::urls::admin_model_url(USER_TABLE, None)),
    ))
}

async fn staff_card() -> Result<WidgetPayload, sqlx::Error> {
    let now = Utc::now();
    let staff = || auth_user::IS_STAFF.eq(true) & auth_user::IS_ACTIVE.eq(true);
    let total = AuthUser::objects().filter(staff()).count().await?;
    let this_week = AuthUser::objects()
        .filter(staff() & auth_user::LAST_LOGIN.gte(now - Duration::days(7)))
        .count()
        .await?;
    Ok(WidgetPayload::Card(
        CardPayload::new(format_thousands(total as f64))
            .icon("shield-check")
            .subtitle(staff_caption(this_week))
            .href(format!(
                "{}?filter_is_staff%5B%5D=true",
                crate::urls::admin_model_url(USER_TABLE, None)
            )),
    ))
}

async fn storage_card() -> Result<WidgetPayload, String> {
    let Some((_, meta)) = find_model(FILE_TABLE) else {
        return Err(format!("the `{FILE_TABLE}` model is not registered"));
    };
    let total = DynQuerySet::for_meta(&meta)
        .count()
        .await
        .map_err(|e| e.to_string())?;
    let Some(window) = typed_timestamp_window(
        &meta,
        "uploaded_at",
        Some(Utc::now() - Duration::days(7)),
        None,
    ) else {
        return Err(format!(
            "`{FILE_TABLE}` has no timestamp column `uploaded_at`"
        ));
    };
    let this_week = DynQuerySet::for_meta(&meta)
        .filter_condition(window)
        .count()
        .await
        .map_err(|e| e.to_string())?;
    Ok(WidgetPayload::Card(
        CardPayload::new(format_thousands(total as f64))
            .icon("hard-drive")
            .subtitle(files_caption(this_week))
            .href(crate::urls::admin_model_url(FILE_TABLE, None)),
    ))
}

/// When each account in the window joined, newest first, from the newest `SCAN_LIMIT` of them.
async fn signup_times(since: DateTime<Utc>) -> Result<Vec<DateTime<Utc>>, sqlx::Error> {
    let rows = AuthUser::objects()
        .filter(auth_user::DATE_JOINED.gte(since))
        .order_by(auth_user::DATE_JOINED.desc())
        .limit(SCAN_LIMIT)
        .values(&["date_joined"])
        .await?;
    if rows.len() as u64 >= SCAN_LIMIT {
        tracing::warn!(
            limit = SCAN_LIMIT,
            "umbral-admin: more signups in the window than a default widget reads; \
             the trend is drawn from the newest ones"
        );
    }
    Ok(parse_instants(&rows, "date_joined"))
}

async fn signup_points(days: i64) -> Result<Vec<ChartPoint>, sqlx::Error> {
    let today = Utc::now().date_naive();
    let times = signup_times(day_start(today - Duration::days(days - 1))).await?;
    Ok(bucket_days(&times, today, days)
        .into_iter()
        .map(|(day, joined)| ChartPoint {
            x: day.format("%Y-%m-%d").to_string(),
            y: joined as f64,
        })
        .collect())
}

async fn recent_signup_rows() -> Result<Vec<Value>, sqlx::Error> {
    let rows = AuthUser::objects()
        .order_by(auth_user::DATE_JOINED.desc())
        .limit(LIST_ROWS)
        .values(&["username", "email", "date_joined"])
        .await?;
    Ok(rows
        .iter()
        .map(|row| {
            let joined = row.get("date_joined").and_then(Value::as_str).unwrap_or("");
            json!({
                "username": row.get("username").cloned().unwrap_or(Value::Null),
                "email": row.get("email").cloned().unwrap_or(Value::Null),
                "joined": wire_instant(joined),
            })
        })
        .collect())
}

/// The audit trail as the viewer may read it: the table's metadata, and the tables whose events
/// they may see (`None` meaning all of them).
fn audit_reader(
    codenames: Option<&HashSet<String>>,
) -> Option<(ModelMeta, Option<HashSet<String>>)> {
    let meta = discover_models()
        .into_iter()
        .map(|(_, meta)| meta)
        .find(|meta| meta.table == AUDIT_TABLE)?;
    Some((meta, viewable_tables(codenames)))
}

/// The audit rows this viewer may see, or `None` when they may see no table's events at all.
fn audit_query<'a>(
    meta: &'a ModelMeta,
    visible: &Option<HashSet<String>>,
) -> Option<DynQuerySet<'a>> {
    let mut rows = DynQuerySet::for_meta(meta);
    if let Some(visible) = visible {
        if visible.is_empty() {
            return None;
        }
        let tables: Vec<String> = visible.iter().cloned().collect();
        rows = rows.filter_in_strings("table_name", &tables);
    }
    Some(rows)
}

/// Audit events per UTC day for the `days` days ending today, oldest first.
async fn audit_day_counts(
    meta: &ModelMeta,
    visible: &Option<HashSet<String>>,
    today: NaiveDate,
    days: i64,
) -> Result<Vec<i64>, String> {
    let mut counts = Vec::new();
    for back in (0..days).rev() {
        let day = today - Duration::days(back);
        let Some(rows) = audit_query(meta, visible) else {
            counts.push(0);
            continue;
        };
        let Some(window) = typed_timestamp_window(
            meta,
            "at",
            Some(day_start(day)),
            Some(day_start(day + Duration::days(1))),
        ) else {
            return Err(format!("`{AUDIT_TABLE}` has no timestamp column `at`"));
        };
        counts.push(
            rows.filter_condition(window)
                .count()
                .await
                .map_err(|e| e.to_string())?,
        );
    }
    Ok(counts)
}

async fn audit_today_card(user: &AuthUser) -> Result<WidgetPayload, String> {
    let codenames = viewer_codenames(user).await;
    let Some((meta, visible)) = audit_reader(codenames.as_ref()) else {
        return Err(format!("the `{AUDIT_TABLE}` table is not registered"));
    };
    let counts = audit_day_counts(&meta, &visible, Utc::now().date_naive(), 7).await?;
    let (today, yesterday) = match counts.as_slice() {
        [.., yesterday, today] => (*today, *yesterday),
        _ => (0, 0),
    };
    Ok(WidgetPayload::Card(
        CardPayload::new(format_thousands(today as f64))
            .icon("scroll-text")
            .subtitle(changes_caption(today, yesterday))
            .sparkline(counts.iter().map(|n| *n as f64))
            .href(crate::urls::admin_system_url("audit")),
    ))
}

async fn recent_change_items(user: &AuthUser) -> Result<Vec<FeedItem>, String> {
    let codenames = viewer_codenames(user).await;
    let Some((meta, visible)) = audit_reader(codenames.as_ref()) else {
        return Err(format!("the `{AUDIT_TABLE}` table is not registered"));
    };
    let Some(rows) = audit_query(&meta, &visible) else {
        return Ok(Vec::new());
    };
    let columns: Vec<String> = ["table_name", "row_pk", "action", "actor", "at"]
        .iter()
        .map(|c| c.to_string())
        .collect();
    let rows = rows
        .select_cols(&columns)
        .order_by_col("at", true)
        .limit(LIST_ROWS)
        .fetch_as_strings()
        .await
        .map_err(|e| e.to_string())?;

    // The audit row holds who acted as the user's primary key; one read turns the few ids on this
    // screen into names.
    let ids: Vec<i64> = rows
        .iter()
        .filter_map(|row| row.get("actor").and_then(|a| a.parse::<i64>().ok()))
        .collect::<HashSet<i64>>()
        .into_iter()
        .collect();
    let mut names: HashMap<i64, String> = HashMap::new();
    if !ids.is_empty() {
        let found = AuthUser::objects()
            .filter(auth_user::ID.in_(&ids))
            .values(&["id", "username"])
            .await
            .map_err(|e| e.to_string())?;
        for user in &found {
            if let (Some(id), Some(name)) = (
                user.get("id").and_then(Value::as_i64),
                user.get("username").and_then(Value::as_str),
            ) {
                names.insert(id, name.to_string());
            }
        }
    }

    let record_labels = record_labels(&rows).await;

    Ok(rows
        .iter()
        .map(|row| {
            let field = |name: &str| row.get(name).map(String::as_str).unwrap_or("");
            let (table, pk, action) = (field("table_name"), field("row_pk"), field("action"));
            let actor = match field("actor") {
                "" => String::new(),
                raw => raw
                    .parse::<i64>()
                    .ok()
                    .and_then(|id| names.get(&id).cloned())
                    .unwrap_or_else(|| format!("User {raw}")),
            };
            // A deleted record has nowhere to link to, and a table the admin does not serve is not
            // linkable either.
            let linkable = action != "delete" && find_model(table).is_some();
            FeedItem {
                actor,
                verb: audit_verb(action),
                object: match record_labels.get(&(table.to_string(), pk.to_string())) {
                    Some(label) => format!("{table} {label}"),
                    None => format!("{table} #{pk}"),
                },
                object_link: linkable.then(|| crate::urls::admin_model_url(table, Some(pk))),
                at: field("at").to_string(),
            }
        })
        .collect())
}

/// `(table, pk) -> label` for the records the feed's events are about, so an event reads "created
/// order CANCEL-005" and not "created order #17". It is the label the audit log shows, read the same
/// way, one query per table.
///
/// A record has no entry, and the feed names it by its number, when it has no label to show, when
/// the admin does not serve its table, or when the event is a delete: that row is gone, and a new
/// row may since have taken its number, so a label found there would name the wrong record.
async fn record_labels(rows: &[HashMap<String, String>]) -> HashMap<(String, String), String> {
    let mut wanted: HashMap<&str, HashSet<String>> = HashMap::new();
    for row in rows {
        let field = |name: &str| row.get(name).map(String::as_str).unwrap_or("");
        if field("action") != "delete" {
            wanted
                .entry(field("table_name"))
                .or_default()
                .insert(field("row_pk").to_string());
        }
    }
    let mut found = HashMap::new();
    for (table, ids) in wanted {
        let Some((_, meta)) = find_model(table) else {
            continue;
        };
        let ids: Vec<String> = ids.into_iter().collect();
        let existing = crate::api::labels::existing_labels(&meta, &ids).await;
        for (pk, label) in existing.into_iter().flatten() {
            if let Some(label) = label {
                found.insert((table.to_string(), pk), label);
            }
        }
    }
    found
}

// =========================================================================
// Pure helpers (no I/O, so each is pinned by a unit test below)
// =========================================================================

/// Midnight UTC at the start of `day`.
fn day_start(day: NaiveDate) -> DateTime<Utc> {
    Utc.from_utc_datetime(&day.and_time(NaiveTime::MIN))
}

/// Counts per UTC day for the `days` days ending on `today`, oldest first, with days that have no
/// event as zero. Anything outside the window is ignored.
fn bucket_days(times: &[DateTime<Utc>], today: NaiveDate, days: i64) -> Vec<(NaiveDate, u64)> {
    let first = today - Duration::days(days - 1);
    let mut counts: BTreeMap<NaiveDate, u64> = BTreeMap::new();
    for time in times {
        let day = time.date_naive();
        if day >= first && day <= today {
            *counts.entry(day).or_insert(0) += 1;
        }
    }
    (0..days)
        .map(|back| {
            let day = first + Duration::days(back);
            (day, counts.get(&day).copied().unwrap_or(0))
        })
        .collect()
}

/// An instant as the ORM writes it into JSON (RFC 3339), or, failing that, the plain
/// `YYYY-MM-DD HH:MM:SS` a SQLite text column holds.
fn parse_instant(text: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(text)
        .map(|t| t.with_timezone(&Utc))
        .ok()
        .or_else(|| {
            NaiveDateTime::parse_from_str(text, "%Y-%m-%d %H:%M:%S%.f")
                .ok()
                .map(|naive| Utc.from_utc_datetime(&naive))
        })
}

/// The instants in column `column` of each JSON row. A value that is not an instant is left out and
/// counted in one warning, so a changed encoding shows up as a log line and not as a flat chart.
fn parse_instants(rows: &[Value], column: &str) -> Vec<DateTime<Utc>> {
    let mut unreadable = 0usize;
    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        match row
            .get(column)
            .and_then(Value::as_str)
            .and_then(parse_instant)
        {
            Some(time) => out.push(time),
            None => unreadable += 1,
        }
    }
    if unreadable > 0 {
        tracing::warn!(
            column,
            unreadable,
            "umbral-admin: a default widget skipped values that are not timestamps"
        );
    }
    out
}

/// A timestamp for a `date` table cell, as RFC 3339 in UTC: `2026-12-23T13:16:01Z`. The browser
/// shows it in the viewer's own zone; the server only keeps it exact. Text that is not a timestamp
/// is passed through as it is.
fn wire_instant(text: &str) -> String {
    match parse_instant(text) {
        Some(time) => time.to_rfc3339_opts(SecondsFormat::Secs, true),
        None => text.to_string(),
    }
}

fn plural(n: usize, one: &str) -> String {
    if n == 1 {
        format!("{n} {one}")
    } else {
        format!("{n} {one}s")
    }
}

fn models_caption(models: usize, plugins: usize) -> String {
    if models == 0 {
        "Nothing registered yet".to_string()
    } else {
        format!("Across {}", plural(plugins, "plugin"))
    }
}

fn users_caption(joined_in_30_days: i64) -> String {
    match joined_in_30_days {
        0 => "No one new in the last 30 days".to_string(),
        n => format!("{} joined in the last 30 days", format_thousands(n as f64)),
    }
}

fn staff_caption(signed_in_this_week: i64) -> String {
    match signed_in_this_week {
        0 => "No one signed in this week".to_string(),
        n => format!("{} signed in this week", format_thousands(n as f64)),
    }
}

fn files_caption(added_this_week: i64) -> String {
    match added_this_week {
        0 => "None added this week".to_string(),
        n => format!("{} added this week", format_thousands(n as f64)),
    }
}

fn changes_caption(today: i64, yesterday: i64) -> String {
    match today.cmp(&yesterday) {
        _ if today == 0 && yesterday == 0 => "All quiet".to_string(),
        std::cmp::Ordering::Greater => format!("{} more than yesterday", today - yesterday),
        std::cmp::Ordering::Less => format!("{} fewer than yesterday", yesterday - today),
        std::cmp::Ordering::Equal => "Same as yesterday".to_string(),
    }
}

/// `(plugin, number of models)` bars, alphabetical, with the app's own models (the implicit `app`
/// plugin) last.
fn plugin_points<'a>(owners: impl IntoIterator<Item = &'a str>) -> Vec<ChartPoint> {
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for owner in owners {
        *counts.entry(owner).or_insert(0) += 1;
    }
    let app = umbral::migrate::APP_PLUGIN_NAME;
    let mut points: Vec<ChartPoint> = counts
        .iter()
        .filter(|(owner, _)| **owner != app)
        .map(|(owner, n)| ChartPoint {
            x: (*owner).to_string(),
            y: *n as f64,
        })
        .collect();
    if let Some(n) = counts.get(app) {
        points.push(ChartPoint {
            x: app.to_string(),
            y: *n as f64,
        });
    }
    points
}

/// The migrations gauge: the ring says what it measures ("Applied"), and the line under it, which
/// carries the state's tone, says how much: the same `N of M applied` the databases screen shows,
/// with what is waiting or missing after it.
fn migration_gauge(applied: usize, pending: usize, missing: usize) -> RadialPayload {
    let total = applied + pending;
    let percent = if total == 0 {
        0.0
    } else {
        applied as f64 / total as f64 * 100.0
    };
    let gauge = RadialPayload::single("Applied", percent);
    let count = format!("{applied} of {total} applied");
    if missing > 0 {
        gauge.status(
            StatusTone::Error,
            format!("{count}, {missing} missing on disk"),
        )
    } else if pending > 0 {
        gauge.status(StatusTone::Warning, format!("{count}, {pending} waiting"))
    } else if total == 0 {
        // Nothing to apply is not a warning, and not a success worth a check either.
        gauge.status(StatusTone::Ok, "Nothing to apply")
    } else {
        gauge.status(StatusTone::Ok, count)
    }
}

fn backend_label(name: &str) -> String {
    match name {
        "sqlite" => "SQLite".to_string(),
        "postgres" => "PostgreSQL".to_string(),
        other => other.to_string(),
    }
}

/// `16.3 (Debian 16.3-1)` -> `16.3`.
fn short_version(version: &str) -> &str {
    version.split_whitespace().next().unwrap_or(version)
}

/// How an audit row's action reads in a sentence: `update` -> `updated`.
fn audit_verb(action: &str) -> String {
    match action {
        "create" => "created".to_string(),
        "update" => "updated".to_string(),
        "delete" => "deleted".to_string(),
        custom => match custom.strip_prefix("action:") {
            Some(name) => format!("ran {name} on"),
            None => custom.to_string(),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::permcheck::{Action, codename};

    fn at(text: &str) -> DateTime<Utc> {
        parse_instant(text).expect("a test timestamp")
    }

    #[test]
    fn codenames_follow_the_permissions_convention() {
        // The owner of each model, as `Plugin::name` registers it, and its table.
        assert_eq!(codename("auth", USER_TABLE, Action::View), VIEW_USERS);
        assert_eq!(
            codename("sessions", SESSION_TABLE, Action::View),
            VIEW_SESSIONS
        );
        assert_eq!(
            codename(umbral::migrate::APP_PLUGIN_NAME, AUDIT_TABLE, Action::View),
            VIEW_AUDIT
        );
        assert_eq!(codename("storage", FILE_TABLE, Action::View), VIEW_FILES);
    }

    #[test]
    fn the_audit_gate_is_the_one_the_audit_log_uses() {
        // `can_read_audit_log` asks for exactly this codename; a widget gated on anything else
        // could show a count to someone the audit log itself turns away.
        let held: HashSet<String> = [VIEW_AUDIT.to_string()].into();
        assert!(crate::permcheck::can_read_audit_log(Some(&held)));
        assert!(!crate::permcheck::can_read_audit_log(Some(&HashSet::new())));
    }

    #[test]
    fn a_source_is_met_by_its_table_and_always_by_always() {
        let tables: HashSet<String> = ["auth_user".to_string()].into();
        assert!(Source::Always.met_by(&HashSet::new()));
        assert!(Source::Table("auth_user").met_by(&tables));
        assert!(!Source::Table("media_file").met_by(&tables));
        assert!(!Source::Table("umbral_audit").met_by(&tables));
    }

    #[test]
    fn every_default_names_its_source_and_has_a_unique_key() {
        let all = all();
        assert_eq!(all.len(), 12);
        let keys: HashSet<&str> = all.iter().map(DefaultWidget::key).collect();
        assert_eq!(keys.len(), all.len(), "keys must be unique");
        let source_of = |key: &str| all.iter().find(|d| d.key() == key).unwrap().source();
        assert_eq!(source_of("default_signups"), Source::Table("auth_user"));
        assert_eq!(source_of("default_sessions"), Source::Table("session"));
        assert_eq!(
            source_of("default_audit_today"),
            Source::Table("umbral_audit")
        );
        assert_eq!(
            source_of("default_recent_changes"),
            Source::Table("umbral_audit")
        );
        assert_eq!(
            source_of("default_storage_files"),
            Source::Table("media_file")
        );
        assert_eq!(source_of("default_models"), Source::Always);
    }

    #[test]
    fn a_widget_with_no_source_is_left_out_and_the_rest_fill_the_row() {
        // No audit trail and no storage: the figures row loses one card, the lists row loses one, the
        // facts row loses one.
        let tables: HashSet<String> = ["auth_user".to_string(), "session".to_string()].into();
        let assembled = assemble_with(all(), false, &tables).expect("some widgets have sources");
        let keys: Vec<&str> = assembled.widgets.iter().map(|w| w.key).collect();
        assert!(!keys.contains(&"default_audit_today"));
        assert!(!keys.contains(&"default_recent_changes"));
        assert!(!keys.contains(&"default_storage_files"));
        assert!(keys.contains(&"default_signups"));
        let cols = |key: &str| {
            assembled
                .widgets
                .iter()
                .find(|w| w.key == key)
                .unwrap()
                .default_span
                .cols
        };
        // Three cards share the first row (4 each), a list alone takes the whole row, and two
        // facts are 6 each.
        assert_eq!(cols("default_models"), 4);
        assert_eq!(cols("default_users"), 4);
        assert_eq!(cols("default_sessions"), 4);
        assert_eq!(cols("default_recent_signups"), 12);
        assert_eq!(cols("default_active_staff"), 6);
        assert_eq!(cols("default_database"), 6);
    }

    #[test]
    fn a_full_section_is_four_figures_three_charts_two_lists_three_facts() {
        let tables: HashSet<String> = ["auth_user", "session", "umbral_audit", "media_file"]
            .iter()
            .map(|t| t.to_string())
            .collect();
        let assembled = assemble_with(all(), false, &tables).expect("everything is present");
        assert_eq!(assembled.title, SECTION_TITLE);
        assert_eq!(
            assembled.subtitle, None,
            "no subtitle on the staff's screen"
        );
        let cols: Vec<u8> = assembled
            .widgets
            .iter()
            .map(|w| w.default_span.cols)
            .collect();
        // figures: 3 3 3 3; charts: 6 3 3; lists: 6 6; facts: 4 4 4
        assert_eq!(cols, vec![3, 3, 3, 3, 6, 3, 3, 6, 6, 4, 4, 4]);
        assert_eq!(cols.iter().map(|c| u32::from(*c)).sum::<u32>(), 48);
    }

    #[test]
    fn without_signups_the_two_other_charts_take_six_each() {
        let list: Vec<DefaultWidget> = all()
            .into_iter()
            .filter(|d| d.key() != "default_signups")
            .collect();
        let assembled = assemble_with(list, true, &HashSet::new()).expect("sourceless ones remain");
        let cols = |key: &str| {
            assembled
                .widgets
                .iter()
                .find(|w| w.key == key)
                .unwrap()
                .default_span
                .cols
        };
        assert_eq!(cols("default_models_by_plugin"), 6);
        assert_eq!(cols("default_migrations"), 6);
    }

    #[test]
    fn a_widget_whose_size_the_developer_fixed_keeps_its_row_as_declared() {
        let list = vec![models().with_span(5, 1), sessions_for_test()];
        let assembled = assemble_with(list, true, &HashSet::new()).expect("models has no source");
        let cols: Vec<u8> = assembled
            .widgets
            .iter()
            .map(|w| w.default_span.cols)
            .collect();
        assert_eq!(
            cols,
            vec![5],
            "sessions has no source here, and models stays at 5"
        );
    }

    fn sessions_for_test() -> DefaultWidget {
        sessions()
    }

    #[test]
    fn nothing_available_means_no_section_at_all() {
        let list = vec![users(), sessions(), signups()];
        assert!(assemble_with(list, false, &HashSet::new()).is_none());
        assert!(assemble_with(Vec::new(), true, &HashSet::new()).is_none());
    }

    #[test]
    fn a_widget_listed_twice_is_kept_once() {
        let assembled = assemble_with(vec![models(), models()], true, &HashSet::new())
            .expect("models is sourceless");
        assert_eq!(assembled.widgets.len(), 1);
    }

    #[test]
    fn spread_hands_out_all_twelve_columns() {
        assert_eq!(spread(&[1, 1, 1, 1]), vec![3, 3, 3, 3]);
        assert_eq!(spread(&[1, 1, 1]), vec![4, 4, 4]);
        assert_eq!(spread(&[1, 1]), vec![6, 6]);
        assert_eq!(spread(&[1]), vec![12]);
        assert_eq!(spread(&[2, 1, 1]), vec![6, 3, 3]);
        assert_eq!(spread(&[2, 1]), vec![8, 4]);
        // 12 does not divide by 5: the rest goes to the first ones, and the row still sums to 12.
        assert_eq!(
            spread(&[1, 1, 1, 1, 1])
                .iter()
                .map(|c| u32::from(*c))
                .sum::<u32>(),
            12
        );
        assert!(spread(&[]).is_empty());
        assert!(spread(&[0, 0]).is_empty());
    }

    fn viewer(superuser: bool) -> AuthUser {
        AuthUser {
            id: 1,
            username: "viewer".to_string(),
            email: "viewer@example.com".to_string(),
            password_hash: String::new(),
            is_active: true,
            is_staff: true,
            is_superuser: superuser,
            date_joined: Utc::now(),
            last_login: None,
            email_verified_at: None,
        }
    }

    #[test]
    fn a_link_to_a_superuser_screen_is_given_only_to_a_superuser() {
        // Plugins and Databases are a superuser's screens: staff are not handed a link to a page that
        // turns them away.
        assert!(system_href(&viewer(false), "plugins", true).is_none());
        assert!(
            system_href(&viewer(true), "plugins", true)
                .expect("a superuser may open it")
                .ends_with("/system/plugins")
        );
        // The schema and the audit log are for any staff who can see the widget.
        assert!(
            system_href(&viewer(false), "schema", false)
                .expect("staff may open it")
                .ends_with("/system/schema")
        );
    }

    #[test]
    fn days_are_bucketed_in_utc_with_the_empty_ones_as_zero() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 23).unwrap();
        let times = [
            at("2026-12-23T00:00:00Z"),
            at("2026-12-23T23:59:59Z"),
            at("2026-12-21T12:00:00Z"),
            at("2026-12-10T12:00:00Z"), // outside the window
            at("2026-12-24T00:00:00Z"), // tomorrow, outside too
        ];
        let buckets = bucket_days(&times, today, 4);
        assert_eq!(
            buckets,
            vec![
                (NaiveDate::from_ymd_opt(2026, 12, 20).unwrap(), 0),
                (NaiveDate::from_ymd_opt(2026, 12, 21).unwrap(), 1),
                (NaiveDate::from_ymd_opt(2026, 12, 22).unwrap(), 0),
                (NaiveDate::from_ymd_opt(2026, 12, 23).unwrap(), 2),
            ]
        );
    }

    #[test]
    fn a_timestamp_is_read_from_rfc3339_or_from_a_sqlite_text_column() {
        assert_eq!(
            at("2026-12-23T13:16:01.092540Z"),
            at("2026-12-23 13:16:01.092540")
        );
        assert_eq!(at("2026-12-23T16:16:01+03:00"), at("2026-12-23T13:16:01Z"));
        assert!(parse_instant("last tuesday").is_none());
        let rows = vec![
            json!({ "date_joined": "2026-12-23T13:16:01Z" }),
            json!({ "date_joined": "not a time" }),
            json!({ "other": 1 }),
        ];
        assert_eq!(parse_instants(&rows, "date_joined").len(), 1);
    }

    #[test]
    fn a_date_cell_carries_the_instant_as_rfc_3339_and_other_text_untouched() {
        // The browser formats it in the viewer's own zone; the server only has to keep it exact.
        assert_eq!(wire_instant("2026-12-23T13:16:01Z"), "2026-12-23T13:16:01Z");
        assert_eq!(
            wire_instant("2026-12-23T16:16:01+03:00"),
            "2026-12-23T13:16:01Z",
            "an offset is folded into UTC"
        );
        assert_eq!(wire_instant("whenever"), "whenever");
    }

    #[test]
    fn captions_say_what_the_number_means() {
        assert_eq!(models_caption(14, 6), "Across 6 plugins");
        assert_eq!(models_caption(3, 1), "Across 1 plugin");
        assert_eq!(models_caption(0, 0), "Nothing registered yet");
        assert_eq!(users_caption(0), "No one new in the last 30 days");
        assert_eq!(users_caption(1_234), "1,234 joined in the last 30 days");
        assert_eq!(staff_caption(4), "4 signed in this week");
        assert_eq!(staff_caption(0), "No one signed in this week");
        assert_eq!(files_caption(64), "64 added this week");
        assert_eq!(files_caption(0), "None added this week");
        assert_eq!(changes_caption(27, 18), "9 more than yesterday");
        assert_eq!(changes_caption(3, 10), "7 fewer than yesterday");
        assert_eq!(changes_caption(5, 5), "Same as yesterday");
        assert_eq!(changes_caption(0, 0), "All quiet");
    }

    #[test]
    fn models_by_plugin_counts_per_plugin_with_the_app_last() {
        let points = plugin_points(["auth", "app", "admin", "auth", "sessions", "app", "app"]);
        let shown: Vec<(&str, f64)> = points.iter().map(|p| (p.x.as_str(), p.y)).collect();
        assert_eq!(
            shown,
            vec![
                ("admin", 1.0),
                ("auth", 2.0),
                ("sessions", 1.0),
                ("app", 3.0)
            ]
        );
    }

    #[test]
    fn the_migrations_gauge_says_caught_up_waiting_or_missing() {
        // The ring is always labelled by what it measures; the count is the sentence under it, the
        // same "N of M applied" the databases screen shows.
        let caught_up = migration_gauge(24, 0, 0);
        assert_eq!(caught_up.tracks[0].label, "Applied");
        assert_eq!(caught_up.tracks[0].value, 100.0);
        assert_eq!(
            caught_up.status,
            Some(WidgetStatus {
                tone: StatusTone::Ok,
                text: "24 of 24 applied".to_string()
            })
        );

        let waiting = migration_gauge(22, 2, 0);
        assert_eq!(waiting.tracks[0].label, "Applied");
        assert_eq!(
            waiting.status,
            Some(WidgetStatus {
                tone: StatusTone::Warning,
                text: "22 of 24 applied, 2 waiting".to_string()
            })
        );

        let missing = migration_gauge(5, 0, 1);
        assert_eq!(
            missing.status,
            Some(WidgetStatus {
                tone: StatusTone::Error,
                text: "5 of 5 applied, 1 missing on disk".to_string()
            })
        );

        // A file gone from disk outranks a waiting one: the error tone and the missing count win.
        let both = migration_gauge(3, 2, 1);
        assert_eq!(
            both.status,
            Some(WidgetStatus {
                tone: StatusTone::Error,
                text: "3 of 5 applied, 1 missing on disk".to_string()
            })
        );

        let none = migration_gauge(0, 0, 0);
        assert_eq!(none.tracks[0].label, "Applied");
        assert_eq!(none.tracks[0].value, 0.0);
        assert_eq!(
            none.status,
            Some(WidgetStatus {
                tone: StatusTone::Ok,
                text: "Nothing to apply".to_string()
            })
        );
    }

    #[test]
    fn the_database_reads_as_its_name_and_its_short_version() {
        assert_eq!(backend_label("postgres"), "PostgreSQL");
        assert_eq!(backend_label("sqlite"), "SQLite");
        assert_eq!(short_version("16.3 (Debian 16.3-1)"), "16.3");
        assert_eq!(short_version("3.45.1"), "3.45.1");
    }

    #[test]
    fn an_audit_action_reads_as_a_verb() {
        assert_eq!(audit_verb("create"), "created");
        assert_eq!(audit_verb("update"), "updated");
        assert_eq!(audit_verb("delete"), "deleted");
        assert_eq!(audit_verb("action:publish"), "ran publish on");
    }

    #[test]
    fn an_unreadable_card_is_a_dash_with_a_state_and_no_sentence_of_its_own() {
        let WidgetPayload::Card(card) = unreadable("default_users", "users", "boom") else {
            panic!("a card");
        };
        assert_eq!(card.value, "—");
        assert_eq!(card.state, Some(CardState::Unreadable));
        assert_eq!(
            card.subtitle, None,
            "the client words the state, so the sentence lives in one place"
        );
    }
}
