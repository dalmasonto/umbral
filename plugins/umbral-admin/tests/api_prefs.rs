//! `PATCH /api/prefs`: the signed-in person's own preferences.
//!
//! The bootstrap document tells a client the viewer's `prefs`; this endpoint is
//! how a client changes them, so the theme, the density, the sidebar and the
//! columns a person turned off follow them across devices. What these tests pin:
//!
//! - a change is saved and read back through the bootstrap, on the person's own
//!   row and nobody else's;
//! - the columns a person hid are the ones the older table preferences already
//!   stored (`preferences.tables.<table>.hidden_cols`), read unchanged, and a
//!   write keeps every other thing stored for that table;
//! - everything is checked before anything is saved: one bad value refuses the
//!   whole change, every problem is named, and a table that does not exist and
//!   one the person may not open are refused in the same words;
//! - it needs a session and the CSRF header like every mutation.

#![allow(dead_code)]

mod api_support;

use api_support::{Browser, Reply, grant_perm, signed_in, sqlite_pool};
use axum::http::Method;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::OnceCell;

use umbral_admin::models::{TablePref, get_table_pref, set_table_pref};
use umbral_admin::{AdminModel, AdminPlugin};
use umbral_auth::{AuthPlugin, AuthUser};
use umbral_permissions::PermissionsPlugin;
use umbral_sessions::SessionsPlugin;

/// Open to the people in these tests.
#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "prefnote")]
struct PrefNote {
    id: i64,
    #[umbral(max_length = 80)]
    title: String,
    #[umbral(max_length = 80)]
    summary: String,
    #[umbral(secret)]
    api_token: String,
}

/// A model `pref_staff` may not open.
#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "preflocked")]
struct PrefLocked {
    id: i64,
    #[umbral(max_length = 80)]
    title: String,
}

struct Fixture {
    router: axum::Router,
}

static BOOT: OnceCell<Fixture> = OnceCell::const_new();

async fn boot() -> &'static Fixture {
    BOOT.get_or_init(|| async {
        let settings = umbral::Settings::from_env().expect("settings");
        let pool = sqlite_pool("api_prefs").await;
        let app = umbral::App::builder()
            .settings(settings)
            .database("default", pool)
            .plugin(AuthPlugin::<AuthUser>::default())
            .plugin(SessionsPlugin::default().without_auto_layer())
            .plugin(PermissionsPlugin)
            .plugin(
                AdminPlugin::default()
                    .register(AdminModel::new("prefnote").list_display(&["title", "summary"]))
                    .register(AdminModel::new("preflocked")),
            )
            .model::<PrefNote>()
            .model::<PrefLocked>()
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
        Fixture {
            router: app.into_router(),
        }
    })
    .await
}

/// A person of their own, so tests that change preferences never share a row
/// and cannot disturb each other. A superuser may open every model; anyone else
/// may open `prefnote` and not `preflocked`.
async fn person(username: &str, superuser: bool) -> Browser {
    let f = boot().await;
    let who = signed_in(&f.router, username, true, superuser).await;
    if !superuser {
        let id = user_id(username).await;
        grant_perm(&umbral::db::pool(), id, "app", "view", "prefnote").await;
    }
    who
}

const PREFS: &str = "/admin/api/prefs";

async fn patch(who: &Browser, body: Value) -> Reply {
    let f = boot().await;
    who.send(&f.router, Method::PATCH, PREFS, Some(body)).await
}

/// The `prefs` object the bootstrap reports for `who`.
async fn prefs_of(who: &Browser) -> Value {
    let f = boot().await;
    let r = who.get(&f.router, "/admin/api/bootstrap").await;
    assert_eq!(r.status.as_u16(), 200, "body: {}", r.raw);
    r.body["prefs"].clone()
}

async fn user_id(username: &str) -> i64 {
    boot().await;
    sqlx::query_scalar("SELECT id FROM auth_user WHERE username = ?")
        .bind(username)
        .fetch_one(&umbral::db::pool())
        .await
        .expect("user id")
}

fn refused(r: &Reply) -> Value {
    assert_eq!(r.status.as_u16(), 422, "body: {}", r.raw);
    assert_eq!(r.body["error"]["code"], "validation_failed", "{}", r.raw);
    r.body["error"]["fields"].clone()
}

#[tokio::test]
async fn a_new_person_has_the_default_preferences_and_no_hidden_columns() {
    let fresh = person("pref_fresh", false).await;

    let prefs = prefs_of(&fresh).await;

    assert_eq!(prefs["theme"], "system", "{prefs}");
    assert_eq!(prefs["density"], "compact", "{prefs}");
    assert_eq!(prefs["sidebar_collapsed"], false, "{prefs}");
    assert_eq!(prefs["hidden_columns"], json!({}), "{prefs}");
}

#[tokio::test]
async fn a_change_is_saved_and_the_answer_and_the_bootstrap_agree() {
    let me = person("pref_saver", true).await;

    let r = patch(
        &me,
        json!({ "theme": "light", "density": "compact", "sidebar_collapsed": true }),
    )
    .await;

    assert_eq!(r.status.as_u16(), 200, "body: {}", r.raw);
    assert_eq!(r.body["theme"], "light", "{}", r.raw);
    assert_eq!(r.body["density"], "compact", "{}", r.raw);
    assert_eq!(r.body["sidebar_collapsed"], true, "{}", r.raw);
    let read_back = prefs_of(&me).await;
    assert_eq!(read_back["theme"], "light", "{read_back}");
    assert_eq!(read_back["density"], "compact", "{read_back}");
    assert_eq!(read_back["sidebar_collapsed"], true, "{read_back}");
}

#[tokio::test]
async fn naming_one_preference_leaves_the_others_alone() {
    let me = person("pref_partial", false).await;
    let first = patch(&me, json!({ "theme": "dark", "density": "compact" })).await;
    assert_eq!(first.status.as_u16(), 200, "body: {}", first.raw);

    let second = patch(&me, json!({ "sidebar_collapsed": true })).await;

    assert_eq!(second.status.as_u16(), 200, "body: {}", second.raw);
    let prefs = prefs_of(&me).await;
    assert_eq!(prefs["theme"], "dark", "{prefs}");
    assert_eq!(prefs["density"], "compact", "{prefs}");
    assert_eq!(prefs["sidebar_collapsed"], true, "{prefs}");
}

#[tokio::test]
async fn a_change_is_one_persons_and_nobody_elses() {
    let me = person("pref_mine", true).await;
    let bystander = person("pref_bystander", false).await;
    let before = prefs_of(&bystander).await;

    let mine = patch(
        &me,
        json!({ "theme": "system", "hidden_columns": { "prefnote": ["summary"] } }),
    )
    .await;

    assert_eq!(mine.status.as_u16(), 200, "body: {}", mine.raw);
    assert_eq!(prefs_of(&bystander).await, before);
}

#[tokio::test]
async fn hidden_columns_are_saved_per_table_and_replaced_whole() {
    let me = person("pref_hider", false).await;

    let hide = patch(
        &me,
        json!({ "hidden_columns": { "prefnote": ["summary"] } }),
    )
    .await;
    assert_eq!(hide.status.as_u16(), 200, "body: {}", hide.raw);
    assert_eq!(
        hide.body["hidden_columns"],
        json!({ "prefnote": ["summary"] })
    );
    assert_eq!(
        prefs_of(&me).await["hidden_columns"],
        json!({ "prefnote": ["summary"] })
    );

    // Naming the table again REPLACES its list; `[]` shows every column.
    let swap = patch(&me, json!({ "hidden_columns": { "prefnote": ["title"] } })).await;
    assert_eq!(
        swap.body["hidden_columns"],
        json!({ "prefnote": ["title"] })
    );
    let clear = patch(&me, json!({ "hidden_columns": { "prefnote": [] } })).await;
    assert_eq!(clear.status.as_u16(), 200, "body: {}", clear.raw);
    assert_eq!(clear.body["hidden_columns"], json!({}));
    assert_eq!(prefs_of(&me).await["hidden_columns"], json!({}));
}

#[tokio::test]
async fn the_columns_stored_before_this_endpoint_are_read_unchanged_and_a_write_keeps_the_rest() {
    let me = person("pref_legacy", false).await;
    let id = user_id("pref_legacy").await;
    // What the old column toggle (and the saved filters) stored.
    let stored = TablePref {
        hidden_cols: vec!["summary".to_string()],
        search: "garden".to_string(),
        per_page: Some(25),
        ..TablePref::default()
    };
    set_table_pref(id, "prefnote", &stored)
        .await
        .expect("store the old preference");

    assert_eq!(
        prefs_of(&me).await["hidden_columns"],
        json!({ "prefnote": ["summary"] }),
        "the stored columns are read as they are"
    );

    let r = patch(&me, json!({ "hidden_columns": { "prefnote": ["title"] } })).await;
    assert_eq!(r.status.as_u16(), 200, "body: {}", r.raw);
    let after = get_table_pref(id, "prefnote")
        .await
        .expect("read")
        .expect("a stored preference");
    assert_eq!(after.hidden_cols, vec!["title".to_string()]);
    assert_eq!(after.search, "garden", "the saved search is kept");
    assert_eq!(after.per_page, Some(25), "the saved page size is kept");
}

#[tokio::test]
async fn one_bad_value_refuses_the_whole_change_and_names_every_problem() {
    let me = person("pref_refused", true).await;
    let before = prefs_of(&me).await;

    let r = patch(
        &me,
        json!({
            "theme": "sepia",
            "density": "comfortable",
            "sidebar_collapsed": "yes",
            "colour": "red",
            "hidden_columns": {
                "prefnote": ["summary", "nope", "api_token"],
                "ghost": [],
                "preflocked": "title"
            }
        }),
    )
    .await;

    let fields = refused(&r);
    assert!(
        fields["theme"][0]
            .as_str()
            .is_some_and(|m| m.contains("light")),
        "{fields}"
    );
    assert!(fields["sidebar_collapsed"].is_array(), "{fields}");
    assert_eq!(fields["colour"][0], "Unknown field.", "{fields}");
    let columns = fields["hidden_columns.prefnote"]
        .as_array()
        .expect("column problems");
    assert_eq!(
        columns.len(),
        2,
        "`nope` and the secret `api_token`: {fields}"
    );
    assert_eq!(
        fields["hidden_columns.ghost"][0], "Unknown model.",
        "{fields}"
    );
    assert_eq!(
        fields["hidden_columns.preflocked"][0], "Must be a list of column names.",
        "{fields}"
    );
    // The valid `density` and `summary` were not applied either.
    assert_eq!(prefs_of(&me).await, before);
}

#[tokio::test]
async fn a_table_the_person_may_not_open_is_refused_like_one_that_does_not_exist() {
    let me = person("pref_limited", false).await;
    let boss = person("pref_boss", true).await;

    let locked = patch(
        &me,
        json!({ "hidden_columns": { "preflocked": ["title"] } }),
    )
    .await;
    let ghost = patch(&me, json!({ "hidden_columns": { "ghost": ["title"] } })).await;

    assert_eq!(
        refused(&locked)["hidden_columns.preflocked"][0],
        "Unknown model."
    );
    assert_eq!(refused(&ghost)["hidden_columns.ghost"][0], "Unknown model.");
    // A person who may open it can hide its columns.
    let allowed = patch(
        &boss,
        json!({ "hidden_columns": { "preflocked": ["title"] } }),
    )
    .await;
    assert_eq!(allowed.status.as_u16(), 200, "body: {}", allowed.raw);
}

#[tokio::test]
async fn it_needs_a_session_and_the_csrf_header() {
    let f = boot().await;
    let me = person("pref_csrf", true).await;

    let no_header = me
        .send_without_csrf(
            &f.router,
            Method::PATCH,
            PREFS,
            Some(json!({ "theme": "dark" })),
        )
        .await;
    let anonymous = api_support::call(
        &f.router,
        Method::PATCH,
        PREFS,
        None,
        &[],
        Some(json!({ "theme": "dark" })),
    )
    .await;

    assert_eq!(no_header.status.as_u16(), 403, "body: {}", no_header.raw);
    assert_eq!(
        anonymous.status.as_u16(),
        403,
        "csrf is checked before the session: {}",
        anonymous.raw
    );
}

#[tokio::test]
async fn a_body_that_is_not_an_object_is_a_bad_request() {
    let me = person("pref_array", true).await;

    let r = patch(&me, json!(["theme", "dark"])).await;

    assert_eq!(r.status.as_u16(), 400, "body: {}", r.raw);
    assert_eq!(r.body["error"]["code"], "bad_request", "{}", r.raw);
}
