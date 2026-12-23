//! The embedded admin SPA is served under `<admin_base>/app/` (`src/spa.rs`).
//!
//! Everything goes through the real router built by `App::build`, and the served bytes are
//! compared with the files in `ui/dist` on disk, so a mismatch between the generated asset table
//! and the routes cannot hide. The classic admin must keep working next to it.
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

/// A model so the classic admin has a changelist to prove it is unaffected.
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

        let admin = AdminPlugin::default().register_for(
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
    let r = get("/admin/app/").await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.header(header::CONTENT_TYPE), "text/html; charset=utf-8");
    assert_eq!(r.header(header::CACHE_CONTROL), "no-cache");

    let html = r.text();
    assert!(html.contains("<base href=\"/admin/app/\">"), "{html}");
    assert!(
        !html.contains("<!--umbral-admin:bootstrap-->"),
        "marker left in: {html}"
    );
    let bootstrap = page_bootstrap(&html);
    assert_eq!(bootstrap["adminBase"], "/admin");
    assert_eq!(bootstrap["appBase"], "/admin/app");
    assert_eq!(bootstrap["apiBase"], "/admin/api");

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
async fn app_without_trailing_slash_redirects_to_the_shell() {
    let r = get("/admin/app").await;
    assert_eq!(r.status, StatusCode::TEMPORARY_REDIRECT);
    assert_eq!(r.header(header::LOCATION), "/admin/app/");
}

#[tokio::test]
async fn client_side_routes_get_the_shell() {
    let shell = get("/admin/app/").await.text();
    // A dot in the last segment is a record id (slug, email, uuid-with-dots), not a file.
    for path in [
        "/admin/app/clients/42/edit",
        "/admin/app/auth_user/john.doe",
        "/admin/app/index.html",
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
        let r = get(&format!("/admin/app/{rel}")).await;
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
        "/admin/app/assets/nope-AbC123.js",
        "/admin/app/assets/fonts/missing.woff2",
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
async fn the_classic_admin_is_unaffected() {
    let login = get("/admin/login").await;
    assert_eq!(login.status, StatusCode::OK);
    assert!(login.text().contains("<form"), "classic login page is gone");

    // Still gated: no session → redirect to the login page, not the SPA shell.
    let index = get("/admin/").await;
    assert!(index.status.is_redirection(), "{}", index.status);
    assert!(
        index.header(header::LOCATION).starts_with("/admin/login"),
        "{}",
        index.header(header::LOCATION)
    );
}
