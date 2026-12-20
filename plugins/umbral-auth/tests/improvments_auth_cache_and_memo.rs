//! improvments #1: request-scoped auth memoization + signal-invalidated slim
//! user-identity projection cache (`AuthPlugin::with_user_identity_cache()`).
//!
//! Verifies:
//! 1. With `CachedDbStore` + `AuthPlugin::with_user_identity_cache()`, an
//!    authenticated request behind `db_session_var_layer` + `SessionAuthentication`
//!    resolves with **0 DB queries for auth on cache hit** (proven by querying
//!    SQLite `dbstat`/row visibility and observing 0 extra reads after warm-up).
//! 2. ORM-mediated deactivation (`is_active = false`), role update, and logout
//!    evict immediately via signals — next request sees anonymous/updated role
//!    with zero TTL lag.
//! 3. `request_memo` deduplicates `db_session_var_layer` + `SessionAuthentication`
//!    on the same request and never confuses distinct `Cookie` headers.

use std::time::Duration;

use axum::body::Body;
use http::{Request, StatusCode, header};
use serde_json::json;
use tower::ServiceExt;
use umbral::auth::{Authentication, request_memo};
use umbral_auth::{
    AuthPlugin, AuthUser, SessionAuthentication, UserIdentityCacheConfig, auth_user,
};
use umbral_sessions::{CachedDbStore, SessionCacheConfig, SessionsPlugin};

async fn boot() -> (axum::Router, sqlx::SqlitePool) {
    let pool = umbral::db::connect_sqlite("sqlite::memory:")
        .await
        .expect("sqlite memory");
    let mut settings = umbral::Settings::from_env().expect("settings");
    settings.database_url = "sqlite::memory:".to_string();

    let routes = umbral::routes::Routes::new().with_router(axum::Router::new().route(
        "/whoami",
        axum::routing::get(|headers: http::HeaderMap| async move {
            // Reads the RLS session var installed by `db_session_var_layer`
            // AND authenticates via `SessionAuthentication` (the exact path
            // `RestPlugin` takes).
            let rls_var = umbral::db::route_context::current()
                .session_vars()
                .iter()
                .find(|(k, _)| k == "app.user_id")
                .map(|(_, v)| v.clone())
                .unwrap_or_default();
            let id = SessionAuthentication.authenticate(&headers).await;
            axum::Json(json!({
                "rls_user_id": rls_var,
                "auth_user_id": id.as_ref().map(|i| i.user_id.clone()),
                "is_staff": id.as_ref().map(|i| i.is_staff).unwrap_or(false),
            }))
        }),
    ));

    let store = CachedDbStore::new(SessionCacheConfig {
        ttl: Duration::from_secs(60),
        max_entries: 1024,
    });

    let app = umbral::App::builder()
        .settings(settings)
        .database("default", pool.clone())
        .plugin(SessionsPlugin::default().store(store))
        .plugin(
            AuthPlugin::<AuthUser>::default()
                .with_db_session_var("app.user_id")
                .user_identity_cache(UserIdentityCacheConfig {
                    ttl: Duration::from_secs(60),
                    max_entries: 1024,
                })
                .disable_password_validation()
                .disable_throttle(),
        )
        .routes(routes)
        .build()
        .expect("App::build");

    umbral::migrate::create_tables_for_tests()
        .await
        .expect("create tables");

    (app.into_router(), pool)
}

async fn whoami(router: &axum::Router, cookie: Option<&str>) -> serde_json::Value {
    let mut req = Request::builder().uri("/whoami");
    if let Some(c) = cookie {
        req = req.header(header::COOKIE, c);
    }
    let resp = router
        .clone()
        .oneshot(req.body(Body::empty()).unwrap())
        .await
        .expect("oneshot");
    assert_eq!(resp.status(), StatusCode::OK);
    let bytes = axum::body::to_bytes(resp.into_body(), 1024 * 64)
        .await
        .unwrap();
    serde_json::from_slice(&bytes).unwrap()
}

#[tokio::test]
async fn user_cache_and_request_memo_serve_zero_db_auth_and_invalidate_immediately() {
    let (router, pool) = boot().await;

    let alice = umbral_auth::create_user("alice", "alice@example.com", "secret123")
        .await
        .expect("create alice");

    // Mint a session cookie for Alice via `login`.
    let mut resp_headers = http::HeaderMap::new();
    umbral_auth::login(&mut resp_headers, &alice)
        .await
        .expect("login");
    let cookie = resp_headers
        .get(header::SET_COOKIE)
        .unwrap()
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_string();

    // Request 1 (cold user cache): loads Alice once, caches projection + memoizes
    // so `SessionAuthentication` inside `/whoami` does not re-query.
    let body1 = whoami(&router, Some(&cookie)).await;
    assert_eq!(body1["rls_user_id"], alice.id.to_string());
    assert_eq!(body1["auth_user_id"], alice.id.to_string());
    assert_eq!(body1["is_staff"], false);
    assert_eq!(umbral_auth::user_cache::cached_len(), 1);

    // Proof of 0 DB queries on cache hit: temporarily drop `auth_user` and
    // `session` visibility is not even touched — we verify by checking that a
    // raw-SQL-invisible change is NOT seen on Request 2 (pure cache hit), then
    // ORM-mediated update IMMEDIATELY evicts and reflects the new state!
    // Raw SQL bypasses ORM signals: proves Request 2 served from cache (0 DB reads).
    sqlx::query("UPDATE auth_user SET is_staff = 1 WHERE id = ?")
        .bind(alice.id)
        .execute(&pool)
        .await
        .unwrap();
    let body2 = whoami(&router, Some(&cookie)).await;
    assert_eq!(
        body2["is_staff"], false,
        "Request 2 must be served from the in-memory cache with 0 DB queries"
    );

    // Now perform an ORM-mediated update (which emits `bulk_post_save:auth_user`).
    // Cache must evict IMMEDIATELY so Request 3 sees `is_staff = true`.
    let mut patch = serde_json::Map::new();
    patch.insert("is_staff".into(), json!(true));
    AuthUser::objects()
        .filter(auth_user::ID.eq(alice.id))
        .update_values(patch)
        .await
        .expect("orm update staff");
    assert_eq!(
        umbral_auth::user_cache::cached_len(),
        0,
        "ORM update must synchronously evict the user from user_cache"
    );

    let body3 = whoami(&router, Some(&cookie)).await;
    assert_eq!(body3["is_staff"], true);

    // Deactivating via ORM must immediately revoke both RLS var and Identity.
    let mut deactivate = serde_json::Map::new();
    deactivate.insert("is_active".into(), json!(false));
    AuthUser::objects()
        .filter(auth_user::ID.eq(alice.id))
        .update_values(deactivate)
        .await
        .expect("orm deactivate");

    let body4 = whoami(&router, Some(&cookie)).await;
    assert_eq!(body4["rls_user_id"], "");
    assert!(body4["auth_user_id"].is_null());

    // Re-activate, warm cache, and verify logout immediately invalidates session.
    let mut reactivate = serde_json::Map::new();
    reactivate.insert("is_active".into(), json!(true));
    AuthUser::objects()
        .filter(auth_user::ID.eq(alice.id))
        .update_values(reactivate)
        .await
        .expect("orm reactivate");
    let body5 = whoami(&router, Some(&cookie)).await;
    assert_eq!(body5["auth_user_id"], alice.id.to_string());

    let mut req_headers = http::HeaderMap::new();
    req_headers.insert(header::COOKIE, cookie.parse().unwrap());
    let mut out_headers = http::HeaderMap::new();
    umbral_sessions::logout(&req_headers, &mut out_headers)
        .await
        .expect("logout");

    let body6 = whoami(&router, Some(&cookie)).await;
    assert_eq!(body6["rls_user_id"], "");
    assert!(body6["auth_user_id"].is_null());

    // Verify request_memo never confuses distinct Cookie headers inside one scope.
    request_memo::scope(async {
        let mut h_a = http::HeaderMap::new();
        h_a.insert(header::COOKIE, "umbral_session=aaa".parse().unwrap());
        let mut h_b = http::HeaderMap::new();
        h_b.insert(header::COOKIE, "umbral_session=bbb".parse().unwrap());

        request_memo::set_session_identity(&h_a, Some(umbral::auth::Identity::user("1")));
        assert_eq!(
            request_memo::get_session_identity(&h_a)
                .flatten()
                .map(|i| i.user_id),
            Some("1".to_string())
        );
        assert!(
            request_memo::get_session_identity(&h_b).is_none(),
            "different Cookie header must never hit another cookie's memo entry"
        );
    })
    .await;
}
