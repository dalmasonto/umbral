//! gaps8 #103: `UMBRAL_DB_IDLE_TIMEOUT_SECS=0` and `UMBRAL_DB_MAX_LIFETIME_SECS=0` turn
//! connection recycling OFF.
//!
//! The settings, the docs (`orm/connection-pooling`, `settings-and-env`) and the comments all
//! say `0` (or empty) "disables" the idle timeout and the max lifetime. The settings did turn it
//! into `None`, but the pool builders only called sqlx's setter for `Some`, and sqlx's own
//! defaults are `Some(10 min)` and `Some(30 min)`. So `0` left sqlx's defaults on: the reaper kept
//! running, with the very timeouts the operator had just asked to remove. Found while costing the
//! sqlx idle-counter underflow, whose only workaround is exactly "no reaper"
//! (`sqlx-core-0.8.6/src/pool/inner.rs`, `spawn_maintenance_tasks`).
//!
//! These tests go through the public lazy constructors for BOTH backends, with the settings read
//! from the real environment, and read the options the pool was built with
//! (`Pool::options().get_idle_timeout()` / `get_max_lifetime()`):
//!
//! - the defaults are 10 and 30 minutes, unchanged;
//! - a value is applied as given;
//! - `0` and the empty string turn the knob off, and each knob is independent of the other.
//!
//! Lazy pools never connect, so no database is needed; the Postgres one points at a closed port.

// `figment::Error` is 208 bytes and `Jail::expect_with` dictates the closure's return type, so
// there is nothing here to box; the crate allows the same lint for its own rich error enums.
#![allow(clippy::result_large_err)]

use std::time::Duration;

use figment::Jail;
use umbral_core::db::{connect_postgres_lazy, connect_sqlite_lazy};

type Recycling = Vec<(&'static str, Option<Duration>, Option<Duration>)>;

/// The `(backend, idle_timeout, max_lifetime)` of the pool the framework builds for each backend,
/// with `env` set. Settings are read from the environment because no `App` is built in this
/// binary, which is the same path a pool opened before `App::build()` takes.
fn recycling_under(env: &[(&str, &str)]) -> Recycling {
    let mut out: Recycling = Vec::new();
    Jail::expect_with(|jail| {
        for (key, value) in env {
            jail.set_env(key, value);
        }
        // Constructing a pool spawns its maintenance task, which needs a runtime.
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        runtime.block_on(async {
            let sqlite = connect_sqlite_lazy("sqlite::memory:").expect("sqlite pool");
            let options = sqlite.options();
            out.push((
                "sqlite",
                options.get_idle_timeout(),
                options.get_max_lifetime(),
            ));

            let postgres = connect_postgres_lazy("postgres://user:pass@127.0.0.1:1/db")
                .expect("postgres pool");
            let options = postgres.options();
            out.push((
                "postgres",
                options.get_idle_timeout(),
                options.get_max_lifetime(),
            ));
        });
        Ok(())
    });
    assert_eq!(out.len(), 2, "both backends must be measured");
    out
}

fn secs(n: u64) -> Option<Duration> {
    Some(Duration::from_secs(n))
}

#[test]
fn the_defaults_are_ten_and_thirty_minutes_on_every_backend() {
    for (backend, idle, lifetime) in recycling_under(&[]) {
        assert_eq!(idle, secs(600), "{backend} idle_timeout");
        assert_eq!(lifetime, secs(1800), "{backend} max_lifetime");
    }
}

#[test]
fn a_value_is_applied_as_given_on_every_backend() {
    let env = [
        ("UMBRAL_DB_IDLE_TIMEOUT_SECS", "120"),
        ("UMBRAL_DB_MAX_LIFETIME_SECS", "240"),
    ];
    for (backend, idle, lifetime) in recycling_under(&env) {
        assert_eq!(idle, secs(120), "{backend} idle_timeout");
        assert_eq!(lifetime, secs(240), "{backend} max_lifetime");
    }
}

#[test]
fn zero_turns_both_off_on_every_backend() {
    let env = [
        ("UMBRAL_DB_IDLE_TIMEOUT_SECS", "0"),
        ("UMBRAL_DB_MAX_LIFETIME_SECS", "0"),
    ];
    for (backend, idle, lifetime) in recycling_under(&env) {
        assert_eq!(
            idle, None,
            "{backend}: `0` must reach sqlx as `None`, not leave its 10-minute default on"
        );
        assert_eq!(
            lifetime, None,
            "{backend}: `0` must reach sqlx as `None`, not leave its 30-minute default on"
        );
    }
}

#[test]
fn an_empty_value_turns_that_knob_off_too() {
    let env = [("UMBRAL_DB_IDLE_TIMEOUT_SECS", "")];
    for (backend, idle, lifetime) in recycling_under(&env) {
        assert_eq!(idle, None, "{backend} idle_timeout");
        assert_eq!(
            lifetime,
            secs(1800),
            "{backend}: the other knob is untouched"
        );
    }
}

#[test]
fn each_knob_is_independent_of_the_other() {
    let idle_off = [
        ("UMBRAL_DB_IDLE_TIMEOUT_SECS", "0"),
        ("UMBRAL_DB_MAX_LIFETIME_SECS", "240"),
    ];
    for (backend, idle, lifetime) in recycling_under(&idle_off) {
        assert_eq!(idle, None, "{backend} idle_timeout");
        assert_eq!(lifetime, secs(240), "{backend} max_lifetime");
    }

    let lifetime_off = [
        ("UMBRAL_DB_IDLE_TIMEOUT_SECS", "120"),
        ("UMBRAL_DB_MAX_LIFETIME_SECS", "0"),
    ];
    for (backend, idle, lifetime) in recycling_under(&lifetime_off) {
        assert_eq!(idle, secs(120), "{backend} idle_timeout");
        assert_eq!(lifetime, None, "{backend} max_lifetime");
    }
}
