//! `GET <admin_base>/api/audit` in an app that audits no model.
//!
//! Such an app has no `umbral_audit` table at all. That is a normal state, not
//! an error: the list answers `enabled: false` with an empty page so the screen
//! can say how to turn auditing on, and a single event is simply not found.
//! It is its own test binary because `App::build` publishes process-wide
//! state, so a second app cannot be built next to the audited one.

mod api_support;

use api_support::{get, session_for, sqlite_pool};
use serde::{Deserialize, Serialize};
use serde_json::json;
use tokio::sync::OnceCell;

use umbral_admin::AdminPlugin;
use umbral_auth::{AuthPlugin, AuthUser};
use umbral_sessions::SessionsPlugin;

/// A model that is deliberately NOT audited.
#[derive(Debug, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "plainnote")]
pub struct PlainNote {
    pub id: i64,
    pub body: String,
}

static BOOT: OnceCell<(axum::Router, String)> = OnceCell::const_new();

async fn boot() -> &'static (axum::Router, String) {
    BOOT.get_or_init(|| async {
        let settings = umbral::Settings::from_env().expect("settings");
        let pool = sqlite_pool("api_audit_disabled").await;
        let app = umbral::App::builder()
            .settings(settings)
            .database("default", pool)
            .plugin(AuthPlugin::<AuthUser>::default())
            .plugin(SessionsPlugin::default().without_auto_layer())
            .plugin(AdminPlugin::default())
            .model::<PlainNote>()
            .build()
            .expect("App::build");

        let migration_dir = tempfile::tempdir().expect("migration dir");
        let migration_dir_path = migration_dir.path().to_path_buf();
        std::mem::forget(migration_dir);
        umbral::migrate::make_in(&migration_dir_path)
            .await
            .expect("make migrations");
        umbral::migrate::run_in(&migration_dir_path)
            .await
            .expect("run migrations");

        let (_, staff) = session_for("plain_staff", true, false).await;
        (app.into_router(), staff)
    })
    .await
}

#[tokio::test]
async fn without_a_session_it_is_still_a_401() {
    let (router, _) = boot().await;
    // Whether auditing is on is not something to tell a stranger.
    for url in ["/admin/api/audit", "/admin/api/audit/1"] {
        let r = get(router, url, None).await;
        assert_eq!(r.status.as_u16(), 401, "{url}; body: {}", r.raw);
        assert_eq!(r.body["error"]["code"], "unauthenticated", "{url}");
    }
}

#[tokio::test]
async fn the_list_says_auditing_is_off_instead_of_failing() {
    let (router, staff) = boot().await;
    let r = get(router, "/admin/api/audit", Some(staff)).await;
    assert_eq!(r.status.as_u16(), 200, "body: {}", r.raw);
    assert!(r.is_json(), "body: {}", r.raw);
    assert_eq!(r.body["enabled"], false);
    assert_eq!(r.body["rows"], json!([]));
    assert_eq!(
        r.body["page"],
        json!({ "page": 1, "page_size": 25, "total": 0, "total_pages": 1 }),
    );
}

#[tokio::test]
async fn a_single_event_is_not_found() {
    let (router, staff) = boot().await;
    let r = get(router, "/admin/api/audit/1", Some(staff)).await;
    assert_eq!(r.status.as_u16(), 404, "body: {}", r.raw);
    assert!(r.is_json(), "body: {}", r.raw);
    assert_eq!(r.body["error"]["code"], "not_found");
}
