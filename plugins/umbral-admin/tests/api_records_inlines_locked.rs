//! `InlineModel::can_delete(false)` through the JSON API.
//!
//! An inline declared `can_delete(false)` does not offer its rows for deletion
//! (the descriptor says `can_delete: false`), and the server must not honour a
//! `_delete` a client sends anyway: the descriptor is a hint to the UI, the
//! rule is the developer's. A refused delete is a 422 on that row and the whole
//! write rolls back, the parent edit included.

#![allow(dead_code)]

mod api_support;

use api_support::{Browser, Reply, signed_in, sqlite_pool};
use axum::http::Method;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::OnceCell;

use umbral::orm::ForeignKey;
use umbral_admin::{AdminModel, AdminPlugin, InlineModel};
use umbral_auth::{AuthPlugin, AuthUser};
use umbral_sessions::SessionsPlugin;

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "inlfrozen")]
struct InlFrozen {
    id: i64,
    #[umbral(max_length = 20)]
    name: String,
}

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "inlfrozenline")]
struct InlFrozenLine {
    id: i64,
    frozen: ForeignKey<InlFrozen>,
    #[umbral(max_length = 10)]
    sku: String,
}

struct Fixture {
    router: axum::Router,
    staff: Browser,
}

static BOOT: OnceCell<Fixture> = OnceCell::const_new();

async fn boot() -> &'static Fixture {
    BOOT.get_or_init(|| async {
        let settings = umbral::Settings::from_env().expect("settings");
        let pool = sqlite_pool("api_records_inlines_locked").await;
        let frozen = AdminModel::new("inlfrozen").inlines(vec![
            InlineModel::new("inlfrozenline", "frozen", &["sku"]).can_delete(false),
        ]);
        let app = umbral::App::builder()
            .settings(settings)
            .database("default", pool)
            .plugin(AuthPlugin::<AuthUser>::default())
            .plugin(SessionsPlugin::default().without_auto_layer())
            .plugin(AdminPlugin::default().register(frozen))
            .model::<InlFrozen>()
            .model::<InlFrozenLine>()
            .build()
            .expect("App::build");
        umbral::migrate::create_tables_for_tests()
            .await
            .expect("create the test schema");
        let router = app.into_router();
        let staff = signed_in(&router, "frozen_staff", true, false).await;
        Fixture { router, staff }
    })
    .await
}

async fn seed(name: &str) -> i64 {
    boot().await;
    sqlx::query("INSERT INTO inlfrozen (name) VALUES (?)")
        .bind(name)
        .execute(&umbral::db::pool())
        .await
        .expect("seed")
        .last_insert_rowid()
}

async fn seed_line(frozen: i64, sku: &str) -> i64 {
    boot().await;
    sqlx::query("INSERT INTO inlfrozenline (frozen, sku) VALUES (?, ?)")
        .bind(frozen)
        .bind(sku)
        .execute(&umbral::db::pool())
        .await
        .expect("seed line")
        .last_insert_rowid()
}

async fn sku_of(id: i64) -> Option<String> {
    boot().await;
    sqlx::query_scalar("SELECT sku FROM inlfrozenline WHERE id = ?")
        .bind(id)
        .fetch_optional(&umbral::db::pool())
        .await
        .expect("read sku")
}

async fn name_of(id: i64) -> String {
    boot().await;
    sqlx::query_scalar("SELECT name FROM inlfrozen WHERE id = ?")
        .bind(id)
        .fetch_one(&umbral::db::pool())
        .await
        .expect("read name")
}

async fn patch(id: i64, body: Value) -> Reply {
    let f = boot().await;
    f.staff
        .send(
            &f.router,
            Method::PATCH,
            &format!("/admin/api/models/inlfrozen/{id}"),
            Some(body),
        )
        .await
}

#[tokio::test]
async fn the_descriptor_says_rows_cannot_be_deleted() {
    let f = boot().await;
    let id = seed("locked-doc").await;
    seed_line(id, "A").await;

    let r = f
        .staff
        .get(&f.router, &format!("/admin/api/models/inlfrozen/{id}"))
        .await;

    assert_eq!(r.status.as_u16(), 200, "body: {}", r.raw);
    assert_eq!(r.body["inlines"][0]["can_delete"], false, "{}", r.raw);
}

#[tokio::test]
async fn a_forged_delete_is_refused_and_rolls_the_whole_write_back() {
    let id = seed("locked-forged").await;
    let line = seed_line(id, "KEEP").await;

    let r = patch(
        id,
        json!({
            "name": "locked-forged-2",
            "inlines": { "inlfrozenline": [ { "id": line, "_delete": true } ] },
        }),
    )
    .await;

    assert_eq!(r.status.as_u16(), 422, "status; body: {}", r.raw);
    assert_eq!(r.body["error"]["code"], "validation_failed", "{}", r.raw);
    assert!(
        r.body["error"]["fields"]["inlines.inlfrozenline.0"]
            .as_array()
            .is_some_and(|m| !m.is_empty()),
        "the refusal is on the row: {}",
        r.raw
    );
    assert_eq!(
        sku_of(line).await.as_deref(),
        Some("KEEP"),
        "the row survived"
    );
    assert_eq!(
        name_of(id).await,
        "locked-forged",
        "the parent edit rolled back with it"
    );
}

#[tokio::test]
async fn an_inline_that_cannot_delete_still_edits_and_adds() {
    let id = seed("locked-ok").await;
    let line = seed_line(id, "OLD").await;

    let r = patch(
        id,
        json!({ "inlines": { "inlfrozenline": [
            { "id": line, "sku": "NEW" },
            { "sku": "ADDED" },
        ] } }),
    )
    .await;

    assert_eq!(r.status.as_u16(), 200, "body: {}", r.raw);
    assert_eq!(sku_of(line).await.as_deref(), Some("NEW"));
    assert_eq!(
        r.body["inlines"][0]["rows"].as_array().map(Vec::len),
        Some(2),
        "{}",
        r.raw
    );
}
