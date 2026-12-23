//! Every admin write runs as the signed-in user, through the admin.
//!
//! `umbral_audit` records who made a change (`actor`) and where it came from
//! (`source`), and both are AMBIENT: the actor is read from the request's
//! routing context and the source from the audit-source scope, not from the
//! write. Nothing sets them for the admin unless the admin does, so without this
//! an admin edit that reaches the audit trail would read "nobody, from nowhere".
//!
//! [`scope_writes`] is a router layer that scopes every request that can change
//! data (any method except GET, HEAD and OPTIONS) to the signed-in user with
//! source `admin`, in ONE place, so the template admin and the JSON API cannot
//! differ and a route added later is covered by construction. Reads are not
//! touched: they never write, so they pay nothing for it.
//!
//! The existing routing context is extended, not replaced, so a tenant or a
//! Postgres session variable the application scoped the request with survives.

use std::future::Future;

use axum::extract::Request;
use axum::http::Method;
use axum::middleware::Next;
use axum::response::Response;

/// The change-origin tag every admin write is recorded under.
pub(crate) const SOURCE: &str = "admin";

/// Run `fut` as the admin user `user_id`, recorded as coming from the admin.
pub(crate) async fn write_scope<F: Future>(user_id: i64, fut: F) -> F::Output {
    let mut ctx = (*umbral::db::route_context()).clone();
    ctx.set_user(user_id.to_string());
    umbral::db::route_context_scope(ctx, umbral::orm::audit::with_audit_source(SOURCE, fut)).await
}

/// The layer: scope every non-read request to the signed-in user.
///
/// A request with no session passes through unscoped: whatever handler it
/// reaches refuses it, and a write with no user in scope records no actor, which
/// is the honest answer.
pub(crate) async fn scope_writes(req: Request, next: Next) -> Response {
    if matches!(*req.method(), Method::GET | Method::HEAD | Method::OPTIONS) {
        return next.run(req).await;
    }
    match umbral_auth::current_session_user_id(req.headers()).await {
        Some(user_id) => write_scope(user_id, next.run(req)).await,
        None => next.run(req).await,
    }
}
