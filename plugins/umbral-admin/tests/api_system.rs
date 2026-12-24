//! `GET <admin_base>/api/system/plugins` and `…/system/migrations`.
//!
//! These endpoints describe how the running app is assembled, so they are
//! superuser-only and every fact in them must come from the framework, not
//! from the endpoint's own assumptions. The app below is real: a migrations
//! tree generated and applied by the migration engine (that tree becomes the
//! working directory, which is where `umbral showmigrations` and the
//! readiness probe look), one extra migration left pending, and one tracking
//! row left behind by a plugin that is no longer installed.
//!
//! The working directory is set once, in the shared boot, and never changed:
//! every test in this binary sees the same tree.

mod api_support;

use api_support::{Reply, get, session_for, sqlite_pool};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::OnceCell;

use umbral_admin::{AdminModel, AdminPlugin, AdminView};
use umbral_auth::{AuthPlugin, AuthUser};
use umbral_sessions::SessionsPlugin;

/// An app model with an explicit admin label.
#[derive(Debug, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "sysnote")]
pub struct SysNote {
    pub id: i64,
    pub body: String,
}

/// An app model nobody registered with the admin: it is still in the admin.
#[derive(Debug, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "sysdraft")]
pub struct SysDraft {
    pub id: i64,
    pub body: String,
}

struct Cookies {
    superuser: String,
    staff: String,
}

static BOOT: OnceCell<(axum::Router, Cookies)> = OnceCell::const_new();

async fn boot() -> &'static (axum::Router, Cookies) {
    BOOT.get_or_init(|| async {
        let settings = umbral::Settings::from_env().expect("settings");
        let pool = sqlite_pool("api_system").await;
        let app = umbral::App::builder()
            .settings(settings)
            .database("default", pool)
            .plugin(AuthPlugin::<AuthUser>::default())
            .plugin(SessionsPlugin::default().without_auto_layer())
            .plugin(
                AdminPlugin::default()
                    .register_for("app", AdminModel::new("sysnote").label("Field notes"))
                    .view(AdminView::new("reports/sales", "Sales report").with_group("Reports"))
                    .view(AdminView::new("internal/hidden", "Hidden page").hide()),
            )
            .model::<SysNote>()
            .model::<SysDraft>()
            .build()
            .expect("App::build");

        // A real migrations tree, applied by the engine, in a directory that
        // becomes the working directory (where `drift_report()` looks).
        let root = tempfile::tempdir().expect("tempdir");
        let root_path = root.path().to_path_buf();
        std::mem::forget(root);
        let migrations = root_path.join(umbral::migrate::MIGRATIONS_DIR);
        umbral::migrate::make_in(&migrations)
            .await
            .expect("make migrations");
        umbral::migrate::run_in(&migrations)
            .await
            .expect("run migrations");
        // One migration on disk that the database has not applied.
        umbral::migrate::make_empty_in(&migrations, "app")
            .await
            .expect("make empty migration");
        // A tracking row for a plugin that is no longer installed.
        umbral::migrate::record_applied("retired_plugin", "0001_initial", "deadbeef")
            .await
            .expect("record orphan");
        std::env::set_current_dir(&root_path).expect("enter the migrations root");

        let (_, superuser) = session_for("sys_super", true, true).await;
        let (_, staff) = session_for("sys_staff", true, false).await;
        (app.into_router(), Cookies { superuser, staff })
    })
    .await
}

const ENDPOINTS: [&str; 3] = [
    "/admin/api/system/plugins",
    "/admin/api/system/migrations",
    "/admin/api/system/databases",
];

/// A 200 JSON reply's body. Asserts status and content type FIRST so a wrong
/// status or an HTML body fails with the raw body rather than a bare panic.
fn ok_body(r: &Reply) -> &Value {
    assert_eq!(r.status.as_u16(), 200, "status; body: {}", r.raw);
    assert!(r.is_json(), "must be JSON; body: {}", r.raw);
    &r.body
}

fn plugin<'a>(body: &'a Value, name: &str) -> &'a Value {
    body["plugins"]
        .as_array()
        .unwrap_or_else(|| panic!("no `plugins` array: {body}"))
        .iter()
        .find(|p| p["name"] == name)
        .unwrap_or_else(|| panic!("plugin `{name}` not listed: {body}"))
}

fn names(body: &Value) -> Vec<String> {
    body["plugins"]
        .as_array()
        .expect("plugins array")
        .iter()
        .map(|p| p["name"].as_str().expect("plugin name").to_string())
        .collect()
}

#[tokio::test]
async fn every_endpoint_requires_a_session() {
    let (router, _) = boot().await;
    for url in ENDPOINTS {
        let r = get(router, url, None).await;
        assert_eq!(r.status.as_u16(), 401, "{url}; body: {}", r.raw);
        assert!(
            r.is_json(),
            "{url} must answer in the JSON envelope: {}",
            r.raw
        );
        assert_eq!(r.body["error"]["code"], "unauthenticated", "{url}");
    }
}

#[tokio::test]
async fn every_endpoint_is_superuser_only() {
    let (router, cookies) = boot().await;
    for url in ENDPOINTS {
        let staff = get(router, url, Some(&cookies.staff)).await;
        assert_eq!(staff.status.as_u16(), 403, "{url}; body: {}", staff.raw);
        assert!(staff.is_json(), "{url}: {}", staff.raw);
        assert_eq!(staff.body["error"]["code"], "forbidden", "{url}");

        let superuser = get(router, url, Some(&cookies.superuser)).await;
        ok_body(&superuser);
    }
}

#[tokio::test]
async fn plugins_are_listed_in_migration_order_with_the_app_last() {
    let (router, cookies) = boot().await;
    let r = get(router, ENDPOINTS[0], Some(&cookies.superuser)).await;
    let body = ok_body(&r);

    let listed = names(body);
    for expected in ["auth", "sessions", "admin", "app"] {
        assert!(
            listed.contains(&expected.to_string()),
            "{expected} missing: {listed:?}"
        );
    }
    assert_eq!(listed.last().map(String::as_str), Some("app"), "{listed:?}");
    let position = |name: &str| listed.iter().position(|n| n == name).expect(name);
    assert!(
        position("auth") < position("admin"),
        "admin depends on auth: {listed:?}"
    );
    assert!(
        position("sessions") < position("admin"),
        "admin depends on sessions: {listed:?}"
    );

    // `order` is the 1-based position in that same walk.
    for (index, p) in body["plugins"]
        .as_array()
        .expect("plugins")
        .iter()
        .enumerate()
    {
        assert_eq!(p["order"], json!(index + 1), "{p}");
    }
}

#[tokio::test]
async fn plugins_report_what_they_declared() {
    let (router, cookies) = boot().await;
    let r = get(router, ENDPOINTS[0], Some(&cookies.superuser)).await;
    let body = ok_body(&r);

    // Dependencies are exactly what `Plugin::dependencies()` returned.
    assert_eq!(
        plugin(body, "admin")["depends_on"],
        json!(["auth", "sessions"])
    );
    assert_eq!(plugin(body, "sessions")["depends_on"], json!([]));
    assert_eq!(plugin(body, "app")["depends_on"], json!([]));

    // Commands are the ones the plugin contributes, with their descriptions.
    let sessions = plugin(body, "sessions");
    assert_eq!(
        sessions["commands"],
        json!([{
            "name": "clearsessions",
            "about": "Delete all expired session rows from the database.",
        }]),
    );
    let auth_commands: Vec<&str> = plugin(body, "auth")["commands"]
        .as_array()
        .expect("auth commands")
        .iter()
        .map(|c| c["name"].as_str().expect("command name"))
        .collect();
    assert!(
        auth_commands.contains(&"createsuperuser"),
        "{auth_commands:?}"
    );
    // A plugin that adds no command reports an empty list, not a missing one.
    assert_eq!(plugin(body, "admin")["commands"], json!([]));
}

/// A plugin's `title` is how a person reads its name: what `Plugin::title()` said, which is
/// the key in title case when the plugin said nothing. A client draws it and never derives
/// one from `name`, so the same key is written one way on every screen.
#[tokio::test]
async fn plugins_carry_the_title_they_state() {
    let (router, cookies) = boot().await;
    let r = get(router, ENDPOINTS[0], Some(&cookies.superuser)).await;
    let body = ok_body(&r);

    assert_eq!(plugin(body, "auth")["title"], "Auth");
    assert_eq!(plugin(body, "sessions")["title"], "Sessions");
    assert_eq!(plugin(body, "admin")["title"], "Admin");
    // The implicit plugin that owns `.model::<T>()` is written by the same rule.
    assert_eq!(plugin(body, "app")["title"], "App");
}

#[tokio::test]
async fn models_are_listed_under_their_owning_plugin() {
    let (router, cookies) = boot().await;
    let r = get(router, ENDPOINTS[0], Some(&cookies.superuser)).await;
    let body = ok_body(&r);

    let tables_of = |name: &str| -> Vec<String> {
        plugin(body, name)["models"]
            .as_array()
            .expect("models array")
            .iter()
            .map(|m| m["table"].as_str().expect("table").to_string())
            .collect()
    };
    assert!(tables_of("auth").contains(&"auth_user".to_string()));
    assert!(tables_of("app").contains(&"sysnote".to_string()));
    // Registered with the admin by nobody, and still listed: every model is
    // reachable in the admin.
    assert!(tables_of("app").contains(&"sysdraft".to_string()));

    // The label is the one the sidebar shows (explicit where registered).
    let note = plugin(body, "app")["models"]
        .as_array()
        .expect("models")
        .iter()
        .find(|m| m["table"] == "sysnote")
        .expect("sysnote listed")
        .clone();
    assert_eq!(
        note,
        json!({ "table": "sysnote", "target": "model", "label": "Field notes" })
    );

    // Each model has exactly one owner.
    let mut all: Vec<String> = body["plugins"]
        .as_array()
        .expect("plugins")
        .iter()
        .flat_map(|p| p["models"].as_array().expect("models").clone())
        .map(|m| m["table"].as_str().expect("table").to_string())
        .collect();
    let total = all.len();
    all.sort();
    all.dedup();
    assert_eq!(all.len(), total, "a table is listed under two plugins");
}

#[tokio::test]
async fn views_are_one_list_without_an_invented_owner() {
    let (router, cookies) = boot().await;
    let r = get(router, ENDPOINTS[0], Some(&cookies.superuser)).await;
    let body = ok_body(&r);

    let views = body["views"].as_array().expect("views array");
    assert!(
        views.contains(&json!({
            "path": "reports/sales",
            "label": "Sales report",
            "group": "Reports",
        })),
        "{views:?}",
    );
    // A hidden view is not navigable, so it is not listed.
    assert!(
        views.iter().all(|v| v["path"] != "internal/hidden"),
        "{views:?}",
    );
    // The framework records no plugin for a view, so no plugin carries one.
    for p in body["plugins"].as_array().expect("plugins") {
        assert!(p.get("views").is_none(), "no per-plugin views: {p}");
    }
}

#[tokio::test]
async fn plugins_carry_their_migration_state() {
    let (router, cookies) = boot().await;
    let r = get(router, ENDPOINTS[0], Some(&cookies.superuser)).await;
    let body = ok_body(&r);
    assert_eq!(body["migrations_available"], true);

    let app = &plugin(body, "app")["migrations"];
    assert_eq!(
        app["counts"],
        json!({ "applied": 1, "pending": 1, "out_of_order": 0, "applied_but_missing": 0 }),
        "{app}",
    );
    let entries = app["entries"].as_array().expect("entries");
    assert_eq!(entries.len(), 2, "{entries:?}");
    assert_eq!(entries[0]["status"], "applied");
    assert_eq!(
        entries[1],
        json!({ "name": "0002_empty", "status": "pending" })
    );

    // A plugin whose migrations were all applied has none pending.
    assert_eq!(plugin(body, "auth")["migrations"]["counts"]["pending"], 0);
}

#[tokio::test]
async fn migrations_report_pending_and_drift() {
    let (router, cookies) = boot().await;
    let r = get(router, ENDPOINTS[1], Some(&cookies.superuser)).await;
    let body = ok_body(&r);

    // The one migration left on disk, not applied.
    assert_eq!(body["pending"], 1, "{body}");
    // A tracking row whose plugin is gone is the engine's critical drift.
    assert_eq!(body["has_critical_drift"], true, "{body}");
    assert_eq!(
        body["orphaned"],
        json!([{
            "plugin": "retired_plugin",
            "name": "0001_initial",
            "status": "applied_but_missing",
        }]),
    );

    // Installed plugins only, in migration order, the app last. (This
    // endpoint keys each entry by `plugin`, not `name`.)
    let entries = body["plugins"].as_array().expect("plugins array");
    let listed: Vec<&str> = entries
        .iter()
        .map(|p| p["plugin"].as_str().expect("plugin"))
        .collect();
    assert!(!listed.contains(&"retired_plugin"), "{listed:?}");
    assert_eq!(listed.last(), Some(&"app"), "{listed:?}");
    let app = entries
        .iter()
        .find(|p| p["plugin"] == "app")
        .expect("app listed");
    assert_eq!(app["counts"]["pending"], 1);
    assert_eq!(app["counts"]["applied"], 1);
    assert_eq!(app["entries"][1]["name"], "0002_empty");
}

#[tokio::test]
async fn databases_report_each_registered_database() {
    let (router, cookies) = boot().await;
    let r = get(router, ENDPOINTS[2], Some(&cookies.superuser)).await;
    let body = ok_body(&r);

    let databases = body["databases"].as_array().expect("databases array");
    assert_eq!(databases.len(), 1, "one database was registered: {}", r.raw);
    let db = &databases[0];
    assert_eq!(db["alias"], "default");
    assert_eq!(db["default"], true);
    assert_eq!(db["backend"], "sqlite");
    assert_eq!(db["reachable"], true);
    assert!(
        db["version"]
            .as_str()
            .is_some_and(|v| v.starts_with(|c: char| c.is_ascii_digit()) && v.contains('.')),
        "{db}"
    );
    // The test pool was opened with at most 5 connections and has been used.
    let pool = &db["pool"];
    assert_eq!(pool["max"], 5, "{db}");
    let (size, idle) = (
        pool["size"].as_u64().expect("size"),
        pool["idle"].as_u64().expect("idle"),
    );
    assert!((1..=5).contains(&size) && idle <= size, "{db}");
    // SQLite has no extension catalogue: none, which is an answer, not "unknown".
    assert_eq!(db["extensions"], json!([]));
}

#[tokio::test]
async fn the_model_count_per_database_agrees_with_the_plugins_listing() {
    let (router, cookies) = boot().await;
    let plugins = get(router, ENDPOINTS[0], Some(&cookies.superuser)).await;
    let databases = get(router, ENDPOINTS[2], Some(&cookies.superuser)).await;

    let in_plugins: usize = ok_body(&plugins)["plugins"]
        .as_array()
        .expect("plugins")
        .iter()
        .map(|p| p["models"].as_array().expect("models").len())
        .sum();
    // Every model lives on the one registered database.
    assert!(in_plugins > 0);
    assert_eq!(ok_body(&databases)["databases"][0]["models"], in_plugins);
}
