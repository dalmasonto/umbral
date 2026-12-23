//! The HTML fragment the template admin's HTMX swap replaces a widget body with.

use minijinja::context;
use umbral::web::{IntoResponse, Response};

use crate::engine::render;
use crate::error::AdminError;
use crate::widgets::{Widget, WidgetFilter, WidgetParams, WidgetPayload};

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
