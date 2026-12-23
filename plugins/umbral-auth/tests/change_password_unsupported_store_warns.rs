//! gaps8 #32: a password change on a session store that cannot revoke must say so.
//!
//! `change_password_keeping` revokes the user's other sessions through the
//! installed `SessionStore`. A store that cannot enumerate sessions by user (the
//! stateless `CookieStore`, or any third-party store that only implements
//! `load`/`save`/`destroy`) answers `RevocationUnsupported`. The caller used to
//! match that exact variant and drop it without a trace, so the one guarantee the
//! password-change flow advertises ("a stolen credential cannot survive a
//! password change") was silently not delivered and nothing recorded it.
//!
//! The password change itself must still succeed (the hash is already rotated by
//! then); what changes is that the skipped revocation is visible, as a `warn`
//! naming the store so an operator knows which part of the config to fix.

#![allow(dead_code)]

use std::io;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
use tracing_subscriber::fmt::MakeWriter;
use umbral_auth::{AuthPlugin, AuthUser, change_password_keeping, create_user};
use umbral_sessions::SessionsPlugin;
use umbral_sessions::store::{SessionRecord, SessionStore};

/// A server-less store: it can load, save and destroy one token at a time but,
/// like `CookieStore`, has no way to enumerate sessions by user. It keeps the
/// trait's default `destroy_user` / `destroy_user_except`, which answer
/// `Err(RevocationUnsupported)`.
#[derive(Debug)]
struct StatelessTestStore;

#[async_trait::async_trait]
impl SessionStore for StatelessTestStore {
    async fn load(
        &self,
        _token: &str,
    ) -> Result<Option<SessionRecord>, umbral_sessions::SessionError> {
        Ok(None)
    }

    async fn save(
        &self,
        token: &str,
        _record: &SessionRecord,
    ) -> Result<String, umbral_sessions::SessionError> {
        Ok(token.to_string())
    }

    async fn destroy(&self, _token: &str) -> Result<(), umbral_sessions::SessionError> {
        Ok(())
    }
}

/// Collects everything `tracing` formats, so the test can read the log lines.
#[derive(Clone, Default)]
struct Captured(Arc<Mutex<Vec<u8>>>);

impl io::Write for Captured {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl<'a> MakeWriter<'a> for Captured {
    type Writer = Captured;
    fn make_writer(&'a self) -> Self::Writer {
        self.clone()
    }
}

impl Captured {
    fn lines(&self) -> Vec<String> {
        String::from_utf8_lossy(&self.0.lock().unwrap())
            .lines()
            .map(str::to_string)
            .collect()
    }
}

#[tokio::test]
async fn password_change_logs_a_warning_naming_a_store_that_cannot_revoke() {
    let settings = umbral::Settings::from_env().expect("figment defaults");
    let tmp = tempfile::tempdir().expect("tempdir");
    let path = tmp.path().join("change_password_unsupported_store.sqlite");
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
        .expect("pool");

    umbral::App::builder()
        .settings(settings)
        .database("default", pool)
        .plugin(SessionsPlugin::default().store(StatelessTestStore))
        .plugin(
            AuthPlugin::<AuthUser>::default()
                .disable_password_validation()
                .disable_throttle(),
        )
        .build()
        .expect("App::build");
    umbral::migrate::create_tables_for_tests()
        .await
        .expect("create the test schema");

    let alice = create_user("alice", "alice@example.com", "secret123")
        .await
        .expect("create alice");

    // Capture only the password change, not the boot above. The runtime is
    // single-threaded (`#[tokio::test]`), so a thread-local subscriber sees every
    // event the call emits.
    let captured = Captured::default();
    let subscriber = tracing_subscriber::fmt()
        .with_writer(captured.clone())
        .with_ansi(false)
        .with_max_level(tracing::Level::TRACE)
        .finish();
    let guard = tracing::subscriber::set_default(subscriber);

    let result = change_password_keeping(
        &alice,
        "secret123",
        "a-brand-new-passphrase-91",
        None,
        Some("the-callers-session-token"),
    )
    .await;

    drop(guard);

    result.expect("the password change itself must succeed even when revocation cannot");

    let revocation_lines: Vec<String> = captured
        .lines()
        .into_iter()
        .filter(|l| l.to_lowercase().contains("revo"))
        .collect();

    let warnings: Vec<&String> = revocation_lines
        .iter()
        .filter(|l| l.contains("WARN") && l.contains("StatelessTestStore"))
        .collect();
    assert_eq!(
        warnings.len(),
        1,
        "expected exactly one WARN naming the store that cannot revoke; revocation log lines were: {revocation_lines:#?}"
    );
    assert!(
        !revocation_lines.iter().any(|l| l.contains("ERROR")),
        "an unsupported store is a configuration limit, not a failure: {revocation_lines:#?}"
    );

    // The same step, called directly the way an admin reset calls it, reports the
    // limit instead of claiming sessions ended. (Called after the capture above is
    // dropped, so it does not add a second WARN to the line count asserted there.)
    let outcome = umbral_auth::revoke_credentials_after_password_change(
        alice.id,
        None,
        Some("the-callers-session-token"),
        true,
    )
    .await;
    assert_eq!(
        outcome.sessions,
        umbral_auth::RevocationOutcome::Unsupported,
        "a store that cannot revoke must be reported as Unsupported, not as 0 revoked"
    );
    assert_eq!(
        outcome.tokens,
        umbral_auth::RevocationOutcome::Revoked(0),
        "bearer tokens are DB rows, so they are still revoked (here: none exist)"
    );
}
