//! Natural-key get-or-create for nested forward-FK and M2M object writes
//! (gaps8 #24), including inside REST `bulk_create`, deep nesting, atomic
//! rollback, opt-in enforcement, and tenant-scope isolation.

#![allow(dead_code, private_interfaces)]

use axum::body::Body;
use axum::http::{HeaderMap, Request, StatusCode, header};
use http_body_util::BodyExt;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
use tokio::sync::OnceCell;
use tower::ServiceExt;
use umbral::auth::Identity;
use umbral::orm::{ForeignKey, M2M};
use umbral_rest::{AllowAny, Authentication, ResourceConfig, RestPlugin, ScopeDecision};

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "ngoc_group")]
struct NgocGroup {
    id: i64,
    name: String,
    #[umbral(unique, slug_from = "name")]
    slug: String,
}

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "ngoc_category")]
struct NgocCategory {
    id: i64,
    name: String,
    #[umbral(unique, slug_from = "name")]
    slug: String,
    group: Option<ForeignKey<NgocGroup>>,
}

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "ngoc_no_lookup")]
struct NgocNoLookup {
    id: i64,
    name: String,
}

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "ngoc_blog")]
struct NgocBlog {
    id: i64,
    title: String,
    primary_category: Option<ForeignKey<NgocCategory>>,
    no_lookup: Option<ForeignKey<NgocNoLookup>>,
    #[sqlx(skip)]
    #[serde(skip)]
    categories: M2M<NgocCategory>,
}

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "ngoc_comment")]
struct NgocComment {
    id: i64,
    blog: ForeignKey<NgocBlog>,
    body: String,
}

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "ngoc_tenant_tag")]
struct NgocTenantTag {
    id: i64,
    tenant: String,
    name: String,
    #[umbral(unique, slug_from = "name")]
    slug: String,
}

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "ngoc_tenant_note")]
struct NgocTenantNote {
    id: i64,
    tenant: String,
    title: String,
    tag: Option<ForeignKey<NgocTenantTag>>,
}

/// Minimal header-based authenticator for tenant-isolation assertions.
struct TenantHeaderAuth;

#[umbral::async_trait]
impl Authentication for TenantHeaderAuth {
    async fn authenticate(&self, headers: &HeaderMap) -> Option<Identity> {
        let tenant = headers.get("x-tenant")?.to_str().ok()?.to_string();
        Some(Identity::user(tenant))
    }
}

fn tenant_scope(id: Option<&Identity>) -> ScopeDecision {
    match id {
        Some(i) => ScopeDecision::Restrict(vec![("tenant".into(), i.user_id.clone())]),
        None => ScopeDecision::None,
    }
}

static BOOT: OnceCell<axum::Router> = OnceCell::const_new();

fn lock() -> &'static tokio::sync::Mutex<()> {
    static L: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    &L
}

async fn boot() -> axum::Router {
    BOOT.get_or_init(|| async {
        let tmp = tempfile::tempdir().expect("tempdir");
        let path = tmp.path().join("nested_goc.sqlite");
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
            .model::<NgocGroup>()
            .model::<NgocCategory>()
            .model::<NgocNoLookup>()
            .model::<NgocBlog>()
            .model::<NgocComment>()
            .model::<NgocTenantTag>()
            .model::<NgocTenantNote>()
            .plugin(
                RestPlugin::default()
                    .authenticate(TenantHeaderAuth)
                    .default_permission(AllowAny)
                    .resource(ResourceConfig::for_::<NgocGroup>().lookup_by(&["slug"]))
                    .resource(ResourceConfig::for_::<NgocCategory>().lookup_by(&["slug"]))
                    .resource(ResourceConfig::for_::<NgocNoLookup>())
                    .resource(
                        ResourceConfig::for_::<NgocBlog>()
                            .bulk()
                            .nested("comments", "ngoc_comment"),
                    )
                    .resource(ResourceConfig::for_::<NgocComment>())
                    .resource(
                        ResourceConfig::for_::<NgocTenantTag>()
                            .lookup_by(&["slug"])
                            .owner_field("tenant")
                            .scope(tenant_scope),
                    )
                    .resource(
                        ResourceConfig::for_::<NgocTenantNote>()
                            .owner_field("tenant")
                            .scope(tenant_scope),
                    ),
            )
            .build()
            .expect("App::build");

        umbral::migrate::create_tables_for_tests()
            .await
            .expect("create tables");

        // Pre-seed "Meals" (slug "meals") so tests verify reuse, not recreation.
        sqlx::query("INSERT INTO ngoc_category (name, slug) VALUES ('Meals', 'meals')")
            .execute(&umbral::db::pool())
            .await
            .expect("seed Meals");

        app.into_router()
    })
    .await
    .clone()
}

async fn send_json(
    method: &str,
    uri: &str,
    body: Value,
    tenant: Option<&str>,
) -> (StatusCode, Value) {
    let mut req = Request::builder()
        .method(method)
        .uri(uri)
        .header(header::CONTENT_TYPE, "application/json");
    if let Some(t) = tenant {
        req = req.header("x-tenant", t);
    }
    let resp = boot()
        .await
        .oneshot(req.body(Body::from(body.to_string())).unwrap())
        .await
        .expect("oneshot");
    let status = resp.status();
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    let parsed: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, parsed)
}

async fn count_rows(table: &str, col: &str, val: &str) -> i64 {
    let sql = format!("SELECT COUNT(*) FROM {table} WHERE {col} = ?");
    sqlx::query_scalar::<_, i64>(sqlx::AssertSqlSafe(sql.as_str()))
        .bind(val)
        .fetch_one(&umbral::db::pool())
        .await
        .expect("count")
}

#[tokio::test]
async fn single_post_reuses_existing_m2m_and_deduplicates() {
    let _g = lock().lock().await;
    let _ = boot().await;

    let meals_id: i64 = sqlx::query_scalar("SELECT id FROM ngoc_category WHERE slug = 'meals'")
        .fetch_one(&umbral::db::pool())
        .await
        .unwrap();

    // Mixed ID + duplicate natural-key objects (including slug derivation) + brand new.
    let (status, row) = send_json(
        "POST",
        "/api/ngoc_blog/",
        json!({
            "title": "Single Post",
            "categories": [
                meals_id,
                { "name": "Meals" },
                { "name": "Tech" },
                { "name": "Tech" }
            ]
        }),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{row}");
    let cats = row["categories"].as_array().expect("categories array");
    assert_eq!(cats.len(), 2, "deduplicated to Meals + Tech: {row}");
    assert!(cats.iter().any(|v| v.as_i64() == Some(meals_id)));

    assert_eq!(count_rows("ngoc_category", "slug", "meals").await, 1);
    assert_eq!(count_rows("ngoc_category", "slug", "tech").await, 1);
}

#[tokio::test]
async fn bulk_create_reuses_existing_creates_new_once_and_nests_deeply() {
    let _g = lock().lock().await;
    let _ = boot().await;

    let meals_id: i64 = sqlx::query_scalar("SELECT id FROM ngoc_category WHERE slug = 'meals'")
        .fetch_one(&umbral::db::pool())
        .await
        .unwrap();

    let (status, rows) = send_json(
        "POST",
        "/api/ngoc_blog/",
        json!([
            {
                "title": "Bulk A",
                "primary_category": { "name": "Meals" },
                "categories": [
                    { "name": "Meals" },
                    { "name": "Travel", "group": { "name": "Lifestyle" } }
                ],
                "comments": [{ "body": "first!" }]
            },
            {
                "title": "Bulk B",
                "primary_category": { "name": "Travel" },
                "categories": [
                    { "name": "Travel", "group": { "name": "Lifestyle" } },
                    { "name": "Cooking", "group": { "name": "Lifestyle" } }
                ],
                "comments": [{ "body": "second!" }]
            }
        ]),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{rows}");
    let arr = rows.as_array().expect("bulk array");
    assert_eq!(arr.len(), 2, "{rows}");

    // Existing Meals reused on Bulk A's primary_category and M2M.
    assert_eq!(arr[0]["primary_category"].as_i64(), Some(meals_id));
    assert_eq!(count_rows("ngoc_category", "slug", "meals").await, 1);

    // Travel created ONCE and attached as both Bulk A M2M and Bulk B primary_category + M2M.
    assert_eq!(count_rows("ngoc_category", "slug", "travel").await, 1);
    let travel_id: i64 = sqlx::query_scalar("SELECT id FROM ngoc_category WHERE slug = 'travel'")
        .fetch_one(&umbral::db::pool())
        .await
        .unwrap();
    assert_eq!(arr[1]["primary_category"].as_i64(), Some(travel_id));
    assert!(
        arr[0]["categories"]
            .as_array()
            .unwrap()
            .contains(&json!(travel_id))
    );
    assert!(
        arr[1]["categories"]
            .as_array()
            .unwrap()
            .contains(&json!(travel_id))
    );

    // Deeply nested Group "Lifestyle" created ONCE and linked to both Travel and Cooking.
    assert_eq!(count_rows("ngoc_group", "slug", "lifestyle").await, 1);
    let group_id: i64 = sqlx::query_scalar("SELECT id FROM ngoc_group WHERE slug = 'lifestyle'")
        .fetch_one(&umbral::db::pool())
        .await
        .unwrap();
    let travel_group: Option<i64> =
        sqlx::query_scalar("SELECT \"group\" FROM ngoc_category WHERE id = ?")
            .bind(travel_id)
            .fetch_one(&umbral::db::pool())
            .await
            .unwrap();
    let cooking_group: Option<i64> =
        sqlx::query_scalar("SELECT \"group\" FROM ngoc_category WHERE slug = 'cooking'")
            .fetch_one(&umbral::db::pool())
            .await
            .unwrap();
    assert_eq!(travel_group, Some(group_id));
    assert_eq!(cooking_group, Some(group_id));

    // Reverse-FK comments also written atomically in the same bulk create.
    assert_eq!(arr[0]["comments"].as_array().unwrap().len(), 1);
    assert_eq!(arr[1]["comments"].as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn bulk_create_rolls_back_all_nested_writes_on_failure() {
    let _g = lock().lock().await;
    let _ = boot().await;

    let (status, err) = send_json(
        "POST",
        "/api/ngoc_blog/",
        json!([
            {
                "title": "Should Roll Back",
                "categories": [{ "name": "EphemeralCat" }]
            },
            {
                "title": "",
                "categories": [{ "name": "NeverCreated" }]
            }
        ]),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{err}");
    assert_eq!(
        count_rows("ngoc_blog", "title", "Should Roll Back").await,
        0
    );
    assert_eq!(count_rows("ngoc_category", "slug", "ephemeralcat").await, 0);
    assert_eq!(count_rows("ngoc_category", "slug", "nevercreated").await, 0);
}

#[tokio::test]
async fn update_patch_supports_m2m_get_or_create() {
    let _g = lock().lock().await;
    let _ = boot().await;

    let (s, blog) = send_json(
        "POST",
        "/api/ngoc_blog/",
        json!({ "title": "Patchable" }),
        None,
    )
    .await;
    assert_eq!(s, StatusCode::CREATED, "{blog}");
    let blog_id = blog["id"].as_i64().unwrap();

    let (status, updated) = send_json(
        "PATCH",
        &format!("/api/ngoc_blog/{blog_id}"),
        json!({ "categories": [{ "name": "Meals" }, { "name": "PatchedCat" }] }),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{updated}");
    assert_eq!(updated["categories"].as_array().unwrap().len(), 2);
    assert_eq!(count_rows("ngoc_category", "slug", "meals").await, 1);
    assert_eq!(count_rows("ngoc_category", "slug", "patchedcat").await, 1);
}

#[tokio::test]
async fn undeclared_lookup_by_is_rejected() {
    let _g = lock().lock().await;
    let _ = boot().await;

    let (status, err) = send_json(
        "POST",
        "/api/ngoc_blog/",
        json!({
            "title": "No Lookup",
            "no_lookup": { "name": "Nope" }
        }),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{err}");
    let msg = err.to_string();
    assert!(msg.contains("lookup_by"), "expected lookup_by hint: {msg}");
}

#[tokio::test]
async fn tenant_scope_blocks_probing_or_attaching_other_tenants_row() {
    let _g = lock().lock().await;
    let _ = boot().await;

    // Tenant A creates "Secret" via get-or-create.
    let (sa, a_row) = send_json(
        "POST",
        "/api/ngoc_tenant_note/",
        json!({ "title": "A note", "tag": { "name": "Secret" } }),
        Some("alpha"),
    )
    .await;
    assert_eq!(sa, StatusCode::CREATED, "{a_row}");
    assert!(a_row["tag"].is_number(), "{a_row}");

    // Tenant A reuses its own "Secret" cleanly.
    let (sa2, a_row2) = send_json(
        "POST",
        "/api/ngoc_tenant_note/",
        json!({ "title": "A note 2", "tag": { "name": "Secret" } }),
        Some("alpha"),
    )
    .await;
    assert_eq!(sa2, StatusCode::CREATED, "{a_row2}");
    assert_eq!(a_row2["tag"], a_row["tag"]);

    // Tenant B tries to reference "Secret" — lookup MUST miss (scoped to beta),
    // insert hits the global UNIQUE slug, and savepoint rollback + scoped re-read
    // refuses to attach alpha's row!
    let (sb, b_err) = send_json(
        "POST",
        "/api/ngoc_tenant_note/",
        json!({ "title": "B note", "tag": { "name": "Secret" } }),
        Some("beta"),
    )
    .await;
    assert_eq!(sb, StatusCode::BAD_REQUEST, "{b_err}");
    assert_eq!(count_rows("ngoc_tenant_note", "title", "B note").await, 0);
}
