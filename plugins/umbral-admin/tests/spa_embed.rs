//! The embedded admin SPA is served at the admin's base path, `<admin_base>/` (`src/spa.rs`).
//!
//! Everything goes through the real router built by `App::build`, and the served bytes are
//! compared with the files in `ui/dist` on disk, so a mismatch between the generated asset table
//! and the routes cannot hide. The server-rendered admin it replaced is gone: its URLs, and the
//! `<base>/app/` prefix the single-page admin had before it took over the base, answer with a
//! redirect to the page that replaced them, and nothing under the base is a template.
//!
//! The non-default admin base lives in `spa_embed_custom_base.rs`: `App::build` seals process-wide
//! globals, so each base needs its own test binary.

use std::path::{Path, PathBuf};

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use http_body_util::BodyExt;
use serde::{Deserialize, Serialize};
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
use tokio::sync::OnceCell;
use tower::ServiceExt;

use umbral_admin::{AdminModel, AdminPlugin};
use umbral_auth::{AuthPlugin, AuthUser};
use umbral_sessions::SessionsPlugin;

/// A registered model, so the old `<base>/post/` URLs have something to redirect to.
#[derive(Debug, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
struct Post {
    id: i64,
    title: String,
}

static BOOT: OnceCell<axum::Router> = OnceCell::const_new();

async fn boot() -> axum::Router {
    BOOT.get_or_init(|| async {
        let settings =
            umbral::Settings::from_env().expect("figment defaults always load in test env");
        let tmp = tempfile::tempdir().expect("tempdir");
        let path = tmp.path().join("admin_spa_embed.sqlite");
        std::mem::forget(tmp);
        let pool = SqlitePoolOptions::new()
            .max_connections(5)
            .connect_with(
                SqliteConnectOptions::new()
                    .busy_timeout(std::time::Duration::from_secs(5))
                    .filename(&path)
                    .create_if_missing(true),
            )
            .await
            .expect("sqlite pool");

        let admin = AdminPlugin::default()
            .site_title("Acme Backoffice")
            .register_for(
                "blog",
                AdminModel::new("post").label("Posts").icon("file-text"),
            );

        let app = umbral::App::builder()
            .settings(settings)
            .database("default", pool)
            .plugin(AuthPlugin::<AuthUser>::default())
            .plugin(SessionsPlugin::default().without_auto_layer())
            .plugin(admin)
            .model::<Post>()
            .build()
            .expect("App::build");
        umbral::migrate::create_tables_for_tests()
            .await
            .expect("create the test schema");
        app.into_router()
    })
    .await
    .clone()
}

struct Reply {
    status: StatusCode,
    headers: axum::http::HeaderMap,
    body: Vec<u8>,
}

impl Reply {
    fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }
    fn header(&self, name: header::HeaderName) -> &str {
        self.headers
            .get(&name)
            .unwrap_or_else(|| panic!("no {name} header"))
            .to_str()
            .expect("ascii header")
    }
}

async fn get(path: &str) -> Reply {
    let req = Request::builder()
        .method("GET")
        .uri(path)
        .body(Body::empty())
        .expect("request");
    let resp = boot().await.oneshot(req).await.expect("oneshot");
    Reply {
        status: resp.status(),
        headers: resp.headers().clone(),
        body: resp
            .into_body()
            .collect()
            .await
            .expect("collect")
            .to_bytes()
            .to_vec(),
    }
}

fn dist_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("ui")
        .join("dist")
}

/// Every non-hidden file under `dir`, as `/`-separated paths relative to `root`.
fn dist_files(root: &Path, dir: &Path, out: &mut Vec<String>) {
    for entry in std::fs::read_dir(dir).expect("read dist dir") {
        let entry = entry.expect("dist entry");
        if entry.file_name().to_string_lossy().starts_with('.') {
            continue;
        }
        let path = entry.path();
        if path.is_dir() {
            dist_files(root, &path, out);
        } else {
            let rel = path.strip_prefix(root).expect("under root");
            out.push(
                rel.components()
                    .map(|c| c.as_os_str().to_string_lossy().into_owned())
                    .collect::<Vec<_>>()
                    .join("/"),
            );
        }
    }
}

/// The JSON inside `<meta name="umbral-admin" content="…">`.
fn page_bootstrap(html: &str) -> serde_json::Value {
    let raw = html
        .split("<meta name=\"umbral-admin\" content=\"")
        .nth(1)
        .and_then(|rest| rest.split('"').next())
        .unwrap_or_else(|| panic!("no umbral-admin bootstrap meta in:\n{html}"));
    serde_json::from_str(&raw.replace("&quot;", "\"")).expect("bootstrap meta is JSON")
}

#[tokio::test]
async fn shell_is_served_with_the_page_bootstrap_and_no_inline_script() {
    // No session: the shell is public (the login screen has to load before there is one).
    let r = get("/admin/").await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.header(header::CONTENT_TYPE), "text/html; charset=utf-8");
    assert_eq!(r.header(header::CACHE_CONTROL), "no-cache");

    let html = r.text();
    assert!(html.contains("<base href=\"/admin/\">"), "{html}");
    assert!(
        !html.contains("<!--umbral-admin:bootstrap-->"),
        "marker left in: {html}"
    );
    let bootstrap = page_bootstrap(&html);
    assert_eq!(bootstrap["adminBase"], "/admin");
    assert_eq!(bootstrap["appBase"], "/admin");
    assert_eq!(bootstrap["apiBase"], "/admin/api");
    assert_eq!(bootstrap["siteTitle"], "Acme Backoffice");

    // Strict CSP (`script-src 'self'`): every <script> loads a file.
    let scripts: Vec<&str> = html
        .match_indices("<script")
        .map(|(at, _)| &html[at..at + html[at..].find('>').expect("script tag closes")])
        .collect();
    assert!(!scripts.is_empty(), "the shell loads no bundle: {html}");
    for tag in scripts {
        assert!(tag.contains("src="), "inline <script> in the shell: {tag}");
    }
}

#[tokio::test]
async fn the_base_without_a_trailing_slash_redirects_to_the_shell() {
    let r = get("/admin").await;
    assert_eq!(r.status, StatusCode::TEMPORARY_REDIRECT);
    assert_eq!(r.header(header::LOCATION), "/admin/");
}

#[tokio::test]
async fn client_side_routes_get_the_shell() {
    let shell = get("/admin/").await.text();
    // A dot in the last segment is a record id (slug, email, uuid-with-dots), not a file.
    for path in [
        "/admin/login",
        "/admin/models/clients/42",
        "/admin/models/auth_user/john.doe",
        "/admin/index.html",
    ] {
        let r = get(path).await;
        assert_eq!(r.status, StatusCode::OK, "{path}");
        assert_eq!(
            r.text(),
            shell,
            "{path} must return the RENDERED shell, not the raw file"
        );
    }
}

#[tokio::test]
async fn every_embedded_file_is_served_exactly_as_built() {
    let root = dist_dir();
    let mut files = Vec::new();
    dist_files(&root, &root, &mut files);
    assert!(
        files
            .iter()
            .any(|f| f.starts_with("assets/") && f.ends_with(".js")),
        "no JS bundle in ui/dist: {files:?}"
    );

    for rel in files.iter().filter(|f| f.as_str() != "index.html") {
        let on_disk = std::fs::read(root.join(rel)).expect("read dist file");
        let r = get(&format!("/admin/{rel}")).await;
        assert_eq!(r.status, StatusCode::OK, "{rel}");
        assert_eq!(
            r.body, on_disk,
            "{rel} was served different bytes than ui/dist holds"
        );

        let content_type = r.header(header::CONTENT_TYPE);
        let expected = match rel.rsplit('.').next().expect("extension") {
            "js" => "text/javascript",
            "css" => "text/css",
            "woff2" => "font/woff2",
            "svg" => "image/svg+xml",
            other => panic!("no expectation for .{other}: extend this test with the new file type"),
        };
        assert!(content_type.starts_with(expected), "{rel}: {content_type}");

        let cache = r.header(header::CACHE_CONTROL);
        if rel.starts_with("assets/") {
            assert!(
                cache.contains("immutable"),
                "hashed asset {rel} is not immutable: {cache}"
            );
        } else {
            assert!(
                !cache.contains("immutable"),
                "unhashed {rel} must not be immutable: {cache}"
            );
        }
    }
}

#[tokio::test]
async fn a_missing_asset_is_404_never_the_shell() {
    for path in [
        "/admin/assets/nope-AbC123.js",
        "/admin/assets/fonts/missing.woff2",
    ] {
        let r = get(path).await;
        assert_eq!(r.status, StatusCode::NOT_FOUND, "{path}");
        assert!(
            r.header(header::CONTENT_TYPE).starts_with("text/plain"),
            "{path}"
        );
        assert!(
            !r.text().contains("<base"),
            "{path} answered with the HTML shell"
        );
    }
}

#[tokio::test]
async fn an_unknown_path_under_api_is_the_apis_404_never_the_shell() {
    for path in ["/admin/api/nope", "/admin/api"] {
        let r = get(path).await;
        assert_eq!(r.status, StatusCode::NOT_FOUND, "{path}");
        assert!(
            r.header(header::CONTENT_TYPE)
                .starts_with("application/json"),
            "{path} must answer in the API's JSON, not HTML: {}",
            r.text()
        );
        let body: serde_json::Value = serde_json::from_slice(&r.body).expect("JSON body");
        assert_eq!(body["error"]["code"], "not_found", "{path}: {body}");
        assert!(
            !r.text().contains("<base"),
            "{path} answered with the shell"
        );
    }
}

#[tokio::test]
async fn the_login_page_the_api_names_is_a_page_the_server_serves() {
    // Signed out, the API answers 401 and names where to sign in. That has to be the shell, or
    // an unauthenticated visit to the admin ends on a dead page.
    let r = get("/admin/api/nav").await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);
    let body: serde_json::Value = serde_json::from_slice(&r.body).expect("JSON body");
    let login = body["error"]["login_url"].as_str().expect("login_url");
    assert_eq!(login, "/admin/login");

    let page = get(login).await;
    assert_eq!(page.status, StatusCode::OK);
    assert_eq!(page.text(), get("/admin/").await.text());
}

#[tokio::test]
async fn an_old_list_or_record_url_redirects_permanently_to_the_screen_that_replaced_it() {
    for (old, new) in [
        ("/admin/post/", "/admin/models/post"),
        ("/admin/post", "/admin/models/post"),
        ("/admin/post/7", "/admin/models/post/7"),
        (
            "/admin/custom-views/reports/sales/",
            "/admin/views/reports/sales",
        ),
        // The old "add" link opens the create sheet over the model's list.
        ("/admin/post/new", "/admin/models/post?mode=create"),
    ] {
        let r = get(old).await;
        assert_eq!(r.status, StatusCode::PERMANENT_REDIRECT, "{old}");
        assert_eq!(r.header(header::LOCATION), new, "{old}");
    }
}

#[tokio::test]
async fn the_single_page_admins_old_app_prefix_redirects_to_the_same_screen_without_it() {
    // It lived under `<base>/app/` before it took over the base. A bookmark of that must land on
    // the screen it named: the shell answers 200 for any path, but its router has no `/app/...`
    // screen, so without the redirect the visitor gets a blank page.
    for (old, new) in [
        ("/admin/app/models/post/7", "/admin/models/post/7"),
        (
            "/admin/app/models/post?page=2&q=a%20b",
            "/admin/models/post?page=2&q=a%20b",
        ),
        ("/admin/app/login", "/admin/login"),
        ("/admin/app/system/audit", "/admin/system/audit"),
        ("/admin/app", "/admin/"),
        ("/admin/app/", "/admin/"),
    ] {
        let r = get(old).await;
        assert_eq!(r.status, StatusCode::PERMANENT_REDIRECT, "{old}");
        assert_eq!(r.header(header::LOCATION), new, "{old}");
    }

    // The API is not the old prefix's: `<base>/api/...` is answered by the API itself.
    let api = get("/admin/api/nav").await;
    assert_eq!(api.status, StatusCode::UNAUTHORIZED);
    assert!(api.headers.get(header::LOCATION).is_none());

    // A write to an old URL is not re-aimed.
    let req = Request::builder()
        .method("POST")
        .uri("/admin/app/models/post/7")
        .body(Body::empty())
        .expect("request");
    let resp = boot().await.oneshot(req).await.expect("oneshot");
    assert_ne!(resp.status(), StatusCode::PERMANENT_REDIRECT);
    assert!(resp.headers().get(header::LOCATION).is_none());
}

#[tokio::test]
async fn only_a_registered_model_and_only_a_get_are_redirected() {
    // The control: a GET to a registered model's old URL IS redirected. Without it the checks
    // below, which only look for the ABSENCE of a redirect, would pass with no redirect layer
    // at all.
    let moved = get("/admin/post/7").await;
    assert_eq!(moved.status, StatusCode::PERMANENT_REDIRECT);
    assert_eq!(moved.header(header::LOCATION), "/admin/models/post/7");

    // Not a model: the shell answers (its client-side router shows the not-found page).
    for path in ["/admin/nonsense/", "/admin/nonsense/new"] {
        let r = get(path).await;
        assert_eq!(r.status, StatusCode::OK, "{path}");
        assert!(r.headers.get(header::LOCATION).is_none(), "{path}");
    }

    // A write to the SAME old URL is not silently re-aimed at a different resource.
    let req = Request::builder()
        .method("POST")
        .uri("/admin/post/7")
        .body(Body::empty())
        .expect("request");
    let resp = boot().await.oneshot(req).await.expect("oneshot");
    assert_ne!(resp.status(), StatusCode::PERMANENT_REDIRECT);
    assert!(resp.headers().get(header::LOCATION).is_none());
}

#[tokio::test]
async fn nothing_under_the_base_is_a_server_rendered_page_any_more() {
    // The old admin's pages and its static mount no longer exist as such: each answers with the
    // single-page shell (or a redirect), never a template.
    let shell = get("/admin/").await.text();
    for path in [
        "/admin/login",
        "/admin/static/admin.css",
        "/admin/post/rows",
    ] {
        let r = get(path).await;
        assert_eq!(r.status, StatusCode::OK, "{path}");
        let text = r.text();
        assert_eq!(text, shell, "{path} must be the rendered SPA shell");
        for marker in ["hx-", "htmx", "{{", "{%"] {
            assert!(!text.contains(marker), "{path} carries `{marker}`");
        }
    }
}
