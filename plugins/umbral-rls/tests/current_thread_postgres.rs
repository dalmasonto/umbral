//! gaps8 #42: `App::build` with `RlsPlugin` and a Postgres pool on a CURRENT-THREAD tokio runtime.
//!
//! The plugin's `on_ready` is sync, so it bridges its DDL through `block_on_ready_checked`. On a
//! current-thread runtime the DDL cannot complete (the pool's connections are driven by the thread the
//! bridge blocks): it used to sit for sqlx's 30 s acquire timeout and surface as a bare `PoolTimedOut`
//! (`rls_plugin_applies_policies_on_postgres`, `#[tokio::test]` default flavour). The build now fails
//! with a clear error that says what to change.
//!
//! No Postgres server is needed: the "server" is a TCP listener that accepts and never answers, with a
//! short `acquire_timeout`. Own file = own process (the ambient pool registry is set once).

use std::time::{Duration, Instant};

use umbral::BuildError;
use umbral::Settings;
use umbral::prelude::*;
use umbral_rls::{Action, RlsPlugin};

#[tokio::test] // current-thread, the default flavour
async fn a_stalled_rls_boot_on_a_current_thread_runtime_gets_a_clear_error() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("a local port");
    let port = listener.local_addr().expect("addr").port();
    let url = format!("postgres://nobody@127.0.0.1:{port}/none");
    let pool = sqlx::postgres::PgPoolOptions::new()
        .acquire_timeout(Duration::from_secs(1))
        .connect_lazy(&url)
        .expect("a lazy pool never connects");
    let mut settings = Settings::from_env().expect("figment defaults");
    settings.database_url = url.clone();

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
        }
        Err(other) => panic!("expected PluginOnReady, got {other:?}"),
        Ok(_) => panic!("expected the stalled boot to fail"),
    }
    assert!(
        took < Duration::from_secs(10),
        "bounded by the pool's acquire timeout, not 30 s; took {took:?}"
    );
    drop(listener);
}
