//! gaps8 #42 (narrowed): a Postgres pool is configured, the caller is on a CURRENT-THREAD runtime, and the
//! bridged future never touches the pool. That used to work, and must keep working.
//!
//! The first version of the #42 fix refused every `block_on_ready` in this situation up front, which broke
//! working code (an app's own `#[tokio::test]` suites with a plugin that bridges pool-free async work).
//! Only a future that actually *uses* the pool stalls on a current-thread runtime, and only that case gets
//! the clear error (see `block_on_ready_pg_current_thread.rs`).
//!
//! A LAZY pool never opens a connection, so no server is needed. Own file = own process: the ambient pool
//! registry is set once.

use umbral::plugin::block_on_ready;

#[tokio::test] // current-thread, the default flavour
async fn a_pool_free_future_runs_on_a_current_thread_runtime_with_a_postgres_pool() {
    let url = "postgres://nobody@127.0.0.1:1/none";
    let pool = sqlx::PgPool::connect_lazy(url).expect("a lazy pool never connects");
    let mut settings = umbral::Settings::from_env().expect("settings");
    settings.database_url = url.to_string();
    umbral::App::builder()
        .settings(settings)
        .database("default", pool)
        .build()
        .expect("App::build with no plugins");

    // No pool access inside: this is the case the first F2 version broke.
    assert_eq!(block_on_ready(async { 42 }), 42);
    assert_eq!(
        block_on_ready(async { "still works".to_string() }),
        "still works"
    );
}
