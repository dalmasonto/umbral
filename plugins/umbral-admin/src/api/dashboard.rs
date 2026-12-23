//! `<admin base>/api/dashboard/…`: the dashboard's catalog, layout, widget data
//! and CSV export.
//!
//! These four endpoints predate the Admin Data API and the template admin's
//! HTMX dashboard still calls them, so they keep their paths and their HTML
//! behaviour (a request carrying `HX-Request: true` is answered with the
//! widget's HTML fragment). What this module adds is what a single-page client
//! needs on top:
//!
//! - the catalog advertises every widget's **filters** (`period`, `date_range`,
//!   `datetime_range`, `choice`), so a client can draw the controls without
//!   fetching a payload first;
//! - the data answer reports each filter **as resolved** for this request (the
//!   URL, else this user's remembered pick, else the default) and whether the
//!   widget is `exportable`;
//! - every failure is the API's one JSON error envelope, not a redirect to the
//!   HTML login page or a bare string.
//!
//! Who may see a widget is decided in ONE place, `can_view_widget`, shared by
//! the catalog, the data endpoint and the export. Three copies of that rule is
//! how one of them quietly drifts and becomes the way around the other two.

use std::collections::{BTreeMap, HashMap, HashSet};

use axum::body::{Body, Bytes};
use axum::extract::{Path, RawQuery, State};
use axum::http::header::{CONTENT_DISPOSITION, CONTENT_TYPE};
use serde::Serialize;
use serde_json::{Value, json};
use umbral::web::{HeaderMap, IntoResponse, Json, Response, StatusCode};

use super::error::ApiError;
use super::window::{parse_day_window, parse_window};
use super::{csrf, gate};
use crate::AdminState;
use crate::handlers::dashboard::{can_view_widget, resolve_widget_params, widget_fragment};
use crate::models;
use crate::util::is_htmx;
use crate::widgets::{
    CatalogEntry, CatalogSection, FilterSpec, Span, Widget, WidgetFilter, WidgetFilterKind,
    WidgetInstance,
};

/// A filter as the data answer reports it: the declaration plus what is in
/// force for this request. `carry` / `carry_lead` (query fragments that exist
/// to drive the HTML templates) are deliberately not part of it.
#[derive(Serialize)]
struct ResolvedFilter {
    #[serde(flatten)]
    spec: FilterSpec,
    /// The value in force, for a period or a choice.
    #[serde(skip_serializing_if = "Option::is_none")]
    active: Option<String>,
    /// The window in force, for a date range or a date-and-time range.
    #[serde(skip_serializing_if = "Option::is_none")]
    active_start: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    active_end: Option<String>,
}

impl From<&WidgetFilter> for ResolvedFilter {
    fn from(f: &WidgetFilter) -> Self {
        Self {
            spec: FilterSpec::from(f),
            active: f.active.clone(),
            active_start: f.active_start.clone(),
            active_end: f.active_end.clone(),
        }
    }
}

/// The registered widget called `key`, or the 404 that says there is none.
fn widget_named<'a>(state: &'a AdminState, key: &str) -> Result<&'a Widget, ApiError> {
    state
        .widget_catalog
        .iter()
        .find(|w| w.key == key)
        .ok_or_else(|| ApiError::NotFound(format!("There is no widget `{key}`.")))
}

/// 403 unless the viewer may see `widget` (its view's gate and its own).
async fn may_view(
    state: &AdminState,
    user: &umbral_auth::AuthUser,
    widget: &Widget,
) -> Result<(), ApiError> {
    if can_view_widget(state, user, widget).await {
        Ok(())
    } else {
        Err(ApiError::Forbidden(
            "You do not have permission to see this widget.",
        ))
    }
}

/// A run of widgets the dashboard draws under one heading, as this viewer sees it.
struct Group<'a> {
    /// `None` for the widgets that are in no dashboard section: the ones a custom
    /// view declares, which the data endpoint serves like any other.
    section: Option<CatalogSection>,
    widgets: Vec<&'a Widget>,
}

/// The widgets `user` may see, grouped the way the dashboard declares them.
///
/// Sections come in declaration order, each with the widgets of it the viewer
/// may see; a section with none left is absent. `section.index` is the section's
/// position as declared (the implicit "Widgets" section for `register_widget`
/// last), the same number for every viewer, so a viewer who may not see one
/// section sees a gap in the numbers. The widgets that are in no section follow
/// as one group with no section. A widget key appears once, in the first place it
/// is declared.
///
/// This is the one definition of who sees what and where it sits. The catalog
/// draws from it, and so does the check on a saved layout, so the two cannot
/// disagree about which widgets exist or which section holds them.
async fn visible_groups<'a>(state: &'a AdminState, user: &umbral_auth::AuthUser) -> Vec<Group<'a>> {
    let mut groups: Vec<Group<'a>> = Vec::new();
    let mut placed: HashSet<&str> = HashSet::new();
    for (index, declared) in state.dashboard_sections.iter().enumerate() {
        let mut widgets = Vec::new();
        for w in &declared.widgets {
            if !placed.contains(w.key) && can_view_widget(state, user, w).await {
                placed.insert(w.key);
                widgets.push(w);
            }
        }
        if !widgets.is_empty() {
            groups.push(Group {
                section: Some(CatalogSection {
                    index,
                    title: declared.title.clone(),
                    subtitle: declared.subtitle.clone(),
                }),
                widgets,
            });
        }
    }
    let mut loose = Vec::new();
    for w in state.widget_catalog.iter() {
        if !placed.contains(w.key) && can_view_widget(state, user, w).await {
            placed.insert(w.key);
            loose.push(w);
        }
    }
    if !loose.is_empty() {
        groups.push(Group {
            section: None,
            widgets: loose,
        });
    }
    groups
}

/// `GET /api/dashboard/catalog`: the widgets this viewer may see, section by
/// section, in the order and at the size they arranged them, each with the filters
/// it declares.
///
/// Every entry carries the `section` it is declared in (`{ index, title, subtitle }`,
/// `null` for a widget that is in none), and the list runs section by section in
/// the order the developer declared them, so a client groups by `section.index`
/// and draws a heading over each group. The arrangement is the viewer's saved
/// layout, applied to each section on its own by the SAME function the template
/// dashboard uses ([`crate::view::apply_saved_layout`]), so the two admins cannot
/// disagree about where a widget goes: saved widgets first, in saved order and at
/// their saved size; every other widget after them, in registration order (a newly
/// installed plugin's widget appears rather than vanishing); an entry naming a
/// widget that is gone, or that the viewer may not see, is ignored, and so is a
/// saved size the layout `PUT` would refuse (that widget keeps its default size).
/// A widget never leaves its section, however the saved order reads. `span` is the
/// size in force; `default_span` stays the size the widget was registered with.
pub(crate) async fn catalog(
    State(state): State<AdminState>,
    headers: HeaderMap,
) -> Result<Json<Vec<CatalogEntry>>, ApiError> {
    let user = gate::staff(&headers).await?;
    let groups: Vec<Vec<CatalogEntry>> = visible_groups(&state, &user)
        .await
        .into_iter()
        .map(|group| {
            group
                .widgets
                .into_iter()
                .map(|w| CatalogEntry::for_widget(w, group.section.clone(), w.default_span.clone()))
                .collect()
        })
        .collect();
    let layout = crate::view::saved_layout(user.id).await;
    Ok(Json(arrange(groups, &layout, user.id)))
}

/// The entries of every group, each group ordered and sized by `layout`, through
/// the template admin's own [`crate::view::apply_saved_layout`] (one rule, no copy).
///
/// The groups reach that function as the section list it takes, one JSON section
/// per group, and the arranged list is read back onto the entries. A saved span the
/// layout `PUT` would refuse never gets here: that function leaves such a widget at
/// its default size and logs a warning (see [`Span::is_valid`]).
fn arrange(
    groups: Vec<Vec<CatalogEntry>>,
    layout: &[WidgetInstance],
    user_id: i64,
) -> Vec<CatalogEntry> {
    let sections: Vec<Value> = groups
        .iter()
        .map(|entries| {
            let widgets: Vec<Value> = entries
                .iter()
                .map(|e| {
                    json!({ "key": e.key, "span": { "cols": e.span.cols, "rows": e.span.rows } })
                })
                .collect();
            json!({ "widgets": widgets })
        })
        .collect();
    let arranged = crate::view::apply_saved_layout(sections, layout, user_id);
    let mut by_key: HashMap<String, CatalogEntry> = groups
        .into_iter()
        .flatten()
        .map(|e| (e.key.to_string(), e))
        .collect();
    let mut out = Vec::with_capacity(by_key.len());
    for w in arranged
        .iter()
        .filter_map(|section| section["widgets"].as_array())
        .flatten()
    {
        let Some(mut entry) = w["key"].as_str().and_then(|k| by_key.remove(k)) else {
            continue;
        };
        if let Ok(span) = serde_json::from_value::<Span>(w["span"].clone()) {
            entry.span = span;
        }
        out.push(entry);
    }
    out
}

/// `GET /api/dashboard/layout`: the viewer's saved layout (`[]` until they
/// save one). The answer is the stored JSON array itself.
pub(crate) async fn layout(headers: HeaderMap) -> Result<Response, ApiError> {
    let user = gate::staff(&headers).await?;
    let prefs = models::fetch_or_default(user.id).await.map_err(|e| {
        tracing::error!(error = %e, "umbral-admin: api: reading the dashboard layout failed");
        ApiError::Internal
    })?;
    Ok(([(CONTENT_TYPE, "application/json")], prefs.dashboard_layout).into_response())
}

/// Check a layout a client sends and turn it into what is stored.
///
/// The layout is an array of `{ key, span: { cols, rows } }` (a
/// [`WidgetInstance`]): `cols` 1 to 12, `rows` 1 to 255, each widget at most once,
/// and every `key` a widget the viewer may see. Writing is stricter than reading
/// (a stored entry for a widget that has since gone is ignored when the
/// dashboard is drawn): a key that names no widget, and a key that names one the
/// viewer may not see, are refused with the SAME words, so the answer cannot be
/// used to find which hidden widgets exist. Every bad entry is reported at once,
/// keyed `layout[i]`; an empty array is valid and means "back to the default
/// arrangement".
///
/// The entries run section by section, in the order the catalog lists the
/// sections ([`visible_groups`]): a widget that turns up after one from a LATER
/// section is a widget moved out of its own section, and is refused (`"A widget
/// stays in its section."`) where the same stored order would only be ignored
/// when read. Entries need not name every widget, only keep that order.
async fn validate_layout(
    state: &AdminState,
    user: &umbral_auth::AuthUser,
    raw: &Value,
) -> Result<Vec<WidgetInstance>, ApiError> {
    fn flag(problems: &mut BTreeMap<String, Vec<String>>, at: &str, message: &str) {
        problems
            .entry(at.to_string())
            .or_default()
            .push(message.to_string());
    }
    let mut problems: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let Some(entries) = raw.as_array() else {
        flag(
            &mut problems,
            "layout",
            "The layout must be an array of { key, span: { cols, rows } }.",
        );
        return Err(ApiError::Validation {
            fields: problems,
            non_field: Vec::new(),
        });
    };

    // Where each widget the viewer may see sits: the position of its group, which
    // is the order the entries must keep.
    let ranks: HashMap<&str, usize> = visible_groups(state, user)
        .await
        .iter()
        .enumerate()
        .flat_map(|(rank, group)| group.widgets.iter().map(move |w| (w.key, rank)))
        .collect();
    let mut furthest = 0;
    let mut seen: HashSet<&str> = HashSet::new();
    let mut layout = Vec::with_capacity(entries.len());
    for (i, entry) in entries.iter().enumerate() {
        let at = format!("layout[{i}]");
        let Some(key) = entry.get("key").and_then(Value::as_str) else {
            flag(
                &mut problems,
                &at,
                "Each entry needs a `key`: a widget's key.",
            );
            continue;
        };
        let mut ok = true;
        let cols = entry.pointer("/span/cols").and_then(Value::as_u64);
        let rows = entry.pointer("/span/rows").and_then(Value::as_u64);
        let cols = cols.filter(|c| (1..=u64::from(Span::MAX_COLS)).contains(c));
        let rows = rows.filter(|r| (1..=u64::from(u8::MAX)).contains(r));
        if cols.is_none() {
            flag(
                &mut problems,
                &at,
                "`span.cols` must be a whole number from 1 to 12.",
            );
            ok = false;
        }
        if rows.is_none() {
            flag(
                &mut problems,
                &at,
                "`span.rows` must be a whole number from 1 to 255.",
            );
            ok = false;
        }
        match ranks.get(key) {
            None => {
                flag(&mut problems, &at, "Unknown widget.");
                ok = false;
            }
            Some(&rank) if rank < furthest => {
                flag(&mut problems, &at, "A widget stays in its section.");
                ok = false;
            }
            Some(&rank) => furthest = rank,
        }
        if !seen.insert(key) {
            flag(&mut problems, &at, "Each widget may appear only once.");
            ok = false;
        }
        if let (true, Some(cols), Some(rows)) = (ok, cols, rows) {
            layout.push(WidgetInstance {
                key: key.to_string(),
                span: Span {
                    cols: cols as u8,
                    rows: rows as u8,
                },
            });
        }
    }
    if problems.is_empty() {
        Ok(layout)
    } else {
        Err(ApiError::Validation {
            fields: problems,
            non_field: Vec::new(),
        })
    }
}

/// `PUT /api/dashboard/layout`: save the viewer's layout.
///
/// The body is an array of `{ key, span: { cols, rows } }`, checked by
/// [`validate_layout`] (a `422` keyed `layout[i]` for each bad entry, an unknown or
/// forbidden widget included, and a widget placed outside its section); `[]` resets
/// to the default arrangement. A body that
/// is not JSON at all is a `400`. What is stored is the validated layout, not the
/// bytes the client sent.
pub(crate) async fn save_layout(
    State(state): State<AdminState>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Json<Value>, ApiError> {
    csrf::verify(&headers)?;
    let user = gate::staff(&headers).await?;
    let raw: Value = serde_json::from_slice(&body)
        .map_err(|_| ApiError::BadRequest("The layout must be valid JSON.".to_string()))?;
    let layout = validate_layout(&state, &user, &raw).await?;

    let mut prefs = models::fetch_or_default(user.id).await.map_err(|e| {
        tracing::error!(error = %e, "umbral-admin: api: reading the dashboard prefs failed");
        ApiError::Internal
    })?;
    prefs.dashboard_layout = serde_json::to_string(&layout).map_err(|e| {
        tracing::error!(error = %e, "umbral-admin: api: serialising the dashboard layout failed");
        ApiError::Internal
    })?;
    models::upsert(prefs).await.map_err(|e| {
        tracing::error!(error = %e, "umbral-admin: api: saving the dashboard layout failed");
        ApiError::Internal
    })?;
    Ok(Json(json!({ "ok": true })))
}

/// Refuse a range the widget cannot honour, before anything is computed or
/// remembered.
///
/// A widget that declares a `datetime_range` or a `date_range` filter takes its
/// window as `?start=` and `?end=`, read by the same rules the audit trail uses
/// (see [`super::window`]): instants with an offset for the first, calendar days
/// for the second. A time with no offset, a day that is not `YYYY-MM-DD`, an
/// unparseable value or an `end` out of order (not after the `start` for instants,
/// before the `start` for days, whose two ends are both included) is the usual
/// `422` keyed `start` or `end`, never a silent fallback to "no window" that would
/// draw every row as if it were the answer. A widget's range is a pair, so one end
/// alone is refused too; both empty is the deliberate "cleared". Because this
/// runs first, a refused value is never saved as the user's sticky pick.
///
/// A widget with neither filter ignores `start` and `end`, as it always has.
fn check_window(widget: &Widget, query: &str) -> Result<(), ApiError> {
    let filters = widget.effective_filters();
    let has = |kind: fn(&WidgetFilterKind) -> bool| filters.iter().any(|f| kind(&f.kind));
    let instants = has(|k| matches!(k, WidgetFilterKind::DateTimeRange));
    let days = has(|k| matches!(k, WidgetFilterKind::DateRange));
    if !instants && !days {
        return Ok(());
    }
    let params: HashMap<String, String> = serde_urlencoded::from_str(query)
        .map_err(|e| ApiError::BadRequest(format!("The query string is malformed: {e}")))?;
    let mut problems: BTreeMap<String, Vec<String>> = BTreeMap::new();
    // A widget declares one range filter (see `Widget::filter`), so it is one or the other.
    let (has_start, has_end) = if instants {
        let w = parse_window(&params, &mut problems);
        (w.start.is_some(), w.end.is_some())
    } else {
        let w = parse_day_window(&params, &mut problems);
        (w.start.is_some(), w.end.is_some())
    };
    if problems.is_empty() {
        let lone = match (has_start, has_end) {
            (true, false) => Some(("end", "start")),
            (false, true) => Some(("start", "end")),
            _ => None,
        };
        if let Some((missing, given)) = lone {
            problems
                .entry(missing.to_string())
                .or_default()
                .push(format!(
                    "Send `{missing}` as well as `{given}`, or leave both empty."
                ));
        }
    }
    if problems.is_empty() {
        Ok(())
    } else {
        Err(ApiError::Validation {
            fields: problems,
            non_field: Vec::new(),
        })
    }
}

/// `GET /api/dashboard/widgets/{key}/data`: compute one widget.
///
/// JSON for a client; an HTML fragment for an HTMX swap. A `datetime_range` or
/// `date_range` the server cannot honour is a `422` (see [`check_window`]).
pub(crate) async fn data(
    State(state): State<AdminState>,
    headers: HeaderMap,
    Path(key): Path<String>,
    RawQuery(query): RawQuery,
) -> Result<Response, ApiError> {
    let user = gate::staff(&headers).await?;
    let widget = widget_named(&state, &key)?;
    may_view(&state, &user, widget).await?;

    let query = query.unwrap_or_default();
    check_window(widget, &query)?;
    let (params, filters) = resolve_widget_params(&user, widget.key, widget, &query).await;
    let payload = widget.data.call(user, params.clone()).await;
    let exportable = payload.to_csv().is_some();

    if is_htmx(&headers) {
        return Ok(widget_fragment(
            widget, &payload, &params, &filters, exportable, &query,
        ));
    }
    let payload = serde_json::to_value(&payload).map_err(|e| {
        tracing::error!(
            error = %e,
            widget = widget.key,
            "umbral-admin: api: serialising a widget payload failed"
        );
        ApiError::Internal
    })?;
    Ok(Json(json!({
        "key": widget.key,
        "kind": widget.kind.as_str(),
        "title": widget.title,
        "payload": payload,
        "filters": filters.iter().map(ResolvedFilter::from).collect::<Vec<_>>(),
        "exportable": exportable,
    }))
    .into_response())
}

/// `GET /api/dashboard/widgets/{key}/export.csv`: what the widget shows, as the
/// file itself.
///
/// It runs the widget's own data closure with the SAME resolved filters the
/// dashboard is showing, so the file you download is the chart you are looking
/// at. An export that ignored the filters would hand someone a spreadsheet that
/// disagrees with the screen they exported it from.
pub(crate) async fn export(
    State(state): State<AdminState>,
    headers: HeaderMap,
    Path(key): Path<String>,
    RawQuery(query): RawQuery,
) -> Result<Response, ApiError> {
    let user = gate::staff(&headers).await?;
    let widget = widget_named(&state, &key)?;
    may_view(&state, &user, widget).await?;

    let query = query.unwrap_or_default();
    check_window(widget, &query)?;
    let (params, _) = resolve_widget_params(&user, widget.key, widget, &query).await;
    let payload = widget.data.call(user, params).await;
    let csv = payload.to_csv().ok_or_else(|| {
        ApiError::NotFound(format!(
            "Widget `{}` renders a shape that has no rows to export.",
            widget.key
        ))
    })?;

    Response::builder()
        .status(StatusCode::OK)
        .header(CONTENT_TYPE, "text/csv; charset=utf-8")
        .header(
            CONTENT_DISPOSITION,
            format!("attachment; filename=\"{}.csv\"", widget.key),
        )
        .body(Body::from(csv))
        .map_err(|e| {
            tracing::error!(error = %e, "umbral-admin: api: building the CSV response failed");
            ApiError::Internal
        })
}
