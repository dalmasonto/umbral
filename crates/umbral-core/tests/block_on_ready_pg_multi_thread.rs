//! gaps8 #42 control: with a Postgres pool configured, a MULTI-thread runtime bridges normally
//! (`block_in_place` hands the thread back to the executor), and a genuine pool timeout there is NOT
//! rewritten: it is not the current-thread stall, so it stays sqlx's `PoolTimedOut`.
//!
//! No Postgres server needed: the "server" is a TCP listener that accepts and never answers, with a short
//! `acquire_timeout`. Own file = own process (the ambient registries are set once).

use std::time::Duration;

use umbral::plugin::{BlockOnReadyError, block_on_ready, block_on_ready_checked};

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn multi_thread_plus_postgres_runs_and_does_not_rewrite_a_real_pool_timeout() {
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

    assert_eq!(block_on_ready(async { 42 }), 42);
    assert_eq!(
        block_on_ready_checked(async { Ok::<_, std::io::Error>(7) }).expect("supported"),
        7
    );

    let err =
        block_on_ready_checked(async { sqlx::query("select 1").execute(&pool).await.map(|_| ()) })
            .expect_err("the server never answers");
    assert!(
        err.downcast_ref::<BlockOnReadyError>().is_none(),
        "a pool timeout on a multi-thread runtime is a real timeout, not the current-thread stall: {err}"
    );
    assert!(
        matches!(
            err.downcast_ref::<sqlx::Error>(),
            Some(sqlx::Error::PoolTimedOut)
        ),
        "it must stay sqlx's PoolTimedOut: {err}"
    );
    drop(listener);
}
