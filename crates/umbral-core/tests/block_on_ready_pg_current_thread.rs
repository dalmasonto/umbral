//! gaps8 #42: the sync-to-async bridge refuses a CURRENT-THREAD runtime when a Postgres pool is configured.
//!
//! `block_on_ready` moves the future to a second thread and blocks the caller. On a current-thread runtime
//! the caller is the only thread driving a Postgres pool's connections, so the future could never get a
//! connection and used to sit for sqlx's 30 s acquire timeout. It must now say so immediately.
//!
//! A LAZY pool never opens a connection, so no server is needed. Own file = own process: the ambient pool
//! registry is set once. The two controls (multi-thread + Postgres, current-thread + SQLite) live in sibling files.

use std::time::{Duration, Instant};

use umbral::plugin::{BlockOnReadyError, block_on_ready, try_block_on_ready};

fn boot_with_a_lazy_postgres_pool() {
    let url = "postgres://nobody@127.0.0.1:1/none";
    let pool = sqlx::PgPool::connect_lazy(url).expect("a lazy pool never connects");
    let mut settings = umbral::Settings::from_env().expect("settings");
    settings.database_url = url.to_string();
    umbral::App::builder()
        .settings(settings)
        .database("default", pool)
        .build()
        .expect("App::build with no plugins");
}

#[tokio::test] // current-thread, the default flavour
async fn current_thread_plus_postgres_is_refused_immediately_with_a_clear_message() {
    boot_with_a_lazy_postgres_pool();

    let started = Instant::now();
    let err = try_block_on_ready(async { 42 }).expect_err("must refuse");
    assert!(matches!(err, BlockOnReadyError::CurrentThreadWithPostgres));
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "must not wait for a pool timeout"
    );
    let msg = err.to_string();
    assert!(
        msg.contains("multi-thread tokio runtime when a Postgres pool is configured")
            && msg.contains("#[tokio::main]")
            && msg.contains("flavor = \"multi_thread\""),
        "the message must say what to do; got: {msg}"
    );

    // `block_on_ready` keeps its infallible signature and panics with the same message.
    let panic = std::panic::catch_unwind(|| block_on_ready(async { 42 })).expect_err("must panic");
    let text = panic
        .downcast_ref::<String>()
        .cloned()
        .or_else(|| panic.downcast_ref::<&str>().map(|s| (*s).to_string()))
        .unwrap_or_default();
    assert!(text.contains("multi-thread tokio runtime"), "got: {text}");
}
