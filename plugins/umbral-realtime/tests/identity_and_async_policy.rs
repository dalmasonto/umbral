//! gaps6 #29: private-room scoping via async `GroupPolicy::can_join` and
//! per-identity delivery (`Realtime::to_identity` / `Realtime::to_identities`).
//!
//! Own binary because `Realtime` uses a process-wide `OnceLock`.

use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use axum::body::Body;
use http::{Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::json;
use tower::ServiceExt;
use umbral_realtime::{Realtime, RealtimePlugin};

async fn boot() -> axum::Router {
    let pool = umbral::db::connect_sqlite("sqlite::memory:")
        .await
        .expect("in-memory sqlite");
    let mut settings = umbral::Settings::from_env().expect("settings");
    settings.database_url = "sqlite::memory:".to_string();

    // Private channel roster: only alice and carol belong to channel:42.
    let roster: Arc<tokio::sync::RwLock<HashSet<(String, String)>>> =
        Arc::new(tokio::sync::RwLock::new(HashSet::from([
            ("alice".to_string(), "channel:42".to_string()),
            ("carol".to_string(), "channel:42".to_string()),
        ])));

    let app = umbral::App::builder()
        .settings(settings)
        .database("default", pool)
        .plugin(
            RealtimePlugin::default()
                .identity_resolver(|headers: http::HeaderMap| async move {
                    headers
                        .get("x-user")
                        .and_then(|v| v.to_str().ok())
                        .map(String::from)
                })
                .group_policy_async_fn(move |user_id, group| {
                    let roster = roster.clone();
                    async move {
                        if group.starts_with("public:") {
                            return true;
                        }
                        let Some(uid) = user_id else { return false };
                        // Channel-scoped sub-groups (`channel:{id}:*`) check the
                        // room roster asynchronously.
                        if let Some(rest) = group.strip_prefix("channel:") {
                            let channel_id = rest.split(':').next().unwrap_or("");
                            let key = format!("channel:{channel_id}");
                            return roster.read().await.contains(&(uid, key));
                        }
                        false
                    }
                }),
        )
        .build()
        .expect("App::build");
    app.into_router()
}

async fn open_sse(router: &axum::Router, uri: &str, user: Option<&str>) -> http::Response<Body> {
    let mut req = Request::builder().uri(uri);
    if let Some(u) = user {
        req = req.header("x-user", u);
    }
    router
        .clone()
        .oneshot(req.body(Body::empty()).unwrap())
        .await
        .expect("oneshot")
}

async fn next_sse_chunk(body: &mut Body) -> Option<String> {
    match tokio::time::timeout(Duration::from_millis(250), body.frame()).await {
        Ok(Some(Ok(frame))) => frame
            .into_data()
            .ok()
            .map(|b| String::from_utf8_lossy(&b).to_string()),
        _ => None,
    }
}

#[tokio::test]
async fn async_roster_policy_and_to_identity_enforce_private_room_isolation() {
    let router = boot().await;

    // 1. Non-roster user (`bob`) cannot join `channel:42:typing` (async policy rejects).
    let bob_denied = open_sse(
        &router,
        "/realtime/sse?groups=channel:42:typing",
        Some("bob"),
    )
    .await;
    assert_eq!(bob_denied.status(), StatusCode::FORBIDDEN);

    // 2. Non-roster user cannot spoof Alice's internal identity channel via `?groups=`.
    let bob_spoof = open_sse(&router, "/realtime/sse?groups=@user:alice", Some("bob")).await;
    assert_eq!(bob_spoof.status(), StatusCode::FORBIDDEN);

    // 3. Roster member (`alice`) joins `channel:42:typing`; `bob` and `carol` connect
    //    to `public:lobby` (and an anonymous client also connects to `public:lobby`).
    let mut alice = open_sse(
        &router,
        "/realtime/sse?groups=channel:42:typing",
        Some("alice"),
    )
    .await;
    assert_eq!(alice.status(), StatusCode::OK);

    let mut carol = open_sse(&router, "/realtime/sse?groups=public:lobby", Some("carol")).await;
    assert_eq!(carol.status(), StatusCode::OK);

    let mut bob = open_sse(&router, "/realtime/sse?groups=public:lobby", Some("bob")).await;
    assert_eq!(bob.status(), StatusCode::OK);

    let mut anon = open_sse(&router, "/realtime/sse?groups=public:lobby", None).await;
    assert_eq!(anon.status(), StatusCode::OK);

    // Publish to `channel:42:typing` -> only alice (who joined it) receives it.
    Realtime::to_group("channel:42:typing")
        .send("typing", &json!({"from": "carol", "channel": 42}))
        .await;

    let alice_msg = next_sse_chunk(alice.body_mut())
        .await
        .expect("alice receives channel:42:typing");
    assert!(
        alice_msg.contains("\"e\":\"typing\"") && alice_msg.contains("\"channel\":42"),
        "unexpected alice chunk: {alice_msg}"
    );
    assert!(
        next_sse_chunk(bob.body_mut()).await.is_none(),
        "bob must never receive channel:42:typing"
    );

    // 4. `to_identity("alice")` reaches ONLY alice's connection (not bob, carol, or anon).
    Realtime::to_identity("alice")
        .send("dm_ping", &json!({"secret": "alice-only"}))
        .await;

    let alice_dm = next_sse_chunk(alice.body_mut())
        .await
        .expect("alice receives to_identity");
    assert!(
        alice_dm.contains("\"e\":\"dm_ping\"") && alice_dm.contains("alice-only"),
        "unexpected alice dm: {alice_dm}"
    );
    assert!(
        next_sse_chunk(bob.body_mut()).await.is_none(),
        "bob must not receive alice's to_identity event"
    );
    assert!(
        next_sse_chunk(carol.body_mut()).await.is_none(),
        "carol must not receive alice's to_identity event"
    );
    assert!(
        next_sse_chunk(anon.body_mut()).await.is_none(),
        "anonymous must not receive alice's to_identity event"
    );

    // 5. `to_identities(["alice", "carol", "alice"])` fans out to the private roster
    //    (deduplicated) without reaching bob or anon.
    Realtime::to_identities(["alice", "carol", "alice"])
        .send("private_typing", &json!({"room": "dm-42"}))
        .await;

    let alice_fan = next_sse_chunk(alice.body_mut())
        .await
        .expect("alice receives to_identities");
    assert!(alice_fan.contains("private_typing"));
    assert!(
        next_sse_chunk(alice.body_mut()).await.is_none(),
        "duplicate identity must be deduplicated"
    );

    let carol_fan = next_sse_chunk(carol.body_mut())
        .await
        .expect("carol receives to_identities");
    assert!(carol_fan.contains("private_typing"));

    assert!(
        next_sse_chunk(bob.body_mut()).await.is_none(),
        "bob must not receive private room fan-out"
    );
    assert!(
        next_sse_chunk(anon.body_mut()).await.is_none(),
        "anonymous must not receive private room fan-out"
    );
}
