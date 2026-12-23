//! Permissions on the inline rows of a record.
//!
//! Editing a record's inlines is writing a different model, so the child
//! model's own permissions apply, on top of the parent's `change`: an insert
//! needs `add` on the child, an update needs `change`, a `_delete` needs
//! `delete`. A missing permission refuses the WHOLE request with a 403 before
//! anything is written, parent edit included. A viewer who may not view the
//! child model is not told the inline exists.
//!
//! Models registered with `.model::<T>()` belong to the implicit `app`
//! plugin, so the codenames are `app.<verb>_pipline` and so on.

#![allow(dead_code)]

mod api_support;

use api_support::{Browser, Reply, grant_perm, signed_in, sqlite_pool};
use axum::http::Method;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::OnceCell;

use umbral::orm::ForeignKey;
use umbral_admin::{AdminModel, AdminPlugin, InlineModel};
use umbral_auth::{AuthPlugin, AuthUser};
use umbral_permissions::PermissionsPlugin;
use umbral_sessions::SessionsPlugin;

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "pipparent")]
struct PipParent {
    id: i64,
    name: String,
}

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "pipline")]
struct PipLine {
    id: i64,
    parent: ForeignKey<PipParent>,
    sku: String,
    qty: i64,
}

struct Fixture {
    router: axum::Router,
    /// every permission on parent and child
    full: Browser,
    /// everything on the child except `add`
    no_add: Browser,
    /// everything on the child except `change`
    no_change: Browser,
    /// everything on the child except `delete`
    no_delete: Browser,
    /// may change the parent, no permission at all on the child
    blind: Browser,
}

static BOOT: OnceCell<Fixture> = OnceCell::const_new();

async fn boot() -> &'static Fixture {
    BOOT.get_or_init(|| async {
        let settings = umbral::Settings::from_env().expect("settings");
        let pool = sqlite_pool("api_records_inlines_permissions").await;
        let parents = AdminModel::new("pipparent").inlines(vec![InlineModel::new(
            "pipline",
            "parent",
            &["sku", "qty"],
        )]);
        let app = umbral::App::builder()
            .settings(settings)
            .database("default", pool)
            .plugin(AuthPlugin::<AuthUser>::default())
            .plugin(SessionsPlugin::default().without_auto_layer())
            .plugin(PermissionsPlugin)
            .plugin(AdminPlugin::default().register(parents))
            .model::<PipParent>()
            .model::<PipLine>()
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
        let full = signed_in(&router, "pip_full", true, false).await;
        let no_add = signed_in(&router, "pip_no_add", true, false).await;
        let no_change = signed_in(&router, "pip_no_change", true, false).await;
        let no_delete = signed_in(&router, "pip_no_delete", true, false).await;
        let blind = signed_in(&router, "pip_blind", true, false).await;

        let parent = [("view", "pipparent"), ("change", "pipparent")];
        let grants: [(&str, Vec<(&str, &str)>); 5] = [
            (
                "pip_full",
                with(&parent, &["view", "add", "change", "delete"]),
            ),
            ("pip_no_add", with(&parent, &["view", "change", "delete"])),
            ("pip_no_change", with(&parent, &["view", "add", "delete"])),
            ("pip_no_delete", with(&parent, &["view", "add", "change"])),
            ("pip_blind", parent.to_vec()),
        ];
        for (user, perms) in grants {
            let id: i64 = sqlx::query_scalar("SELECT id FROM auth_user WHERE username = ?")
                .bind(user)
                .fetch_one(&pool)
                .await
                .expect("user id");
            for (verb, table) in perms {
                grant_perm(&pool, id, "app", verb, table).await;
            }
        }

        Fixture {
            router,
            full,
            no_add,
            no_change,
            no_delete,
            blind,
        }
    })
    .await
}

/// The parent's permissions plus `verbs` on the child.
fn with<'a>(parent: &[(&'a str, &'a str)], verbs: &[&'a str]) -> Vec<(&'a str, &'a str)> {
    let mut all = parent.to_vec();
    all.extend(verbs.iter().map(|verb| (*verb, "pipline")));
    all
}

async fn seed_parent(name: &str) -> i64 {
    boot().await;
    sqlx::query("INSERT INTO pipparent (name) VALUES (?)")
        .bind(name)
        .execute(&umbral::db::pool())
        .await
        .expect("seed parent")
        .last_insert_rowid()
}

async fn seed_line(parent: i64, sku: &str, qty: i64) -> i64 {
    boot().await;
    sqlx::query("INSERT INTO pipline (parent, sku, qty) VALUES (?, ?, ?)")
        .bind(parent)
        .bind(sku)
        .bind(qty)
        .execute(&umbral::db::pool())
        .await
        .expect("seed line")
        .last_insert_rowid()
}

async fn name_of(parent: i64) -> String {
    boot().await;
    sqlx::query_scalar("SELECT name FROM pipparent WHERE id = ?")
        .bind(parent)
        .fetch_one(&umbral::db::pool())
        .await
        .expect("read parent")
}

async fn lines_of(parent: i64) -> Vec<(String, i64)> {
    boot().await;
    sqlx::query_as("SELECT sku, qty FROM pipline WHERE parent = ? ORDER BY id")
        .bind(parent)
        .fetch_all(&umbral::db::pool())
        .await
        .expect("read lines")
}

fn uri(parent: i64) -> String {
    format!("/admin/api/models/pipparent/{parent}")
}

async fn patch(who: &Browser, parent: i64, body: Value) -> Reply {
    let f = boot().await;
    who.send(&f.router, Method::PATCH, &uri(parent), Some(body))
        .await
}

fn assert_forbidden(r: &Reply) {
    assert_eq!(r.status.as_u16(), 403, "status; body: {}", r.raw);
    assert!(r.is_json(), "must be JSON; body: {}", r.raw);
    assert_eq!(r.body["error"]["code"], "forbidden", "body: {}", r.raw);
}

#[tokio::test]
async fn each_row_operation_needs_its_own_permission_on_the_child() {
    let f = boot().await;

    // No `add`: an insert is refused, and so is the parent edit sent with it.
    let p = seed_parent("pip-add").await;
    let r = patch(
        &f.no_add,
        p,
        json!({ "name": "pip-add-2", "inlines": { "pipline": [ { "sku": "NEW", "qty": 1 } ] } }),
    )
    .await;
    assert_forbidden(&r);
    assert_eq!(
        name_of(p).await,
        "pip-add",
        "the parent edit was not applied"
    );
    assert!(lines_of(p).await.is_empty(), "no row was inserted");

    // No `change`: an update is refused.
    let p = seed_parent("pip-change").await;
    let line = seed_line(p, "OLD", 1).await;
    let r = patch(
        &f.no_change,
        p,
        json!({ "inlines": { "pipline": [ { "id": line, "qty": 9 } ] } }),
    )
    .await;
    assert_forbidden(&r);
    assert_eq!(lines_of(p).await, [("OLD".to_string(), 1)]);

    // No `delete`: a `_delete` is refused.
    let p = seed_parent("pip-delete").await;
    let line = seed_line(p, "KEEP", 1).await;
    let r = patch(
        &f.no_delete,
        p,
        json!({ "inlines": { "pipline": [ { "id": line, "_delete": true } ] } }),
    )
    .await;
    assert_forbidden(&r);
    assert_eq!(lines_of(p).await, [("KEEP".to_string(), 1)]);
}

#[tokio::test]
async fn one_missing_permission_refuses_the_whole_request() {
    let f = boot().await;
    let p = seed_parent("pip-mixed").await;
    let line = seed_line(p, "OLD", 1).await;

    // `no_add` may update a row, but this request also inserts one.
    let r = patch(
        &f.no_add,
        p,
        json!({ "inlines": { "pipline": [
            { "id": line, "qty": 9 },
            { "sku": "NEW", "qty": 1 },
        ] } }),
    )
    .await;

    assert_forbidden(&r);
    assert_eq!(
        lines_of(p).await,
        [("OLD".to_string(), 1)],
        "the permitted update was not applied either"
    );
}

#[tokio::test]
async fn what_a_user_may_do_is_still_allowed() {
    let f = boot().await;

    // Updates need only `change` on the child.
    let p = seed_parent("pip-ok-update").await;
    let line = seed_line(p, "OLD", 1).await;
    let r = patch(
        &f.no_add,
        p,
        json!({ "inlines": { "pipline": [ { "id": line, "qty": 9 } ] } }),
    )
    .await;
    assert_eq!(r.status.as_u16(), 200, "body: {}", r.raw);
    assert_eq!(lines_of(p).await, [("OLD".to_string(), 9)]);

    // Everything at once for a user who holds every permission.
    let p = seed_parent("pip-ok-all").await;
    let keep = seed_line(p, "KEEP", 1).await;
    let gone = seed_line(p, "GONE", 1).await;
    let r = patch(
        &f.full,
        p,
        json!({ "name": "pip-ok-all-2", "inlines": { "pipline": [
            { "id": keep, "qty": 2 },
            { "sku": "NEW", "qty": 3 },
            { "id": gone, "_delete": true },
        ] } }),
    )
    .await;
    assert_eq!(r.status.as_u16(), 200, "body: {}", r.raw);
    assert_eq!(name_of(p).await, "pip-ok-all-2");
    assert_eq!(
        lines_of(p).await,
        [("KEEP".to_string(), 2), ("NEW".to_string(), 3)]
    );
}

#[tokio::test]
async fn the_document_says_what_the_viewer_may_do_with_each_inline() {
    let f = boot().await;
    let p = seed_parent("pip-doc").await;
    seed_line(p, "A", 1).await;

    let r = f.no_add.get(&f.router, &uri(p)).await;

    assert_eq!(r.status.as_u16(), 200, "body: {}", r.raw);
    assert_eq!(
        r.body["inlines"][0]["perms"],
        json!({ "add": false, "change": true, "delete": true }),
        "{}",
        r.raw
    );
}

#[tokio::test]
async fn a_viewer_who_may_not_view_the_child_is_not_told_the_inline_exists() {
    let f = boot().await;
    let p = seed_parent("pip-blind").await;
    seed_line(p, "SECRETISH", 1).await;

    let read = f.blind.get(&f.router, &uri(p)).await;
    assert_eq!(read.status.as_u16(), 200, "body: {}", read.raw);
    assert_eq!(
        read.body["inlines"],
        json!([]),
        "the child's rows are not shown to a user who may not view it: {}",
        read.raw
    );

    // Naming the inline anyway needs the child permission they do not have.
    let write = patch(
        &f.blind,
        p,
        json!({ "inlines": { "pipline": [ { "sku": "NEW", "qty": 1 } ] } }),
    )
    .await;
    assert_forbidden(&write);

    // The parent alone is still editable.
    let plain = patch(&f.blind, p, json!({ "name": "pip-blind-2" })).await;
    assert_eq!(plain.status.as_u16(), 200, "body: {}", plain.raw);
    assert_eq!(name_of(p).await, "pip-blind-2");
}
