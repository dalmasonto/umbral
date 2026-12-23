//! End-to-end tests for GraphQL nested mutations (gaps8 #25):
//! - 5-level deep creation in ONE atomic GraphQL mutation (1:1 account +
//!   forward-FK `country_input` with `lookup_by` + 1:N blogs + M2M categories
//!   with `lookup_by` dedup + self-referential child categories).
//! - Atomic rollback & structured multi-field path-prefixed GraphQL errors.
//! - Nested `update<Model>` child upserts (update existing by `id`, create new)
//!   and M2M `<field>_ids` scalar attachment.
//! - Per-child `mutable_if` authorization & `owned_by` isolation on nested writes.

use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use serde::{Deserialize, Serialize};
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
use tokio::sync::OnceCell;
use tower::ServiceExt;
use umbral::orm::{ForeignKey, M2M, Model, OneToOne};
use umbral_graphql::GraphqlPlugin;

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, Model)]
#[umbral(table = "gn_country")]
pub struct GnCountry {
    pub id: i64,
    pub name: String,
    #[umbral(unique)]
    pub code: String,
}

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, Model)]
#[umbral(table = "gn_user")]
pub struct GnUser {
    pub id: i64,
    pub name: String,
}

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, Model)]
#[umbral(table = "gn_account")]
pub struct GnAccount {
    pub id: i64,
    pub user: OneToOne<GnUser>,
    pub address: String,
    pub country: ForeignKey<GnCountry>,
}

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, Model)]
#[umbral(table = "gn_category")]
pub struct GnCategory {
    pub id: i64,
    #[umbral(unique)]
    pub name: String,
    pub parent: Option<ForeignKey<GnCategory>>,
}

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, Model)]
#[umbral(table = "gn_blog")]
pub struct GnBlog {
    pub id: i64,
    pub user: ForeignKey<GnUser>,
    pub title: String,
    pub excerpt: String,
    #[sqlx(skip)]
    #[serde(skip)]
    pub categories: M2M<GnCategory>,
}

/// Separate pair of models for testing `mutable_if` child denial + `owned_by` scope.
#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, Model)]
#[umbral(table = "gn_project")]
pub struct GnProject {
    pub id: i64,
    pub title: String,
    pub owner_id: String,
}

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, Model)]
#[umbral(table = "gn_secret_note")]
pub struct GnSecretNote {
    pub id: i64,
    pub project: ForeignKey<GnProject>,
    pub body: String,
}

/// Header-based test authentication (`X-Test-User: <id>` / `X-Test-Staff: 1`).
struct HeaderAuth;

#[async_trait::async_trait]
impl umbral::auth::Authentication for HeaderAuth {
    async fn authenticate(
        &self,
        headers: &umbral::web::HeaderMap,
    ) -> Option<umbral::auth::Identity> {
        let user_id = headers
            .get("x-test-user")
            .and_then(|v| v.to_str().ok())?
            .to_string();
        let is_staff = headers
            .get("x-test-staff")
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| v == "1");
        Some(umbral::auth::Identity {
            user_id,
            is_staff,
            is_superuser: false,
            extras: Default::default(),
        })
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
        let path = tmp.path().join("gql_nested.sqlite");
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
            .model::<GnCountry>()
            .model::<GnUser>()
            .model::<GnAccount>()
            .model::<GnCategory>()
            .model::<GnBlog>()
            .model::<GnProject>()
            .model::<GnSecretNote>()
            .plugin(
                GraphqlPlugin::new()
                    .authenticate(HeaderAuth)
                    .expose("gn_country")
                    .mutable("gn_country")
                    .unscoped_ok("gn_country")
                    .expose("gn_user")
                    .mutable("gn_user")
                    .unscoped_ok("gn_user")
                    .expose("gn_account")
                    .mutable("gn_account")
                    .unscoped_ok("gn_account")
                    .expose("gn_category")
                    .mutable("gn_category")
                    .unscoped_ok("gn_category")
                    .expose("gn_blog")
                    .mutable("gn_blog")
                    .unscoped_ok("gn_blog")
                    .nested("gn_user", "account", "gn_account")
                    .nested("gn_user", "blogs", "gn_blog")
                    .nested("gn_category", "categories", "gn_category")
                    .lookup_by("gn_country", &["code"])
                    .lookup_by("gn_category", &["name"])
                    // Scoped + staff-gated child models:
                    .expose("gn_project")
                    .mutable_if("gn_project", |id| id.is_some())
                    .owned_by("gn_project", "owner_id")
                    .expose("gn_secret_note")
                    .mutable_if("gn_secret_note", |id| id.is_some_and(|i| i.is_staff))
                    .unscoped_ok("gn_secret_note")
                    .nested("gn_project", "notes", "gn_secret_note")
                    .max_depth(20)
                    .max_complexity(1000),
            )
            .build()
            .expect("App::build");

        umbral::migrate::create_tables_for_tests()
            .await
            .expect("create test tables");

        let _ = Arc::new(());
        app.into_router()
    })
    .await
    .clone()
}

async fn gql(query: &str, user: Option<&str>, staff: bool) -> serde_json::Value {
    let body = serde_json::json!({ "query": query }).to_string();
    let mut builder = Request::builder()
        .method("POST")
        .uri("/graphql")
        .header("content-type", "application/json");
    if let Some(u) = user {
        builder = builder.header("x-test-user", u);
    }
    if staff {
        builder = builder.header("x-test-staff", "1");
    }
    let res = boot()
        .await
        .oneshot(builder.body(Body::from(body)).unwrap())
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let bytes = axum::body::to_bytes(res.into_body(), 1 << 20)
        .await
        .unwrap();
    serde_json::from_slice(&bytes).expect("valid json")
}

async fn count_table(table: &str) -> i64 {
    let pool = umbral::db::pool();
    sqlx::query_scalar::<_, i64>(sqlx::AssertSqlSafe(format!("SELECT COUNT(*) FROM {table}")))
        .fetch_one(&pool)
        .await
        .expect("count")
}

#[tokio::test]
async fn five_level_nested_create_dedups_natural_keys_and_hydrates_response() {
    let _g = lock().lock().await;
    let _ = boot().await;

    let mutation = r#"
        mutation {
            createGnUser(data: {
                name: "Dalmas",
                account: {
                    address: "1234 main",
                    country_input: { name: "usa", code: "us" }
                },
                blogs: [
                    {
                        title: "title 1",
                        excerpt: "excerpt 1",
                        categories: [
                            {
                                name: "finance",
                                categories: [
                                    { name: "Budgeting" },
                                    { name: "Debt Management" }
                                ]
                            }
                        ]
                    },
                    {
                        title: "title 2",
                        excerpt: "excerpt 2",
                        categories: [
                            {
                                name: "finance",
                                categories: [
                                    { name: "Budgeting" },
                                    { name: "Debt Management" }
                                ]
                            }
                        ]
                    }
                ]
            }) {
                id
                name
                account {
                    address
                    country { id name code }
                }
                blogs {
                    id
                    title
                    categories {
                        id
                        name
                        categories { id name }
                    }
                }
            }
        }
    "#;

    let out = gql(mutation, None, false).await;
    assert!(
        out.get("errors").is_none(),
        "unexpected GraphQL errors: {out}"
    );
    let u = &out["data"]["createGnUser"];
    assert_eq!(u["name"], "Dalmas");
    assert_eq!(u["account"]["address"], "1234 main");
    assert_eq!(u["account"]["country"]["code"], "us");
    let blogs = u["blogs"].as_array().expect("blogs array");
    assert_eq!(blogs.len(), 2);
    // Both blogs attach to the EXACT SAME `finance` category row, with 2 child categories.
    let fin_id_0 = blogs[0]["categories"][0]["id"].as_str().unwrap();
    let fin_id_1 = blogs[1]["categories"][0]["id"].as_str().unwrap();
    assert_eq!(fin_id_0, fin_id_1, "finance category must be deduplicated");
    assert_eq!(
        blogs[0]["categories"][0]["categories"]
            .as_array()
            .unwrap()
            .len(),
        2
    );

    // Database row counts confirm zero duplicates across all 5 levels.
    assert_eq!(count_table("gn_country").await, 1);
    assert_eq!(count_table("gn_category").await, 3); // finance, Budgeting, Debt Management
    assert_eq!(count_table("gn_blog").await, 2);

    // Second user referencing the same `code: "us"` country reuses it without duplicating.
    let second = r#"
        mutation {
            createGnUser(data: {
                name: "Alice",
                account: {
                    address: "5678 oak",
                    country_input: { name: "United States", code: "us" }
                }
            }) {
                id
                account { country { id code } }
            }
        }
    "#;
    let out2 = gql(second, None, false).await;
    assert!(out2.get("errors").is_none(), "second create failed: {out2}");
    assert_eq!(
        out2["data"]["createGnUser"]["account"]["country"]["id"], u["account"]["country"]["id"],
        "country `us` must be reused by natural key"
    );
    assert_eq!(count_table("gn_country").await, 1);

    // Nested update: edit blog 1 by id + add blog 3 attaching `finance` via `categories_ids`.
    let user_id = u["id"].as_str().unwrap();
    let blog0_id = blogs[0]["id"].as_str().unwrap();
    let update_q = format!(
        r#"
        mutation {{
            updateGnUser(id: "{user_id}", data: {{
                name: "Dalmas Updated",
                blogs: [
                    {{ id: "{blog0_id}", title: "title 1 edited" }},
                    {{ title: "title 3", excerpt: "excerpt 3", categories_ids: ["{fin_id_0}"] }}
                ]
            }}) {{
                name
                blogs {{
                    id
                    title
                    categories {{ id name }}
                }}
            }}
        }}
        "#
    );
    let u_out = gql(&update_q, None, false).await;
    assert!(
        u_out.get("errors").is_none(),
        "nested update failed: {u_out}"
    );
    assert_eq!(u_out["data"]["updateGnUser"]["name"], "Dalmas Updated");
    let updated_blogs = u_out["data"]["updateGnUser"]["blogs"].as_array().unwrap();
    assert_eq!(updated_blogs.len(), 3);
    assert!(updated_blogs.iter().any(|b| b["title"] == "title 1 edited"));
    let blog3 = updated_blogs
        .iter()
        .find(|b| b["title"] == "title 3")
        .expect("blog 3 created");
    assert_eq!(blog3["categories"][0]["id"], fin_id_0);
}

#[tokio::test]
async fn validation_errors_return_all_path_prefixed_fields_and_roll_back_atomically() {
    let _g = lock().lock().await;
    let _ = boot().await;

    let users_before = count_table("gn_user").await;
    let blogs_before = count_table("gn_blog").await;
    let countries_before = count_table("gn_country").await;

    // Both root `name` AND nested `blogs[1].title` are blank -> Pass 1 collects BOTH
    // errors in one response and writes ZERO rows.
    let bad = r#"
        mutation {
            createGnUser(data: {
                name: "",
                account: {
                    address: "999 rollback st",
                    country_input: { name: "Kenya", code: "ke" }
                },
                blogs: [
                    { title: "valid blog", excerpt: "ok" },
                    { title: "", excerpt: "bad" }
                ]
            }) {
                id
            }
        }
    "#;
    let out = gql(bad, None, false).await;
    let errs = out["errors"].as_array().expect("validation errors");
    assert!(!errs.is_empty());
    let field_errors = &errs[0]["extensions"]["field_errors"];
    assert!(
        field_errors.get("name").is_some(),
        "expected root `name` error in {field_errors}"
    );
    assert!(
        field_errors.get("blogs[1].title").is_some(),
        "expected nested `blogs[1].title` error in {field_errors}"
    );

    // Zero rows committed across any table.
    assert_eq!(count_table("gn_user").await, users_before);
    assert_eq!(count_table("gn_blog").await, blogs_before);
    assert_eq!(count_table("gn_country").await, countries_before);
}

#[tokio::test]
async fn child_mutable_if_and_owner_scope_are_enforced_on_nested_mutations() {
    let _g = lock().lock().await;
    let _ = boot().await;

    let projects_before = count_table("gn_project").await;

    // Non-staff user tries to create a project WITH a staff-only nested `notes` child:
    // must be denied AND the parent project must roll back atomically!
    let denied_child = r#"
        mutation {
            createGnProject(data: {
                title: "Unauthorized Nested",
                owner_id: "attacker",
                notes: [{ body: "sneaky" }]
            }) { id }
        }
    "#;
    let out = gql(denied_child, Some("alice"), false).await;
    assert!(
        out.get("errors").is_some(),
        "expected forbidden error: {out}"
    );
    assert_eq!(out["errors"][0]["extensions"]["code"], "forbidden");
    assert_eq!(
        count_table("gn_project").await,
        projects_before,
        "parent row must roll back when child write is forbidden"
    );

    // Staff user `alice` succeeds; `owner_id` is forced to "alice" (cannot forge "bob").
    let allowed = r#"
        mutation {
            createGnProject(data: {
                title: "Alice Project",
                owner_id: "bob",
                notes: [{ body: "staff note" }]
            }) {
                id
                owner_id
                notes { body }
            }
        }
    "#;
    let ok = gql(allowed, Some("alice"), true).await;
    assert!(ok.get("errors").is_none(), "staff create failed: {ok}");
    assert_eq!(ok["data"]["createGnProject"]["owner_id"], "alice");
    assert_eq!(
        ok["data"]["createGnProject"]["notes"][0]["body"],
        "staff note"
    );

    // Different staff user `bob` cannot nested-update Alice's project (returns null, zero writes).
    let pid = ok["data"]["createGnProject"]["id"].as_str().unwrap();
    let notes_before = count_table("gn_secret_note").await;
    let hijack = format!(
        r#"
        mutation {{
            updateGnProject(id: "{pid}", data: {{
                title: "Hijacked",
                notes: [{{ body: "injected by bob" }}]
            }}) {{ id title }}
        }}
        "#
    );
    let hijack_out = gql(&hijack, Some("bob"), true).await;
    assert!(
        hijack_out.get("errors").is_none(),
        "unexpected error: {hijack_out}"
    );
    assert!(
        hijack_out["data"]["updateGnProject"].is_null(),
        "cross-owner nested update must return null"
    );
    assert_eq!(
        count_table("gn_secret_note").await,
        notes_before,
        "cross-owner nested update must not write any child rows"
    );
}
