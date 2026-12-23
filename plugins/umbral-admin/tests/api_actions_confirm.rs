//! Which actions a client must ask about first.
//!
//! The actions catalog carries `requires_confirm`, decided on the server: true
//! for every `danger` action and every action that has a `confirm` text. A UI
//! that forgets to read `variant` (a name change on one side, a missing case on
//! the other) must not be able to run a destructive action unasked, so the flag
//! does not depend on the developer remembering to write a question. The
//! server sends no words of its own: `confirm` stays the developer's text, or
//! `null`.

#![allow(dead_code)]

mod api_support;

use api_support::{Browser, signed_in, sqlite_pool};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::sync::OnceCell;

use umbral_admin::{Action, ActionResult, AdminModel, AdminPlugin};
use umbral_auth::{AuthPlugin, AuthUser};
use umbral_sessions::SessionsPlugin;

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "cfmnote")]
struct CfmNote {
    id: i64,
    title: String,
}

struct Fixture {
    router: axum::Router,
    staff: Browser,
}

static BOOT: OnceCell<Fixture> = OnceCell::const_new();

fn action(key: &'static str) -> Action {
    Action::new(key, key, "zap", |_| async move {
        Ok(ActionResult::RefreshTable)
    })
}

async fn boot() -> &'static Fixture {
    BOOT.get_or_init(|| async {
        let settings = umbral::Settings::from_env().expect("settings");
        let pool = sqlite_pool("api_actions_confirm").await;
        let notes = AdminModel::new("cfmnote").actions(vec![
            // Destructive, and the developer wrote no question.
            action("archive").danger(),
            // Destructive, with the developer's own wording.
            action("purge").danger().confirm("Purge for good?"),
            // Harmless and silent.
            action("tidy"),
            // Harmless, but the developer wants it confirmed.
            action("ask").confirm("Really?"),
        ]);
        let app = umbral::App::builder()
            .settings(settings)
            .database("default", pool)
            .plugin(AuthPlugin::<AuthUser>::default())
            .plugin(SessionsPlugin::default().without_auto_layer())
            .plugin(AdminPlugin::default().register(notes))
            .model::<CfmNote>()
            .build()
            .expect("App::build");
        umbral::migrate::create_tables_for_tests()
            .await
            .expect("create the test schema");
        let router = app.into_router();
        let staff = signed_in(&router, "cfm_staff", true, false).await;
        Fixture { router, staff }
    })
    .await
}

/// The catalog entry for `key`, from the schema.
async fn entry(key: &str) -> Value {
    let f = boot().await;
    let r = f
        .staff
        .get(&f.router, "/admin/api/models/cfmnote/schema")
        .await;
    assert_eq!(r.status.as_u16(), 200, "body: {}", r.raw);
    r.body["actions"]
        .as_array()
        .and_then(|all| all.iter().find(|a| a["key"] == key))
        .unwrap_or_else(|| panic!("no `{key}` action in {}", r.raw))
        .clone()
}

#[tokio::test]
async fn a_danger_action_with_no_wording_still_requires_confirmation_and_sends_no_text() {
    let a = entry("archive").await;

    assert_eq!(a["variant"], "danger", "{a}");
    assert_eq!(a["requires_confirm"], true, "{a}");
    assert!(a["confirm"].is_null(), "the server invents no words: {a}");
}

#[tokio::test]
async fn a_danger_action_with_wording_keeps_it() {
    let a = entry("purge").await;

    assert_eq!(a["requires_confirm"], true, "{a}");
    assert_eq!(a["confirm"], "Purge for good?");
}

#[tokio::test]
async fn an_ordinary_silent_action_does_not_ask() {
    let a = entry("tidy").await;

    assert_eq!(a["variant"], "default", "{a}");
    assert_eq!(a["requires_confirm"], false, "{a}");
}

#[tokio::test]
async fn an_action_with_a_question_asks_even_when_it_is_not_destructive() {
    let a = entry("ask").await;

    assert_eq!(a["variant"], "default", "{a}");
    assert_eq!(a["requires_confirm"], true, "{a}");
    assert_eq!(a["confirm"], "Really?");
}

#[tokio::test]
async fn the_built_in_actions_follow_the_same_rule() {
    // `delete` is destructive and carries its own question; `view` and `edit`
    // are navigation and never ask.
    assert_eq!(entry("delete").await["requires_confirm"], true);
    assert_eq!(entry("view").await["requires_confirm"], false);
    assert_eq!(entry("edit").await["requires_confirm"], false);
}
