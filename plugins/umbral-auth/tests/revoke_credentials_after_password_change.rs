//! `umbral_auth::revoke_credentials_after_password_change`: the one place the
//! "end the user's other tokens and sessions after a password change" policy
//! lives, shared by `change_password_keeping` and by an admin reset (gaps8 #32).
//!
//! These tests drive it directly against real rows on the default DB-backed
//! session store: real tokens, real sessions, read back through the public
//! lookups, and the returned outcome compared with what actually happened.
//! "The store cannot revoke" is covered next door, in
//! `change_password_unsupported_store_warns.rs`, which owns a stateless store.

use std::time::Duration;

use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
use tokio::sync::{Mutex, MutexGuard, OnceCell};
use umbral_auth::{
    AuthPlugin, AuthToken, AuthUser, RevocationOutcome, create_user,
    revoke_credentials_after_password_change, revoke_on_password_change_enabled,
    set_revoke_on_password_change,
};
use umbral_sessions::SessionsPlugin;

static BOOT: OnceCell<()> = OnceCell::const_new();

/// The opt-out is a process-wide flag. Tests that flip it hold this lock, and so
/// do the tests that rely on it being on, so none sees another's setting.
static OPT_OUT_FLAG: Mutex<()> = Mutex::const_new(());

async fn boot() {
    BOOT.get_or_init(|| async {
        let tmp = tempfile::tempdir().expect("tempdir");
        let path = tmp.path().join("revoke_credentials.sqlite");
        std::mem::forget(tmp);
        let pool = SqlitePoolOptions::new()
            .max_connections(5)
            .connect_with(
                SqliteConnectOptions::new()
                    .busy_timeout(Duration::from_secs(5))
                    .filename(&path)
                    .create_if_missing(true),
            )
            .await
            .expect("sqlite pool");

        umbral::App::builder()
            .settings(umbral::Settings::from_env().expect("settings"))
            .database("default", pool)
            .plugin(SessionsPlugin::default().without_auto_layer())
            .plugin(AuthPlugin::<AuthUser>::default())
            .build()
            .expect("App::build");
        umbral::migrate::create_tables_for_tests()
            .await
            .expect("create the test schema");
    })
    .await;
}

/// Hold the flag lock with revocation switched ON, and restore ON on drop.
///
/// `_lock` is never read: it exists to be HELD until this guard drops, which is
/// what keeps the other tests out while one of them flips the process-wide flag.
struct FlagGuard<'a> {
    _lock: MutexGuard<'a, ()>,
}

impl Drop for FlagGuard<'_> {
    fn drop(&mut self) {
        set_revoke_on_password_change(true);
    }
}

async fn flag_on() -> FlagGuard<'static> {
    let lock = OPT_OUT_FLAG.lock().await;
    set_revoke_on_password_change(true);
    FlagGuard { _lock: lock }
}

struct Holdings {
    user: AuthUser,
    /// `(row id, plaintext)` of two bearer tokens.
    tokens: [(i64, String); 2],
    /// Two session ids.
    sessions: [String; 2],
}

async fn user_with_two_of_each(name: &str) -> Holdings {
    let user = create_user(name, &format!("{name}@example.com"), "Old$Passw0rd!")
        .await
        .expect("create user");
    let (r1, p1) = AuthToken::create_for(&user, "one").await.unwrap();
    let (r2, p2) = AuthToken::create_for(&user, "two").await.unwrap();
    let s1 = umbral_sessions::create_session(Some(user.id.to_string()), None)
        .await
        .unwrap();
    let s2 = umbral_sessions::create_session(Some(user.id.to_string()), None)
        .await
        .unwrap();
    Holdings {
        user,
        tokens: [(r1.id, p1.0), (r2.id, p2.0)],
        sessions: [s1, s2],
    }
}

async fn token_live(plaintext: &str) -> bool {
    AuthToken::lookup(plaintext).await.unwrap().is_some()
}

async fn session_live(id: &str) -> bool {
    umbral_sessions::read_session(id).await.unwrap().is_some()
}

#[tokio::test]
async fn keeps_the_callers_credentials_and_ends_the_rest_for_that_user_only() {
    boot().await;
    let _flag = flag_on().await;
    let alice = user_with_two_of_each("rev_keep_alice").await;
    let bob = user_with_two_of_each("rev_keep_bob").await;

    let outcome = revoke_credentials_after_password_change(
        alice.user.id,
        Some(alice.tokens[0].0),
        Some(&alice.sessions[0]),
        true,
    )
    .await;

    assert_eq!(outcome.tokens, RevocationOutcome::Revoked(1));
    assert_eq!(outcome.sessions, RevocationOutcome::Revoked(1));
    assert!(
        token_live(&alice.tokens[0].1).await,
        "the token in use stays"
    );
    assert!(
        !token_live(&alice.tokens[1].1).await,
        "the other token ends"
    );
    assert!(
        session_live(&alice.sessions[0]).await,
        "the session in use stays"
    );
    assert!(
        !session_live(&alice.sessions[1]).await,
        "the other session ends"
    );
    for (_, plaintext) in &bob.tokens {
        assert!(
            token_live(plaintext).await,
            "another user's token is untouched"
        );
    }
    for id in &bob.sessions {
        assert!(
            session_live(id).await,
            "another user's session is untouched"
        );
    }
}

#[tokio::test]
async fn an_admin_reset_of_another_user_ends_everything_that_user_holds() {
    boot().await;
    let _flag = flag_on().await;
    let target = user_with_two_of_each("rev_all_target").await;
    let bystander = user_with_two_of_each("rev_all_bystander").await;

    let outcome = revoke_credentials_after_password_change(target.user.id, None, None, false).await;

    assert_eq!(outcome.tokens, RevocationOutcome::Revoked(2));
    assert_eq!(outcome.sessions, RevocationOutcome::Revoked(2));
    for (_, plaintext) in &target.tokens {
        assert!(
            !token_live(plaintext).await,
            "every token of the target ends"
        );
    }
    for id in &target.sessions {
        assert!(!session_live(id).await, "every session of the target ends");
    }
    for (_, plaintext) in &bystander.tokens {
        assert!(
            token_live(plaintext).await,
            "a bystander's token is untouched"
        );
    }
    for id in &bystander.sessions {
        assert!(session_live(id).await, "a bystander's session is untouched");
    }
}

#[tokio::test]
async fn the_app_opt_out_stops_a_self_service_change_but_not_an_admin_reset() {
    boot().await;
    let _flag = flag_on().await;
    let user = user_with_two_of_each("rev_opt_out").await;

    set_revoke_on_password_change(false);
    assert!(!revoke_on_password_change_enabled());

    // Honoured: nothing is attempted, so nothing ends, and the outcome says so.
    let honoured = revoke_credentials_after_password_change(user.user.id, None, None, true).await;
    assert_eq!(honoured.tokens, RevocationOutcome::NotAttempted);
    assert_eq!(honoured.sessions, RevocationOutcome::NotAttempted);
    for (_, plaintext) in &user.tokens {
        assert!(token_live(plaintext).await, "opted out: tokens survive");
    }
    for id in &user.sessions {
        assert!(session_live(id).await, "opted out: sessions survive");
    }

    // Not honoured (an admin reset): the opt-out does not stop it.
    let forced = revoke_credentials_after_password_change(user.user.id, None, None, false).await;
    assert_eq!(forced.tokens, RevocationOutcome::Revoked(2));
    assert_eq!(forced.sessions, RevocationOutcome::Revoked(2));
    for (_, plaintext) in &user.tokens {
        assert!(
            !token_live(plaintext).await,
            "an admin reset ends the tokens"
        );
    }
    for id in &user.sessions {
        assert!(!session_live(id).await, "an admin reset ends the sessions");
    }
}

#[tokio::test]
async fn a_user_with_nothing_to_revoke_reports_zero_not_failure() {
    boot().await;
    let _flag = flag_on().await;
    let user = create_user("rev_empty", "rev_empty@example.com", "Old$Passw0rd!")
        .await
        .expect("create user");

    let outcome = revoke_credentials_after_password_change(user.id, None, None, true).await;

    assert_eq!(outcome.tokens, RevocationOutcome::Revoked(0));
    assert_eq!(outcome.sessions, RevocationOutcome::Revoked(0));
}
