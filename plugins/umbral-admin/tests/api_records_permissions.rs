//! Per-model permissions on the record endpoints.
//!
//! Every endpoint checks the viewer's `view` / `add` / `change` / `delete`
//! permission on the server, whatever the client shows. A refused write must
//! be refused BEFORE it happens: each test re-reads the row to prove nothing
//! was written. Related-record labels are only revealed to a viewer who may
//! view the related model.
//!
//! Models registered with `.model::<T>()` belong to the implicit `app` plugin,
//! so the codenames are `app.<verb>_permpost` and `app.view_permauthor`.

#![allow(dead_code)]

mod api_support;

use api_support::{Browser, Reply, grant_perm, signed_in, sqlite_pool};
use axum::http::Method;
use serde::{Deserialize, Serialize};
use serde_json::json;
use tokio::sync::OnceCell;

use umbral::orm::ForeignKey;
use umbral_admin::AdminPlugin;
use umbral_auth::{AuthPlugin, AuthUser};
use umbral_permissions::PermissionsPlugin;
use umbral_sessions::SessionsPlugin;

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "permauthor")]
struct PermAuthor {
    id: i64,
    #[umbral(string)]
    name: String,
}

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "permpost")]
struct PermPost {
    id: i64,
    #[umbral(string)]
    title: String,
    author: Option<ForeignKey<PermAuthor>>,
}

struct Fixture {
    router: axum::Router,
    /// staff, no grants at all
    nobody: Browser,
    /// `view_permpost` only
    viewer: Browser,
    /// `view_permpost` + `change_permpost` + `view_permauthor`
    editor: Browser,
    /// `view_permpost` + `add_permpost`
    adder: Browser,
    /// `view_permpost` + `delete_permpost`
    deleter: Browser,
    /// `add_permpost` only: may write a record but not read one
    blind: Browser,
    superuser: Browser,
    ada: i64,
}

static BOOT: OnceCell<Fixture> = OnceCell::const_new();

async fn boot() -> &'static Fixture {
    BOOT.get_or_init(|| async {
        let settings = umbral::Settings::from_env().expect("settings");
        let pool = sqlite_pool("api_records_permissions").await;
        let app = umbral::App::builder()
            .settings(settings)
            .database("default", pool)
            .plugin(AuthPlugin::<AuthUser>::default())
            .plugin(SessionsPlugin::default().without_auto_layer())
            .plugin(PermissionsPlugin)
            .plugin(AdminPlugin::default())
            .model::<PermAuthor>()
            .model::<PermPost>()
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
        let ada = sqlx::query("INSERT INTO permauthor (name) VALUES ('Ada')")
            .execute(&pool)
            .await
            .expect("seed author")
            .last_insert_rowid();

        let nobody = signed_in(&router, "perm_nobody", true, false).await;
        let viewer = signed_in(&router, "perm_viewer", true, false).await;
        let editor = signed_in(&router, "perm_editor", true, false).await;
        let adder = signed_in(&router, "perm_adder", true, false).await;
        let deleter = signed_in(&router, "perm_deleter", true, false).await;
        let blind = signed_in(&router, "perm_blind", true, false).await;
        let superuser = signed_in(&router, "perm_super", true, true).await;

        for (user, grants) in [
            ("perm_viewer", &[("view", "permpost")][..]),
            (
                "perm_editor",
                &[
                    ("view", "permpost"),
                    ("change", "permpost"),
                    ("view", "permauthor"),
                ][..],
            ),
            (
                "perm_adder",
                &[("view", "permpost"), ("add", "permpost")][..],
            ),
            (
                "perm_deleter",
                &[("view", "permpost"), ("delete", "permpost")][..],
            ),
            ("perm_blind", &[("add", "permpost")][..]),
        ] {
            let id: i64 = sqlx::query_scalar("SELECT id FROM auth_user WHERE username = ?")
                .bind(user)
                .fetch_one(&pool)
                .await
                .expect("user id");
            for (verb, table) in grants {
                grant_perm(&pool, id, "app", verb, table).await;
            }
        }

        Fixture {
            router,
            nobody,
            viewer,
            editor,
            adder,
            deleter,
            blind,
            superuser,
            ada,
        }
    })
    .await
}

async fn seed_post(title: &str, author: Option<i64>) -> i64 {
    // Every helper that touches the ambient pool boots the app first, so a
    // test may call it before any request helper without depending on order.
    boot().await;
    let pool = umbral::db::pool();
    sqlx::query("INSERT INTO permpost (title, author) VALUES (?, ?)")
        .bind(title)
        .bind(author)
        .execute(&pool)
        .await
        .expect("seed post")
        .last_insert_rowid()
}

async fn title_of(id: i64) -> Option<String> {
    // Every helper that touches the ambient pool boots the app first, so a
    // test may call it before any request helper without depending on order.
    boot().await;
    let pool = umbral::db::pool();
    sqlx::query_scalar("SELECT title FROM permpost WHERE id = ?")
        .bind(id)
        .fetch_optional(&pool)
        .await
        .expect("read back")
}

async fn count_titled(title: &str) -> i64 {
    // Every helper that touches the ambient pool boots the app first, so a
    // test may call it before any request helper without depending on order.
    boot().await;
    let pool = umbral::db::pool();
    sqlx::query_scalar("SELECT COUNT(*) FROM permpost WHERE title = ?")
        .bind(title)
        .fetch_one(&pool)
        .await
        .expect("count")
}

fn uri(id: i64) -> String {
    format!("/admin/api/models/permpost/{id}")
}

fn assert_forbidden(r: &Reply) {
    assert_eq!(r.status.as_u16(), 403, "status; body: {}", r.raw);
    assert!(r.is_json(), "must be JSON; body: {}", r.raw);
    assert_eq!(r.body["error"]["code"], "forbidden", "body: {}", r.raw);
}

async fn put_title(who: &Browser, id: i64, title: &str) -> Reply {
    let f = boot().await;
    who.send(
        &f.router,
        Method::PATCH,
        &uri(id),
        Some(json!({ "title": title })),
    )
    .await
}

async fn create_titled(who: &Browser, title: &str) -> Reply {
    let f = boot().await;
    who.send(
        &f.router,
        Method::POST,
        "/admin/api/models/permpost",
        Some(json!({ "title": title })),
    )
    .await
}

async fn remove(who: &Browser, id: i64) -> Reply {
    let f = boot().await;
    who.send(&f.router, Method::DELETE, &uri(id), None).await
}

#[tokio::test]
async fn a_staff_user_with_no_grants_can_read_and_write_nothing() {
    let f = boot().await;
    let id = seed_post("perm-nobody", None).await;

    assert_forbidden(&f.nobody.get(&f.router, &uri(id)).await);
    assert_forbidden(&f.nobody.get(&f.router, "/admin/api/models/permpost").await);
    assert_forbidden(
        &f.nobody
            .get(&f.router, "/admin/api/models/permpost/schema")
            .await,
    );
    assert_forbidden(&put_title(&f.nobody, id, "changed").await);
    assert_forbidden(&create_titled(&f.nobody, "perm-nobody-new").await);
    assert_forbidden(&remove(&f.nobody, id).await);

    assert_eq!(
        title_of(id).await.as_deref(),
        Some("perm-nobody"),
        "untouched"
    );
    assert_eq!(count_titled("perm-nobody-new").await, 0);
}

#[tokio::test]
async fn view_permission_reads_but_every_write_is_refused_before_it_happens() {
    let f = boot().await;
    let id = seed_post("perm-viewer", None).await;

    let read = f.viewer.get(&f.router, &uri(id)).await;
    assert_eq!(read.status.as_u16(), 200, "body: {}", read.raw);
    assert_eq!(read.body["perms"]["view"], true);
    assert_eq!(read.body["perms"]["change"], false);
    assert_eq!(
        read.body["row_actions"],
        json!(["view"]),
        "only what this viewer may do is offered"
    );

    assert_forbidden(&put_title(&f.viewer, id, "changed").await);
    assert_forbidden(&create_titled(&f.viewer, "perm-viewer-new").await);
    assert_forbidden(&remove(&f.viewer, id).await);

    assert_eq!(
        title_of(id).await.as_deref(),
        Some("perm-viewer"),
        "nothing was written"
    );
    assert_eq!(count_titled("perm-viewer-new").await, 0);
}

#[tokio::test]
async fn change_permission_allows_update_and_nothing_else() {
    let f = boot().await;
    let id = seed_post("perm-editor", None).await;

    let ok = put_title(&f.editor, id, "perm-editor-2").await;
    assert_eq!(ok.status.as_u16(), 200, "body: {}", ok.raw);
    assert_eq!(title_of(id).await.as_deref(), Some("perm-editor-2"));

    assert_forbidden(&create_titled(&f.editor, "perm-editor-new").await);
    assert_forbidden(&remove(&f.editor, id).await);
    assert!(title_of(id).await.is_some(), "the row still exists");
}

#[tokio::test]
async fn add_permission_allows_create_and_nothing_else() {
    let f = boot().await;
    let id = seed_post("perm-adder", None).await;

    let ok = create_titled(&f.adder, "perm-adder-new").await;
    assert_eq!(ok.status.as_u16(), 201, "body: {}", ok.raw);
    assert_eq!(count_titled("perm-adder-new").await, 1);

    assert_forbidden(&put_title(&f.adder, id, "changed").await);
    assert_forbidden(&remove(&f.adder, id).await);
    assert_eq!(title_of(id).await.as_deref(), Some("perm-adder"));
}

#[tokio::test]
async fn a_user_who_may_add_but_not_view_cannot_read_the_record_back() {
    let f = boot().await;

    // The write is allowed...
    let made = create_titled(&f.blind, "perm-blind-new").await;
    assert_eq!(made.status.as_u16(), 201, "body: {}", made.raw);
    assert_eq!(count_titled("perm-blind-new").await, 1);

    // ...but the answer to it must not hand the record to someone who may not
    // view the model: it says only what was created.
    assert!(
        made.body.get("record").is_none(),
        "the created record is not echoed to a user without `view`: {}",
        made.raw
    );
    assert!(
        made.body["id"].is_i64(),
        "the new id is named: {}",
        made.raw
    );
    assert_eq!(made.body["perms"]["view"], false);

    // And reading it is refused outright.
    let id = made.body["id"].as_i64().expect("new id");
    assert_forbidden(&f.blind.get(&f.router, &uri(id)).await);
}

#[tokio::test]
async fn delete_permission_allows_delete_and_nothing_else() {
    let f = boot().await;
    let keep = seed_post("perm-keep", None).await;
    let doomed = seed_post("perm-doomed", None).await;

    assert_forbidden(&put_title(&f.deleter, keep, "changed").await);
    assert_forbidden(&create_titled(&f.deleter, "perm-deleter-new").await);
    assert_eq!(title_of(keep).await.as_deref(), Some("perm-keep"));

    let ok = remove(&f.deleter, doomed).await;
    assert_eq!(ok.status.as_u16(), 204, "body: {}", ok.raw);
    assert_eq!(title_of(doomed).await, None, "the row is gone");
}

#[tokio::test]
async fn a_related_label_is_only_revealed_to_a_viewer_of_the_related_model() {
    let f = boot().await;
    let id = seed_post("perm-labels", Some(f.ada)).await;

    // `viewer` may view posts but NOT authors: the link target is there (so the
    // client can show the id), the name is not.
    let hidden = f.viewer.get(&f.router, &uri(id)).await;
    assert_eq!(hidden.status.as_u16(), 200, "body: {}", hidden.raw);
    assert_eq!(
        hidden.body["record"]["author"],
        json!({ "id": f.ada, "table": "permauthor", "label": null }),
        "no view permission on the author model, so no label: {}",
        hidden.raw
    );

    // `editor` may view authors too, so the label is shown.
    let shown = f.editor.get(&f.router, &uri(id)).await;
    assert_eq!(
        shown.body["record"]["author"],
        json!({ "id": f.ada, "table": "permauthor", "label": "Ada" })
    );
}

#[tokio::test]
async fn a_superuser_may_do_everything() {
    let f = boot().await;
    let id = seed_post("perm-super", None).await;

    let ok = put_title(&f.superuser, id, "perm-super-2").await;
    assert_eq!(ok.status.as_u16(), 200, "body: {}", ok.raw);
    assert_eq!(ok.body["perms"]["delete"], true);
    assert_eq!(remove(&f.superuser, id).await.status.as_u16(), 204);
}
