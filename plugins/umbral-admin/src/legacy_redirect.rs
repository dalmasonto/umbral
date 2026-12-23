//! The 308 redirects that keep the template admin's URLs working once the single-page admin
//! replaces it (gaps8 #92).
//!
//! The template admin served a model's list at `<base>/<table>/`, one record at
//! `<base>/<table>/<id>` and a custom view at `<base>/custom-views/<path>/`. Bookmarks,
//! documentation and emails still carry those. The single-page admin keeps the same things at
//! `<base>/models/<table>[/<id>]` and `<base>/views/<path>` (see [`crate::urls`]),
//! so [`redirect_legacy`], mounted as a layer over the admin routes, answers
//! `308 Permanent Redirect` to the new place.
//!
//! Three rules keep it from ever taking a URL that is not legacy:
//!
//! - only a REGISTERED model redirects, so `/admin/nonsense/` is the 404 it always was;
//! - the single-page admin's own first segments win (`models`, `system`, `views`, `login`,
//!   `api`, `assets`, `csp-probe`), even for a model whose table has that name, so a redirect
//!   can never loop or shadow a screen;
//! - only `GET` and `HEAD` are redirected: a write to an old URL is not silently re-aimed.
//!
//! The query string is not carried over: the template admin's parameters mean nothing to the
//! single-page admin.
//!
//! Mounted in `AdminPlugin::routes` as a layer next to `write_scope::scope_writes`. As a layer it sees
//! a request before routing, so it works wherever the single-page admin sits under the base.

use axum::extract::Request;
use axum::http::Method;
use axum::middleware::Next;
use axum::response::{IntoResponse, Redirect, Response};

/// First path segments the single-page admin owns. A request starting with one is never legacy.
const SPA_SEGMENTS: [&str; 7] = [
    "api",
    "assets",
    "csp-probe",
    "login",
    "models",
    "system",
    "views",
];

/// Second segments of the template admin's own routes (`/<table>/new`, `/<table>/rows`, ...).
/// None of them was ever a record id, so none is redirected as one.
const TEMPLATE_VERBS: [&str; 8] = [
    "action",
    "actions",
    "columns",
    "create",
    "filter-dialog",
    "new",
    "new-sheet",
    "rows",
];

/// Where the legacy URL `path` lives now, or `None` when it is not a legacy URL.
///
/// `base` is the admin base path (`"/admin"`, or `""`), `spa_prefix` where the single-page admin
/// is mounted under it ([`crate::spa::SPA_PREFIX`], `""`) and `is_model` says whether a table
/// is a registered admin model.
pub(crate) fn legacy_target(
    base: &str,
    spa_prefix: &str,
    path: &str,
    is_model: impl Fn(&str) -> bool,
) -> Option<String> {
    let rest = path.strip_prefix(base)?.strip_prefix('/')?;
    let rest = rest.strip_suffix('/').unwrap_or(rest);
    if rest.is_empty() {
        return None;
    }
    let segments: Vec<&str> = rest.split('/').collect();
    if segments
        .iter()
        .any(|segment| segment.is_empty() || *segment == "." || *segment == "..")
    {
        return None;
    }
    let is_table = |table: &str| !SPA_SEGMENTS.contains(&table) && is_model(table);
    match segments.as_slice() {
        ["custom-views", view @ ..] if !view.is_empty() => {
            Some(format!("{base}{spa_prefix}/views/{}", view.join("/")))
        }
        [table] if is_table(table) => Some(format!("{base}{spa_prefix}/models/{table}")),
        [table, id] if is_table(table) && !TEMPLATE_VERBS.contains(id) => {
            Some(format!("{base}{spa_prefix}/models/{table}/{id}"))
        }
        _ => None,
    }
}

/// The layer's whole behaviour, with its three inputs passed in so it can be driven over HTTP
/// without a booted app. [`redirect_legacy`] is this with the real ones.
pub(crate) async fn redirect_with(
    req: Request,
    next: Next,
    base: &str,
    spa_prefix: &str,
    is_model: impl Fn(&str) -> bool,
) -> Response {
    let target = matches!(*req.method(), Method::GET | Method::HEAD)
        .then(|| legacy_target(base, spa_prefix, req.uri().path(), is_model))
        .flatten();
    match target {
        Some(target) => Redirect::permanent(&target).into_response(),
        None => next.run(req).await,
    }
}

/// The layer to mount: the configured base path, where the single-page admin sits, and the
/// registry's own answer to "is this a model" (the call every per-model API route makes).
pub(crate) async fn redirect_legacy(req: Request, next: Next) -> Response {
    let base = crate::branding::current().base_path;
    redirect_with(req, next, &base, crate::spa::SPA_PREFIX, |table| {
        crate::discovery::find_model(table).is_some()
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::Router;
    use axum::body::Body;
    use axum::http::{StatusCode, header};
    use tower::ServiceExt;

    fn is_model(table: &str) -> bool {
        // `models` is registered on purpose: a model whose table is a name the single-page admin
        // owns must still not be redirected.
        matches!(table, "post" | "order" | "models" | "app")
    }

    fn target(path: &str) -> Option<String> {
        legacy_target("/admin", crate::spa::SPA_PREFIX, path, is_model)
    }

    #[test]
    fn a_list_and_a_record_redirect_to_the_models_screens() {
        assert_eq!(
            target("/admin/post/").as_deref(),
            Some("/admin/models/post")
        );
        assert_eq!(target("/admin/post").as_deref(), Some("/admin/models/post"));
        assert_eq!(
            target("/admin/post/7").as_deref(),
            Some("/admin/models/post/7")
        );
        assert_eq!(
            target("/admin/post/7/").as_deref(),
            Some("/admin/models/post/7")
        );
    }

    #[test]
    fn a_custom_view_redirects_with_its_whole_path() {
        assert_eq!(
            target("/admin/custom-views/security/rls/").as_deref(),
            Some("/admin/views/security/rls")
        );
        assert_eq!(
            target("/admin/custom-views/reports").as_deref(),
            Some("/admin/views/reports")
        );
        assert_eq!(target("/admin/custom-views/"), None, "no view named");
    }

    #[test]
    fn the_target_follows_where_the_single_page_admin_is_mounted() {
        assert_eq!(
            legacy_target("/admin", "", "/admin/post/7", is_model).as_deref(),
            Some("/admin/models/post/7"),
            "after the move to the base path"
        );
        assert_eq!(
            legacy_target("", "", "/post/", is_model).as_deref(),
            Some("/models/post"),
            "with no base path at all"
        );
    }

    #[test]
    fn a_model_named_app_is_an_ordinary_legacy_url() {
        // `app` was reserved while the single-page admin lived under `<base>/app/`. It is not
        // any more: the old list URL of a model with that table name redirects like any other.
        assert_eq!(target("/admin/app/").as_deref(), Some("/admin/models/app"));
    }

    #[test]
    fn only_a_registered_model_redirects() {
        assert_eq!(target("/admin/nonsense/"), None);
        assert_eq!(target("/admin/nonsense/7"), None);
    }

    #[test]
    fn the_single_page_admins_own_segments_win_even_over_a_model_with_that_name() {
        for path in [
            "/admin/models/",
            "/admin/models/post",
            "/admin/models/post/7",
            "/admin/system/audit",
            "/admin/views/security/rls",
            "/admin/login",
            "/admin/api/models/post",
            "/admin/assets/index.js",
            "/admin/csp-probe",
        ] {
            assert_eq!(target(path), None, "{path} is the single-page admin's own");
        }
    }

    #[test]
    fn the_template_admins_own_routes_are_not_taken_for_a_record_id() {
        for path in [
            "/admin/post/new",
            "/admin/post/create",
            "/admin/post/rows",
            "/admin/post/action",
            "/admin/post/new-sheet",
            "/admin/post/filter-dialog",
        ] {
            assert_eq!(target(path), None, "{path} was never a record");
        }
        assert_eq!(
            target("/admin/post/7/edit"),
            None,
            "deeper paths are left alone"
        );
    }

    #[test]
    fn nothing_outside_the_base_path_or_malformed_is_redirected() {
        for path in [
            "/other/post/",
            "/administrator/post/",
            "/admin",
            "/admin/",
            "/admin/post//7",
            "/admin/post/..",
            "/admin/post/.",
        ] {
            assert_eq!(target(path), None, "{path}");
        }
    }

    fn app() -> Router {
        Router::new()
            .route(
                "/{*rest}",
                axum::routing::any(|| async { (StatusCode::OK, "served by the route table") }),
            )
            .layer(axum::middleware::from_fn(
                |req: Request, next: Next| async move {
                    redirect_with(req, next, "/admin", crate::spa::SPA_PREFIX, is_model).await
                },
            ))
    }

    async fn send(method: Method, uri: &str) -> Response {
        app()
            .oneshot(
                axum::http::Request::builder()
                    .method(method)
                    .uri(uri)
                    .body(Body::empty())
                    .expect("request"),
            )
            .await
            .expect("response")
    }

    fn location(resp: &Response) -> &str {
        resp.headers()
            .get(header::LOCATION)
            .and_then(|v| v.to_str().ok())
            .unwrap_or_else(|| panic!("no Location header on {}", resp.status()))
    }

    #[tokio::test]
    async fn a_get_to_a_legacy_url_is_a_308_to_the_new_place() {
        let list = send(Method::GET, "/admin/post/").await;
        assert_eq!(list.status(), StatusCode::PERMANENT_REDIRECT);
        assert_eq!(location(&list), "/admin/models/post");

        let record = send(Method::GET, "/admin/post/7").await;
        assert_eq!(record.status(), StatusCode::PERMANENT_REDIRECT);
        assert_eq!(location(&record), "/admin/models/post/7");

        let view = send(Method::GET, "/admin/custom-views/security/rls/").await;
        assert_eq!(view.status(), StatusCode::PERMANENT_REDIRECT);
        assert_eq!(location(&view), "/admin/views/security/rls");
    }

    #[tokio::test]
    async fn a_head_is_redirected_the_same_way() {
        let resp = send(Method::HEAD, "/admin/post/").await;
        assert_eq!(resp.status(), StatusCode::PERMANENT_REDIRECT);
        assert_eq!(location(&resp), "/admin/models/post");
    }

    #[tokio::test]
    async fn a_write_to_a_legacy_url_is_not_re_aimed() {
        for method in [Method::POST, Method::PUT, Method::PATCH, Method::DELETE] {
            let resp = send(method.clone(), "/admin/post/7").await;
            assert_eq!(
                resp.status(),
                StatusCode::OK,
                "{method} must reach the route table untouched"
            );
        }
    }

    #[tokio::test]
    async fn a_url_that_is_not_legacy_reaches_the_route_table() {
        for path in [
            "/admin/models/post",
            "/admin/nonsense/",
            "/admin/post/new",
            "/elsewhere/post/",
        ] {
            let resp = send(Method::GET, path).await;
            assert_eq!(resp.status(), StatusCode::OK, "{path}");
            assert!(resp.headers().get(header::LOCATION).is_none(), "{path}");
        }
    }
}
