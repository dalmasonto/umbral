//! improvments #6: GraphQL parsed-document AST cache (`QueryParseCache`) and
//! selection-set column projection on list and Relay connection queries.

use std::sync::atomic::Ordering;

use axum::body::Body;
use http::{Request, StatusCode, header};
use serde::{Deserialize, Serialize};
use serde_json::json;
use tower::ServiceExt;
use umbral::orm::ForeignKey;
use umbral_graphql::{GraphqlPlugin, QUERY_PARSE_CACHE_HITS};

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "gql_p_author")]
struct GqlPAuthor {
    id: i64,
    name: String,
    bio: String,
}

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "gql_p_post")]
struct GqlPPost {
    id: i64,
    title: String,
    body: String,
    author: ForeignKey<GqlPAuthor>,
}

async fn post_gql(router: &axum::Router, query: &str) -> serde_json::Value {
    let resp = router
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/graphql")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(json!({ "query": query }).to_string()))
                .unwrap(),
        )
        .await
        .expect("oneshot");
    assert_eq!(resp.status(), StatusCode::OK);
    let bytes = axum::body::to_bytes(resp.into_body(), 1024 * 256)
        .await
        .unwrap();
    serde_json::from_slice(&bytes).unwrap()
}

#[tokio::test]
async fn query_parse_cache_hits_and_selection_projection_serves_paginated_relations() {
    let pool = umbral::db::connect_sqlite("sqlite::memory:")
        .await
        .expect("sqlite memory");
    let mut settings = umbral::Settings::from_env().expect("settings");
    settings.database_url = "sqlite::memory:".to_string();

    let app = umbral::App::builder()
        .settings(settings)
        .database("default", pool)
        .model::<GqlPAuthor>()
        .model::<GqlPPost>()
        .plugin(
            GraphqlPlugin::new()
                .expose("gql_p_author")
                .expose("gql_p_post"),
        )
        .build()
        .expect("App::build");

    umbral::migrate::create_tables_for_tests()
        .await
        .expect("create tables");

    let alice = GqlPAuthor::objects()
        .create(GqlPAuthor {
            id: 0,
            name: "Alice".into(),
            bio: "long bio text".into(),
        })
        .await
        .unwrap();
    let bob = GqlPAuthor::objects()
        .create(GqlPAuthor {
            id: 0,
            name: "Bob".into(),
            bio: "another bio".into(),
        })
        .await
        .unwrap();

    for (title, author_id) in [
        ("Post 1", alice.id),
        ("Post 2", bob.id),
        ("Post 3", alice.id),
    ] {
        GqlPPost::objects()
            .create(GqlPPost {
                id: 0,
                title: title.into(),
                body: "large body column not requested".into(),
                author: ForeignKey::new(author_id),
            })
            .await
            .unwrap();
    }

    let router = app.into_router();

    // 1. Plain list with relation (`title` + `author { name }`, NOT `body`).
    let q = "{ gql_p_posts(limit: 10) { id title author { name } } }";
    let hits_before = QUERY_PARSE_CACHE_HITS.load(Ordering::Relaxed);
    let reads_before = umbral_graphql::DB_READS.load(Ordering::Relaxed);

    let r1 = post_gql(&router, q).await;
    assert!(r1["errors"].is_null(), "errors: {r1}");
    let reads_after_r1 = umbral_graphql::DB_READS.load(Ordering::Relaxed) - reads_before;
    assert_eq!(
        reads_after_r1, 2,
        "1 projected list read + 1 batched author loader read (no N+1)"
    );
    assert_eq!(r1["data"]["gql_p_posts"].as_array().unwrap().len(), 3);
    assert_eq!(r1["data"]["gql_p_posts"][0]["author"]["name"], "Alice");

    // 2. Repeating the exact same query hits QueryParseCache (0 re-parse).
    let r2 = post_gql(&router, q).await;
    assert!(r2["errors"].is_null(), "errors: {r2}");
    assert_eq!(
        QUERY_PARSE_CACHE_HITS.load(Ordering::Relaxed),
        hits_before + 1,
        "second execution of identical query must hit QueryParseCache"
    );

    // 3. Relay connection with selection-set projection + relation.
    let conn_q = "{ gql_p_postsConnection(first: 2) { edges { cursor node { id title author { name } } } pageInfo { hasNextPage endCursor } } }";
    let rc1 = post_gql(&router, conn_q).await;
    assert!(rc1["errors"].is_null(), "conn errors: {rc1}");
    let edges = rc1["data"]["gql_p_postsConnection"]["edges"]
        .as_array()
        .unwrap();
    assert_eq!(edges.len(), 2);
    assert_eq!(edges[0]["node"]["title"], "Post 1");
    assert_eq!(edges[0]["node"]["author"]["name"], "Alice");
    assert_eq!(
        rc1["data"]["gql_p_postsConnection"]["pageInfo"]["hasNextPage"],
        true
    );
}
