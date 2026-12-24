//! Heavy 5-level deep nested creation test matching the owner's real-world
//! shape from TaskFlow #170 msg 14802:
//!
//! ```text
//! user (L1)
//!   ├── account (L2, 1:1 single object)
//!   │     └── country (L3, forward FK get-or-create by `code`)
//!   └── blogs (L2, 1:N array)
//!         ├── tags (L3, M2M get-or-create by `slug`)
//!         └── categories (L3, M2M get-or-create by `slug`)
//!               └── categories (L4, self-ref reverse-FK `parent`)
//!                     └── categories (L5, self-ref reverse-FK `parent`)
//! ```
//!
//! Verifies:
//! 1. Single POST creates all 5 levels atomically in one transaction with
//!    `account` accepted & echoed as a single JSON object (not an array).
//! 2. Repeated categories (`finance`, `Budgeting`, `Debt Management`), tags,
//!    and country (`us`) across sibling blogs AND across a second request /
//!    bulk batch are reused (zero duplicates, zero `UniqueViolation`).
//! 3. Self-ref `parent` FK pointers are attached cleanly at L4 and L5.
//! 4. A failure at L5 rolls back all 5 levels cleanly (0 orphaned rows).

#![allow(dead_code, private_interfaces)]

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use http_body_util::BodyExt;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
use tokio::sync::OnceCell;
use tower::ServiceExt;
use umbral::orm::{ForeignKey, M2M};
use umbral_rest::{AllowAny, ResourceConfig, RestPlugin};

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "fl_country")]
struct FlCountry {
    id: i64,
    name: String,
    #[umbral(unique)]
    code: String,
}

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "fl_user")]
struct FlUser {
    id: i64,
    name: String,
}

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "fl_account")]
struct FlAccount {
    id: i64,
    #[umbral(unique)]
    user: ForeignKey<FlUser>,
    address: String,
    country: ForeignKey<FlCountry>,
}

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "fl_tag")]
struct FlTag {
    id: i64,
    name: String,
    #[umbral(unique, slug_from = "name")]
    slug: String,
}

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "fl_category")]
struct FlCategory {
    id: i64,
    name: String,
    #[umbral(unique, slug_from = "name")]
    slug: String,
    parent: Option<ForeignKey<FlCategory>>,
}

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "fl_blog")]
struct FlBlog {
    id: i64,
    user: ForeignKey<FlUser>,
    title: String,
    excerpt: String,
    #[sqlx(skip)]
    #[serde(skip)]
    categories: M2M<FlCategory>,
    #[sqlx(skip)]
    #[serde(skip)]
    tags: M2M<FlTag>,
}

static BOOT: OnceCell<axum::Router> = OnceCell::const_new();

fn lock() -> &'static tokio::sync::Mutex<()> {
    static L: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    &L
}

async fn boot() -> axum::Router {
    BOOT.get_or_init(|| async {
        let tmp = tempfile::tempdir().expect("tempdir");
        let path = tmp.path().join("five_levels.sqlite");
        std::mem::forget(tmp);
        let pool = SqlitePoolOptions::new()
            .max_connections(5)
            .connect_with(
                SqliteConnectOptions::new()
                    .busy_timeout(std::time::Duration::from_secs(5))
                    .filename(&path)
                    .create_if_missing(true),
            )
            .await
            .expect("pool");

        let app = umbral::App::builder()
            .settings(umbral::Settings::from_env().expect("settings"))
            .database("default", pool)
            .model::<FlCountry>()
            .model::<FlUser>()
            .model::<FlAccount>()
            .model::<FlTag>()
            .model::<FlCategory>()
            .model::<FlBlog>()
            .plugin(
                RestPlugin::default()
                    .default_permission(AllowAny)
                    .resource(ResourceConfig::for_::<FlCountry>().lookup_by(&["code"]))
                    .resource(ResourceConfig::for_::<FlTag>().lookup_by(&["slug"]))
                    .resource(
                        ResourceConfig::for_::<FlCategory>()
                            .lookup_by(&["slug"])
                            .nested("categories", "fl_category"),
                    )
                    .resource(
                        ResourceConfig::for_::<FlUser>()
                            .bulk()
                            .nested("account", "fl_account")
                            .nested("blogs", "fl_blog"),
                    )
                    .resource(ResourceConfig::for_::<FlAccount>())
                    .resource(ResourceConfig::for_::<FlBlog>()),
            )
            .build()
            .expect("App::build");

        umbral::migrate::create_tables_for_tests()
            .await
            .expect("create tables");

        app.into_router()
    })
    .await
    .clone()
}

async fn post_json(uri: &str, body: Value) -> (StatusCode, Value) {
    let resp = boot()
        .await
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(uri)
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(body.to_string()))
                .unwrap(),
        )
        .await
        .expect("oneshot");
    let status = resp.status();
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    let parsed: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, parsed)
}

async fn count_all(table: &str) -> i64 {
    let sql = format!("SELECT COUNT(*) FROM {table}");
    sqlx::query_scalar::<_, i64>(sqlx::AssertSqlSafe(sql.as_str()))
        .fetch_one(&umbral::db::pool())
        .await
        .expect("count")
}

async fn count_where(table: &str, col: &str, val: &str) -> i64 {
    let sql = format!("SELECT COUNT(*) FROM {table} WHERE {col} = ?");
    sqlx::query_scalar::<_, i64>(sqlx::AssertSqlSafe(sql.as_str()))
        .bind(val)
        .fetch_one(&umbral::db::pool())
        .await
        .expect("count_where")
}

#[tokio::test]
async fn five_level_user_account_country_blogs_tags_and_self_ref_categories() {
    let _g = lock().lock().await;
    let _ = boot().await;

    let payload = json!({
        "name": "Dalmas",
        "account": {
            "address": "1234 main",
            "country": { "name": "usa", "code": "us" }
        },
        "blogs": [
            {
                "title": "title",
                "excerpt": "excerpt",
                "tags": [{ "name": "money" }, { "name": "guides" }],
                "categories": [
                    {
                        "name": "finance",
                        "categories": [
                            {
                                "name": "Budgeting",
                                "categories": [
                                    { "name": "Monthly Budget" }
                                ]
                            },
                            { "name": "Debt Management" }
                        ]
                    }
                ]
            },
            {
                "title": "title 2",
                "excerpt": "excerpt",
                "tags": [{ "name": "money" }, { "name": "planning" }],
                "categories": [
                    {
                        "name": "finance",
                        "categories": [
                            {
                                "name": "Budgeting",
                                "categories": [
                                    { "name": "Monthly Budget" }
                                ]
                            },
                            { "name": "Debt Management" }
                        ]
                    }
                ]
            }
        ]
    });

    let (status, user) = post_json("/api/fl_user/", payload).await;
    assert_eq!(status, StatusCode::CREATED, "{user}");

    // L2 account is echoed as a single JSON object (1:1), with L3 country PK attached.
    assert!(user["account"].is_object(), "expected 1:1 object: {user}");
    assert_eq!(user["account"]["address"], "1234 main");
    assert_eq!(user["account"]["user"], user["id"]);
    let us_id: i64 = sqlx::query_scalar("SELECT id FROM fl_country WHERE code = 'us'")
        .fetch_one(&umbral::db::pool())
        .await
        .unwrap();
    assert_eq!(user["account"]["country"], us_id);

    // L2 blogs (2), L3 tags (3 unique), L3-L5 categories (4 unique total).
    let blogs = user["blogs"].as_array().expect("blogs array");
    assert_eq!(blogs.len(), 2);
    assert_eq!(count_all("fl_country").await, 1);
    assert_eq!(count_all("fl_tag").await, 3);
    assert_eq!(count_all("fl_category").await, 4);

    // Both blogs share the exact same `finance` category ID and `money` tag ID.
    let finance_id: i64 = sqlx::query_scalar("SELECT id FROM fl_category WHERE slug = 'finance'")
        .fetch_one(&umbral::db::pool())
        .await
        .unwrap();
    let budgeting_id: i64 =
        sqlx::query_scalar("SELECT id FROM fl_category WHERE slug = 'budgeting'")
            .fetch_one(&umbral::db::pool())
            .await
            .unwrap();
    let debt_id: i64 =
        sqlx::query_scalar("SELECT id FROM fl_category WHERE slug = 'debt-management'")
            .fetch_one(&umbral::db::pool())
            .await
            .unwrap();
    let monthly_id: i64 =
        sqlx::query_scalar("SELECT id FROM fl_category WHERE slug = 'monthly-budget'")
            .fetch_one(&umbral::db::pool())
            .await
            .unwrap();
    assert_eq!(blogs[0]["categories"], json!([finance_id]));
    assert_eq!(blogs[1]["categories"], json!([finance_id]));

    // Verify self-ref parent pointers at L4 and L5.
    let budgeting_parent: Option<i64> =
        sqlx::query_scalar("SELECT parent FROM fl_category WHERE id = ?")
            .bind(budgeting_id)
            .fetch_one(&umbral::db::pool())
            .await
            .unwrap();
    let debt_parent: Option<i64> =
        sqlx::query_scalar("SELECT parent FROM fl_category WHERE id = ?")
            .bind(debt_id)
            .fetch_one(&umbral::db::pool())
            .await
            .unwrap();
    let monthly_parent: Option<i64> =
        sqlx::query_scalar("SELECT parent FROM fl_category WHERE id = ?")
            .bind(monthly_id)
            .fetch_one(&umbral::db::pool())
            .await
            .unwrap();
    assert_eq!(budgeting_parent, Some(finance_id));
    assert_eq!(debt_parent, Some(finance_id));
    assert_eq!(monthly_parent, Some(budgeting_id));

    // Bulk POST with 2 more users reusing country, tags, and the entire 3-level
    // category tree — zero duplicates created.
    let (bs, bulk_out) = post_json(
        "/api/fl_user/",
        json!([
            {
                "name": "Alice",
                "account": { "address": "1 oak", "country": { "name": "usa", "code": "us" } },
                "blogs": [{
                    "title": "a post",
                    "excerpt": "a",
                    "tags": [{ "name": "money" }],
                    "categories": [{ "name": "finance", "categories": [{ "name": "Budgeting" }] }]
                }]
            },
            {
                "name": "Bob",
                "account": { "address": "2 pine", "country": { "name": "usa", "code": "us" } },
                "blogs": [{
                    "title": "b post",
                    "excerpt": "b",
                    "tags": [{ "name": "money" }, { "name": "investing" }],
                    "categories": [{ "name": "finance", "categories": [{ "name": "Tax" }] }]
                }]
            }
        ]),
    )
    .await;
    assert_eq!(bs, StatusCode::CREATED, "{bulk_out}");
    assert_eq!(count_all("fl_user").await, 3);
    assert_eq!(count_all("fl_account").await, 3);
    assert_eq!(count_all("fl_country").await, 1);
    assert_eq!(count_all("fl_tag").await, 4); // +investing only
    // NOTE: finance already existed so lookup-hit reuses it without mutating its children;
    // the 4 original categories stay intact and zero duplicates are created.
    assert_eq!(count_all("fl_category").await, 4);
}

#[tokio::test]
async fn level_five_failure_rolls_back_entire_tree() {
    let _g = lock().lock().await;
    let _ = boot().await;

    let users_before = count_all("fl_user").await;
    let accounts_before = count_all("fl_account").await;
    let blogs_before = count_all("fl_blog").await;
    let cats_before = count_all("fl_category").await;

    let (status, err) = post_json(
        "/api/fl_user/",
        json!({
            "name": "RollbackUser",
            "account": {
                "address": "99 void",
                "country": { "name": "nowhere", "code": "nw" }
            },
            "blogs": [{
                "title": "rb post",
                "excerpt": "rb",
                "categories": [{
                    "name": "rb-root",
                    "categories": [{
                        "name": "rb-child",
                        "categories": [{ "name": "" }]
                    }]
                }]
            }]
        }),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{err}");
    assert_eq!(count_all("fl_user").await, users_before);
    assert_eq!(count_all("fl_account").await, accounts_before);
    assert_eq!(count_all("fl_blog").await, blogs_before);
    assert_eq!(count_all("fl_category").await, cats_before);
    assert_eq!(count_where("fl_country", "code", "nw").await, 0);
}
