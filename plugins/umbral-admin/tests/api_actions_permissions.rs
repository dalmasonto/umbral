//! Who may run an action through `POST …/api/models/{table}/actions/{key}`.
//!
//! The gates are model-level and are checked on the server before the handler
//! is called, for the whole request:
//!
//! - any custom action needs `change` on the model;
//! - an action that declares its own `permission` codename also needs that;
//! - the destructive built-ins need `delete` as well;
//! - the built-in `delete` needs `delete` (and not `change`: a user who may
//!   delete may delete, which is also what the actions catalog offers them).
//!
//! Every refusal is a 403 and leaves the rows untouched.
//!
//! Models registered with `.model::<T>()` belong to the implicit `app` plugin,
//! so the codenames are `app.<verb>_acppost`.

#![allow(dead_code)]

mod api_support;

use api_support::{Browser, Reply, grant_perm, signed_in, sqlite_pool};
use axum::http::Method;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::OnceCell;

use umbral_admin::{Action, ActionResult, AdminModel, AdminPlugin, ToastLevel};
use umbral_auth::{AuthPlugin, AuthUser};
use umbral_permissions::PermissionsPlugin;
use umbral_sessions::SessionsPlugin;

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "acppost")]
struct AcpPost {
    id: i64,
    title: String,
    status: String,
}

struct Fixture {
    router: axum::Router,
    /// staff, no grants at all
    nobody: Browser,
    /// `view_acppost`
    viewer: Browser,
    /// `view_acppost` + `change_acppost`
    editor: Browser,
    /// the editor's grants + `publish_acppost`
    publisher: Browser,
    /// `view_acppost` + `delete_acppost`
    deleter: Browser,
    superuser: Browser,
}

static BOOT: OnceCell<Fixture> = OnceCell::const_new();

fn mark(key: &'static str, label: &'static str, status: &'static str) -> Action {
    Action::new(key, label, "send", move |inv| async move {
        for id in &inv.ids {
            sqlx::query("UPDATE acppost SET status = ? WHERE id = ?")
                .bind(status)
                .bind(id)
                .execute(&umbral::db::pool())
                .await
                .map_err(|e| e.to_string())?;
        }
        Ok(ActionResult::Toast {
            message: format!("Marked {}.", inv.ids.len()),
            level: ToastLevel::Success,
        })
    })
}

async fn boot() -> &'static Fixture {
    BOOT.get_or_init(|| async {
        let settings = umbral::Settings::from_env().expect("settings");
        let pool = sqlite_pool("api_actions_permissions").await;
        let posts = AdminModel::new("acppost").actions(vec![
            mark("publish", "Publish", "published"),
            mark("restricted", "Restricted", "restricted").permission("app.publish_acppost"),
            Action::delete_selected(),
        ]);
        let app = umbral::App::builder()
            .settings(settings)
            .database("default", pool)
            .plugin(AuthPlugin::<AuthUser>::default())
            .plugin(SessionsPlugin::default().without_auto_layer())
            .plugin(PermissionsPlugin)
            .plugin(AdminPlugin::default().register(posts))
            .model::<AcpPost>()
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

        let pool = umbral::db::pool();
        let nobody = signed_in(&router, "acp_nobody", true, false).await;
        let viewer = signed_in(&router, "acp_viewer", true, false).await;
        let editor = signed_in(&router, "acp_editor", true, false).await;
        let publisher = signed_in(&router, "acp_publisher", true, false).await;
        let deleter = signed_in(&router, "acp_deleter", true, false).await;
        let superuser = signed_in(&router, "acp_super", true, true).await;

        for (user, grants) in [
            ("acp_viewer", &["view"][..]),
            ("acp_editor", &["view", "change"][..]),
            ("acp_publisher", &["view", "change", "publish"][..]),
            ("acp_deleter", &["view", "delete"][..]),
        ] {
            let id: i64 = sqlx::query_scalar("SELECT id FROM auth_user WHERE username = ?")
                .bind(user)
                .fetch_one(&pool)
                .await
                .expect("user id");
            for verb in grants {
                grant_perm(&pool, id, "app", verb, "acppost").await;
            }
        }

        Fixture {
            router,
            nobody,
            viewer,
            editor,
            publisher,
            deleter,
            superuser,
        }
    })
    .await
}

async fn seed(title: &str) -> i64 {
    boot().await;
    sqlx::query("INSERT INTO acppost (title, status) VALUES (?, 'new')")
        .bind(title)
        .execute(&umbral::db::pool())
        .await
        .expect("seed")
        .last_insert_rowid()
}

async fn status_of(id: i64) -> Option<String> {
    boot().await;
    sqlx::query_scalar("SELECT status FROM acppost WHERE id = ?")
        .bind(id)
        .fetch_optional(&umbral::db::pool())
        .await
        .expect("read")
}

async fn run(who: &Browser, key: &str, ids: &[i64]) -> Reply {
    let f = boot().await;
    who.send(
        &f.router,
        Method::POST,
        &format!("/admin/api/models/acppost/actions/{key}"),
        Some(json!({ "ids": ids })),
    )
    .await
}

fn assert_forbidden(r: &Reply) {
    assert_eq!(r.status.as_u16(), 403, "status; body: {}", r.raw);
    assert!(r.is_json(), "must be JSON; body: {}", r.raw);
    assert_eq!(r.body["error"]["code"], "forbidden", "body: {}", r.raw);
}

fn assert_ran(r: &Reply, matched: u64) {
    assert_eq!(r.status.as_u16(), 200, "status; body: {}", r.raw);
    assert_eq!(r.body["matched"], matched, "body: {}", r.raw);
}

#[tokio::test]
async fn a_user_with_no_grants_runs_nothing() {
    let f = boot().await;
    let id = seed("acp-nobody").await;

    assert_forbidden(&run(&f.nobody, "publish", &[id]).await);
    assert_forbidden(&run(&f.nobody, "delete", &[id]).await);

    assert_eq!(status_of(id).await.as_deref(), Some("new"), "untouched");
}

#[tokio::test]
async fn a_viewer_cannot_run_an_action() {
    let f = boot().await;
    let id = seed("acp-viewer").await;

    assert_forbidden(&run(&f.viewer, "publish", &[id]).await);
    assert_forbidden(&run(&f.viewer, "delete", &[id]).await);

    assert_eq!(status_of(id).await.as_deref(), Some("new"), "untouched");
}

#[tokio::test]
async fn change_permission_runs_an_action_that_declares_no_permission_of_its_own() {
    let f = boot().await;
    let id = seed("acp-editor").await;

    let r = run(&f.editor, "publish", &[id]).await;

    assert_ran(&r, 1);
    assert_eq!(status_of(id).await.as_deref(), Some("published"));
}

#[tokio::test]
async fn an_actions_own_permission_is_required_on_top_of_change() {
    let f = boot().await;
    let refused = seed("acp-restricted-no").await;
    let allowed = seed("acp-restricted-yes").await;

    assert_forbidden(&run(&f.editor, "restricted", &[refused]).await);
    assert_eq!(status_of(refused).await.as_deref(), Some("new"));

    assert_ran(&run(&f.publisher, "restricted", &[allowed]).await, 1);
    assert_eq!(status_of(allowed).await.as_deref(), Some("restricted"));
}

#[tokio::test]
async fn the_built_in_delete_needs_delete_and_not_change() {
    let f = boot().await;
    let kept = seed("acp-delete-kept").await;
    let removed = seed("acp-delete-removed").await;

    // `change` alone is not enough to delete.
    assert_forbidden(&run(&f.editor, "delete", &[kept]).await);
    assert_eq!(status_of(kept).await.as_deref(), Some("new"));

    // `delete` alone is: that is what the catalog offers such a user.
    let r = run(&f.deleter, "delete", &[removed]).await;
    assert_ran(&r, 1);
    assert_eq!(status_of(removed).await, None, "the row is gone");
}

#[tokio::test]
async fn the_destructive_bulk_action_needs_both_change_and_delete() {
    let f = boot().await;
    let id = seed("acp-bulk-delete").await;

    // Change without delete, and delete without change, are both refused.
    assert_forbidden(&run(&f.editor, "delete_selected", &[id]).await);
    assert_forbidden(&run(&f.deleter, "delete_selected", &[id]).await);
    assert_eq!(status_of(id).await.as_deref(), Some("new"));

    assert_ran(&run(&f.superuser, "delete_selected", &[id]).await, 1);
    assert_eq!(status_of(id).await, None);
}

#[tokio::test]
async fn a_superuser_may_run_everything() {
    let f = boot().await;
    let id = seed("acp-super").await;

    assert_ran(&run(&f.superuser, "restricted", &[id]).await, 1);
    assert_eq!(status_of(id).await.as_deref(), Some("restricted"));
}

#[tokio::test]
async fn a_refusal_is_decided_before_the_body_is_read() {
    let f = boot().await;
    // An unauthorised user learns nothing about the body: not even that it is
    // malformed.
    let r = f
        .viewer
        .send(
            &f.router,
            Method::POST,
            "/admin/api/models/acppost/actions/publish",
            Some(Value::String("not an object".to_string())),
        )
        .await;
    assert_forbidden(&r);
}
