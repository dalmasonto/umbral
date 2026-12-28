//! A batteries-included web framework for Rust.
//!
//! `umbral` is the stable surface for users and plugin authors. Code in
//! user crates and third-party plugins should `use umbral::prelude::*;`
//! and never depend on `umbral-core` or `umbral-macros` directly. The
//! visibility rule is set out in `arch.md §2.1`; the contract that plugin
//! authors write against lives in `docs/specs/02-plugin-contract.md`.
//!
//! The internal crate split (`umbral-core`, `umbral-macros`, …) can be
//! refactored freely as long as the names exposed here keep their shape.
//!
//! Surfaces `App`, `Settings`, the ORM & migration engine, the web
//! re-exports, forms, validation, signals, codegen, and `Plugin` traits.

pub mod prelude {
    //! Common imports for handlers, models, and plugin authors.
    //!
    //! `use umbral::prelude::*;` pulls in the items most code reaches for:
    //! the `App` builder, `Settings`, the router-construction surface, the
    //! standard extractors, and the response traits. Power-user items live
    //! on the facade itself rather than in the prelude: for example, the
    //! raw pool accessors are reached as `umbral::db::pool()` so they do
    //! not pollute the prelude with bare names like `pool`.
    //!
    //! **Relation traversal (`post.author()`, `dev.software_groups()`, …).**
    //! The prelude carries the engine type, [`Relation`], because that's a
    //! name a caller writes by hand (a struct field, a function return
    //! type). It does NOT carry the per-model `<M>Relations` trait that
    //! `#[derive(Model)]` generates for each of your models — that trait is
    //! defined in YOUR crate (the derive expands inside your struct's own
    //! module), and a facade crate structurally cannot re-export a trait a
    //! downstream crate hasn't written yet. `#[derive(Model)]` emits
    //! `pub trait <Model>Relations` as a sibling item at the same module
    //! scope as the model struct, so the same `use your_crate::models::*;`
    //! (or whatever glob already brings the model itself into scope) also
    //! brings its relation trait into scope — no separate hand-`use` per
    //! model is needed. Built-in models shipped inside `umbral-core` itself
    //! would be preluded the normal way if any had relation fields; as of
    //! Phase 1 none do (the only hand-rolled fixture model, `Post`, predates
    //! `#[derive(Model)]` and has no relations), so there is nothing else to
    //! re-export here yet.

    pub use crate::db::{DatabaseRouter, RouteContext, TenantKey};
    pub use crate::middleware::Middleware;
    pub use crate::orm::{
        ChoiceField, Choices, F, FColExt, FileField, ForeignKey, ImageField, M2M, Masked,
        Materialized, Model, MultiChoice, New, OneToOne, Q, Relation, ReverseRelations,
    };
    pub use crate::plugin::{AppContext, Plugin, StaticDir};
    pub use crate::routes::Routes;
    // `Valid<T>` + the derive: a request body that is checked in the signature rather
    // than by a helper the handler must remember to call.
    pub use crate::validate::{Valid, Validate};
    // `#[derive(Dto)]`: a response struct that is not a model still belongs in the
    // generated client.
    pub use crate::typegen::Dto;
    // The `Storage` trait so plugin authors can implement a custom
    // file-bytes backend via `use umbral::prelude::*`. The ambient
    // accessors (`storage`/`try_storage`/`set_storage`/`storage_opt`) stay on the
    // `umbral::storage` module — power-user surface, not bare names.
    pub use crate::storage::Storage;
    pub use crate::web::{
        ApiError, Form, Html, IntoResponse, Json, JsonResponse, Path, Query, Router,
        StreamingResponse, delete, get, patch, post, put,
    };
    pub use crate::{App, AppBuilder, Environment, Settings};
    // `models![Product, Order, Customer]` — type-safe shorthand
    // for "the TABLE strings of these models." Brought into the
    // prelude because it pairs with the rest of the model APIs.
    pub use crate::models;
}

/// The `async_trait` attribute macro, re-exported so plugin authors can
/// write `#[umbral::async_trait] impl Middleware for ...` (feature #68)
/// without declaring a direct `async-trait` dependency. The desugared
/// trait is dyn-compatible (`Arc<dyn Middleware>`), which a native
/// `async fn` in a trait is not.
pub use async_trait::async_trait;

/// `umbral::mixin_cols!(Model: Base)` — generate the typed column consts
/// (`Model::CREATED_AT`, …) for a model's `#[umbral(flatten)]`-inherited
/// [`ModelBase`](orm::ModelBase) fields, so they're usable in `filter` /
/// `order_by` just like a model's own field consts. See the ORM
/// "reusable model bases" docs.
pub use umbral_macros::mixin_cols;

/// `#[umbral::model(base = TimeStamped)]` — embed a [`ModelBase`](orm::ModelBase)
/// as REAL, flat fields on a model, so inherited columns read natively
/// (`country.id`, `country.created_at`, never `country.base.id`) — gaps4 #62.
/// One attribute replaces the old `#[umbral(flatten)] #[serde(flatten)]
/// #[sqlx(flatten)]` trio on a nested field (gaps4 #64) AND auto-generates the
/// base's typed column consts, so `Country::CREATED_AT` works with no
/// hand-written `mixin_cols!` line (gaps4 #67).
///
/// Write it ABOVE the `#[derive(Model, …)]` line (attribute macros expand
/// top-to-bottom; this one has to run before the derives see the struct —
/// the same rule as `serde_with::serde_as`). Single base per model for now;
/// use `#[umbral(flatten)]` for multi-base composition. Also re-exported in
/// the prelude as a bare `#[model(base = …)]`.
pub use umbral_macros::model;

/// Resolve a list of `Model` types to their `TABLE` strings.
/// Use anywhere an API takes table names — admin config, model
/// allowlists, anywhere — so a `#[umbral(table = "...")]` rename
/// or a struct rename propagates without chasing string
/// references through downstream config.
///
/// ```rust,ignore
/// use umbral::prelude::*;
/// use ecommerce::models::{Product, Order, Customer};
///
/// let tables: [&str; 3] = models![Product, Order, Customer];
/// // pass `&tables` to any `&[&str]`-accepting API
/// ```
///
/// Each type must implement `umbral::orm::Model` (every
/// `#[derive(Model)]` struct does). Expansion is a plain array
/// literal `[T::TABLE, U::TABLE, ...]` so you can pass it as
/// `&models![...]` to any `&[&str]`-accepting API.
#[macro_export]
macro_rules! models {
    ($($model:ty),+ $(,)?) => {
        [$(<$model as $crate::orm::Model>::TABLE),+]
    };
}

/// Every `#[derive(Model)]` in the CALLING crate, as `Vec<ModelMeta>` —
/// the one-line body for a plugin's `models()` (gaps4 #40):
///
/// ```rust,ignore
/// impl Plugin for EcommercePlugin {
///     fn name(&self) -> &'static str { "ecommerce" }
///     fn models(&self) -> Vec<umbral::migrate::ModelMeta> {
///         umbral::discovered_models!()   // replaces 16 ModelMeta::for_::<T>() lines
///     }
/// }
/// ```
///
/// Discovery is the same link-time slice `AppBuilder::auto_models()` reads,
/// filtered to the calling crate (each derive records its `module_path!()`).
/// It inherits `auto_models()`' caveat: a model in an object file nothing
/// references can be dropped by the linker and would then be missing —
/// which for `models()` means missing from `makemigrations`. In practice a
/// plugin crate's models are referenced by its own routes/handlers; if a
/// table must NEVER silently go missing, keep listing it explicitly.
#[macro_export]
macro_rules! discovered_models {
    () => {
        $crate::migrate::models_registered_in(::core::module_path!())
    };
}

/// Re-export of `serde_json` for use in macro-generated code.
///
/// The `#[derive(Model)]` macro emits `::umbral::_serde_json::from_value`
/// in `HydrateRelated::hydrate_fk` bodies. Routing through this re-export
/// means user crates don't need a direct `serde_json` dep for the generated
/// code to compile (umbral already depends on it).
#[doc(hidden)]
pub use serde_json as _serde_json;

/// Re-export of `serde` for use in macro-generated code.
///
/// `#[derive(Choices)]` emits `serde::Serialize` / `serde::Deserialize`
/// impls (behind `::umbral::_serde::*`) that (de)serialize the enum as its
/// canonical DB string — the SAME value `ChoiceField::as_str` /
/// `#[choices(rename_all = …)]` produce — so serde stays single-sourced with
/// the stored/validated vocabulary. Routing through this re-export means user
/// crates don't need their own direct `serde` dep for the generated code to
/// compile.
#[doc(hidden)]
pub use serde as _serde;

/// Re-export of `sea_query` for use in macro-generated code.
///
/// The `#[derive(Model)]` macro emits `::umbral::_sea_query::Value` in the
/// `write_pending_m2m` body (form-staged M2M junction writes). Routing
/// through this re-export means user crates don't need a direct
/// `sea-query` dep for the generated code to compile.
#[doc(hidden)]
pub use umbral_core::_sea_query;

/// Re-export of `sqlx` for use in macro-generated code.
///
/// `#[derive(Choices)]` emits `sqlx::Type` / `Encode` / `Decode` impls
/// behind `::umbral::_sqlx::*`, so user crates don't need their own
/// direct `sqlx` dependency for the generated code to compile.
#[doc(hidden)]
pub use sqlx as _sqlx;

/// Re-export of `sqlx`, as a first-class (not `#[doc(hidden)]`) power-user
/// surface — gaps4 #65.
///
/// Reach `umbral::sqlx::SqlitePool`, `umbral::sqlx::PgPool`, `umbral::sqlx::Row`,
/// `umbral::sqlx::Error`, and friends through here so a plugin that only needs
/// *types* — a function signature naming a pool, matching on a driver error —
/// never has to declare its own `sqlx` dependency (with its own version, its
/// own feature flags to keep in sync) just to spell the type. One crate names
/// the version; every consumer of this re-export shares whatever that
/// resolves to.
///
/// **This does NOT extend to `#[derive(sqlx::FromRow)]`.** That's a hard
/// Rust/proc-macro limitation, not an oversight: sqlx's derive expands to
/// code that hardcodes absolute `::sqlx::...` paths (`FromRow`, `Decode`,
/// `Type`, …), and — unlike serde's `#[serde(crate = "...")]` — sqlx has no
/// escape hatch to point those paths somewhere else. `::sqlx::` only
/// resolves when the *deriving crate itself* has `sqlx` as a real, direct
/// Cargo dependency; writing `#[derive(umbral::sqlx::FromRow)]` in a crate
/// with no such dependency fails with "cannot find `sqlx` in the crate
/// root," even though the derive macro itself was found and ran (confirmed
/// empirically while building this fix — see gaps4 #65's closing note for
/// the repro). A `use umbral::sqlx;` import doesn't help either: the
/// generated code's paths are `::`-absolute (crate-root/extern-prelude
/// lookups), which a local `use` binding can't satisfy.
///
/// So the real prevention for a `FromRow`-deriving struct is narrower than
/// "never name a version": the deriving crate still needs a direct `sqlx`
/// dependency, but that dependency's *version* should track the one
/// `umbral-core` itself pins (see that crate's `Cargo.toml` for the current
/// value). `umbral startproject` / `umbral startplugin` generate exactly
/// that — a pinned `sqlx = "..."` line matching umbral-core's, with a
/// comment pointing back here. `umbral doctor` (gaps4 #65c) is the safety
/// net for when that pin drifts anyway (a hand-edit, a third-party base
/// crate): it scans `Cargo.lock` for more than one resolved `sqlx` (or
/// `serde`/`chrono`) version and prints a plain-English diagnosis instead of
/// leaving the trait-bound error to speak for itself.
///
/// A genuine structural fix for the derive case — one where a member crate
/// truly cannot specify its own `sqlx` version — needs a Cargo workspace
/// with `[workspace.dependencies]` (`sqlx.workspace = true` in every
/// member); that's a larger scaffold change tracked separately from this
/// re-export.
pub use sqlx;

pub use umbral_core::app::{App, AppBuilder, BuildError, FkEdge};
pub use umbral_core::random_token_hex;
pub use umbral_core::settings::{Environment, Settings};

/// A boxed-error `Result` alias short enough to write as a `main` return
/// type (gaps4 #60): `-> umbral::Result` instead of
/// `-> Result<(), Box<dyn std::error::Error + Send + Sync>>`.
///
/// Pairs with [`main`] — `#[umbral::main] async fn main() -> umbral::Result
/// { ... }` is the short form of the hand-written
/// `#[tokio::main] async fn main() -> Result<(), Box<dyn
/// std::error::Error + Send + Sync>>` every example wrote before. `T`
/// defaults to `()`; write `umbral::Result<SomeType>` anywhere else a
/// function wants the same "any `Send + Sync + 'static` error" story.
///
/// Not in the prelude on purpose: a bare `Result` re-export would shadow
/// `std::result::Result` for every file that does `use
/// umbral::prelude::*;`, silently breaking every handler that returns a
/// plain two-parameter `Result<T, E>`. Reach for it by its full path,
/// `umbral::Result`.
pub use umbral_core::rt::Result;

/// The `#[umbral::main]` attribute macro (gaps4 #60) — see its doc
/// comment (in `umbral-macros`, re-exported here) for the accepted
/// shapes and how it reaches tokio without the calling crate needing a
/// direct `tokio` dependency.
pub use umbral_macros::main;

/// Runtime bootstrap `#[umbral::main]` expands to. `#[doc(hidden)]`: an
/// implementation detail of the macro, not a surface users call by hand
/// — call sites should apply `#[umbral::main]` to their `async fn main`
/// instead of calling `block_on_main` directly.
#[doc(hidden)]
pub mod __rt {
    pub use umbral_core::rt::block_on_main;
}

/// The authentication identity contract (gaps2 #76).
///
/// [`Identity`] and [`Authentication`] live in `umbral-core` so that
/// `umbral-auth` and `umbral-rest` both depend *inward* on core.
/// Re-exported here so plugin authors and app code reach them via
/// `umbral::auth::Identity` / `umbral::auth::Authentication`, and so
/// `umbral-auth` can drop its `umbral-rest` dependency entirely.
pub mod auth {
    pub use umbral_core::auth_contract::{
        Authentication, ChainAuthentication, FnAuthentication, Identity, IdentityPkError,
        NoAuthentication, default_authentication, parse_basic_credentials, request_memo,
        set_default_authentication,
    };
}

/// CORS configuration for [`AppBuilder::cors`]. See
/// [`umbral_core::cors`] for the full surface.
pub mod cors {
    pub use umbral_core::cors::CorsConfig;
}

/// Ambient, object-safe tagged-cache contract (feature: media access). The
/// contract lives in `umbral-core` so plugins can consume it without
/// depending on `umbral-cache`, which implements and registers it.
pub mod cache {
    pub use umbral_core::cache::{TaggedCache, ambient_tagged_cache, set_ambient_tagged_cache};
}

/// Feature #74 — per-model JSON fixture load / dump for tests
/// and dev seeding. Plain JSON arrays of row objects; hand-
/// editable, diff-friendly. See [`umbral_core::fixtures`] for the
/// full API surface.
pub mod fixtures {
    pub use umbral_core::fixtures::{FixtureError, dump_fixture, load_fixture};
}

/// Gap 106: IANA timezone-aware datetime marshalling.
///
/// Re-exports the helpers the admin form layer uses to render
/// stored UTC values as wall-clock local time, and to interpret
/// naive form inputs in the configured project tz. The active tz
/// comes from [`Settings::time_zone`]; `None` falls back to UTC
/// (the historical behaviour).
pub mod timezone {
    pub use umbral_core::timezone::{
        LocalTimeError, active_tz, naive_local_to_utc, naive_local_to_utc_checked, tz_or_utc,
        utc_to_naive_local,
    };
}

/// gaps3 #38: TypeScript types generated from the model registry.
///
/// Power-user surface, not in the prelude — most apps reach this through the
/// `umbral typegen` CLI subcommand rather than by calling it. [`typescript`]
/// reads the live registry; [`typescript_for`] is the pure function behind it.
pub mod typegen {
    pub use umbral_core::typegen::{
        DtoField, DtoMeta, registered_dtos, ts_base_type, ts_field_type, ts_field_type_inline,
        ts_interface_open, ts_m2m_type, typescript, typescript_for, typescript_for_dtos,
        typescript_for_with_optional, typescript_resolving,
    };

    /// The `#[derive(Dto)]` proc macro — put a hand-shaped response struct into the
    /// generated TypeScript client (gaps3 #29 item 5).
    pub use umbral_macros::Dto;
}

/// Kikosi #5 — graceful-shutdown drain coordination.
///
/// [`is_draining`] is what a readiness probe reads to report 503 the moment a
/// shutdown signal arrives (see `AppBuilder::shutdown_drain`); [`begin_drain`]
/// lets an app driving its own shutdown flip the flag itself.
pub mod shutdown {
    pub use umbral_core::shutdown::{begin_drain, is_draining};
}

/// Settings accessors — `get()` returns the live `Settings` published
/// at `App::build` time. Used by plugin code that needs to branch on
/// `environment` / `bind_addr` etc. (e.g. umbral-email checking whether
/// to warn about console-backend usage in prod).
///
/// `get_opt()` is the non-panicking variant; returns `None` when
/// `App::build()` has not been called yet. Useful in plugin helpers that
/// run at route-build time (before boot) and need to check the environment
/// without forcing the app to be fully initialised.
pub mod settings {
    pub use umbral_core::settings::{client_ip, get, get_opt, redact_url_userinfo};
}

pub mod db {
    //! Database pool accessors and transaction helpers.
    //!
    //! `connect` opens a new pool dispatched on the URL scheme,
    //! returning a [`DbPool`] enum (sqlite or postgres). For callers
    //! that want a typed sqlite pool directly, use [`connect_sqlite`].
    //!
    //! `pool` / `pool_for` keep returning [`sqlx::SqlitePool`]
    //! through Phase 1 of the Postgres rollout so existing plugin
    //! code continues to compile unchanged. The dispatched
    //! versions ([`pool_dispatched`] and [`pool_for_dispatched`])
    //! hand back a `&DbPool` for code that's ready to branch on the
    //! backend.
    //!
    //! ## Transactions
    //!
    //! Use [`transaction`] to run a multi-statement business operation
    //! that commits on `Ok` and rolls back on `Err`:
    //!
    //! ```rust,ignore
    //! use umbral::db::transaction;
    //!
    //! let order = transaction(|tx| Box::pin(async move {
    //!     let o = Order::objects().on_tx(tx).create(new_order).await?;
    //!     Stock::objects()
    //!         .on_tx(tx)
    //!         .filter(stock::SKU.eq(sku))
    //!         .update_values(delta)
    //!         .await?;
    //!     Ok::<_, MyError>(o)
    //! })).await?;
    //! ```

    pub use umbral_core::db::route_context::scope as route_context_scope;
    pub use umbral_core::db::router::install_router_from_plugin;
    pub use umbral_core::db::{
        Alias, DatabaseRouter, DbExtension, DbPool, DefaultRouter, PoolStats, RouteContext,
        RouteOp, Schema, TenantKey, Transaction, TxFuture, begin, begin_for, begin_pg,
        begin_sqlite, close, connect, connect_sqlite, ping, pool, pool_alias_registered,
        pool_dispatched, pool_for, pool_for_dispatched, refresh_view, register_tenant_pool,
        registered_aliases, route_context, router, transaction, transaction_on, transaction_pg,
        transaction_sqlite,
    };

    /// The bound-parameter value type for [`crate::orm`]'s `raw_with` escape
    /// hatch (gaps4 #24). `Value::from(x)` accepts any bindable scalar, so a
    /// hand-written `raw_with("… WHERE x = ?", vec![Value::from(x)])` binds its
    /// inputs instead of concatenating them.
    pub mod query {
        pub use umbral_core::_sea_query::Value;
    }
}

/// Run an async closure inside a database transaction against the ambient pool.
///
/// Sugar for `umbral::db::transaction(...)`. See that function for full docs.
///
/// ```rust,ignore
/// let order = umbral::transaction(|tx| Box::pin(async move {
///     let o = Order::objects().on_tx(tx).create(new_order).await?;
///     Stock::objects().on_tx(tx).filter(...).update_values(...).await?;
///     Ok::<_, MyError>(o)
/// })).await?;
/// ```
pub use umbral_core::db::{transaction, transaction_pg, transaction_sqlite};

pub mod backend {
    //! The database backend abstraction (M4).
    //!
    //! `active()` returns the backend that `App::build()` matched
    //! against `settings.database_url`. Plugin code consults this when
    //! it needs to gate Postgres-only behaviour or render dialect-aware
    //! SQL. See `docs/specs/05-backends-and-system-check.md`.

    pub use umbral_core::backend::{
        BackendDetectError, BackendFeature, DatabaseBackend, PostgresBackend, SqliteBackend,
        active, detect,
    };
}

pub mod check {
    //! The boot-time system check framework (M4).
    //!
    //! Plugins return their own checks from `Plugin::system_checks()`
    //! (M7); the framework's built-in checks live in `umbral-core` and
    //! get walked alongside in phase 4 of `App::build()`.

    pub use umbral_core::check::{
        CheckContext, CheckLocation, Severity, SystemCheck, SystemCheckFinding, framework_checks,
        run_all,
    };
}

/// Re-export so `#[derive(Model)]`'s self-registration (gaps3 #46) resolves
/// without the app adding an `inventory` dependency of its own.
pub use umbral_core::inventory;

/// Re-export of `toml` — `Settings.extra` publicly stores `toml::Value`
/// (the flattened catch-all for `UMBRAL_*` env vars and `umbral.toml`
/// keys), so consumers that construct or match those values reach the
/// exact same crate version here instead of pinning their own.
pub use umbral_core::toml;

/// Per-field clean / validate hooks (features #83).
pub mod cleaners {
    pub use umbral_core::orm::cleaners::{Cleaner, clear_for_tests, register_cleaner};
}

pub mod transfer {
    //! The data-transfer engine: a resumable, PK-preserving, streaming row copy
    //! between two umbral databases (env1 -> env2). See
    //! `docs/decisions/2026-08-16-data-transfer-engine.md`.

    pub use umbral_core::transfer::{
        CustomMap, TransferError, TransferMap, TransferOptions, TransferReport, fk_topo_levels,
        fk_topo_order, fk_topo_plan, transfer,
    };
}

pub mod migrate {
    //! The migration engine (M5).
    //!
    //! Implements the declare → migrate → change → migrate loop. Users
    //! register models with `App::builder().model::<T>()`; `make`
    //! generates a JSON migration file from the diff against the
    //! latest snapshot; `run` applies pending migrations against the
    //! ambient pool inside one transaction per file.

    pub use umbral_core::migrate::{
        ALLOW_DESTRUCTIVE_ENV, APP_PLUGIN_NAME, ClassifiedOp, Column, CreateTableParts,
        DriftReport, M2MRelation, MIGRATIONS_DIR, MigrateError, MigrationEntry, MigrationFile,
        MigrationRef, MigrationStatus, ModelMeta, ModelRegistration, OpSafety, Operation, Snapshot,
        SquashOutcome, check_pending_safety, check_pending_safety_in, classify_file_safety,
        classify_operation, column_supported_on, create_tables_for_tests,
        create_tables_for_tests_on, detect_all_drift, detect_drift, diff, drift_report,
        drift_report_in, fake_apply, fake_apply_in, fake_initial, fake_initial_in,
        fk_effective_type, is_initialised, link_registered_models, make, make_empty, make_empty_in,
        make_in, migrate_apps_into_pool, migrate_apps_into_pool_in, model_alias,
        model_meta_for_table, models_for_plugin, models_registered_in, pk_meta_for_table,
        plugin_info, plugin_order, plugin_order_opt, plugin_title, record_applied,
        registered_api_endpoints, registered_models, registered_models_opt, registered_plugins,
        render_column_sql, render_column_type_sql, render_create_table_parts_for,
        render_operation_for, run, run_checked, run_checked_in, run_for_schema, run_for_schema_in,
        run_in, run_shared, run_shared_in, show, show_in, squash_in, table_alias,
        table_is_internal,
    };
}

pub mod routes {
    //! Route registry — snapshot of every declared URL path the
    //! framework knows about, grouped by plugin.
    //!
    //! Populated at `App::build()` time from the user binary's
    //! `Routes` (via `AppBuilder::routes`) plus each plugin's
    //! `Plugin::route_paths()` contribution. Read by
    //! the dev-mode default 404 page to surface the route list when a
    //! request misses every match.

    pub use umbral_core::routes::{
        RouteRegistry, RouteSpec, Routes, get, init, init_openapi, init_openapi_spec_url,
        registered_openapi_paths, registered_openapi_spec_url,
    };
}

pub mod plugin {
    //! The Plugin trait (M7), umbral's extension mechanism.
    //!
    //! Auth, sessions, admin, tasks, REST, and OpenAPI are all
    //! plugins; so is every third-party crate that ships models,
    //! routes, or commands. The trait is also re-exported from the
    //! prelude so `use umbral::prelude::*;` brings it in.

    pub use umbral_core::plugin::{
        ApiEndpoint, AppContext, BlockOnReadyError, Plugin, PluginCommandInfo, PluginError,
        PluginInfo, StaticDir, StaticFile, block_on_ready, block_on_ready_checked, default_title,
    };
}

pub mod middleware {
    //! Framework request/response middleware (feature #68).
    //!
    //! Implement [`Middleware`]'s `before_request` / `after_response`
    //! hooks for the common "look at every request / response" case;
    //! register it with `AppBuilder::middleware` or contribute it from a
    //! plugin via `Plugin::middleware`. The trait is also re-exported
    //! from the prelude. [`MiddlewareStack`] is the collected, ordered
    //! set `App::build` installs as one axum layer.
    //!
    //! [`MiddlewareRegistry`] is the introspection snapshot (task #323):
    //! which typed middleware is active, grouped by the plugin that
    //! contributed it and replayable in effective chain order via
    //! [`MiddlewareRegistry::effective_order`]. Read it with [`get`] after
    //! `App::build`. It is the middleware analog of [`crate::routes`]; like
    //! that registry, raw `wrap_router` layers are opaque and not enumerable.
    //! Power-user surface — not re-exported from the prelude.

    pub use umbral_core::middleware::{
        Middleware, MiddlewareRegistry, MiddlewareSource, MiddlewareSpec, MiddlewareStack,
        SyncAfter, SyncBefore, get, init,
    };
}

pub mod static_files {
    //! The unified static-asset pipeline's request → file resolution.
    //!
    //! Plugins contribute on-disk source dirs via
    //! [`Plugin::static_dirs`](crate::plugin::Plugin::static_dirs); the
    //! framework mounts one handler at `settings.static_url` that serves
    //! `/static/<namespace>/<rest>` live-from-source in dev and from
    //! `settings.static_root` in prod.
    //!
    //! Power-user surface — most code never names these types directly.
    //! [`serve_file`] is the framework's single file-serving function
    //! (Content-Type, ETag, range, conditional requests via
    //! `tower_http::ServeFile`); a plugin that needs to serve a file off
    //! disk should route through it rather than hand-rolling MIME / range
    //! handling. [`resolve_under_root`] is the path-traversal-safe
    //! resolver behind the handler.

    pub use umbral_core::static_files::{
        CollectError, CollectSummary, CollectedNamespace, LocalStorage, MANIFEST_FILENAME,
        MissingSourceDir, PublishedStatic, StaticContribution, StaticError, StaticHandlerState,
        StaticNamespaceCollision, StaticRegistry, StaticStorage, collect_into, collect_into_with,
        collect_static, content_hash, hashed_name, load_manifest, manifest_loaded, manifest_lookup,
        publish_static, published_static, resolve_under_root, serve_file, static_handler,
    };
}

pub mod storage {
    //! The file-bytes storage backend and its ambient registry.
    //!
    //! [`Storage`] is the backend-agnostic seam for file uploads — the
    //! file counterpart to the DB pool. The filesystem impl (`FsStorage`)
    //! ships in the `umbral-storage` plugin, which registers it as the
    //! ambient default in `on_ready`; future `FileField` / `ImageField`
    //! and the admin resolve uploads through [`storage`] without naming
    //! a backend.
    //!
    //! Plugin authors implementing a custom backend get the [`Storage`]
    //! trait from the prelude (`use umbral::prelude::*`). The ambient
    //! accessors ([`storage`], [`try_storage`], [`storage_opt`], [`set_storage`]) are
    //! power-user surface, reached as `umbral::storage::storage()` so they
    //! don't pollute the prelude with bare names.

    pub use umbral_core::storage::{
        ByteStream, DEFAULT, STATICFILES, Storage, StorageError, StoredFile, cap_stream, check_key,
        is_cap_exceeded, set_storage, set_storage_named, storage, storage_named, storage_opt,
        storage_opt_named, try_storage, try_storage_named,
    };

    /// Re-export of `async-trait` so a plugin author implementing
    /// [`Storage`] (an `#[async_trait]` trait) can annotate the impl as
    /// `#[umbral::storage::async_trait]` without adding a direct
    /// `async-trait` dependency to their crate. Mirrors
    /// `umbral::forms::async_trait`.
    pub use umbral_core::storage::async_trait_reexport as async_trait;
}

pub mod cli {
    //! Plugin-contributed CLI subcommands.
    //!
    //! Plugins implement [`PluginCommand`] and return values from
    //! `Plugin::commands()`; the user's binary calls [`dispatch`] with
    //! the App's plugin list to route args to the right handler. See
    //! `docs/specs/02-plugin-contract.md` and `umbral-core::cli` for
    //! the full design.
    //!
    //! ```ignore
    //! use umbral::cli::dispatch;
    //!
    //! #[tokio::main]
    //! async fn main() {
    //!     let app = umbral::App::builder()
    //!         .plugin(my_plugin::MyPlugin)
    //!         .build()
    //!         .unwrap();
    //!     dispatch(app.plugins(), std::env::args_os()).await.unwrap();
    //! }
    //! ```

    //! A project's *own* command (one that belongs to the binary, not to
    //! any plugin) skips the plugin dance entirely: implement
    //! [`PluginCommand`], hand it to `App::builder().command(...)`, and
    //! `dispatch` routes to it. `umbral startcommand` scaffolds exactly
    //! that.

    pub use umbral_core::cli::{
        CliError, DispatchOutcome, PluginCommand, command_catalog,
        command_catalog_with_app_commands, dispatch, dispatch_with_app_commands, render_help,
    };

    /// Re-export of `clap` — the crate [`PluginCommand`] names in its own
    /// signature (`fn command(&self) -> clap::Command`).
    ///
    /// Implement the trait against *this* clap and you cannot land on a
    /// different major version than the dispatcher that parses your args.
    /// Nothing else in the facade pulls clap in, so a project that writes no
    /// commands never sees it.
    pub use umbral_core::cli::clap;
}

pub mod codegen {
    //! Scaffolding primitives for commands that generate code.
    //!
    //! A plugin can ship a generator (`umbral-rest` ships `startpermission`,
    //! `startauthentication`, `startpagination`, `startthrottle`) without
    //! reaching for `umbral-cli` — which it couldn't anyway, since
    //! dependencies point inward. Resolve "root or which plugin?", write files
    //! that never overwrite, and make the two edits a generator is allowed to
    //! make to a file it doesn't own: declare a module, and insert before a
    //! marker comment.
    //!
    //! See `umbral_core::codegen` for the design notes.

    pub use umbral_core::codegen::{
        CodegenError, ResolvedTarget, Scaffolded, Target, declare_module, discover_plugins,
        ensure_dependency, insert_before_marker, insert_before_marker_once, insert_line_after,
        insert_line_before, pascal_case_from_ident, pascal_case_from_table, prompt, resolve_target,
        to_snake_case, validate_ident, write_new_file,
    };
}

pub mod forms {
    //! Form parsing, validation, and HTML rendering.
    //!
    //! Two layers:
    //!
    //! - **Primitives**: `Field`, `Validator` impls (`Required`,
    //!   `MinLength`, `MaxLength`, `EmailFormat`), `ValidationErrors`.
    //!   Build forms by hand when the macro doesn't fit.
    //! - **`#[derive(Form)]`**: lowers a struct + per-field
    //!   `#[form(min_length = N, email, password, optional, ...)]`
    //!   attrs into an `impl Form` that validates a `HashMap` into
    //!   the typed struct and renders the HTML.

    pub use umbral_core::forms::{
        EmailFormat, Field, Form, FormErrors, FormValidate, InputKind, MaxLength, MinLength,
        PkKind, Required, ValidationErrors, Validator,
    };

    /// Re-export of `async-trait` so the `#[derive(Form)]` macro can
    /// name `::umbral::forms::async_trait` on the `impl FormValidate`
    /// it emits — the trait is `#[async_trait]`, so its impls must be
    /// too. `#[doc(hidden)]`: an implementation detail of the derive,
    /// not a surface users call directly.
    #[doc(hidden)]
    pub use umbral_core::forms::async_trait_reexport as async_trait;

    /// The `#[derive(Form)]` proc-macro. Shares the `Form` name with
    /// the extractor struct — Rust's type and macro namespaces are
    /// separate so both ride in on one import. The derive emits
    /// `impl FormValidate for <Struct>`; the `Form<T>` extractor
    /// then calls into that impl via `FromRequest`.
    pub use umbral_macros::Form;
}

pub mod validate {
    //! Request-body validation for DTOs that are not models (gaps3 #29 item 4).
    //!
    //! `#[derive(Validate)]` uses the SAME field attributes as `#[derive(Model)]` —
    //! `trim`, `lowercase`, `min_length`, `max_length`, `email`, `url`, `slug`,
    //! `choices`, `min`, `max` — and `email`/`url`/`slug` call the very same validator
    //! the ORM's write path calls. Two definitions of "a valid email" is how an API
    //! ends up accepting a value its own database rejects.
    //!
    //! `Valid<T>` is an extractor, so the check lives in the handler's signature: a
    //! handler that forgot to validate does not compile into existence.
    //!
    //! ```ignore
    //! #[derive(serde::Deserialize, Validate)]
    //! struct CreateGoal {
    //!     #[umbral(trim, min_length = 1, max_length = 80)]
    //!     scorer: String,
    //!     #[umbral(choices = ["home", "away"])]
    //!     side: String,
    //! }
    //!
    //! async fn create_goal(Valid(body): Valid<CreateGoal>) -> impl IntoResponse { ... }
    //! ```
    pub use umbral_core::validate::{
        Valid, ValidRejection, Validate, ValidationErrors, check_choices, check_max,
        check_max_length, check_min, check_min_length, check_text_format,
    };

    /// The ORM's own email / url / slug validator — the single definition that BOTH a
    /// `#[umbral(email)]` DTO field and a `#[umbral(email)]` model field are checked
    /// against. Re-exported so the shared rule is nameable, and so nobody is tempted to
    /// write a second one.
    pub use umbral_core::orm::validators::validate_text_format;

    /// The `#[derive(Validate)]` proc macro. Shares its name with the trait — Rust's
    /// type and macro namespaces are separate, so one import brings both.
    pub use umbral_macros::Validate;
}

pub mod backup {
    //! Dump every registered model's rows to JSON; load them back.
    //!
    //! The `dump` / `load` pair is the upgrade-safety net: a user
    //! preparing for a breaking framework change runs `dumpdata`,
    //! migrates the schema (or the framework version), then runs
    //! `loaddata` to put their rows back. The receiving schema has
    //! to already exist — `loaddata` doesn't run migrations.
    //!
    //! `umbral-cli dumpdata --output backup.json` and `umbral-cli
    //! loaddata backup.json` are the CLI entry points.

    pub use umbral_core::backup::{
        BackupError, Dump, LoadReport, ModelDump, dump, dump_to_path, load, load_from_path,
    };
}

pub mod templates {
    //! Server-side HTML rendering via minijinja.
    //!
    //! Templates live under a project-level `templates/` directory
    //! (configurable on the builder via `AppBuilder::templates_dir`).
    //! Render with `umbral::templates::render(name, &ctx)`; the engine
    //! is published into a process-wide ambient handle by
    //! `App::build()`, same pattern as the DB pool.
    //!
    //! `minijinja::context!` is the most ergonomic context builder —
    //! it's re-exported here so a user crate doesn't need to depend on
    //! minijinja directly.

    //! Plugins add custom tags/filters by returning
    //! [`TemplateRegistrar`]s from `Plugin::template_registrars`; each is
    //! a closure over the minijinja [`Environment`] (re-exported here so a
    //! plugin crate doesn't depend on minijinja directly).

    pub use minijinja::{Environment, Value, context};
    #[doc(hidden)]
    pub use umbral_core::templates::render_str;
    pub use umbral_core::templates::{
        CURRENT_CSRF, CURRENT_USER, LazyUser, TemplateError, TemplateRegistrar, current_csrf,
        highlight_css, merge_ambient_context, merge_ambient_value, render, resolve_static_url,
        safe_url, with_current_csrf, with_current_user, with_current_user_lazy,
    };
}

pub mod pagination {
    //! Template-rendered list-view pagination.
    //!
    //! A [`Paginator`] counts a [`QuerySet`](crate::orm::QuerySet) once and
    //! slices it into fixed-size [`Page`]s for server-rendered (Jinja) list
    //! views — distinct from REST's JSON pagination. No plugin to register:
    //! `Paginator::new(Post::objects().order_by(..), 10).page(n).await?`,
    //! then pass `page.context()` into a template that `{% include %}`s the
    //! bundled `_pagination.html` partial. The `{{ querystring_with(..) }}`
    //! template global (registered by the core engine) rebuilds the
    //! querystring so a `?sort=` filter survives every `?page=N` link.

    pub use umbral_core::pagination::{
        Page, PageContext, PageError, PageItem, PageItemContext, PaginationError, Paginator,
        querystring_with,
    };
}

pub mod ratelimit {
    //! In-memory sliding-window rate limiter — the primitive behind
    //! umbral-rest's API throttles ([`umbral_rest::throttle`]).
    //!
    //! Not a plugin: a [`RateLimiter`] is a standalone keyed counter a
    //! throttle (or any caller) wraps. Build a [`Rate`] from a rate
    //! string (`Rate::parse("100/hour")`) and ask `limiter.check(key)` for
    //! a [`RateDecision`]. See `umbral-core`'s `ratelimit` module for the
    //! window semantics and the single-process / multi-instance caveats.

    pub use umbral_core::ratelimit::{Rate, RateDecision, RateLimiter};
}

pub mod signals {
    //! In-process signal registry.
    //!
    //! The generic name-keyed pub/sub that the ORM write paths call
    //! automatically for per-row lifecycle events. Use
    //! `umbral_signals::on_model::<M>()` from the `umbral-signals` plugin
    //! for the typed per-model API; reach `umbral::signals::subscribe`
    //! directly only for application-defined (non-model-tied) signals.

    pub use umbral_core::signals::{
        clear_for_tests, current_actor, emit, emit_post_delete, emit_post_delete_by_table,
        emit_post_save, emit_post_save_by_table, emit_txn, has_txn_subscribers, subscribe,
        subscribe_async, subscribe_txn, with_actor,
    };
}

pub mod inspect {
    //! `inspectdb` (M6): introspect an existing database into umbral
    //! models that drop straight into the M5 migration loop.
    //!
    //! M6 v1 ships SQLite introspection and a flat output (one
    //! `models.rs` plus `migrations/app/0001_initial.json`). The
    //! plugin-crate output, Postgres backend, FK / index detection,
    //! and the `--strip-prefix` / `--ignore-builtin` flags are
    //! deferred per `docs/specs/07-inspectdb.md`.

    pub use umbral_core::inspect::{
        Framework, INITIAL_MIGRATION_ID, INSPECTED_PLUGIN_NAME, InspectError, InspectOptions,
        InspectReport, IntrospectedColumn, IntrospectedSchema, IntrospectedTable,
        apply_recovered_conventions, inspectdb, introspect_pool, introspect_pool_pg,
        render_initial_migration, render_models, render_models_with, write_outputs,
    };
}

pub mod web {
    //! The web layer: router, extractors, and response types.
    //!
    //! Re-exports `umbral-core`'s web surface (currently a curated slice of
    //! axum). Later milestones will add umbral-specific wrappers without
    //! changing the names here.

    pub use umbral_core::api_error::ApiError;
    pub use umbral_core::slash::SlashRedirect;
    pub use umbral_core::web::multipart::{
        FilePart, MultipartError, MultipartForm, MultipartUploadError, is_multipart,
        parse_and_store_multipart, parse_multipart,
    };
    pub use umbral_core::web::*;
}

pub mod orm {
    //! The ORM: model trait, querysets, column types, and the `Model`
    //! derive.
    //!
    //! At M2 the trait `Model` is implemented by hand on user types; at
    //! M3 the same impl is generated by `#[derive(Model)]`. The QuerySet
    //! is generic over `T: Model`, so plugin authors and users get the
    //! full query API by implementing one trait, by hand or via derive.

    pub use umbral_core::orm::write::{SaveError, WriteError, slugify};
    // Macro-emitted diagnosability hook: `#[derive(Model)]`'s hydration arms
    // call `::umbral::orm::__hydrate_failed(..)` when a decoded related row
    // fails to deserialize, so the failure is a warning instead of a silent
    // drop. Not for direct use.
    #[doc(hidden)]
    pub use umbral_core::orm::__hydrate_failed;
    #[cfg(feature = "bench-support")]
    #[doc(hidden)]
    pub use umbral_core::orm::{
        __bench_decode_row_json, __bench_fetch_raw, __bench_fetch_related_as_json,
    };
    pub use umbral_core::orm::{
        __fetch_typed_by_pk, __typed_prefetch_count, Aggregate, AggregateKind, ArrayElement,
        ChoiceField, Cmp, CsvImportReport, DEFAULT_UNBOUNDED_FETCH_WARN_THRESHOLD, DecimalSpec,
        DirectJsonPage, DynError, DynQuerySet, Email, F, FColExt, FExpr, FieldSpec, FileField,
        FkAction, ForeignKey, GeometryKind, GeometrySpec, GetError, HydrateRelated, ImageField,
        InsertedPk, JoinKind, M2M, M2MRelationSpec, Manager, MaskError, MaskKeyring, Masked,
        Materialized, MaterializedSpec, Model, ModelBase, MultiChoice, OneToOne,
        OneToOneRelationSpec, Post, Predicate, PrefetchMapQuery, Prefetched, PrimaryKey, Q,
        QuerySet, QuerySetTx, Relation, ReverseError, ReverseFkRelationSpec, ReverseRelations,
        ReverseSet, Search, SearchHit, SearchMatch, Searchable, Slug, SqlType, TryForEachError,
        TsVector, Url, ValidatorError, build_dynamic_relation, column, concat_field_specs,
        decode_to_string, escape_like_literal, import_table_rows, load_junction_selection,
        mask_keyring_configured, never_matches, pk_key, set_junction_dynamic,
        set_junction_dynamic_in_tx, set_mask_keyring, set_unbounded_fetch_warn_threshold,
        stored_value_unchanged, typed_cmp_condition, typed_eq_condition, typed_eq_expr,
        typed_json_value, typed_timestamp_window, unbounded_fetch_warn_threshold,
        validate_text_format, write,
    };

    /// PostGIS spatial value type (`postgis` feature). `umbral::orm::gis::Geometry`
    /// — power-user surface, not in the prelude, the same way `TsVector` and the
    /// raw query builders are exposed.
    #[cfg(feature = "postgis")]
    pub use umbral_core::orm::gis;

    /// Model-level audit trail helpers (`with_audit_scope`, `with_audit_source`,
    /// `set_audit_scope_session_var`, `erase_record_values`, gaps8 #18/#19/#20).
    pub use umbral_core::orm::audit;

    /// The reusable nested-tree writer (gaps4 #77): hand ONE nested JSON
    /// document to ONE call and write a parent plus every declared reverse-FK
    /// child subtree (and any M2M links carried in each node) on ONE
    /// transaction, callable with no REST plugin / HTTP request. See
    /// [`umbral::orm::nested`](umbral_core::orm::nested).
    pub use umbral_core::orm::nested;

    /// The `#[derive(Model)]` proc macro. Shares the `Model` name with the
    /// trait — Rust's type and macro namespaces are separate, so both can
    /// coexist behind one import.
    pub use umbral_macros::Model;

    /// The `#[derive(ModelBase)]` proc macro for a reusable field group (a
    /// Django-style abstract base model). Embed the base into a model with
    /// `#[umbral(flatten)] #[serde(flatten)] #[sqlx(flatten)]`. Shares the
    /// `ModelBase` name with the trait.
    pub use umbral_macros::ModelBase;

    /// The `#[derive(New)]` proc macro — a partial "insert shape" companion
    /// struct `<Model>New` that omits ORM-auto-managed fields (autoincrement
    /// PK, `auto_now`/`auto_now_add`/`auto_uuid`/`auto_user*`) and column-less
    /// relations (`M2M`/`ReverseSet`/`OneToOne`), so a caller names only the
    /// data it must supply — Django's `create(name=…)` at the type level. With
    /// the `impl Into<T>` arguments on `create`/`get_or_create`/`update_or_create`,
    /// `Model::objects().create(<Model>New { … })` works (gaps4 #88).
    pub use umbral_macros::New;

    /// The `#[model(base = …)]` attribute macro — the recommended way to embed
    /// a single [`ModelBase`](super::orm::ModelBase) as flat, native fields
    /// (gaps4 #62/#64/#67). Write it ABOVE the `#[derive(Model, …)]` line. See
    /// [`umbral::model`](super::model) for the full contract.
    pub use umbral_macros::model;

    /// The `#[derive(Choices)]` proc macro for closed-set enum field
    /// types. Pair the enum derive with `#[umbral(choices)]` on the
    /// owning model field. See `umbral::orm::ChoiceField`.
    pub use umbral_macros::Choices;

    /// The relation-traversal handles and their static hop descriptors —
    /// `to_one_hop`, `HopSpec`, `HopKind`, `JunctionSpec`, `RelationSource`.
    /// `Relation` itself is also re-exported flat above.
    pub use umbral_core::orm::relation;

    /// The typed column constants for the demo `Post` model.
    ///
    /// `umbral::orm::post::ID`, `::TITLE`, `::BODY`, `::PUBLISHED_AT`. `Post`
    /// itself lives at `umbral::orm::Post`. The model is a development
    /// fixture: M3's `#[derive(Model)]` retires it; users defining their
    /// own model produce their own column module from the derive.
    pub use umbral_core::orm::post::post;
    pub use umbral_core::orm::secrets::{
        HARD_DENIED_FIELDS, is_hard_denied_field, is_secret_column,
    };

    /// Runtime helpers the `#[derive(Form)]` macro emits calls to —
    /// choice membership, FK existence probes, async `<select>` option
    /// fetches, M2M id parsing. `#[doc(hidden)]`: an implementation
    /// detail of the Form derive, not a surface users call by hand.
    #[doc(hidden)]
    pub use umbral_core::orm::forms_runtime;
}

/// The `#[task]` attribute macro.
///
/// Marks an `async fn` as an umbral background task. Emits the original
/// function unchanged and a companion `register_<fn_name>()` function
/// that registers the handler with `umbral_tasks::register_handler`.
///
/// Generated code references `::umbral_tasks::register_handler` directly,
/// so user crates that apply `#[umbral::task]` must have `umbral-tasks` in
/// their `[dependencies]` (they would anyway, since using the tasks plugin
/// implies depending on `umbral-tasks`).
///
/// # Constraints
///
/// - Must be `async fn`.
/// - Must take exactly one parameter (the typed payload implementing
///   `serde::Deserialize`).
/// - Must return `Result<(), String>`.
///
/// # Example
///
/// ```ignore
/// use serde::Deserialize;
///
/// #[derive(Deserialize)]
/// struct WelcomeEmailPayload { user_id: i64 }
///
/// #[umbral::task]
/// async fn send_welcome(payload: WelcomeEmailPayload) -> Result<(), String> {
///     Ok(())
/// }
///
/// // At boot (Plugin::on_ready or main):
/// register_send_welcome();
/// ```
pub use umbral_macros::task;
