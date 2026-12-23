//! `GET <admin_base>/api/nav` — the sidebar tree, pre-filtered on the server.
//!
//! The SPA must only ever learn about what the viewer may open ("no
//! hidden-but-present items"), so these tests boot a real `PermissionsPlugin`
//! with real grant rows and compare what a restricted staff user, a fully
//! granted one and a superuser each receive.
//!
//! Models registered with `.model::<T>()` belong to the implicit `app`
//! plugin and use bare table names, so the codenames the permissions plugin
//! keys on are `app.view_navpublic` / `app.view_navsecret`.

mod api_support;

use api_support::{Reply, get, session_for, sqlite_pool};
use serde::{Deserialize, Serialize};
use tokio::sync::OnceCell;

use umbral_admin::{AdminModel, AdminPlugin, AdminView};
use umbral_auth::{AuthPlugin, AuthUser};
use umbral_permissions::PermissionsPlugin;
use umbral_sessions::SessionsPlugin;

/// A model the restricted user may NOT view.
#[derive(Debug, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "navsecret")]
pub struct NavSecret {
    pub id: i64,
    pub data: String,
}

/// A model the restricted user MAY view (and nothing more).
#[derive(Debug, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "navpublic")]
pub struct NavPublic {
    pub id: i64,
    pub name: String,
}

/// Registered through `AdminPlugin::register` (which records the plugin as
/// `"admin"`), yet owned by the implicit `app` plugin: the owner, not the
/// registration, decides both the grouping and the permission codename.
#[derive(Debug, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "navthird")]
pub struct NavThird {
    pub id: i64,
    pub note: String,
}

struct Cookies {
    /// staff, only `app.view_navpublic`
    restricted: String,
    /// staff, `app.view_navpublic` + `app.view_navsecret`
    privileged: String,
    /// superuser, no grant rows (bypass is implicit)
    superuser: String,
}

static BOOT: OnceCell<(axum::Router, Cookies)> = OnceCell::const_new();

async fn grant(pool: &sqlx::SqlitePool, user_id: i64, codename: &str) {
    sqlx::query(
        "INSERT OR IGNORE INTO permissions_userpermission (user_id, permission_id) VALUES (?, ?)",
    )
    .bind(user_id.to_string())
    .bind(codename)
    .execute(pool)
    .await
    .unwrap_or_else(|e| panic!("grant {codename}: {e}"));
}

async fn seed_permission(pool: &sqlx::SqlitePool, model: &str) {
    sqlx::query(
        "INSERT OR IGNORE INTO permissions_contenttype (app_label, model) VALUES ('app', ?)",
    )
    .bind(model)
    .execute(pool)
    .await
    .expect("insert content type");
    let ct: i64 = sqlx::query_scalar(
        "SELECT id FROM permissions_contenttype WHERE app_label = 'app' AND model = ?",
    )
    .bind(model)
    .fetch_one(pool)
    .await
    .expect("content type id");
    sqlx::query(
        "INSERT OR IGNORE INTO permissions_permission (codename, content_type_id, name) \
         VALUES (?, ?, ?)",
    )
    .bind(format!("app.view_{model}"))
    .bind(ct)
    .bind(format!("Can view {model}"))
    .execute(pool)
    .await
    .expect("insert permission");
}

async fn boot() -> &'static (axum::Router, Cookies) {
    BOOT.get_or_init(|| async {
        let settings = umbral::Settings::from_env().expect("settings");
        let pool = sqlite_pool("api_nav").await;
        let app = umbral::App::builder()
            .settings(settings)
            .database("default", pool)
            .plugin(AuthPlugin::<AuthUser>::default())
            .plugin(SessionsPlugin::default().without_auto_layer())
            .plugin(PermissionsPlugin)
            .plugin(
                AdminPlugin::default()
                    .register_for(
                        "app",
                        AdminModel::new("navpublic")
                            .label("Public pages")
                            .icon("globe"),
                    )
                    .register(AdminModel::new("navthird").label("Third things"))
                    .view(
                        AdminView::new("reports/sales", "Sales report")
                            .with_icon("bar-chart")
                            .with_group("Reports"),
                    )
                    .view(AdminView::new("internal/hidden", "Hidden page").hide())
                    .view(
                        AdminView::new("internal/secret", "Secret page")
                            .with_group("Reports")
                            .with_permission("app.view_navsecret"),
                    ),
            )
            .model::<NavSecret>()
            .model::<NavPublic>()
            .model::<NavThird>()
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
        umbral_permissions::seed_standard_permissions_for_tests()
            .await
            .expect("seed standard permissions");

        let pool = umbral::db::pool();
        seed_permission(&pool, "navsecret").await;
        seed_permission(&pool, "navpublic").await;
        seed_permission(&pool, "navthird").await;

        let (restricted_id, restricted) = session_for("nav_restricted", true, false).await;
        grant(&pool, restricted_id, "app.view_navpublic").await;
        grant(&pool, restricted_id, "app.view_navthird").await;

        let (privileged_id, privileged) = session_for("nav_privileged", true, false).await;
        grant(&pool, privileged_id, "app.view_navpublic").await;
        grant(&pool, privileged_id, "app.view_navsecret").await;

        let (_, superuser) = session_for("nav_super", true, true).await;

        (
            app.into_router(),
            Cookies {
                restricted,
                privileged,
                superuser,
            },
        )
    })
    .await
}

/// `apps[*].models[*]` flattened to `(plugin, table)` pairs.
/// The `apps` array of a nav reply. Asserts the reply is a 200 JSON response
/// FIRST, so a wrong status or an HTML/plain-text body fails with the status
/// and raw body rather than a bare "apps array" panic.
fn apps_of(r: &Reply) -> &Vec<serde_json::Value> {
    assert_eq!(r.status.as_u16(), 200, "nav status; body: {}", r.raw);
    assert!(
        r.is_json(),
        "nav must be JSON, got content-type {:?}; body: {}",
        r.headers.get("content-type"),
        r.raw
    );
    r.body["apps"]
        .as_array()
        .unwrap_or_else(|| panic!("nav response has no `apps` array: {}", r.raw))
}

fn models_of(r: &Reply) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for app in apps_of(r) {
        let plugin = app["plugin"].as_str().expect("plugin").to_string();
        for m in app["models"].as_array().expect("models array") {
            out.push((
                plugin.clone(),
                m["table"].as_str().expect("table").to_string(),
            ));
        }
    }
    out
}

fn model<'a>(r: &'a Reply, table: &str) -> &'a serde_json::Value {
    apps_of(r)
        .iter()
        .flat_map(|a| a["models"].as_array().expect("models array").iter())
        .find(|m| m["table"] == table)
        .unwrap_or_else(|| panic!("no model `{table}` in nav: {}", r.raw))
}

#[tokio::test]
async fn nav_without_a_session_is_a_json_401() {
    let (router, _) = boot().await;

    let r = get(router, "/admin/api/nav", None).await;

    assert_eq!(r.status.as_u16(), 401, "body: {}", r.raw);
    assert!(r.is_json());
    assert_eq!(r.body["error"]["code"], "unauthenticated");
}

#[tokio::test]
async fn nav_groups_models_under_their_owning_plugin_with_the_registered_label_and_icon() {
    let (router, cookies) = boot().await;

    let r = get(router, "/admin/api/nav", Some(&cookies.superuser)).await;

    assert_eq!(r.status.as_u16(), 200, "body: {}", r.raw);
    assert!(r.is_json());
    let pairs = models_of(&r);
    assert!(
        pairs.contains(&("app".to_string(), "navpublic".to_string())),
        "navpublic belongs to the implicit `app` plugin: {pairs:?}"
    );
    assert!(
        pairs.contains(&("app".to_string(), "navsecret".to_string())),
        "navsecret belongs to the implicit `app` plugin: {pairs:?}"
    );
    assert!(
        pairs.iter().any(|(p, t)| p == "auth" && t == "auth_user"),
        "plugin-owned models are grouped under the plugin that owns them: {pairs:?}"
    );

    let public = model(&r, "navpublic");
    assert_eq!(
        public["label"], "Public pages",
        "explicit AdminModel label wins"
    );
    assert_eq!(public["icon"], "globe", "explicit AdminModel icon wins");
    assert!(
        model(&r, "navsecret")["label"]
            .as_str()
            .is_some_and(|l| !l.is_empty()),
        "an auto-discovered model still gets a label: {}",
        r.raw
    );
}

#[tokio::test]
async fn nav_hides_models_the_viewer_may_not_view_but_never_from_a_permitted_one() {
    let (router, cookies) = boot().await;

    let restricted = get(router, "/admin/api/nav", Some(&cookies.restricted)).await;
    assert_eq!(restricted.status.as_u16(), 200, "body: {}", restricted.raw);
    let tables: Vec<String> = models_of(&restricted).into_iter().map(|(_, t)| t).collect();
    assert!(tables.contains(&"navpublic".to_string()), "{tables:?}");
    assert!(
        !tables.contains(&"navsecret".to_string()),
        "a model without the view permission must be absent, not merely disabled: {tables:?}"
    );
    assert!(
        !tables.contains(&"auth_user".to_string()),
        "no grant for auth_user, so it must be absent: {tables:?}"
    );

    let privileged = get(router, "/admin/api/nav", Some(&cookies.privileged)).await;
    let tables: Vec<String> = models_of(&privileged).into_iter().map(|(_, t)| t).collect();
    assert!(tables.contains(&"navpublic".to_string()), "{tables:?}");
    assert!(tables.contains(&"navsecret".to_string()), "{tables:?}");

    let superuser = get(router, "/admin/api/nav", Some(&cookies.superuser)).await;
    let tables: Vec<String> = models_of(&superuser).into_iter().map(|(_, t)| t).collect();
    assert!(tables.contains(&"navsecret".to_string()), "{tables:?}");
    assert!(tables.contains(&"auth_user".to_string()), "{tables:?}");
}

#[tokio::test]
async fn nav_reports_what_the_viewer_may_do_with_each_model() {
    let (router, cookies) = boot().await;

    let restricted = get(router, "/admin/api/nav", Some(&cookies.restricted)).await;
    let p = &model(&restricted, "navpublic")["perms"];
    assert_eq!(p["view"], true);
    assert_eq!(p["add"], false, "only view was granted: {}", restricted.raw);
    assert_eq!(p["change"], false);
    assert_eq!(p["delete"], false);

    let superuser = get(router, "/admin/api/nav", Some(&cookies.superuser)).await;
    let p = &model(&superuser, "navpublic")["perms"];
    assert_eq!(p["view"], true);
    assert_eq!(p["add"], true);
    assert_eq!(p["change"], true);
    assert_eq!(p["delete"], true);
}

#[tokio::test]
async fn nav_row_counts_are_opt_in_and_match_the_table() {
    let (router, cookies) = boot().await;
    for name in ["one", "two", "three"] {
        NavPublic::objects()
            .create(NavPublic {
                id: 0,
                name: name.to_string(),
            })
            .await
            .expect("insert navpublic row");
    }
    let expected = NavPublic::objects().count().await.expect("count");
    assert!(expected >= 3);

    let plain = get(router, "/admin/api/nav", Some(&cookies.superuser)).await;
    assert!(
        model(&plain, "navpublic").get("count").is_none(),
        "counts cost one query per model, so they are opt-in: {}",
        plain.raw
    );

    let counted = get(router, "/admin/api/nav?counts=1", Some(&cookies.superuser)).await;
    assert_eq!(counted.status.as_u16(), 200, "body: {}", counted.raw);
    assert_eq!(model(&counted, "navpublic")["count"], expected);
}

#[tokio::test]
async fn nav_lists_custom_views_by_group_hiding_hidden_and_forbidden_ones() {
    let (router, cookies) = boot().await;

    let restricted = get(router, "/admin/api/nav", Some(&cookies.restricted)).await;
    assert_eq!(restricted.status.as_u16(), 200, "body: {}", restricted.raw);
    let groups = restricted.body["views"].as_array().expect("views array");
    let reports = groups
        .iter()
        .find(|g| g["label"] == "Reports")
        .unwrap_or_else(|| panic!("no Reports group: {}", restricted.raw));
    let titles: Vec<&str> = reports["views"]
        .as_array()
        .expect("group views")
        .iter()
        .map(|v| v["label"].as_str().expect("label"))
        .collect();
    assert_eq!(
        titles,
        vec!["Sales report"],
        "the permission-gated view is absent for the restricted user, and the hidden view never appears: {}",
        restricted.raw
    );
    let sales = &reports["views"][0];
    assert_eq!(sales["icon"], "bar-chart");
    assert_eq!(
        sales["path"], "reports/sales",
        "the view's normalized path is its identity for the views endpoint: {}",
        restricted.raw
    );

    let privileged = get(router, "/admin/api/nav", Some(&cookies.privileged)).await;
    let reports = privileged.body["views"]
        .as_array()
        .expect("views array")
        .iter()
        .find(|g| g["label"] == "Reports")
        .expect("Reports group");
    let titles: Vec<&str> = reports["views"]
        .as_array()
        .expect("group views")
        .iter()
        .map(|v| v["label"].as_str().expect("label"))
        .collect();
    assert_eq!(
        titles,
        vec!["Sales report", "Secret page"],
        "{}",
        privileged.raw
    );
}

#[tokio::test]
async fn nav_groups_and_gates_an_explicitly_registered_model_by_its_owning_plugin() {
    let (router, cookies) = boot().await;

    // `navthird` is registered through `AdminPlugin::register`, which records
    // the plugin as "admin". It is OWNED by the `app` plugin, so it must be
    // listed under `app`, never under a phantom `admin` group, and it must be
    // gated by `app.view_navthird`, the codename the server enforces. The
    // restricted user holds exactly that grant.
    let restricted = get(router, "/admin/api/nav", Some(&cookies.restricted)).await;
    let pairs = models_of(&restricted);
    assert!(
        pairs.contains(&("app".to_string(), "navthird".to_string())),
        "an explicitly registered model belongs under its owning plugin: {pairs:?}"
    );
    assert!(
        !pairs.iter().any(|(plugin, _)| plugin == "admin"),
        "no model may be grouped under the registration's placeholder plugin: {pairs:?}"
    );
    assert_eq!(model(&restricted, "navthird")["label"], "Third things");
    assert_eq!(
        model(&restricted, "navthird")["perms"]["view"],
        true,
        "the flags come from the owner's codenames, so the grant is honoured"
    );

    // A viewer WITHOUT `app.view_navthird` must not see it at all.
    let privileged = get(router, "/admin/api/nav", Some(&cookies.privileged)).await;
    let tables: Vec<String> = models_of(&privileged).into_iter().map(|(_, t)| t).collect();
    assert!(
        !tables.contains(&"navthird".to_string()),
        "no grant for app.view_navthird, so it must be absent: {tables:?}"
    );
}
