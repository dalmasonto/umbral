//! The two built-in dashboard widgets, and what the dashboard's JSON endpoints
//! (`crate::api::dashboard`) share with the template admin's HTMX swap.

use minijinja::context;
use umbral::orm::DynQuerySet;
use umbral::web::{IntoResponse, Response};

use crate::AdminState;
use crate::discovery::find_model;
use crate::engine::render;
use crate::error::AdminError;
use crate::models;
use crate::widgets::{
    BarPayload, ChartPoint, FeedItem, FeedPayload, Series, Span, Widget, WidgetDataFn,
    WidgetFilter, WidgetFilterKind, WidgetKind, WidgetParams, WidgetPayload,
};

// =========================================================================
// Built-in widgets
// =========================================================================

/// `Models by plugin` bar chart — counts every model the migration
/// registry knows about, grouped by plugin. Cheap to compute and
/// always present.
pub fn builtin_total_models_widget() -> Widget {
    Widget {
        key: "umbral_total_models",
        title: "Models by Plugin".to_string(),
        kind: WidgetKind::Bar,
        default_span: Span { cols: 4, rows: 2 },
        permission: None,
        default_period: None,
        filters: Vec::new(),
        data: WidgetDataFn::new(|_user| async move {
            let points = models_by_plugin_points();
            WidgetPayload::Bar(BarPayload {
                series: vec![Series {
                    name: "models".to_string(),
                    points,
                }],
                x_type: "plugin".to_string(),
            })
        }),
    }
}

fn models_by_plugin_points() -> Vec<ChartPoint> {
    let mut assigned = std::collections::HashSet::new();
    let mut points: Vec<ChartPoint> = Vec::new();

    for plugin in umbral::migrate::registered_plugins() {
        let models = umbral::migrate::models_for_plugin(&plugin);
        for model in &models {
            assigned.insert(model.table.clone());
        }
        if !models.is_empty() {
            points.push(ChartPoint {
                x: plugin,
                y: models.len() as f64,
            });
        }
    }

    let app_count = umbral::migrate::registered_models()
        .into_iter()
        .filter(|model| !assigned.contains(&model.table))
        .count();
    if app_count > 0 {
        points.push(ChartPoint {
            x: "app".to_string(),
            y: app_count as f64,
        });
    }

    points.sort_by(|a, b| match (a.x.as_str(), b.x.as_str()) {
        ("app", "app") => std::cmp::Ordering::Equal,
        ("app", _) => std::cmp::Ordering::Greater,
        (_, "app") => std::cmp::Ordering::Less,
        _ => a.x.cmp(&b.x),
    });
    points
}

/// `Recent signups` feed — last 5 `auth_user` rows ordered by
/// `date_joined`. Gracefully degrades to an empty list if the table
/// is absent (e.g. an admin-only install where `AuthPlugin` isn't
/// registered), so this widget never breaks the dashboard.
///
/// Goes through [`DynQuerySet`] keyed off the `auth_user` `ModelMeta`
/// — that way the widget works against any custom user model
/// `AuthPlugin::<U>` registers, not just the built-in `AuthUser`. If
/// the registry doesn't know about an `auth_user` table (the
/// degraded-install case), the widget returns an empty feed.
pub fn builtin_recent_users_widget() -> Widget {
    Widget {
        key: "umbral_recent_users",
        title: "Recent Signups".to_string(),
        kind: WidgetKind::Feed,
        default_span: Span { cols: 4, rows: 2 },
        permission: None,
        default_period: None,
        filters: Vec::new(),
        data: WidgetDataFn::new(|_user| async move {
            let items = match find_model("auth_user") {
                Some((_, meta)) => {
                    let rows = DynQuerySet::for_meta(&meta)
                        .select_cols(&["username".to_string(), "date_joined".to_string()])
                        .order_by_col("date_joined", true)
                        .limit(5)
                        .fetch_as_strings()
                        .await;
                    match rows {
                        Ok(rows) => rows
                            .into_iter()
                            .map(|r| FeedItem {
                                actor: r.get("username").cloned().unwrap_or_default(),
                                verb: "signed".to_string(),
                                object: "up".to_string(),
                                object_link: None,
                                at: r.get("date_joined").cloned().unwrap_or_default(),
                            })
                            .collect(),
                        Err(e) => {
                            tracing::debug!(error = %e, "umbral_recent_users: auth_user fetch failed; empty feed");
                            vec![]
                        }
                    }
                }
                None => vec![],
            };
            // Auto-resolve "View all →" to the admin's auth_user
            // changelist — works for any UserModel registered with
            // AuthPlugin since the table name is read from the
            // ModelMeta we already looked up.
            let mut payload = FeedPayload::new(items);
            if let Some((_, meta)) = find_model("auth_user") {
                payload.view_all_url = Some(format!(
                    "{}/{}/",
                    crate::branding::current().base_path,
                    meta.table,
                ));
            }
            WidgetPayload::Feed(payload)
        }),
    }
}

// =========================================================================
// Shared with the JSON API (`crate::api::dashboard`)
// =========================================================================

/// Who may see a widget, in one place: the view-level permission gate
/// (`state.widget_gates`, for a widget that belongs to a permission-gated custom
/// view) AND the widget's own permission (`widget.permission`).
///
/// The catalog, the data endpoint and the CSV export all ask THIS function. When
/// they each carried their own copy, a widget could be hidden from the catalog
/// and still readable through its export, which is the kind of drift that turns
/// into the way round the other two (gaps7 #132).
pub(crate) async fn can_view_widget(
    state: &AdminState,
    user: &umbral_auth::AuthUser,
    widget: &Widget,
) -> bool {
    if let Some(code) = state.widget_gates.get(widget.key) {
        if !crate::permcheck::has_codename(user, code).await {
            return false;
        }
    }
    if let Some(code) = widget.permission {
        if !crate::permcheck::has_codename(user, code).await {
            return false;
        }
    }
    true
}

/// The HTML fragment an HTMX swap replaces a widget body with.
///
/// `query` is the request's raw query string: the export link in the fragment
/// carries it, so the file matches the chart on screen.
pub(crate) fn widget_fragment(
    widget: &Widget,
    payload: &WidgetPayload,
    params: &WidgetParams,
    filters: &[WidgetFilter],
    exportable: bool,
    query: &str,
) -> Response {
    let to_value = |what: &str, value: Result<serde_json::Value, serde_json::Error>| {
        value.map_err(|e| {
            AdminError::Render(format!(
                "could not serialise the {what} of widget `{}`: {e}",
                widget.key
            ))
        })
    };
    let payload_json = match to_value("payload", serde_json::to_value(payload)) {
        Ok(v) => v,
        Err(e) => return e.into_response(),
    };
    let filters_json = match to_value("filters", serde_json::to_value(filters)) {
        Ok(v) => v,
        Err(e) => return e.into_response(),
    };
    // Declared vs. synthesized: a line chart with no declared filters keeps its
    // own inline chip strip (the historic behaviour). One that declares filters
    // hands rendering to the generic strip and suppresses its chips, so a widget
    // never shows two competing period strips.
    let has_declared_filters = !widget.filters.is_empty();
    match render(
        "admin/widget_data.html",
        context!(
            kind                 => widget.kind.as_str(),
            title                => widget.title.clone(),
            payload              => payload_json,
            widget_key           => widget.key,
            active_period        => params.period.clone().unwrap_or_default(),
            filters              => filters_json,
            has_declared_filters => has_declared_filters,
            exportable           => exportable,
            export_query         => query.to_string(),
        ),
    ) {
        Ok(html) => html.into_response(),
        Err(e) => e.into_response(),
    }
}

/// Resolve a widget's per-request params + filter states.
///
/// Shared by the data and export endpoints so a CSV can never be computed from
/// different filters than the chart it came from.
pub(crate) async fn resolve_widget_params(
    user: &umbral_auth::AuthUser,
    key: &str,
    widget: &Widget,
    raw_query: &str,
) -> (WidgetParams, Vec<WidgetFilter>) {
    let user = user.clone();
    let key = key.to_string();

    // Per-request parameters parsed from the query string.
    // Closures registered via `WidgetDataFn::with_params` read
    // these to vary the response (`?period=7d`, etc.); closures
    // registered via plain `::new` see them dropped.
    let mut params = WidgetParams::from_query(raw_query);

    // gaps2 #11 round 2 — period resolution priority:
    //
    //   1. URL `?period=` (explicit user click on a chip THIS visit).
    //   2. User's saved override at
    //      `preferences.dashboard.widget_periods.<key>`.
    //   3. Widget's registration-time `default_period`.
    //
    // When the URL carries an explicit `?period=`, we ALSO persist
    // it as the user's new preference — chip clicks become sticky
    // across reloads / tabs / devices without any extra UI surface
    // or HTMX wiring.
    if let Some(explicit) = params.period.clone() {
        if let Err(e) = models::set_widget_period(user.id, &key, &explicit).await {
            tracing::warn!(
                user = user.id,
                widget = %key,
                period = %explicit,
                error = %e,
                "gaps2 #11: failed to persist widget period (continuing render)"
            );
        }
    } else {
        if let Ok(Some(saved)) = models::get_widget_period(user.id, &key).await {
            params.period = Some(saved);
        } else if let Some(default) = widget.default_period {
            params.period = Some(default.to_string());
        }
    }

    // Declarative filters resolve on the same ladder the period does:
    //
    //   1. an explicit value in THIS request's query string,
    //   2. the value this user last picked (sticky, persisted),
    //   3. the filter's registration-time default.
    //
    // An explicit pick is persisted so it survives a reload — the same deal
    // period chips already got, extended to every control. The resolved value
    // is written back into `params` so the data closure sees the user's choice
    // even when the URL is bare, which is what makes a bookmarked /admin land
    // on the dashboard you left rather than a reset one.
    let mut filters = widget.effective_filters();
    let saved = models::get_widget_filters(user.id, &key)
        .await
        .unwrap_or_default();

    for filter in &mut filters {
        match &filter.kind {
            WidgetFilterKind::DateRange => {
                // A date range is two params, and a half-specified range is not
                // a range — only persist and apply it when both ends are given.
                if let (Some(s), Some(e)) = (params.start.clone(), params.end.clone()) {
                    let _ = models::set_widget_filter(user.id, &key, "start", &s).await;
                    let _ = models::set_widget_filter(user.id, &key, "end", &e).await;
                } else {
                    if params.start.is_none() {
                        params.start = saved.get("start").cloned();
                    }
                    if params.end.is_none() {
                        params.end = saved.get("end").cloned();
                    }
                }
                filter.active_start = params.start.clone();
                filter.active_end = params.end.clone();
            }
            WidgetFilterKind::DateTimeRange => {
                // `from` / `to` are a pick when EITHER is in the request, and a
                // half pick is not completed from an older one: "from 08:00"
                // with no end is not a window, and splicing it onto yesterday's
                // end would show data nobody asked for. Only a whole, valid
                // window is remembered, or a deliberate clear (both ends sent
                // empty), so a typo cannot become the sticky choice.
                let sent = params.raw.contains_key("from") || params.raw.contains_key("to");
                if sent {
                    let cleared = params.choice("from").is_none() && params.choice("to").is_none();
                    if params.datetime_range().is_some() || cleared {
                        for end in ["from", "to"] {
                            let value = params.raw.get(end).cloned().unwrap_or_default();
                            if let Err(e) =
                                models::set_widget_filter(user.id, &key, end, &value).await
                            {
                                tracing::warn!(
                                    user = user.id, widget = %key, end, error = %e,
                                    "admin: failed to persist widget filter (continuing render)"
                                );
                            }
                        }
                    }
                } else {
                    for end in ["from", "to"] {
                        if let Some(v) = saved.get(end).filter(|v| !v.is_empty()) {
                            params.raw.insert(end.to_string(), v.clone());
                        }
                    }
                }
                // Report only a window that is actually in force.
                if params.datetime_range().is_some() {
                    filter.active_start = params.raw.get("from").cloned();
                    filter.active_end = params.raw.get("to").cloned();
                }
            }
            WidgetFilterKind::Period { .. } => {
                // Resolved above; mirror it so the chip strip highlights.
                filter.active = params.period.clone().or(filter.default.clone());
            }
            WidgetFilterKind::Choice { .. } => {
                let fk = filter.key.clone();
                if let Some(explicit) = params.raw.get(&fk).cloned() {
                    if let Err(e) = models::set_widget_filter(user.id, &key, &fk, &explicit).await {
                        tracing::warn!(
                            user = user.id, widget = %key, filter = %fk, error = %e,
                            "admin: failed to persist widget filter (continuing render)"
                        );
                    }
                    filter.active = Some(explicit);
                } else {
                    let resolved = saved.get(&fk).cloned().or_else(|| filter.default.clone());
                    if let Some(v) = &resolved {
                        params.raw.insert(fk, v.clone());
                    }
                    filter.active = resolved;
                }
            }
        }
    }

    // Each control must carry the OTHER controls' current values in its URL.
    // Without this, clicking "30d" on a widget filtered to status=paid would
    // navigate to `?period=30d` alone and silently drop the status — the filter
    // strip would lie about what the user is looking at.
    //
    // What a filter contributes is the query parameters that reproduce its
    // value: its own key for a period or a choice, but TWO parameters for a
    // range, and not the same two for every kind of range (`start`/`end` for
    // whole days, `from`/`to` for instants). Naming them from the kind keeps one
    // range from being carried under the other's names.
    let contributions: Vec<(String, Vec<(String, String)>)> = filters
        .iter()
        .map(|f| {
            let pairs = match (&f.kind, &f.active_start, &f.active_end) {
                (WidgetFilterKind::DateRange, Some(s), Some(e)) => {
                    vec![
                        ("start".to_string(), s.clone()),
                        ("end".to_string(), e.clone()),
                    ]
                }
                (WidgetFilterKind::DateTimeRange, Some(s), Some(e)) => {
                    vec![
                        ("from".to_string(), s.clone()),
                        ("to".to_string(), e.clone()),
                    ]
                }
                _ => f
                    .active
                    .iter()
                    .map(|v| (f.key.clone(), v.clone()))
                    .collect(),
            };
            (f.key.clone(), pairs)
        })
        .collect();
    for filter in &mut filters {
        let mut carry = String::new();
        for (other_key, pairs) in &contributions {
            if *other_key == filter.key {
                continue;
            }
            for (name, value) in pairs {
                carry.push_str(&format!(
                    "&{}={}",
                    crate::util::urlencoding_simple(name),
                    crate::util::urlencoding_simple(value)
                ));
            }
        }
        filter.carry_lead = carry.trim_start_matches('&').to_string();
        filter.carry = carry;
    }

    (params, filters)
}
