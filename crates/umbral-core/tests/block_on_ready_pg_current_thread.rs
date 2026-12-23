//! gaps8 #42: on a CURRENT-THREAD runtime with a Postgres pool, the sync-to-async bridge cannot serve a
//! future that USES the pool, and says so clearly instead of surfacing sqlx's bare `PoolTimedOut`.
//!
//! `block_on_ready` moves the future to a second thread and blocks the caller. On a current-thread runtime
//! the caller is the only thread driving the pool's connections, so a pool-using future sits until the
//! acquire timeout. `block_on_ready_checked` maps exactly that failure (a `PoolTimedOut` on a current-thread
//! runtime with a Postgres pool) to `BlockOnReadyError::CurrentThreadWithPostgres`, and touches nothing else:
//! a pool-free future runs, other errors pass through (see also `block_on_ready_pg_pool_free.rs`).
//!
//! No Postgres server is needed. The "server" is a local TCP listener that accepts the connection and never
//! answers, so the pool's acquire can only time out; a short `acquire_timeout` keeps the test fast. One
//! `#[tokio::test]` in this file because the ambient settings/pool registries are set once per process.

use std::time::{Duration, Instant};

use umbral::plugin::{BlockOnReadyError, block_on_ready, block_on_ready_checked};

#[tokio::test] // current-thread, the default flavour
async fn only_a_pool_timeout_on_a_current_thread_runtime_gets_the_clear_error() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("a local port");
    let port = listener.local_addr().expect("addr").port();
    let url = format!("postgres://nobody@127.0.0.1:{port}/none");
    let pool = sqlx::postgres::PgPoolOptions::new()
        .acquire_timeout(Duration::from_secs(1))
        .connect_lazy(&url)
        .expect("a lazy pool never connects");
    let mut settings = umbral::Settings::from_env().expect("settings");
    settings.database_url = url.clone();
    umbral::App::builder()
        .settings(settings)
        .database("default", pool.clone())
        .build()
        .expect("App::build with no plugins");

    // 1. A future that USES the pool and times out: the clear error, with the cause kept.
    let started = Instant::now();
    let err =
        block_on_ready_checked(async { sqlx::query("select 1").execute(&pool).await.map(|_| ()) })
            .expect_err("the pool can never answer on this runtime");
    let took = started.elapsed();
    assert!(
        err.downcast_ref::<BlockOnReadyError>().is_some(),
        "expected the clear error, got a bare one: {err}"
    );
    let msg = err.to_string();
    assert!(
        msg.contains("multi-thread tokio runtime")
            && msg.contains("#[tokio::main]")
            && msg.contains("flavor = \"multi_thread\""),
        "the message must say what to do; got: {msg}"
    );
    assert!(
        msg.contains("timed out"),
        "the original cause is kept: {msg}"
    );
    assert!(
        took < Duration::from_secs(10),
        "bounded by the pool's acquire timeout, not 30 s; took {took:?}"
    );

    // 2. A future that does NOT use the pool runs, through both forms (the case the first F2 version broke).
    assert_eq!(block_on_ready(async { 42 }), 42);
    assert_eq!(
        block_on_ready_checked(async { Ok::<_, std::io::Error>(7) }).expect("pool-free"),
        7
    );

    // 3. Any other error passes through unchanged, as the original error type.
    let other = block_on_ready_checked(async { Err::<(), _>(std::io::Error::other("boom")) })
        .expect_err("boom");
    assert!(other.downcast_ref::<BlockOnReadyError>().is_none());
    assert_eq!(other.to_string(), "boom");
    let not_a_stall = block_on_ready_checked(async { Err::<(), _>(sqlx::Error::RowNotFound) })
        .expect_err("row not found");
    assert!(
        matches!(
            not_a_stall.downcast_ref::<sqlx::Error>(),
            Some(sqlx::Error::RowNotFound)
        ),
        "a sqlx error that is not a pool timeout is untouched: {not_a_stall}"
    );
    drop(listener);
}
