//! `GET <admin base>/api/views/{path}` — a custom admin view
//! (`AdminPlugin::view`) as JSON, for the single-page admin to draw with the
//! same grid it draws the dashboard with.
//!
//! ```json
//! { "path": "reports/sales", "title": "Sales report", "subtitle": null,
//!   "icon": "bar-chart", "group": "Reports",
//!   "sections": [ { "index": 0, "title": "This month", "subtitle": null,
//!                   "widgets": [ { "key", "title", "kind", "default_span",
//!                                  "span", "filters" } ] } ] }
//! ```
//!
//! Each widget is a dashboard catalog entry, so one component draws both, and its
//! data and CSV export are the dashboard's own `dashboard/widgets/{key}/data` and
//! `…/export.csv` routes: a view's widgets are registered in the same catalog.
//!
//! Who sees what is exactly what the template page enforced: unknown path is a
//! 404; a view whose own permission the viewer lacks is a 403 (and a superuser-only
//! view needs a superuser, with or without `PermissionsPlugin`); inside an allowed
//! view a widget the viewer may not see is ABSENT, not an error, and a section
//! left with no widget is absent too. One rule decides a widget
//! ([`crate::handlers::dashboard::can_view_widget`]), the same one the dashboard
//! catalog, the data endpoint and the export use.
//!
//! A view is a fixed page: its sections and widgets come in the order and at
//! the size the developer declared, and a viewer's saved dashboard arrangement is
//! neither applied nor written. (The template admin let a drag on a view overwrite
//! the dashboard's saved layout, which is a bug and not carried over.) A view
//! hidden from the sidebar with `.hide()` is still served here: hidden is about
//! navigation, not access.

use axum::Router;
use axum::extract::{Path, State};
use axum::routing::get;
use serde_json::{Value, json};
use umbral::routes::RouteSpec;
use umbral::web::{HeaderMap, Json};

use super::error::ApiError;
use super::gate;
use crate::AdminState;
use crate::handlers::dashboard::can_view_widget;
use crate::permcheck;
use crate::widgets::{CatalogEntry, Widget};

/// Mount the custom-view route under `<base>/api/`. The path of a view contains
/// slashes (`reports/sales`), so it is captured whole.
pub(crate) fn mount(router: Router<AdminState>, base: &str) -> Router<AdminState> {
    router.route(&format!("{base}/api/views/{{*path}}"), get(view))
}

/// This module's routes for the dev-mode route list (the companion of [`mount`]).
pub(crate) fn route_specs(base: &str) -> Vec<RouteSpec> {
    vec![RouteSpec::new(
        format!("{base}/api/views/{{*path}}"),
        vec!["GET"],
    )]
}

/// A widget as the dashboard catalog describes it, at its declared size.
///
/// It is `CatalogEntry::for_widget`, the one constructor the dashboard's own
/// catalog calls, so the two cannot describe the same widget differently. The
/// entry carries no section: a view's widgets are already listed inside the
/// view's own sections.
fn entry(w: &Widget) -> CatalogEntry {
    CatalogEntry::for_widget(w, None, w.default_span.clone())
}

/// `GET views/{path}`, see the module documentation.
///
/// Errors, in order: 401 (staff gate), 404 for a path no view has, 403 when the
/// viewer lacks the view's permission.
pub(crate) async fn view(
    State(state): State<AdminState>,
    headers: HeaderMap,
    Path(path): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let user = gate::staff(&headers).await?;
    let slug = crate::views::normalize_path(&path);
    let Some(view) = state.custom_views.iter().find(|v| v.slug() == slug) else {
        return Err(ApiError::NotFound(format!("There is no view `{slug}`.")));
    };
    if let Some(code) = view.permission() {
        if !permcheck::has_codename(&user, code).await {
            return Err(ApiError::Forbidden(
                "You do not have permission to open this page.",
            ));
        }
    }

    let mut sections: Vec<Value> = Vec::new();
    for (index, section) in view.sections().iter().enumerate() {
        let mut widgets: Vec<CatalogEntry> = Vec::new();
        for w in &section.widgets {
            if can_view_widget(&state, &user, w).await {
                widgets.push(entry(w));
            }
        }
        if widgets.is_empty() {
            continue;
        }
        // `index` is the section's position as DECLARED, so two sections with the
        // same title stay two, and it does not shift when an earlier section is
        // left out for this viewer.
        sections.push(json!({
            "index": index,
            "title": section.title,
            "subtitle": section.subtitle,
            "widgets": widgets,
        }));
    }

    Ok(Json(json!({
        "path": view.path(),
        "title": view.title(),
        "subtitle": view.subtitle(),
        "icon": view.icon(),
        "group": view.group(),
        "sections": sections,
    })))
}
