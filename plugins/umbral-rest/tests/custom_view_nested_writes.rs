//! End-to-end tests for public `umbral_rest::nested_*` helpers called directly
//! from custom axum views / handlers:
//! - `nested_create` / `nested_create_model` / `nested_create_in_tx`
//! - `nested_update` / `nested_update_model` / `nested_update_in_tx`
//! - `nested_bulk_create` / `nested_bulk_create_model`
//! - `umbral_rest::ApiError` returned directly via `?` from custom handlers
//! - Full REST security enforcement (permissions, `owned_by`, hidden fields,
//!   natural-key `lookup_by` deduplication, and atomic transaction rollback).

use axum::body::Body;
use http::{Method, Request, StatusCode, header};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use tower::ServiceExt;
use umbral::auth::{FnAuthentication, Identity};
use umbral::orm::{ForeignKey, M2M};
use umbral_rest::{ApiError, IsAuthenticated, ResourceConfig, RestPlugin};

/// A registered model that declared itself `internal` (gaps8 #31): stands in for
/// a framework table, so the "closed table" assertion below is about a real
/// registered model rather than a name that simply doesn't exist.
#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "cv_internal", internal)]
struct CvInternal {
    id: i64,
    note: String,
}

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "cv_tag")]
struct CvTag {
    id: i64,
    #[umbral(unique)]
    name: String,
}

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "cv_article")]
struct CvArticle {
    id: i64,
    title: String,
    owner_id: String,
    internal_flag: Option<String>,
    #[sqlx(skip)]
    #[umbral(m2m = "cv_tag")]
    tags: M2M<CvTag>,
}

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "cv_comment")]
struct CvComment {
    id: i64,
    article: ForeignKey<CvArticle>,
    body: String,
}

async fn custom_create_handler(
    headers: http::HeaderMap,
    axum::Json(body): axum::Json<Map<String, Value>>,
) -> Result<(StatusCode, axum::Json<Map<String, Value>>), ApiError> {
    let identity = headers
        .get("x-user")
        .and_then(|v| v.to_str().ok())
        .map(Identity::user);
    let created = umbral_rest::nested_create_model::<CvArticle>(body, identity.as_ref()).await?;
    Ok((StatusCode::CREATED, axum::Json(created)))
}

async fn custom_update_handler(
    axum::extract::Path(id): axum::extract::Path<i64>,
    headers: http::HeaderMap,
    axum::Json(body): axum::Json<Map<String, Value>>,
) -> Result<axum::Json<Map<String, Value>>, ApiError> {
    let identity = headers
        .get("x-user")
        .and_then(|v| v.to_str().ok())
        .map(Identity::user);
    let updated =
        umbral_rest::nested_update_model::<CvArticle>(id, body, identity.as_ref()).await?;
    Ok(axum::Json(updated))
}

async fn custom_bulk_create_handler(
    headers: http::HeaderMap,
    axum::Json(items): axum::Json<Vec<Value>>,
) -> Result<(StatusCode, axum::Json<Vec<Value>>), ApiError> {
    let identity = headers
        .get("x-user")
        .and_then(|v| v.to_str().ok())
        .map(Identity::user);
    let created =
        umbral_rest::nested_bulk_create_model::<CvArticle>(items, identity.as_ref()).await?;
    Ok((StatusCode::CREATED, axum::Json(created)))
}

async fn custom_atomic_tx_handler(
    headers: http::HeaderMap,
    axum::Json(mut body): axum::Json<Map<String, Value>>,
) -> Result<(StatusCode, axum::Json<Map<String, Value>>), ApiError> {
    let identity = headers
        .get("x-user")
        .and_then(|v| v.to_str().ok())
        .map(Identity::user);
    let fail_after = body
        .remove("force_rollback")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);

    let mut tx = umbral::db::begin().await?;
    let created =
        umbral_rest::nested_create_in_tx("cv_article", &mut body, identity.as_ref(), &mut tx)
            .await?;
    let created_id = created["id"].as_i64().unwrap().to_string();

    let mut patch = Map::new();
    patch.insert(
        "title".into(),
        Value::String(format!("{} (verified)", created["title"].as_str().unwrap())),
    );
    let updated = umbral_rest::nested_update_in_tx(
        "cv_article",
        &created_id,
        &mut patch,
        identity.as_ref(),
        &mut tx,
    )
    .await?;

    if fail_after {
        return Err(ApiError::BadInput("rolled back by custom view".into()));
    }
    tx.commit().await?;
    Ok((StatusCode::CREATED, axum::Json(updated)))
}

async fn boot() -> axum::Router {
    let pool = umbral::db::connect_sqlite("sqlite::memory:")
        .await
        .expect("sqlite memory");
    let mut settings = umbral::Settings::from_env().expect("settings");
    settings.database_url = "sqlite::memory:".to_string();

    let auth = FnAuthentication::new(|headers: http::HeaderMap| async move {
        headers
            .get("x-user")
            .and_then(|v| v.to_str().ok())
            .map(Identity::user)
    });

    let rest = RestPlugin::default()
        .include_only(["cv_article", "cv_comment", "cv_tag"])
        .authenticate(auth)
        .default_permission(IsAuthenticated)
        .hide("cv_article", "internal_flag")
        .resource(
            ResourceConfig::new("cv_tag")
                .permission(IsAuthenticated)
                .lookup_by(&["name"])
                .unscoped_ok("shared tags"),
        )
        .resource(
            ResourceConfig::new("cv_comment")
                .permission(IsAuthenticated)
                .unscoped_ok("comments scoped through article"),
        )
        .resource(
            ResourceConfig::new("cv_article")
                .permission(IsAuthenticated)
                .owner_field("owner_id")
                .owned_by("owner_id")
                .nested("comments", "cv_comment")
                .bulk(),
        );

    let custom_routes = umbral::routes::Routes::new().with_router(
        axum::Router::new()
            .route(
                "/custom/articles",
                axum::routing::post(custom_create_handler),
            )
            .route(
                "/custom/articles/{id}",
                axum::routing::patch(custom_update_handler),
            )
            .route(
                "/custom/articles/bulk",
                axum::routing::post(custom_bulk_create_handler),
            )
            .route(
                "/custom/articles/tx",
                axum::routing::post(custom_atomic_tx_handler),
            ),
    );

    let app = umbral::App::builder()
        .settings(settings)
        .database("default", pool)
        .model::<CvInternal>()
        .model::<CvTag>()
        .model::<CvArticle>()
        .model::<CvComment>()
        .plugin(rest)
        .routes(custom_routes)
        .build()
        .expect("App::build");

    umbral::migrate::create_tables_for_tests()
        .await
        .expect("create tables");

    app.into_router()
}

async fn send(
    router: &axum::Router,
    method: Method,
    uri: &str,
    user: Option<&str>,
    body: Value,
) -> (StatusCode, Value) {
    let mut b = Request::builder()
        .method(method)
        .uri(uri)
        .header(header::CONTENT_TYPE, "application/json");
    if let Some(u) = user {
        b = b.header("x-user", u);
    }
    let resp = router
        .clone()
        .oneshot(b.body(Body::from(body.to_string())).unwrap())
        .await
        .expect("oneshot");
    let status = resp.status();
    let bytes = axum::body::to_bytes(resp.into_body(), 1024 * 256)
        .await
        .unwrap();
    let json = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, json)
}

#[tokio::test]
async fn custom_views_can_call_nested_create_update_bulk_and_in_tx_with_full_security() {
    let router = boot().await;

    // 1. Anonymous caller is rejected with 401 by the REST permission gate.
    let (s_anon, _) = send(
        &router,
        Method::POST,
        "/custom/articles",
        None,
        json!({ "title": "Nope", "internal_flag": "forged" }),
    )
    .await;
    assert_eq!(s_anon, StatusCode::UNAUTHORIZED);

    // 2a. Supplying `owner_id` in the body when `.owner_field("owner_id")` is configured
    //     must be rejected with 400 (cannot forge ownership).
    let (s_forge, _) = send(
        &router,
        Method::POST,
        "/custom/articles",
        Some("alice"),
        json!({
            "title": "Forged",
            "owner_id": "bob"
        }),
    )
    .await;
    assert_eq!(s_forge, StatusCode::BAD_REQUEST);

    // 2b. Nested create from custom view: creates article + comments + deduped tags,
    //     injects owner_id = "alice", and strips hidden `internal_flag`.
    let (s_create, created) = send(
        &router,
        Method::POST,
        "/custom/articles",
        Some("alice"),
        json!({
            "title": "Hello Nested",
            "internal_flag": "should-be-stripped",
            "tags": [{ "name": "rust" }, { "name": "web" }],
            "comments": [{ "body": "first comment" }]
        }),
    )
    .await;
    assert_eq!(s_create, StatusCode::CREATED, "got: {created}");
    assert_eq!(created["owner_id"], "alice");
    assert!(
        created.get("internal_flag").is_none(),
        "hidden field must be stripped on response"
    );
    let article_id = created["id"].as_i64().unwrap();
    let comment_id = created["comments"][0]["id"].as_i64().unwrap();
    assert_eq!(created["comments"][0]["body"], "first comment");

    // Verify hidden field was stripped BEFORE insert (not stored in DB).
    let stored = CvArticle::objects()
        .filter(cv_article::ID.eq(article_id))
        .first()
        .await
        .unwrap()
        .unwrap();
    assert_eq!(stored.internal_flag, None);

    // 3. Another user ("bob") attempting to update Alice's article gets 404 (IDOR blocked).
    let (s_idor, _) = send(
        &router,
        Method::PATCH,
        &format!("/custom/articles/{article_id}"),
        Some("bob"),
        json!({ "title": "Hijacked" }),
    )
    .await;
    assert_eq!(s_idor, StatusCode::NOT_FOUND);

    // 4. Nested update from custom view: updates parent title + existing comment by PK,
    //    adds a new comment, and reuses existing "rust" tag without duplicating it.
    let (s_upd, updated) = send(
        &router,
        Method::PATCH,
        &format!("/custom/articles/{article_id}"),
        Some("alice"),
        json!({
            "title": "Hello Updated",
            "tags": [{ "name": "rust" }, { "name": "async" }],
            "comments": [
                { "id": comment_id, "body": "edited comment" },
                { "body": "second comment" }
            ]
        }),
    )
    .await;
    assert_eq!(s_upd, StatusCode::OK, "got: {updated}");
    assert_eq!(updated["title"], "Hello Updated");
    assert_eq!(updated["comments"].as_array().unwrap().len(), 2);
    assert_eq!(
        CvTag::objects().count().await.unwrap(),
        3,
        "rust must be reused via lookup_by (total tags: rust, web, async)"
    );

    // 5. Nested bulk create from custom view reuses existing tags across items.
    let (s_bulk, bulk) = send(
        &router,
        Method::POST,
        "/custom/articles/bulk",
        Some("alice"),
        json!([
            {
                "title": "Bulk 1",
                "tags": [{ "name": "rust" }],
                "comments": [{ "body": "b1" }]
            },
            {
                "title": "Bulk 2",
                "tags": [{ "name": "rust" }, { "name": "orm" }],
                "comments": [{ "body": "b2" }]
            }
        ]),
    )
    .await;
    assert_eq!(s_bulk, StatusCode::CREATED, "got: {bulk}");
    assert_eq!(bulk.as_array().unwrap().len(), 2);
    assert_eq!(CvTag::objects().count().await.unwrap(), 4);

    // 6. Transactional composition (`nested_create_in_tx` + `nested_update_in_tx`):
    //    (a) commit path succeeds atomically.
    let (s_tx_ok, tx_ok) = send(
        &router,
        Method::POST,
        "/custom/articles/tx",
        Some("alice"),
        json!({
            "title": "Tx Article",
            "comments": [{ "body": "tx comment" }]
        }),
    )
    .await;
    assert_eq!(s_tx_ok, StatusCode::CREATED, "got: {tx_ok}");
    assert_eq!(tx_ok["title"], "Tx Article (verified)");

    //    (b) rollback path leaves zero new rows in DB.
    let count_before = CvArticle::objects().count().await.unwrap();
    let (s_tx_rb, _) = send(
        &router,
        Method::POST,
        "/custom/articles/tx",
        Some("alice"),
        json!({
            "title": "Must Rollback",
            "force_rollback": true,
            "comments": [{ "body": "must rollback" }]
        }),
    )
    .await;
    assert_eq!(s_tx_rb, StatusCode::BAD_REQUEST);
    assert_eq!(CvArticle::objects().count().await.unwrap(), count_before);

    // 7. A closed table is rejected even when called directly: an `internal`
    // model that IS registered (so the rejection is the gate, not "no such
    // table"), and the framework's `auth_user`.
    let mut body = Map::new();
    body.insert("note".to_string(), json!("written through a custom view"));
    let err = umbral_rest::nested_create("cv_internal", body, Some(&Identity::user("alice")))
        .await
        .expect_err("an internal model must be rejected");
    assert!(matches!(err, ApiError::NotFound(_)), "{err:?}");
    assert_eq!(
        CvInternal::objects().count().await.unwrap(),
        0,
        "a custom view wrote an internal table"
    );
    let err = umbral_rest::nested_create("auth_user", Map::new(), Some(&Identity::user("alice")))
        .await
        .expect_err("blocked table must be rejected");
    assert!(matches!(err, ApiError::NotFound(_)));
}
