//! `SessionStore::active_count`: how many sessions are live right now.
//!
//! The admin dashboard's "Active sessions" card asks the installed store. A store
//! that keeps its sessions in the `session` table can answer; one that does not
//! (a stateless cookie store, Redis) must say it cannot, because reading the
//! table would report 0 while people are signed in.

use chrono::{Duration, Utc};
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
use tokio::sync::OnceCell;

use umbral_auth::{AuthPlugin, AuthUser};
use umbral_sessions::{
    CachedDbStore, CookieStore, DbStore, Session, SessionCacheConfig, SessionStore, SessionsPlugin,
    create_session,
};

static BOOT: OnceCell<()> = OnceCell::const_new();

async fn boot() {
    BOOT.get_or_init(|| async {
        let settings = umbral::Settings::from_env().expect("figment defaults load");
        let tmp = tempfile::tempdir().expect("tempdir");
        let path = tmp.path().join("active_count.sqlite");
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
            .expect("sqlite tempfile pool");

        umbral::App::builder()
            .settings(settings)
            .database("default", pool)
            .plugin(AuthPlugin::<AuthUser>::default())
            .plugin(SessionsPlugin::default())
            .build()
            .expect("App::build with SessionsPlugin");

        umbral::migrate::create_tables_for_tests()
            .await
            .expect("create the test schema");
    })
    .await;
}

/// One test, one table: the counts below are absolute, so no other test in this
/// binary may write sessions.
#[tokio::test]
async fn a_db_backed_store_counts_the_live_sessions_and_only_those() {
    boot().await;

    assert_eq!(
        DbStore.active_count().await.expect("count"),
        Some(0),
        "an empty session table has no live sessions: a real zero, not `None`"
    );

    // Two live sessions, one signed in and one anonymous (a session exists from
    // the first write, before anyone logs in).
    create_session(Some("1".to_string()), Some(Duration::hours(1)))
        .await
        .expect("a signed-in session");
    create_session(None, Some(Duration::hours(1)))
        .await
        .expect("an anonymous session");

    // One session that expired a minute ago and has not been swept yet.
    Session::objects()
        .create(Session {
            id: "expired-but-not-swept".to_string(),
            user_id: Some("2".to_string()),
            data: "{}".to_string(),
            created_at: Utc::now() - Duration::hours(2),
            expires_at: Utc::now() - Duration::minutes(1),
        })
        .await
        .expect("an expired session row");

    assert_eq!(
        DbStore.active_count().await.expect("count"),
        Some(2),
        "the expired row is dead even though `clearsessions` has not removed it"
    );
    assert_eq!(
        CachedDbStore::new(SessionCacheConfig::default())
            .active_count()
            .await
            .expect("count"),
        Some(2),
        "the cached store reports the table's truth, not what its cache holds"
    );
}

/// A store with nothing server-side to enumerate says so; it never invents 0.
#[tokio::test]
async fn a_stateless_store_says_it_cannot_count() {
    let store = CookieStore::with_secret("a-secret-long-enough-for-the-test-0123456789");
    assert_eq!(store.active_count().await.expect("count"), None);
}
