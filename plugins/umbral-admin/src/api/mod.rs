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

mod actions;
mod audit;
mod bootstrap;
mod catalog;
mod csrf;
mod error;
mod gate;
mod labels;
mod list;
mod model;
mod nav;
mod schema;
mod session;
mod sidebar;
mod system;

use axum::Router;
use axum::routing::{get, post};

use crate::AdminState;

/// Mount the API's routes onto the admin router under `<base>/api/`.
///
/// `base` is the configured admin base path (`""` when mounted at the root),
/// so every route honours `AdminPlugin::at(..)` exactly like the template
/// routes do.
pub(crate) fn mount(router: Router<AdminState>, base: &str) -> Router<AdminState> {
    router
        .route(&format!("{base}/api/bootstrap"), get(bootstrap::bootstrap))
        .route(&format!("{base}/api/login"), post(session::login))
        .route(&format!("{base}/api/logout"), post(session::logout))
        .route(&format!("{base}/api/nav"), get(nav::nav))
        .route(&format!("{base}/api/models/{{table}}"), get(list::list))
        .route(
            &format!("{base}/api/models/{{table}}/schema"),
            get(schema::schema),
        )
        .route(
            &format!("{base}/api/models/{{table}}/typescript"),
            get(catalog::typescript),
        )
        .route(&format!("{base}/api/schema/graph"), get(catalog::graph))
        .route(&format!("{base}/api/schema/views"), get(catalog::views))
        .route(&format!("{base}/api/audit"), get(audit::list))
        .route(&format!("{base}/api/audit/{{id}}"), get(audit::detail))
        .route(
            &format!("{base}/api/system/databases"),
            get(system::databases),
        )
        .route(&format!("{base}/api/system/plugins"), get(system::plugins))
        .route(
            &format!("{base}/api/system/migrations"),
            get(system::migrations),
        )
}
