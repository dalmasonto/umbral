//! gaps8 #42: `App::build` with a Postgres pool on a CURRENT-THREAD tokio runtime must fail fast.
//!
//! The plugin's `on_ready` is sync, so it bridges its DDL through `try_block_on_ready`. On a current-thread
//! runtime that bridge blocks the one thread that drives the Postgres pool's connections, so the DDL could
//! never complete: it used to sit for sqlx's 30 s acquire timeout and surface as `PoolTimedOut`
//! (`rls_plugin_applies_policies_on_postgres`, `#[tokio::test]` default flavour). It now returns a clear
//! error immediately.
//!
//! A LAZY pool never opens a connection, so this needs no Postgres server and is not `#[ignore]`d. It lives in
//! its own file (its own process) because the ambient pool registry is set once per process.

use std::time::{Duration, Instant};

use umbral::BuildError;
use umbral::Settings;
use umbral::prelude::*;
use umbral_rls::{Action, RlsPlugin};

#[tokio::test] // current-thread, the default flavour
async fn build_on_a_current_thread_runtime_with_postgres_fails_fast_with_a_clear_error() {
    let url = "postgres://nobody@127.0.0.1:1/none";
    let pool = sqlx::PgPool::connect_lazy(url).expect("a lazy pool never connects");
    let mut settings = Settings::from_env().expect("figment defaults");
    settings.database_url = url.to_string();

    let started = Instant::now();
    let result = App::builder()
        .settings(settings)
        .database("default", pool)
        .plugin(RlsPlugin::new().policy("post", "owner_read", Action::Select, "user_id = 1"))
        .build();
    let took = started.elapsed();

    match result {
        Err(BuildError::PluginOnReady { plugin, source }) => {
            assert_eq!(plugin, "umbral-rls");
            let msg = source.to_string();
            assert!(
                msg.contains("multi-thread tokio runtime") && msg.contains("Postgres"),
                "the error must say what to do; got: {msg}"
            );
            assert!(
                !msg.contains("PoolTimedOut"),
                "must be the clear error, not the pool timeout; got: {msg}"
            );
        }
        Err(other) => panic!("expected PluginOnReady, got {other:?}"),
        Ok(_) => panic!("expected the build to refuse a current-thread runtime with Postgres"),
    }
    assert!(
        took < Duration::from_secs(5),
        "must fail fast, not wait out sqlx's 30 s acquire timeout; took {took:?}"
    );
}
