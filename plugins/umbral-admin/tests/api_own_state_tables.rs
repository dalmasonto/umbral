//! The admin's own preferences table is not a model the generic admin serves.
//!
//! `admin_user_pref` holds what each person chose in the admin itself: theme,
//! density, hidden columns, the dashboard layout. Its screen is the theme menu,
//! the sidebar and the View controls, so shown as a model it is a "User
//! preferences" entry with a bare `User ID 1`, raw JSON, and a way to hand-edit
//! what those controls already write. The generic admin treats it the way it
//! treats the audit trails (`api_trail_tables.rs`): by the same rule, not a
//! second one. Not in the sidebar, not in the search, not a model to open from the
//! Schema picker, and a 404, indistinguishable from a table that does not exist,
//! for every per-model verb, even for a superuser, and even when a developer
//! registers it explicitly.
//!
//! What stays: the person's own controls (`PATCH prefs`), and the table as a node
//! in the schema graph and a name on the plugin screen, each saying why it has no
//! screen in its own words (`target_note`).

#![allow(dead_code)]

mod api_support;

use api_support::{Browser, Reply, sqlite_pool};
use axum::http::Method;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::OnceCell;

use umbral_admin::models::{AdminUserPref, upsert};
use umbral_admin::{AdminModel, AdminPlugin};
use umbral_auth::{AuthPlugin, AuthUser};
use umbral_permissions::PermissionsPlugin;
use umbral_sessions::SessionsPlugin;

const PREFS: &str = "admin_user_pref";
const HISTORY: &str = "admin_audit_log";
/// Text only the preferences row (its dashboard layout) and the ordinary row carry.
const PROBE: &str = "ownstateprobe";
/// Whose row the seed writes: not the signed-in user's, whose own row the controls test writes.
const SEEDED_USER: i64 = 4242;

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "ownnote")]
struct OwnNote {
    id: i64,
    #[umbral(max_length = 60)]
    title: String,
}

struct Fixture {
    router: axum::Router,
    root: Browser,
    /// the id of the one `ownnote` row
    note: i64,
    /// the id of the one preferences row
    pref: i64,
}

static BOOT: OnceCell<Fixture> = OnceCell::const_new();

async fn boot() -> &'static Fixture {
    BOOT.get_or_init(|| async {
        let settings = umbral::Settings::from_env().expect("settings");
        let pool = sqlite_pool("api_own_state_tables").await;
        let app = umbral::App::builder()
            .settings(settings)
            .database("default", pool)
            .plugin(AuthPlugin::<AuthUser>::default())
            .plugin(SessionsPlugin::default().without_auto_layer())
            .plugin(PermissionsPlugin)
            // A developer who registers the table explicitly gets no more than one
            // who does not: the registration is dropped.
            .plugin(AdminPlugin::default().register(AdminModel::new(PREFS)))
            .model::<OwnNote>()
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
        let router = app.into_router();

        let root = api_support::signed_in(&router, "own_root", true, true).await;

        let note = OwnNote::objects()
            .create(OwnNote {
                id: 0,
                title: format!("{PROBE} note"),
            })
            .await
            .expect("an ordinary row")
            .id;

        // A preferences row the way the controls write one, with text the search
        // could find it by.
        let mut prefs = AdminUserPref::default_for(SEEDED_USER);
        prefs.dashboard_layout = format!("{PROBE} layout");
        let pref = upsert(prefs).await.expect("a preferences row").id;

        Fixture {
            router,
            root,
            note,
            pref,
        }
    })
    .await
}

/// The seeded row as text, so "nothing moved" is a comparison.
async fn pref_rows() -> Vec<String> {
    boot().await;
    let rows: Vec<(i64, i64, String, String, String)> = sqlx::query_as(
        "SELECT id, user_id, theme, density, dashboard_layout FROM admin_user_pref \
         WHERE user_id = ? ORDER BY id",
    )
    .bind(SEEDED_USER)
    .fetch_all(&umbral::db::pool())
    .await
    .expect("read admin_user_pref");
    rows.into_iter().map(|r| format!("{r:?}")).collect()
}

fn assert_not_a_model(r: &Reply, what: &str) {
    assert_eq!(r.status.as_u16(), 404, "{what}: status; body: {}", r.raw);
    assert!(r.is_json(), "{what}: must be the JSON envelope: {}", r.raw);
    assert_eq!(
        r.body["error"]["code"], "not_found",
        "{what}: code; body: {}",
        r.raw
    );
}

#[tokio::test]
async fn the_seed_wrote_a_preferences_row() {
    // Guards the other tests against passing because there was nothing to touch.
    let f = boot().await;
    assert!(f.pref > 0);
    assert_eq!(pref_rows().await.len(), 1);
}

#[tokio::test]
async fn no_generic_verb_reaches_the_preferences_table_through_the_api() {
    let f = boot().await;
    let before = pref_rows().await;
    let base = format!("/admin/api/models/{PREFS}");
    let id = f.pref;

    let probes: Vec<(&str, Reply)> = vec![
        ("list", f.root.get(&f.router, &base).await),
        (
            "schema",
            f.root.get(&f.router, &format!("{base}/schema")).await,
        ),
        (
            "detail",
            f.root.get(&f.router, &format!("{base}/{id}")).await,
        ),
        (
            "create",
            f.root
                .send(
                    &f.router,
                    Method::POST,
                    &base,
                    Some(json!({ "user_id": 1 })),
                )
                .await,
        ),
        (
            "update",
            f.root
                .send(
                    &f.router,
                    Method::PATCH,
                    &format!("{base}/{id}"),
                    Some(json!({ "theme": "tampered" })),
                )
                .await,
        ),
        (
            "delete",
            f.root
                .send(&f.router, Method::DELETE, &format!("{base}/{id}"), None)
                .await,
        ),
        (
            "bulk delete",
            f.root
                .send(
                    &f.router,
                    Method::POST,
                    &format!("{base}/actions/delete"),
                    Some(json!({ "ids": [id] })),
                )
                .await,
        ),
    ];
    for (verb, reply) in &probes {
        assert_not_a_model(reply, &format!("{PREFS} {verb}"));
    }

    assert_eq!(pref_rows().await, before, "a preferences row moved");
}

#[tokio::test]
async fn an_ordinary_model_is_untouched_by_the_rule() {
    let f = boot().await;

    let detail = f
        .root
        .get(&f.router, &format!("/admin/api/models/ownnote/{}", f.note))
        .await;

    assert_eq!(detail.status.as_u16(), 200, "body: {}", detail.raw);
    assert_eq!(
        detail.body["record"]["title"],
        format!("{PROBE} note"),
        "{}",
        detail.raw
    );
}

#[tokio::test]
async fn the_nav_lists_an_ordinary_model_and_not_the_preferences_even_when_registered() {
    let f = boot().await;

    let r = f.root.get(&f.router, "/admin/api/nav").await;

    assert_eq!(r.status.as_u16(), 200, "body: {}", r.raw);
    let tables: Vec<&str> = r.body["apps"]
        .as_array()
        .expect("apps")
        .iter()
        .flat_map(|app| app["models"].as_array().into_iter().flatten())
        .filter_map(|m| m["table"].as_str())
        .collect();
    assert!(tables.contains(&"ownnote"), "the nav is empty: {}", r.raw);
    assert!(
        !tables.contains(&PREFS),
        "{PREFS} is in the sidebar: {}",
        r.raw
    );
}

#[tokio::test]
async fn the_search_finds_the_ordinary_row_and_never_a_preferences_row() {
    let f = boot().await;

    let r = f
        .root
        .get(&f.router, &format!("/admin/api/search?q={PROBE}"))
        .await;

    assert_eq!(r.status.as_u16(), 200, "body: {}", r.raw);
    let hits: Vec<&str> = r.body["results"]
        .as_array()
        .expect("results")
        .iter()
        .filter_map(|hit| hit["table"].as_str())
        .collect();
    assert!(
        hits.contains(&"ownnote"),
        "the search found nothing to compare against: {}",
        r.raw
    );
    assert!(
        !hits.contains(&PREFS),
        "{PREFS} is in the search: {}",
        r.raw
    );
}

/// The schema graph names every table, and a table with no screen is a node whose
/// target is `none`. The Schema picker keeps only `model` nodes, so this is what
/// keeps the preferences out of it.
#[tokio::test]
async fn the_schema_keeps_the_preferences_as_a_node_with_no_screen_and_says_why() {
    let f = boot().await;

    let r = f.root.get(&f.router, "/admin/api/schema/graph").await;

    assert_eq!(r.status.as_u16(), 200, "body: {}", r.raw);
    let node = |table: &str| -> Value {
        r.body["nodes"]
            .as_array()
            .expect("nodes")
            .iter()
            .find(|n| n["table"] == table)
            .cloned()
            .unwrap_or_else(|| panic!("no node for {table}: {}", r.raw))
    };

    let prefs = node(PREFS);
    assert_eq!(prefs["target"], "none", "{prefs}");
    let history = node(HISTORY);
    assert_eq!(history["target"], "none", "{history}");
    let ordinary = node("ownnote");
    assert_eq!(ordinary["target"], "model", "{ordinary}");

    // Each table with no screen says its own reason; one with a screen says nothing.
    let prefs_note = prefs["target_note"].as_str().expect("the preferences note");
    let history_note = history["target_note"].as_str().expect("the history note");
    assert_eq!(history_note, "Read through each record's History.");
    assert_eq!(
        prefs_note,
        "Each person's own theme, sidebar, list and dashboard settings, saved as they use the admin."
    );
    assert_ne!(prefs_note, history_note);
    assert!(ordinary.get("target_note").is_none(), "{ordinary}");
}

#[tokio::test]
async fn the_plugin_screen_names_the_preferences_table_with_its_note_and_no_screen() {
    let f = boot().await;

    let r = f.root.get(&f.router, "/admin/api/system/plugins").await;

    assert_eq!(r.status.as_u16(), 200, "body: {}", r.raw);
    let models: Vec<Value> = r.body["plugins"]
        .as_array()
        .expect("plugins")
        .iter()
        .flat_map(|p| p["models"].as_array().into_iter().flatten().cloned())
        .collect();
    let find = |table: &str| -> &Value {
        models
            .iter()
            .find(|m| m["table"] == table)
            .unwrap_or_else(|| panic!("no model {table} on the plugin screen: {}", r.raw))
    };

    let prefs = find(PREFS);
    assert_eq!(prefs["target"], "none", "{prefs}");
    assert!(
        prefs["target_note"]
            .as_str()
            .is_some_and(|n| n.starts_with("Each person's own")),
        "{prefs}"
    );
    assert_ne!(prefs["target_note"], find(HISTORY)["target_note"]);
    assert!(find("ownnote").get("target_note").is_none());
}

/// The person's own controls are the preferences' screen, and hiding the model must
/// leave them working.
#[tokio::test]
async fn the_persons_own_controls_still_write_their_preferences() {
    let f = boot().await;

    let r = f
        .root
        .send(
            &f.router,
            Method::PATCH,
            "/admin/api/prefs",
            Some(json!({ "theme": "dark" })),
        )
        .await;

    assert_eq!(r.status.as_u16(), 200, "body: {}", r.raw);
    let theme: String = sqlx::query_scalar(
        "SELECT p.theme FROM admin_user_pref p JOIN auth_user u ON u.id = p.user_id \
         WHERE u.username = 'own_root'",
    )
    .fetch_one(&umbral::db::pool())
    .await
    .expect("the root user's preferences row");
    assert_eq!(theme, "dark");
}
