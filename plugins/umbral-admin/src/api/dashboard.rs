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

use std::collections::{BTreeMap, HashMap};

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
use crate::widgets::{CatalogEntry, FilterSpec, Widget, WidgetFilter, WidgetFilterKind};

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

/// `GET /api/dashboard/catalog`: the widgets this viewer may add to a
/// dashboard, each with the filters it declares.
pub(crate) async fn catalog(
    State(state): State<AdminState>,
    headers: HeaderMap,
) -> Result<Json<Vec<CatalogEntry>>, ApiError> {
    let user = gate::staff(&headers).await?;
    let mut entries = Vec::with_capacity(state.widget_catalog.len());
    for w in state.widget_catalog.iter() {
        if !can_view_widget(&state, &user, w).await {
            continue;
        }
        entries.push(CatalogEntry {
            key: w.key,
            title: w.title.clone(),
            kind: w.kind.as_str().to_string(),
            default_span: w.default_span.clone(),
            filters: w.effective_filters().iter().map(FilterSpec::from).collect(),
        });
    }
    Ok(Json(entries))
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

/// `PUT /api/dashboard/layout`: save the viewer's layout. The body is the JSON
/// to store; what it must contain is the client's contract with the page that
/// reads it back, so the server checks only that it is JSON.
pub(crate) async fn save_layout(headers: HeaderMap, body: Bytes) -> Result<Json<Value>, ApiError> {
    csrf::verify(&headers)?;
    let user = gate::staff(&headers).await?;
    let layout: Value = serde_json::from_slice(&body)
        .map_err(|_| ApiError::BadRequest("The layout must be valid JSON.".to_string()))?;

    let mut prefs = models::fetch_or_default(user.id).await.map_err(|e| {
        tracing::error!(error = %e, "umbral-admin: api: reading the dashboard prefs failed");
        ApiError::Internal
    })?;
    prefs.dashboard_layout = layout.to_string();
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
/// unparseable value or an `end` that is not after the `start` is the usual `422`
/// keyed `start` or `end`, never a silent fallback to "no window" that would draw
/// every row as if it were the answer. A widget's range is a pair, so one end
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
