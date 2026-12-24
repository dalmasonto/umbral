//! The Admin Data API: JSON endpoints under `<admin base>/api/` that the
//! single-page admin is built on.
//!
//! Everything it serves is derived from code the developer wrote (the model
//! registry, `AdminModel` configuration, registered widgets and views) or from
//! the viewer's own stored state. Every endpoint:
//!
//! - authenticates through [`gate::staff`] and checks permissions on the
//!   server (responses are pre-filtered, never "hidden but present");
//! - fails with the one [`ApiError`] envelope (JSON, never a redirect);
//! - derives every URL it emits from the configured admin base path.
//!
//! Design: `docs/superpowers/specs/2026-12-23-admin-spa-design.md` and
//! `docs/admin-backend/backend-prd.md` §5–9. User docs:
//! `documentation/docs/v0.0.1/admin/data-api.mdx`.
//!
//! # Adding an endpoint
//!
//! - **One module per resource** under `api/`, handlers as
//!   `pub(crate) async fn … -> Result<_, ApiError>`. Never build an error
//!   response by hand: every failure is an [`error::ApiError`] variant, so the
//!   envelope stays one shape.
//! - **Gate first.** `gate::staff(&headers)` for an admin-wide screen;
//!   `model::resolve(&headers, table, Perm::X)` for a per-model one (401, then
//!   404, then 403, always in that order). A screen only a superuser may see
//!   returns `ApiError::Forbidden(..)` after the staff gate.
//! - **A mutation starts with `csrf::verify(&headers)?`**, before any lookup.
//! - **Mount from your module**: give it `pub(crate) fn mount(router, base)`
//!   and `pub(crate) fn route_specs(base)`, and add one line for each below.
//!   That keeps this file the only place a new module touches.
//! - **Never return or describe a hidden column**
//!   (`labels::is_hidden_column`): secrets, private columns, hashes.
//! - **Related records are links** `{ id, table, label }`; the label is only
//!   revealed when the viewer may view the related model
//!   (`list::related_labels`).
//! - **ORM only**: no `sqlx::query` in plugin code (CLAUDE.md). Read-only
//!   introspection goes through core accessors, never a raw connection.
//! - **Tests** use `tests/api_support` (`signed_in`, `Browser::get/send`,
//!   `grant_perm`): real rows, the real router, a permitted and a forbidden
//!   viewer per endpoint.
//! - **Docs**: a section per endpoint in
//!   `documentation/docs/v0.0.1/admin/data-api.mdx`.

mod action_runner;
mod actions;
mod audit;
mod bootstrap;
mod catalog;
mod csrf;
mod custom_views;
mod dashboard;
mod error;
pub(crate) mod file_url;
mod gate;
pub(crate) mod history;
mod inline_rows;
pub(crate) mod labels;
mod list;
mod model;
mod nav;
mod options;
mod palette;
pub(crate) mod password;
mod prefs;
mod records;
mod schema;
mod schema_model;
mod session;
mod system;
pub(crate) mod uploads;
pub(crate) mod window;

use axum::Router;
use axum::extract::DefaultBodyLimit;
use axum::routing::{any, get, patch, post};
use umbral::routes::RouteSpec;
use umbral::web::{IntoResponse, Response};

use crate::AdminState;

/// Mount the API's routes onto the admin router under `<base>/api/`.
///
/// `base` is the configured admin base path (`""` when mounted at the root),
/// so every route honours `AdminPlugin::at(..)` exactly like the template
/// routes do.
pub(crate) fn mount(router: Router<AdminState>, base: &str) -> Router<AdminState> {
    let router = router
        .route(&format!("{base}/api/bootstrap"), get(bootstrap::bootstrap))
        .route(&format!("{base}/api/login"), post(session::login))
        .route(&format!("{base}/api/logout"), post(session::logout))
        .route(&format!("{base}/api/nav"), get(nav::nav))
        .route(&format!("{base}/api/prefs"), patch(prefs::patch))
        .route(
            &format!("{base}/api/dashboard/catalog"),
            get(dashboard::catalog),
        )
        .route(
            &format!("{base}/api/dashboard/layout"),
            get(dashboard::layout).put(dashboard::save_layout),
        )
        .route(
            &format!("{base}/api/dashboard/widgets/{{key}}/data"),
            get(dashboard::data),
        )
        .route(
            &format!("{base}/api/dashboard/widgets/{{key}}/export.csv"),
            get(dashboard::export),
        )
        .route(
            &format!("{base}/api/models/{{table}}"),
            get(list::list).merge(
                post(records::create).layer(DefaultBodyLimit::max(uploads::MAX_REQUEST_BYTES)),
            ),
        )
        .route(
            &format!("{base}/api/models/{{table}}/schema"),
            get(schema::schema),
        )
        .route(
            &format!("{base}/api/models/{{table}}/actions/{{key}}"),
            post(action_runner::run),
        )
        .route(
            &format!("{base}/api/models/{{table}}/{{id}}/history"),
            get(history::history),
        )
        .route(
            &format!("{base}/api/models/{{table}}/{{field}}/options"),
            get(options::options),
        )
        .route(
            &format!("{base}/api/models/{{table}}/{{field}}/options/resolve"),
            get(options::resolve),
        )
        // A static segment (`schema`, `typescript`, `history`) wins over the
        // `{id}` parameter, so a record whose key is literally one of those is
        // not reachable here.
        .route(
            &format!("{base}/api/models/{{table}}/{{id}}"),
            get(records::detail).delete(records::delete).merge(
                patch(records::update).layer(DefaultBodyLimit::max(uploads::MAX_REQUEST_BYTES)),
            ),
        )
        .route(
            &format!("{base}/api/uploads"),
            post(uploads::upload).layer(DefaultBodyLimit::max(uploads::MAX_REQUEST_BYTES)),
        );
    // The read-only schema, audit and system endpoints mount from their own
    // modules, one line each.
    let router = catalog::mount(router, base);
    let router = schema_model::mount(router, base);
    let router = audit::mount(router, base);
    let router = palette::mount(router, base);
    let router = custom_views::mount(router, base);
    let router = file_url::mount(router, base);
    let router = system::mount(router, base);
    // Everything else under `<base>/api/` is the API's own 404, in its error envelope, for every
    // method. Without these the single-page admin's catch-all (`<base>/{*path}`) would answer a
    // mistyped API URL with the HTML shell and a 200. A more specific route above always wins.
    router
        .route(&format!("{base}/api"), any(|| async { unknown_route() }))
        .route(
            &format!("{base}/api/{{*rest}}"),
            any(|| async { unknown_route() }),
        )
}

/// The answer for a path under `<base>/api/` that no route claims: the API's own 404 in its one
/// error envelope. [`mount`] answers with it for the paths it can name; the single-page admin's
/// catch-all (`spa.rs`) calls it too, as a backstop for any path under `api/` that routing hands
/// it anyway, so a mistyped API URL never comes back as the HTML shell with a 200.
pub(crate) fn unknown_route() -> Response {
    error::ApiError::NotFound("There is no such API route.".to_string()).into_response()
}

/// The API's routes for the dev-mode route list (the companion of [`mount`]).
/// Keep it in step with the `.route(..)` calls above.
pub(crate) fn route_specs(base: &str) -> Vec<RouteSpec> {
    let at = |suffix: &str| format!("{base}/api{suffix}");
    let mut specs = vec![
        RouteSpec::new(at("/bootstrap"), vec!["GET"]),
        RouteSpec::new(at("/login"), vec!["POST"]),
        RouteSpec::new(at("/logout"), vec!["POST"]),
        RouteSpec::new(at("/nav"), vec!["GET"]),
        RouteSpec::new(at("/prefs"), vec!["PATCH"]),
        RouteSpec::new(at("/dashboard/catalog"), vec!["GET"]),
        RouteSpec::new(at("/dashboard/layout"), vec!["GET", "PUT"]),
        RouteSpec::new(at("/dashboard/widgets/{key}/data"), vec!["GET"]),
        RouteSpec::new(at("/dashboard/widgets/{key}/export.csv"), vec!["GET"]),
        RouteSpec::new(at("/uploads"), vec!["POST"]),
        RouteSpec::new(at("/models/{table}"), vec!["GET", "POST"]),
        RouteSpec::new(at("/models/{table}/schema"), vec!["GET"]),
        RouteSpec::new(at("/models/{table}/actions/{key}"), vec!["POST"]),
        RouteSpec::new(at("/models/{table}/{id}/history"), vec!["GET"]),
        RouteSpec::new(at("/models/{table}/{field}/options"), vec!["GET"]),
        RouteSpec::new(at("/models/{table}/{field}/options/resolve"), vec!["GET"]),
        RouteSpec::new(at("/models/{table}/{id}"), vec!["GET", "PATCH", "DELETE"]),
    ];
    specs.extend(catalog::route_specs(base));
    specs.extend(schema_model::route_specs(base));
    specs.extend(audit::route_specs(base));
    specs.extend(palette::route_specs(base));
    specs.extend(custom_views::route_specs(base));
    specs.extend(file_url::route_specs(base));
    specs.extend(system::route_specs(base));
    specs
}
