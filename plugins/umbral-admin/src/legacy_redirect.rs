//! The 308 redirects that keep the admin's old URLs working once the single-page admin
//! replaces the template admin (gaps8 #92).
//!
//! The template admin served a model's list at `<base>/<table>/`, one record at
//! `<base>/<table>/<id>`, its add form at `<base>/<table>/new` and a custom view at
//! `<base>/custom-views/<path>/`. Bookmarks, documentation and emails still carry those. The
//! single-page admin keeps the same things at `<base>/models/<table>[/<id>]`,
//! `<base>/models/<table>?mode=create` (the list with the create sheet open) and
//! `<base>/views/<path>` (see [`crate::urls`]), so [`redirect_legacy`], mounted as a layer over
//! the admin routes, answers `308 Permanent Redirect` to the new place.
//!
//! The single-page admin itself lived under `<base>/app/` before it took over the base, and
//! bookmarks of that exist too. Every URL it had there is the URL it has now with the prefix in
//! front, so `<base>/app[/<rest>]` redirects to `<base>/<rest>`. Without the redirect those URLs
//! fall to the shell, which answers 200 for any path, and the router in the browser has no
//! `/app/...` screen to show.
//!
//! Four rules keep it from ever taking a URL that is not legacy:
//!
//! - only a REGISTERED model redirects, so `/admin/nonsense/` is the 404 it always was;
//! - the single-page admin's own first segments win (`models`, `system`, `views`, `login`,
//!   `api`, `assets`, `csp-probe`), even for a model whose table has that name, so a redirect
//!   can never loop or shadow a screen;
//! - a model whose table is literally `app` keeps its own list and record URLs, which are the
//!   template admin's `/app/` and `/app/<id>`; only the deeper paths under `app` are the old
//!   single-page prefix;
//! - only `GET` and `HEAD` are redirected: a write to an old URL is not silently re-aimed.
//!
//! The template admin's query string is not carried over: its parameters mean nothing to the
//! single-page admin. The old single-page prefix's is: it is that admin's own (`?page=`, `?q=`,
//! a login `next`) and means the same thing at the new place.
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
/// None of them was ever a record id, so none is redirected as one. (`new`, the add form, is
/// redirected, but to the create sheet and by its own rule.)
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

/// The first segment the single-page admin had before it took over the base path
/// (`<base>/app/...`).
const OLD_SPA_PREFIX: &str = "app";

/// Where the legacy URL `path` (with its `query`, when it has one) lives now, as the full
/// `Location` value, or `None` when it is not a legacy URL.
///
/// `base` is the admin base path (`"/admin"`, or `""`), `spa_prefix` where the single-page admin
/// is mounted under it ([`crate::spa::SPA_PREFIX`], `""`) and `is_model` says whether a table
/// is a registered admin model. Only the old single-page prefix keeps the query; see the module
/// docs.
pub(crate) fn legacy_target(
    base: &str,
    spa_prefix: &str,
    path: &str,
    query: Option<&str>,
    is_model: impl Fn(&str) -> bool,
) -> Option<String> {
    let rest = path.strip_prefix(base)?.strip_prefix('/')?;
    let rest = rest.strip_suffix('/').unwrap_or(rest);
    if rest.is_empty() {
        return None;
    }
    let segments: Vec<&str> = rest.split('/').collect();
    // The old-prefix rule echoes the request's own segments into the `Location`, so a segment
    // that a browser would read as something else (`\` is a `/` to it) is refused with the
    // empty and dot ones.
    if segments.iter().any(|segment| {
        segment.is_empty() || *segment == "." || *segment == ".." || segment.contains('\\')
    }) {
        return None;
    }
    let is_table = |table: &str| !SPA_SEGMENTS.contains(&table) && is_model(table);
    match segments.as_slice() {
        ["custom-views", view @ ..] if !view.is_empty() => {
            Some(format!("{base}{spa_prefix}/views/{}", view.join("/")))
        }
        [table] if is_table(table) => Some(format!("{base}{spa_prefix}/models/{table}")),
        [table, "new"] if is_table(table) => {
            Some(format!("{base}{spa_prefix}/models/{table}?mode=create"))
        }
        [table, id] if is_table(table) && !TEMPLATE_VERBS.contains(id) => {
            Some(format!("{base}{spa_prefix}/models/{table}/{id}"))
        }
        // After the two model rules, so a model named `app` keeps its own URLs.
        [OLD_SPA_PREFIX, moved @ ..] => {
            let mut to = format!("{base}{spa_prefix}/{}", moved.join("/"));
            if let Some(query) = query.filter(|query| !query.is_empty()) {
                to.push('?');
                to.push_str(query);
            }
            Some(to)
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
        .then(|| {
            let uri = req.uri();
            legacy_target(base, spa_prefix, uri.path(), uri.query(), is_model)
        })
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
        matches!(table, "post" | "order" | "models")
    }

    /// The same models plus one whose table is literally `app`, the old single-page prefix.
    fn is_model_with_app(table: &str) -> bool {
        table == "app" || is_model(table)
    }

    fn target(path: &str) -> Option<String> {
        legacy_target("/admin", crate::spa::SPA_PREFIX, path, None, is_model)
    }

    fn target_with_query(path: &str, query: &str) -> Option<String> {
        legacy_target(
            "/admin",
            crate::spa::SPA_PREFIX,
            path,
            Some(query),
            is_model,
        )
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
            legacy_target("/admin", "", "/admin/post/7", None, is_model).as_deref(),
            Some("/admin/models/post/7"),
            "after the move to the base path"
        );
        assert_eq!(
            legacy_target("", "", "/post/", None, is_model).as_deref(),
            Some("/models/post"),
            "with no base path at all"
        );
        assert_eq!(
            legacy_target("/admin", "/ui", "/admin/app/models/post", None, is_model).as_deref(),
            Some("/admin/ui/models/post"),
            "the old single-page prefix follows it too"
        );
        assert_eq!(
            legacy_target("", "", "/app/models/post/7", None, is_model).as_deref(),
            Some("/models/post/7"),
            "the old single-page prefix with no base path at all"
        );
        assert_eq!(
            legacy_target("", "", "/app/", None, is_model).as_deref(),
            Some("/")
        );
        assert_eq!(
            legacy_target("/admin", "/ui", "/admin/post/new", None, is_model).as_deref(),
            Some("/admin/ui/models/post?mode=create"),
            "the create sheet follows it too"
        );
        assert_eq!(
            legacy_target("", "", "/post/new", None, is_model).as_deref(),
            Some("/models/post?mode=create")
        );
    }

    #[test]
    fn a_model_named_app_keeps_its_own_list_and_record_urls() {
        // `app` was reserved while the single-page admin lived under `<base>/app/`. It is not
        // any more: the old list and record URLs of a model with that table name redirect like
        // any other, and only the deeper paths under `app` are the old single-page prefix.
        let to = |path: &str| {
            legacy_target(
                "/admin",
                crate::spa::SPA_PREFIX,
                path,
                None,
                is_model_with_app,
            )
        };
        assert_eq!(to("/admin/app/").as_deref(), Some("/admin/models/app"));
        assert_eq!(to("/admin/app/7").as_deref(), Some("/admin/models/app/7"));
        assert_eq!(
            to("/admin/app/models/post/7").as_deref(),
            Some("/admin/models/post/7")
        );
    }

    #[test]
    fn the_old_single_page_prefix_is_dropped_wherever_it_led() {
        for (old, new) in [
            ("/admin/app/models/post", "/admin/models/post"),
            ("/admin/app/models/post/7", "/admin/models/post/7"),
            ("/admin/app/models/post/7/", "/admin/models/post/7"),
            ("/admin/app/system/audit", "/admin/system/audit"),
            ("/admin/app/views/security/rls", "/admin/views/security/rls"),
            ("/admin/app/login", "/admin/login"),
            ("/admin/app/assets/index.js", "/admin/assets/index.js"),
            // The old prefix maps onto every path the same way, the API's included; it is the
            // API's own `<base>/api/...` that this rule never takes (see the next test).
            ("/admin/app/api/bootstrap", "/admin/api/bootstrap"),
        ] {
            assert_eq!(target(old).as_deref(), Some(new), "{old}");
        }
    }

    #[test]
    fn the_bare_old_prefix_is_the_admin_root() {
        assert_eq!(target("/admin/app").as_deref(), Some("/admin/"));
        assert_eq!(target("/admin/app/").as_deref(), Some("/admin/"));
    }

    #[test]
    fn the_old_single_page_prefix_keeps_its_query_and_the_template_urls_do_not() {
        assert_eq!(
            target_with_query("/admin/app/models/post", "page=2&q=a%20b").as_deref(),
            Some("/admin/models/post?page=2&q=a%20b")
        );
        assert_eq!(
            target_with_query("/admin/app/login", "next=%2Fadmin%2Fmodels%2Fpost").as_deref(),
            Some("/admin/login?next=%2Fadmin%2Fmodels%2Fpost")
        );
        assert_eq!(
            target_with_query("/admin/app/", "x=1").as_deref(),
            Some("/admin/?x=1")
        );
        assert_eq!(
            target_with_query("/admin/app/models/post", "").as_deref(),
            Some("/admin/models/post"),
            "an empty query is no query"
        );
        assert_eq!(
            target_with_query("/admin/post/7", "page=2").as_deref(),
            Some("/admin/models/post/7"),
            "the template admin's parameters mean nothing to the single-page admin"
        );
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
            "/admin/api/bootstrap",
            "/admin/assets/index.js",
            "/admin/csp-probe",
        ] {
            assert_eq!(target(path), None, "{path} is the single-page admin's own");
        }
    }

    #[test]
    fn the_template_admins_own_routes_are_not_taken_for_a_record_id() {
        for path in [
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
    fn the_old_add_link_opens_the_create_sheet() {
        assert_eq!(
            target("/admin/post/new").as_deref(),
            Some("/admin/models/post?mode=create")
        );
        assert_eq!(
            target("/admin/post/new/").as_deref(),
            Some("/admin/models/post?mode=create")
        );
        assert_eq!(
            target_with_query("/admin/post/new", "next=%2Fadmin%2Fpost%2F").as_deref(),
            Some("/admin/models/post?mode=create"),
            "the template admin's parameters mean nothing to the single-page admin"
        );
        for path in [
            "/admin/nonsense/new",
            "/admin/models/new",
            "/admin/post/new/extra",
        ] {
            assert_eq!(target(path), None, "{path}");
        }
        assert_eq!(
            target("/admin/post/newer").as_deref(),
            Some("/admin/models/post/newer"),
            "only the exact segment `new` is the add form; `newer` is an ordinary record id"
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
            "/other/app/models/post",
            "/administrator/app/models/post",
            "/admin/application/models/post",
            "/admin/app//models/post",
            "/admin/app/..",
            "/admin/app/models/../post",
            "/admin/app/\\evil.example",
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

        let add = send(Method::GET, "/admin/post/new").await;
        assert_eq!(add.status(), StatusCode::PERMANENT_REDIRECT);
        assert_eq!(location(&add), "/admin/models/post?mode=create");
    }

    #[tokio::test]
    async fn a_head_is_redirected_the_same_way() {
        let resp = send(Method::HEAD, "/admin/post/").await;
        assert_eq!(resp.status(), StatusCode::PERMANENT_REDIRECT);
        assert_eq!(location(&resp), "/admin/models/post");

        let old = send(Method::HEAD, "/admin/app/models/post").await;
        assert_eq!(old.status(), StatusCode::PERMANENT_REDIRECT);
        assert_eq!(location(&old), "/admin/models/post");
    }

    #[tokio::test]
    async fn a_get_to_the_old_single_page_prefix_is_a_308_that_keeps_its_query() {
        let deep = send(Method::GET, "/admin/app/models/post/7?page=2&q=x").await;
        assert_eq!(deep.status(), StatusCode::PERMANENT_REDIRECT);
        assert_eq!(location(&deep), "/admin/models/post/7?page=2&q=x");

        for bare in ["/admin/app", "/admin/app/"] {
            let root = send(Method::GET, bare).await;
            assert_eq!(root.status(), StatusCode::PERMANENT_REDIRECT, "{bare}");
            assert_eq!(location(&root), "/admin/", "{bare}");
        }

        let login = send(Method::GET, "/admin/app/login").await;
        assert_eq!(login.status(), StatusCode::PERMANENT_REDIRECT);
        assert_eq!(location(&login), "/admin/login");
    }

    #[tokio::test]
    async fn a_write_to_a_legacy_url_is_not_re_aimed() {
        for method in [Method::POST, Method::PUT, Method::PATCH, Method::DELETE] {
            for path in [
                "/admin/post/7",
                "/admin/post/new",
                "/admin/app/models/post/7",
            ] {
                let resp = send(method.clone(), path).await;
                assert_eq!(
                    resp.status(),
                    StatusCode::OK,
                    "{method} {path} must reach the route table untouched"
                );
            }
        }
    }

    #[tokio::test]
    async fn a_url_that_is_not_legacy_reaches_the_route_table() {
        for path in [
            "/admin/models/post",
            "/admin/api/bootstrap",
            "/admin/nonsense/",
            "/admin/application/models/post",
            "/admin/post/new-sheet",
            "/elsewhere/post/",
            "/elsewhere/app/models/post",
        ] {
            let resp = send(Method::GET, path).await;
            assert_eq!(resp.status(), StatusCode::OK, "{path}");
            assert!(resp.headers().get(header::LOCATION).is_none(), "{path}");
        }
    }
}
