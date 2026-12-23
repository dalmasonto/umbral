//! gaps8 #42: on a current-thread runtime, an unreachable Postgres server and the pool stall look the same
//! to the bridge, because both end as sqlx's `PoolTimedOut`: sqlx retries a refused connection with backoff
//! until the acquire deadline (30 s by default) and only then reports a timeout. The clear error therefore
//! cannot claim the runtime is the cause; it must say "if the database is reachable ... if it is not, fix the
//! connection", and keep the original error text.
//!
//! A lazy pool to a closed port with a 1 s `acquire_timeout`, so no server is needed and the test is fast.
//! Own file = own process (the ambient pool registry is set once).

use std::time::{Duration, Instant};

use umbral::BuildError;
use umbral::Settings;
use umbral::prelude::*;
use umbral_rls::{Action, RlsPlugin};

#[tokio::test] // current-thread, the default flavour
async fn an_unreachable_server_message_does_not_blame_only_the_runtime() {
    let url = "postgres://nobody@127.0.0.1:1/none";
    let pool = sqlx::postgres::PgPoolOptions::new()
        .acquire_timeout(Duration::from_secs(1))
        .connect_lazy(url)
        .expect("a lazy pool never connects");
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
                msg.contains("If the database is reachable")
                    && msg.contains("If the database is not reachable"),
                "the message must name both causes; got: {msg}"
            );
            assert!(
                msg.contains("timed out"),
                "the original cause is kept: {msg}"
            );
        }
        Err(other) => panic!("expected PluginOnReady, got {other:?}"),
        Ok(_) => panic!("expected the boot to fail: nothing listens on port 1"),
    }
    assert!(
        took < Duration::from_secs(10),
        "bounded by the 1 s acquire timeout; took {took:?}"
    );
}
