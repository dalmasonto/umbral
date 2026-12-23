//! gaps8 #32: `RedisStore` must support "log out every OTHER session", the
//! primitive behind revoke-on-password-change.
//!
//! `change_password_keeping` revokes a user's other sessions through
//! `SessionStore::destroy_user_except(user, Some(keep))`. The trait default only
//! handles `keep == None` and answers `Err(RevocationUnsupported)` otherwise.
//! `DbStore` and `CachedDbStore` override it; `RedisStore` overrode only
//! `destroy_user`, so with Redis sessions a stolen session survived a password
//! change, and the caller swallowed exactly that error without logging it.
//!
//! These run against a LIVE Redis and skip (loudly) when `UMBRAL_REDIS_URL` is
//! unset, the same convention as the Postgres tests:
//!
//! ```bash
//! UMBRAL_REDIS_URL=redis://127.0.0.1:6379/15 \
//!   cargo test -p umbral-sessions --features redis --test redis_revocation
//! ```
//!
//! Point it at a scratch database index. Every test uses its own random user id
//! and removes what it created; nothing here flushes a database.

#![cfg(feature = "redis")]

use chrono::{Duration, Utc};
use umbral_sessions::RedisStore;
use umbral_sessions::store::{SessionRecord, SessionStore};

async fn live_store() -> Option<RedisStore> {
    if std::env::var("UMBRAL_REDIS_URL").is_err() {
        eprintln!("UMBRAL_REDIS_URL not set: skipping the live Redis revocation test");
        return None;
    }
    Some(
        RedisStore::from_env()
            .await
            .expect("connect to the Redis named by UMBRAL_REDIS_URL"),
    )
}

fn fresh_user() -> String {
    format!("rev-user-{}", uuid::Uuid::new_v4())
}

fn fresh_token() -> String {
    format!("rev-token-{}", uuid::Uuid::new_v4())
}

fn record_for(user: &str) -> SessionRecord {
    let now = Utc::now();
    SessionRecord {
        user_id: Some(user.to_string()),
        data: "{}".to_string(),
        created_at: now,
        expires_at: now + Duration::seconds(3600),
    }
}

async fn sign_in(store: &RedisStore, user: &str) -> String {
    let token = fresh_token();
    store
        .save(&token, &record_for(user))
        .await
        .expect("save a session");
    token
}

async fn is_live(store: &RedisStore, token: &str) -> bool {
    store.load(token).await.expect("load").is_some()
}

/// The reported bug, end to end on the store: three devices, one of them
/// changes the password. The other two must be gone and the caller must stay in.
#[tokio::test]
async fn destroy_user_except_logs_out_every_other_session_and_keeps_the_caller() {
    let Some(store) = live_store().await else {
        return;
    };
    let user = fresh_user();
    let phone = sign_in(&store, &user).await;
    let laptop = sign_in(&store, &user).await;
    let caller = sign_in(&store, &user).await;

    let removed = store
        .destroy_user_except(&user, Some(&caller))
        .await
        .expect("a server-side store must be able to revoke the other sessions");

    assert_eq!(removed, 2, "the two other sessions are removed");
    assert!(!is_live(&store, &phone).await, "the phone session survived");
    assert!(
        !is_live(&store, &laptop).await,
        "the laptop session survived"
    );
    assert!(
        is_live(&store, &caller).await,
        "the caller's own session must stay signed in"
    );

    store.destroy_user(&user).await.expect("cleanup");
}

/// Revoking the others must not forget the caller. If the per-user index were
/// wiped instead of trimmed, a later "log out everywhere" would miss the kept
/// session and leave it live forever.
#[tokio::test]
async fn kept_session_is_still_revocable_afterwards() {
    let Some(store) = live_store().await else {
        return;
    };
    let user = fresh_user();
    let _other = sign_in(&store, &user).await;
    let caller = sign_in(&store, &user).await;

    store
        .destroy_user_except(&user, Some(&caller))
        .await
        .expect("revoke the others");
    let removed = store.destroy_user(&user).await.expect("log out everywhere");

    assert_eq!(
        removed, 1,
        "the kept session is still indexed under the user"
    );
    assert!(!is_live(&store, &caller).await);
}

/// Another account's sessions are never touched.
#[tokio::test]
async fn destroy_user_except_leaves_other_users_alone() {
    let Some(store) = live_store().await else {
        return;
    };
    let user = fresh_user();
    let bystander = fresh_user();
    let _stolen = sign_in(&store, &user).await;
    let caller = sign_in(&store, &user).await;
    let bystander_session = sign_in(&store, &bystander).await;

    store
        .destroy_user_except(&user, Some(&caller))
        .await
        .expect("revoke the others");

    assert!(
        is_live(&store, &bystander_session).await,
        "an unrelated user's session was revoked"
    );

    store.destroy_user(&user).await.expect("cleanup");
    store.destroy_user(&bystander).await.expect("cleanup");
}

/// A `keep_token` that names no live session (a stale cookie) must fail safe:
/// revoke everything rather than leave an unknown session standing. This matches
/// `DbStore`, whose `id != keep` predicate removes every row in that case.
#[tokio::test]
async fn destroy_user_except_with_an_unknown_keep_token_revokes_everything() {
    let Some(store) = live_store().await else {
        return;
    };
    let user = fresh_user();
    let one = sign_in(&store, &user).await;
    let two = sign_in(&store, &user).await;

    let removed = store
        .destroy_user_except(&user, Some("a-token-that-was-never-saved"))
        .await
        .expect("revoke");

    assert_eq!(removed, 2);
    assert!(!is_live(&store, &one).await);
    assert!(!is_live(&store, &two).await);
}

/// Control: `keep_token = None` already worked through the trait default
/// (`destroy_user`), so this passes before and after the fix.
#[tokio::test]
async fn control_destroy_user_except_none_revokes_every_session() {
    let Some(store) = live_store().await else {
        return;
    };
    let user = fresh_user();
    let one = sign_in(&store, &user).await;
    let two = sign_in(&store, &user).await;

    let removed = store
        .destroy_user_except(&user, None)
        .await
        .expect("revoke everything");

    assert_eq!(removed, 2);
    assert!(!is_live(&store, &one).await);
    assert!(!is_live(&store, &two).await);
}
