//! umbral internals: ORM, migrations, routing, DB backends, the Plugin trait.
//!
//! Do not depend on this crate directly. Use the `umbral` facade.
//!
//! Status: M0 shipped — Settings, db pool, web re-exports, App builder.

#![allow(clippy::result_large_err)] // rich error enums; boxing every Result would be a wide API change

pub mod api_error;
pub mod app;
pub mod auth_contract;
pub mod backend;
pub mod backup;
pub mod cache;
pub mod check;
pub mod cli;
pub mod codegen;
pub mod cors;
pub mod db;
pub mod errors;
pub mod fixtures;
pub mod forms;
pub(crate) mod hosts;
pub mod inspect;
pub mod middleware;
pub mod validate;
pub use inventory;
// `Settings.extra` publicly stores `toml::Value`, so the crate that names
// the foreign type re-exports it — a consumer constructing or matching an
// extra value (tests, plugin config readers) must not need its own `toml`
// dep pinned to a compatible version.
pub use toml;

pub mod migrate;
pub mod orm;
pub mod pagination;
pub mod plugin;
pub mod ratelimit;
pub mod routes;
pub mod rt;
pub mod settings;
pub mod shutdown;
pub mod signals;
pub mod slash;
pub mod static_files;
pub mod storage;
pub mod templates;
pub mod timeout;
pub mod timezone;
pub mod transfer;
pub mod typegen;
pub mod web;

/// Top-level transaction helper. Sugar for `umbral_core::db::transaction`.
///
/// Exposes `umbral_core::transaction(|tx| async { ... })` at the crate root
/// so the facade re-export becomes `umbral::transaction(...)`.
pub use db::{transaction, transaction_pg, transaction_sqlite};

/// Re-export of `sea_query` for use in macro-generated code.
///
/// The `#[derive(Model)]` macro emits `::umbral::_sea_query::Value` in the
/// `HydrateRelated::write_pending_m2m` body (form-staged M2M junction
/// writes). Routing through this re-export means user crates don't need a
/// direct `sea-query` dep for the generated code to compile.
#[doc(hidden)]
pub use sea_query as _sea_query;

/// Generate a cryptographically random hex token of `num_bytes` bytes (output
/// length `2 * num_bytes`) using the OS CSPRNG (`rand_core::OsRng`). Shared by
/// plugins that mint short-lived opaque tokens (e.g. `umbral-realtime` tickets)
/// without pulling duplicate RNG crates.
pub fn random_token_hex(num_bytes: usize) -> String {
    use rand_core::{OsRng, RngCore};
    use std::fmt::Write as _;
    let mut buf = vec![0u8; num_bytes];
    OsRng.fill_bytes(&mut buf);
    let mut out = String::with_capacity(num_bytes * 2);
    for b in buf {
        let _ = write!(out, "{b:02x}");
    }
    out
}
