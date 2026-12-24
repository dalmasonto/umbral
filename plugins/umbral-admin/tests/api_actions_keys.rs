//! The action runner on models whose primary key is not an integer.
//!
//! `ActionResult::OpenRecord` exists because an `i64` cannot name a record of a
//! model keyed by a `String` or a `Uuid`, and the runner reads and writes every
//! key as a string. So the claim to pin is end to end, on real rows of each key
//! type: a row action receives exactly the keys that were sent, an action that
//! opens a record answers with the exact key string, and the built-in `delete`
//! removes exactly the rows it was pointed at, whether it is given ids or a
//! search. A key that names no row (or is not even a key of the right shape) is
//! dropped, not a server error.

#![allow(dead_code)]

mod api_support;

use api_support::{Browser, Reply, signed_in, sqlite_pool};
use axum::http::Method;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::OnceCell;
use uuid::Uuid;

use umbral_admin::{Action, ActionResult, AdminModel, AdminPlugin, ToastLevel};
use umbral_auth::{AuthPlugin, AuthUser};
use umbral_sessions::SessionsPlugin;

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "actslug")]
struct ActSlug {
    #[umbral(primary_key, max_length = 40)]
    slug: String,
    title: String,
}

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "actuid")]
struct ActUid {
    id: Uuid,
    title: String,
}

struct Fixture {
    router: axum::Router,
    staff: Browser,
}

static BOOT: OnceCell<Fixture> = OnceCell::const_new();

/// How a model's key is bound when an action writes through it by hand.
#[derive(Clone, Copy)]
enum KeyKind {
    Text,
    Uuid,
}

/// The two row actions every model here carries: one that opens the first row it
/// was given, one that writes through the keys it received (binding each in the
/// form the table stores: a `Uuid` is a `Uuid`, not its text).
fn actions(table: &'static str, key_column: &'static str, kind: KeyKind) -> Vec<Action> {
    vec![
        Action::new("open", "Open", "external-link", |inv| async move {
            Ok(ActionResult::OpenRecord {
                table: inv.table.clone(),
                id: inv.ids[0].clone(),
            })
        }),
        Action::new("mark", "Mark", "check", move |inv| async move {
            for id in &inv.ids {
                let sql = format!("UPDATE {table} SET title = 'marked' WHERE {key_column} = ?");
                let query = sqlx::query(sqlx::AssertSqlSafe(sql.as_str()));
                let query = match kind {
                    KeyKind::Text => query.bind(id.clone()),
                    KeyKind::Uuid => query.bind(Uuid::parse_str(id).map_err(|e| e.to_string())?),
                };
                query
                    .execute(&umbral::db::pool())
                    .await
                    .map_err(|e| e.to_string())?;
            }
            Ok(ActionResult::Toast {
                message: format!("Marked {}.", inv.ids.len()),
                level: ToastLevel::Success,
            })
        }),
    ]
}

async fn boot() -> &'static Fixture {
    BOOT.get_or_init(|| async {
        let settings = umbral::Settings::from_env().expect("settings");
        let pool = sqlite_pool("api_actions_keys").await;
        let app = umbral::App::builder()
            .settings(settings)
            .database("default", pool)
            .plugin(AuthPlugin::<AuthUser>::default())
            .plugin(SessionsPlugin::default().without_auto_layer())
            .plugin(
                AdminPlugin::default()
                    .register(
                        AdminModel::new("actslug")
                            .search_fields(&["title"])
                            .actions(actions("actslug", "slug", KeyKind::Text)),
                    )
                    .register(
                        AdminModel::new("actuid")
                            .search_fields(&["title"])
                            .actions(actions("actuid", "id", KeyKind::Uuid)),
                    ),
            )
            .model::<ActSlug>()
            .model::<ActUid>()
            .build()
            .expect("App::build");
        umbral::migrate::create_tables_for_tests()
            .await
            .expect("create the test schema");
        let router = app.into_router();
        let staff = signed_in(&router, "act_keys_staff", true, false).await;
        Fixture { router, staff }
    })
    .await
}

async fn run(table: &str, key: &str, body: Value) -> Reply {
    let f = boot().await;
    f.staff
        .send(
            &f.router,
            Method::POST,
            &format!("/admin/api/models/{table}/actions/{key}"),
            Some(body),
        )
        .await
}

async fn seed_slug(slug: &str, title: &str) {
    boot().await;
    sqlx::query("INSERT INTO actslug (slug, title) VALUES (?, ?)")
        .bind(slug)
        .bind(title)
        .execute(&umbral::db::pool())
        .await
        .expect("seed slug");
}

/// Seeded through the ORM: it stores a `Uuid` in the form it reads back, which a
/// raw `INSERT` of the text form would not.
async fn seed_uid(title: &str) -> String {
    boot().await;
    let id = Uuid::new_v4();
    ActUid::objects()
        .create(ActUid {
            id,
            title: title.to_string(),
        })
        .await
        .expect("seed uid");
    id.to_string()
}

/// The title of the row keyed `key`, `None` if there is no such row.
async fn title_of(table: &str, key_column: &str, key: &str) -> Option<String> {
    boot().await;
    sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT title FROM {table} WHERE {key_column} = ?"
    )))
    .bind(key)
    .fetch_optional(&umbral::db::pool())
    .await
    .expect("read title")
}

/// The title of the `actuid` row with this key, `None` if there is none. The key
/// is bound as a `Uuid`, the form the table stores.
async fn uid_title(id: &str) -> Option<String> {
    boot().await;
    let id = Uuid::parse_str(id).expect("a uuid");
    sqlx::query_scalar("SELECT title FROM actuid WHERE id = ?")
        .bind(id)
        .fetch_optional(&umbral::db::pool())
        .await
        .expect("read title")
}

fn assert_ok(r: &Reply) {
    assert_eq!(r.status.as_u16(), 200, "status; body: {}", r.raw);
    assert!(r.is_json(), "must be JSON; body: {}", r.raw);
}

// ---------------------------------------------------------------------------
// A String primary key
// ---------------------------------------------------------------------------

#[tokio::test]
async fn a_string_key_is_opened_with_its_exact_text() {
    seed_slug("Nairobi-01/east", "open-me").await;

    let r = run("actslug", "open", json!({ "ids": ["Nairobi-01/east"] })).await;

    assert_ok(&r);
    assert_eq!(
        r.body["result"],
        json!({ "kind": "open_record", "table": "actslug", "id": "Nairobi-01/east" }),
        "{}",
        r.raw
    );
    assert_eq!(r.body["matched"], 1);
}

#[tokio::test]
async fn a_row_action_reaches_exactly_the_string_keys_it_was_given() {
    seed_slug("mark-a", "untouched").await;
    seed_slug("mark-b", "untouched").await;
    seed_slug("mark-c", "untouched").await;

    let r = run("actslug", "mark", json!({ "ids": ["mark-a", "mark-c"] })).await;

    assert_ok(&r);
    assert_eq!(r.body["matched"], 2, "{}", r.raw);
    assert_eq!(
        title_of("actslug", "slug", "mark-a").await.as_deref(),
        Some("marked")
    );
    assert_eq!(
        title_of("actslug", "slug", "mark-c").await.as_deref(),
        Some("marked")
    );
    assert_eq!(
        title_of("actslug", "slug", "mark-b").await.as_deref(),
        Some("untouched"),
        "a row that was not selected is not touched"
    );
}

#[tokio::test]
async fn the_built_in_delete_removes_exactly_the_string_keys_it_was_given() {
    seed_slug("del-a", "x").await;
    seed_slug("del-b", "x").await;
    seed_slug("del-c", "x").await;

    let r = run("actslug", "delete", json!({ "ids": ["del-a", "del-c"] })).await;

    assert_ok(&r);
    assert_eq!(r.body["matched"], 2, "{}", r.raw);
    assert_eq!(title_of("actslug", "slug", "del-a").await, None);
    assert_eq!(title_of("actslug", "slug", "del-c").await, None);
    assert_eq!(
        title_of("actslug", "slug", "del-b").await.as_deref(),
        Some("x"),
        "the row that was not named survives"
    );
}

#[tokio::test]
async fn a_search_resolves_to_string_keys_and_deletes_only_what_it_matches() {
    seed_slug("search-a", "zapme").await;
    seed_slug("search-b", "zapme too").await;
    seed_slug("search-c", "keepme").await;

    let r = run(
        "actslug",
        "delete",
        json!({ "all_matching": { "search": "zapme" } }),
    )
    .await;

    assert_ok(&r);
    assert_eq!(r.body["matched"], 2, "{}", r.raw);
    assert_eq!(title_of("actslug", "slug", "search-a").await, None);
    assert_eq!(title_of("actslug", "slug", "search-b").await, None);
    assert_eq!(
        title_of("actslug", "slug", "search-c").await.as_deref(),
        Some("keepme")
    );
}

#[tokio::test]
async fn a_string_key_that_names_no_row_is_dropped() {
    seed_slug("present", "x").await;

    let r = run("actslug", "mark", json!({ "ids": ["absent", "present"] })).await;

    assert_ok(&r);
    assert_eq!(r.body["matched"], 1, "{}", r.raw);
}

// ---------------------------------------------------------------------------
// A Uuid primary key
// ---------------------------------------------------------------------------

#[tokio::test]
async fn a_uuid_key_is_opened_with_its_exact_text() {
    let id = seed_uid("open-me").await;

    let r = run("actuid", "open", json!({ "ids": [id.clone()] })).await;

    assert_ok(&r);
    assert_eq!(
        r.body["result"],
        json!({ "kind": "open_record", "table": "actuid", "id": id }),
        "{}",
        r.raw
    );
    assert_eq!(r.body["matched"], 1);
}

#[tokio::test]
async fn a_row_action_reaches_exactly_the_uuid_keys_it_was_given() {
    let a = seed_uid("untouched").await;
    let b = seed_uid("untouched").await;
    let c = seed_uid("untouched").await;

    let r = run("actuid", "mark", json!({ "ids": [a.clone(), c.clone()] })).await;

    assert_ok(&r);
    assert_eq!(r.body["matched"], 2, "{}", r.raw);
    assert_eq!(uid_title(&a).await.as_deref(), Some("marked"));
    assert_eq!(uid_title(&c).await.as_deref(), Some("marked"));
    assert_eq!(
        uid_title(&b).await.as_deref(),
        Some("untouched"),
        "a row that was not selected is not touched"
    );
}

#[tokio::test]
async fn the_built_in_delete_removes_exactly_the_uuid_keys_it_was_given() {
    let a = seed_uid("x").await;
    let b = seed_uid("x").await;
    let c = seed_uid("x").await;

    let r = run("actuid", "delete", json!({ "ids": [a.clone(), c.clone()] })).await;

    assert_ok(&r);
    assert_eq!(r.body["matched"], 2, "{}", r.raw);
    assert_eq!(uid_title(&a).await, None);
    assert_eq!(uid_title(&c).await, None);
    assert_eq!(
        uid_title(&b).await.as_deref(),
        Some("x"),
        "the row that was not named survives"
    );
}

#[tokio::test]
async fn a_search_resolves_to_uuid_keys_and_deletes_only_what_it_matches() {
    let a = seed_uid("uidzap").await;
    let b = seed_uid("uidzap too").await;
    let keep = seed_uid("uidkeep").await;

    let r = run(
        "actuid",
        "delete",
        json!({ "all_matching": { "search": "uidzap" } }),
    )
    .await;

    assert_ok(&r);
    assert_eq!(r.body["matched"], 2, "{}", r.raw);
    assert_eq!(uid_title(&a).await, None);
    assert_eq!(uid_title(&b).await, None);
    assert_eq!(uid_title(&keep).await.as_deref(), Some("uidkeep"));
}

#[tokio::test]
async fn an_absent_or_malformed_uuid_is_dropped_not_a_server_error() {
    let present = seed_uid("x").await;

    let r = run(
        "actuid",
        "mark",
        json!({ "ids": [Uuid::new_v4().to_string(), "not-a-uuid", present.clone()] }),
    )
    .await;

    assert_ok(&r);
    assert_eq!(r.body["matched"], 1, "{}", r.raw);
    assert_eq!(uid_title(&present).await.as_deref(), Some("marked"));
}
