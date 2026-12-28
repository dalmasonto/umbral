//! The SPA follows `AdminPlugin::at(..)`: every URL it hands the browser derives from the
//! configured admin base, never a literal `/admin` (see `spa_embed.rs` for the default base).

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use http_body_util::BodyExt;
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
use tokio::sync::OnceCell;
use tower::ServiceExt;

use umbral_admin::AdminPlugin;
use umbral_auth::{AuthPlugin, AuthUser};
use umbral_sessions::SessionsPlugin;

static BOOT: OnceCell<axum::Router> = OnceCell::const_new();

async fn boot() -> axum::Router {
    BOOT.get_or_init(|| async {
        let settings =
            umbral::Settings::from_env().expect("figment defaults always load in test env");
        let tmp = tempfile::tempdir().expect("tempdir");
        let path = tmp.path().join("admin_spa_custom_base.sqlite");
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

        let app = umbral::App::builder()
            .settings(settings)
            .database("default", pool)
            .plugin(AuthPlugin::<AuthUser>::default())
            .plugin(SessionsPlugin::default().without_auto_layer())
            .plugin(AdminPlugin::default().at("/staff/"))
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

async fn get(path: &str) -> (StatusCode, axum::http::HeaderMap, String) {
    let req = Request::builder()
        .method("GET")
        .uri(path)
        .body(Body::empty())
        .expect("request");
    let resp = boot().await.oneshot(req).await.expect("oneshot");
    let (status, headers) = (resp.status(), resp.headers().clone());
    let bytes = resp
        .into_body()
        .collect()
        .await
        .expect("collect")
        .to_bytes();
    (
        status,
        headers,
        String::from_utf8_lossy(&bytes).into_owned(),
    )
}

#[tokio::test]
async fn shell_and_bootstrap_follow_the_configured_admin_base() {
    let (status, _, html) = get("/staff/").await;
    assert_eq!(status, StatusCode::OK);
    assert!(html.contains("<base href=\"/staff/\">"), "{html}");

    let raw = html
        .split("<meta name=\"umbral-admin\" content=\"")
        .nth(1)
        .and_then(|rest| rest.split('"').next())
        .unwrap_or_else(|| panic!("no bootstrap meta in:\n{html}"));
    let bootstrap: serde_json::Value =
        serde_json::from_str(&raw.replace("&quot;", "\"")).expect("bootstrap meta is JSON");
    assert_eq!(bootstrap["adminBase"], "/staff");
    assert_eq!(bootstrap["appBase"], "/staff");
    assert_eq!(bootstrap["apiBase"], "/staff/api");
    assert_eq!(bootstrap["siteTitle"], "umbral admin");
    assert!(
        !html.contains("/admin"),
        "a literal /admin leaked into the shell: {html}"
    );
}

#[tokio::test]
async fn redirect_and_assets_follow_the_configured_admin_base() {
    let (status, headers, _) = get("/staff").await;
    assert_eq!(status, StatusCode::TEMPORARY_REDIRECT);
    assert_eq!(headers[header::LOCATION], "/staff/");

    // The bundle named by the shell is served under the same prefix.
    let (_, _, html) = get("/staff/").await;
    let js = html
        .split("src=\"./")
        .nth(1)
        .and_then(|rest| rest.split('"').next())
        .expect("shell references a bundle");
    let (status, headers, body) = get(&format!("/staff/{js}")).await;
    assert_eq!(status, StatusCode::OK, "{js}");
    assert!(
        headers[header::CONTENT_TYPE]
            .to_str()
            .unwrap()
            .starts_with("text/javascript")
    );
    assert!(!body.is_empty());
}

#[tokio::test]
async fn the_default_base_is_not_mounted_when_the_admin_moves() {
    let (status, _, html) = get("/admin/").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(!html.contains("<base href"), "{html}");
}

#[tokio::test]
async fn an_unknown_api_path_follows_the_base_and_is_json() {
    let (status, headers, body) = get("/staff/api/nope").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(
        headers[header::CONTENT_TYPE]
            .to_str()
            .unwrap()
            .starts_with("application/json"),
        "{body}"
    );
    assert!(!body.contains("<base"), "{body}");
}
