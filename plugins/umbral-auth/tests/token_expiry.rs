//! gaps7 #32: bearer token expiry (`expires_at`), lazy deletion on `lookup`,
//! and expired-row pruning per user.

use chrono::Duration;
use umbral_auth::{AuthPlugin, AuthToken, AuthUser};

#[tokio::test]
async fn bearer_tokens_enforce_expiry_and_prune_expired_rows() {
    let settings = umbral::Settings::from_env().expect("figment defaults");
    let pool = umbral::db::connect_sqlite("sqlite::memory:")
        .await
        .expect("in-memory sqlite");

    umbral::App::builder()
        .settings(settings)
        .database("default", pool)
        .plugin(AuthPlugin::<AuthUser>::default().disable_password_validation())
        .build()
        .expect("App::build");
    umbral::migrate::create_tables_for_tests()
        .await
        .expect("create tables");

    let user = umbral_auth::create_user("alice", "alice@example.com", "pw")
        .await
        .expect("create user");

    // 1. Default token gets a 30-day expiry and resolves normally.
    let (live_row, live_plain) = AuthToken::create_for(&user, "login").await.expect("mint");
    assert!(
        live_row.expires_at.is_some(),
        "default token must carry an expires_at timestamp"
    );
    assert!(
        AuthToken::lookup(&live_plain.0)
            .await
            .expect("lookup")
            .is_some(),
        "live token must resolve"
    );

    // 2. Expired token fails lookup and is lazily deleted.
    let (_expired_row, expired_plain) =
        AuthToken::create_for_with_ttl(&user, "old", Some(-Duration::seconds(5)))
            .await
            .expect("mint expired");
    assert!(
        AuthToken::lookup(&expired_plain.0)
            .await
            .expect("lookup expired")
            .is_none(),
        "expired token must not resolve"
    );
    assert_eq!(
        AuthToken::objects().count().await.expect("count"),
        1,
        "expired token must be lazily deleted on lookup"
    );

    // 3. `prune_expired_for_user` drops expired rows while preserving live + non-expiring tokens.
    let (_e1, _) = AuthToken::create_for_with_ttl(&user, "stale-1", Some(-Duration::seconds(10)))
        .await
        .expect("mint stale-1");
    let (_e2, _) = AuthToken::create_for_with_ttl(&user, "stale-2", Some(-Duration::seconds(20)))
        .await
        .expect("mint stale-2");
    let (forever_row, forever_plain) = AuthToken::create_for_with_ttl(&user, "ci", None)
        .await
        .expect("mint non-expiring");
    assert!(forever_row.expires_at.is_none());

    let pruned = AuthToken::prune_expired_for_user(user.id)
        .await
        .expect("prune");
    assert_eq!(pruned, 2);
    assert_eq!(AuthToken::objects().count().await.expect("count"), 2);
    assert!(
        AuthToken::lookup(&forever_plain.0)
            .await
            .expect("lookup forever")
            .is_some()
    );
}
