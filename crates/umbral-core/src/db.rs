//! Database pool registry and connection helpers.
//!
//! ## DbPool: the multi-backend seam
//!
//! [`DbPool`] is a small enum that wraps either a [`sqlx::SqlitePool`]
//! or a [`sqlx::PgPool`]. It's the type [`connect`] returns and the
//! type [`AppBuilder::database`](crate::app::AppBuilder::database)
//! stores, so the framework remembers which backend each registered
//! alias is connected to.
//!
//! ### Why an enum, not `sqlx::AnyPool`
//!
//! `sqlx::AnyPool` is the more "correct" abstraction at the type
//! level: one pool type that dispatches to the right driver at
//! runtime. But it has a real-world cost — sea-query-binder (the
//! crate the QuerySet uses to bind parameters) doesn't have an
//! `Any` backend; values must be bound through the per-driver
//! query builder. Forcing every plugin and the queryset onto
//! `AnyPool` therefore turns the simple multi-backend goal into a
//! cascade through every binding site.
//!
//! The enum is the right shape. The migration engine and queryset
//! dispatch on the variant through [`pool_dispatched`], so both
//! backends work. Legacy SQLite-only call sites can still get a typed
//! `SqlitePool` from [`pool`] / [`pool_for`] and use `sqlx::query(...)`
//! against it unchanged (those panic on a Postgres pool, pointing the
//! caller at the dispatch API).
//!
//! ### Postgres and the backend-dispatched accessors
//!
//! [`connect`] accepts both `sqlite://...` and `postgres://...`
//! URLs and returns a [`DbPool`] of the matching variant. The
//! detection mirrors [`crate::backend::detect`], so the boot path
//! has one URL parser and they can't drift.
//!
//! Postgres is fully wired: the queryset and migration engine
//! dispatch on the [`DbPool`] variant via [`pool_dispatched`] /
//! [`pool_for_dispatched`]. The older [`pool`] / [`pool_for`]
//! accessors still hand back a concrete `SqlitePool` and therefore
//! panic on a Postgres pool with a message telling the caller to
//! migrate to [`pool_dispatched`]. They remain only for legacy
//! SQLite-only call sites that haven't moved to the dispatch API
//! yet; new code should call [`pool_dispatched`] directly.

use std::collections::HashMap;
use std::pin::Pin;
use std::sync::OnceLock;

use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions, SqliteSynchronous};
use sqlx::{ConnectOptions, PgPool, SqlitePool};
use std::str::FromStr;
use std::time::Duration;

pub mod route_context;
pub mod router;

pub use route_context::{RouteContext, TenantKey, current as route_context};
pub use router::{Alias, DatabaseRouter, DefaultRouter, RouteOp, Schema, router};

/// A pool of database connections, typed by backend.
///
/// Cloning is cheap — both variants wrap an `Arc`-backed inner
/// pool, so a `clone()` just bumps the refcount.
#[derive(Debug, Clone)]
pub enum DbPool {
    /// SQLite-backed connection pool. The default backend (SQLite for
    /// tests / local dev, per the Postgres-first principle) and the one
    /// the legacy concrete-`SqlitePool` accessors return directly.
    Sqlite(SqlitePool),
    /// Postgres-backed connection pool. Fully supported: the queryset
    /// and migration engine dispatch on this variant through
    /// [`pool_dispatched`]. Only the legacy concrete-`SqlitePool`
    /// accessors ([`pool`] / [`pool_for`], via [`Self::sqlite_or_panic`])
    /// reject it, with a message pointing at the dispatch API.
    Postgres(PgPool),
}

impl DbPool {
    /// Borrow the inner `SqlitePool`. Returns `None` for a Postgres
    /// pool. Legacy SQLite-only callers that haven't migrated to the
    /// dispatch API yet typically reach for [`Self::sqlite_or_panic`];
    /// the returned-Option variant is for code that wants to
    /// gracefully fall back.
    pub fn as_sqlite(&self) -> Option<&SqlitePool> {
        match self {
            DbPool::Sqlite(p) => Some(p),
            DbPool::Postgres(_) => None,
        }
    }

    /// Borrow the inner `PgPool`. Returns `None` for a SQLite pool.
    pub fn as_postgres(&self) -> Option<&PgPool> {
        match self {
            DbPool::Sqlite(_) => None,
            DbPool::Postgres(p) => Some(p),
        }
    }

    /// Borrow the inner `SqlitePool`, panicking on a Postgres variant.
    /// Used by [`pool`] and [`pool_for`] so a legacy SQLite-only call
    /// site doesn't quietly limp along when the operator connects to
    /// Postgres. Postgres itself is fully supported — the fix is to
    /// migrate the call site to [`pool_dispatched`], which dispatches
    /// on the [`DbPool`] variant instead of assuming SQLite.
    pub fn sqlite_or_panic(&self) -> &SqlitePool {
        self.as_sqlite().expect(
            "umbral: a Postgres pool is registered but this code path \
             still reads a concrete SqlitePool. Migrate this call site to \
             `umbral::db::pool_dispatched()` (or `pool_for_dispatched`) \
             and dispatch on the DbPool variant — see the `DbPool` rustdoc.",
        )
    }

    /// The string identifier of the underlying backend. Matches
    /// [`crate::backend::DatabaseBackend::name`] for the active
    /// pool variant.
    pub fn backend_name(&self) -> &'static str {
        match self {
            DbPool::Sqlite(_) => "sqlite",
            DbPool::Postgres(_) => "postgres",
        }
    }

    /// Connection counts for this pool: connections currently open, how many of
    /// those are idle, and the configured maximum. Read from the pool itself, so
    /// it runs no query and cannot fail.
    pub fn stats(&self) -> PoolStats {
        let (size, idle, max) = match self {
            DbPool::Sqlite(p) => (p.size(), p.num_idle(), p.options().get_max_connections()),
            DbPool::Postgres(p) => (p.size(), p.num_idle(), p.options().get_max_connections()),
        };
        PoolStats {
            size,
            idle: settled_idle(idle, size),
            max,
        }
    }

    /// The database server's own version string: `sqlite_version()` for SQLite,
    /// the `server_version` setting for Postgres (e.g. `"16.3 (Debian 16.3-1)"`).
    ///
    /// One fixed, parameterless, read-only statement. A pool that cannot be
    /// reached is an `Err`, never a made-up version.
    pub async fn server_version(&self) -> Result<String, sqlx::Error> {
        match self {
            DbPool::Sqlite(p) => {
                sqlx::query_scalar::<_, String>("SELECT sqlite_version()")
                    .fetch_one(p)
                    .await
            }
            DbPool::Postgres(p) => {
                sqlx::query_scalar::<_, String>("SELECT current_setting('server_version')")
                    .fetch_one(p)
                    .await
            }
        }
    }

    /// The extensions installed in the database, ordered by name.
    ///
    /// Postgres reads its `pg_extension` catalogue. SQLite has no such
    /// catalogue (a loaded extension is not listed by the engine), so it
    /// reports none: an empty list is the true answer for SQLite, not a
    /// failure to ask.
    pub async fn installed_extensions(&self) -> Result<Vec<DbExtension>, sqlx::Error> {
        match self {
            DbPool::Sqlite(_) => Ok(Vec::new()),
            DbPool::Postgres(p) => {
                let rows = sqlx::query_as::<_, (String, String)>(
                    "SELECT extname::text, extversion::text FROM pg_extension ORDER BY extname",
                )
                .fetch_all(p)
                .await?;
                Ok(rows
                    .into_iter()
                    .map(|(name, version)| DbExtension { name, version })
                    .collect())
            }
        }
    }
}

/// Connection counts for one pool; see [`DbPool::stats`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PoolStats {
    /// Connections currently open (in use plus idle).
    pub size: u32,
    /// Open connections not currently in use.
    pub idle: u32,
    /// The most connections the pool will open.
    pub max: u32,
}

/// The idle count to report, from sqlx's raw idle counter and the pool size that was
/// read just before it.
///
/// `size` is a separate atomic read before the counter, so even on a fixed sqlx the
/// counter can be one higher than the `size` it is paired with, when a connection is
/// opened and returned between the two reads. A pool cannot have more idle connections
/// than open ones, so the count is capped at `size`; a count too large for a `u32` is
/// capped the same way and is never turned into `u32::MAX`. No `as` cast is involved.
///
/// History (gaps8 #94): sqlx 0.8.6 (`pool/inner.rs`) pushed a returned connection to the
/// queue (line 205) and only then counted it (line 213), while a task that popped it
/// counted it out at once (line 193), so a read between the two steps saw the counter
/// one below zero, which as a `usize` is `usize::MAX`: `stats()` once reported
/// `4294967295` idle connections out of 5. This function used to report such a read as
/// no idle connections. sqlx 0.9.1 (PR #4289) counts before pushing and uses
/// `saturating_sub` when popping, so that read cannot happen any more and the branch
/// went with the upgrade.
fn settled_idle(raw_idle: usize, size: u32) -> u32 {
    u32::try_from(raw_idle).map_or(size, |idle| idle.min(size))
}

/// One extension installed in a database; see [`DbPool::installed_extensions`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DbExtension {
    pub name: String,
    pub version: String,
}

impl From<SqlitePool> for DbPool {
    fn from(pool: SqlitePool) -> Self {
        DbPool::Sqlite(pool)
    }
}

impl From<PgPool> for DbPool {
    fn from(pool: PgPool) -> Self {
        DbPool::Postgres(pool)
    }
}

/// Holds all registered database pools, keyed by alias.
/// The "default" pool is always present after `App::build()` succeeds.
static POOLS: OnceLock<HashMap<String, DbPool>> = OnceLock::new();

/// Runtime tenant-pool registry for **database-per-tenant** multitenancy:
/// pools registered AFTER `App::build()`, as tenants are onboarded (e.g. by a
/// `DatabaseRouter` that maps a request's tenant to its own database). The
/// static `POOLS` map above is set once at build; this `RwLock`-backed map
/// grows at runtime via [`register_tenant_pool`]. Stored pools are leaked to
/// `&'static` on insert — a tenant pool lives for the whole process (you never
/// drop one mid-serve), so [`pool_for_dispatched`] keeps its zero-cost
/// `&'static DbPool` return: the `&'static` is copied out before the read guard
/// drops, so no lock guard ever escapes.
static DYNAMIC_POOLS: OnceLock<std::sync::RwLock<HashMap<String, &'static DbPool>>> =
    OnceLock::new();

/// Global default for whether ORM write terminals should wrap in a
/// transaction. Set by `AppBuilder::atomic_transactions(...)`; read by
/// every terminal that supports `.atomic()` / `.non_atomic()`. Unset
/// (the default) means "no wrapping" — preserves existing behaviour for
/// apps that don't opt in.
static ATOMIC_DEFAULT: OnceLock<bool> = OnceLock::new();

/// Publish the app-wide atomic-transactions default. Called by
/// `AppBuilder::build()` exactly when the user set the flag via
/// `atomic_transactions(...)`. Idempotent across re-init attempts —
/// the first set wins, matching the rest of the OnceLock-backed
/// ambient state.
pub(crate) fn init_atomic_default(enabled: bool) {
    let _ = ATOMIC_DEFAULT.set(enabled);
}

/// Read the app-wide atomic-transactions default. Returns `false` when
/// the builder didn't call `atomic_transactions(...)` (or when the
/// ambient state hasn't been published yet, as in unit tests that
/// drive the ORM with `.on(&pool)` and never call `App::build()`).
pub fn atomic_default() -> bool {
    *ATOMIC_DEFAULT.get().unwrap_or(&false)
}

/// Initialize the pool registry. Called by `AppBuilder::build()` only.
pub(crate) fn init(pools: HashMap<String, DbPool>) {
    POOLS
        .set(pools)
        .expect("umbral::db::init called more than once");
}

/// Return the default connection pool, typed as a [`SqlitePool`].
///
/// Legacy SQLite-only accessor. The internal storage is a [`DbPool`];
/// this unwraps to the `SqlitePool` variant or panics with a hint to
/// migrate to [`pool_dispatched`] on a Postgres pool. New code should
/// call [`pool_dispatched`] and dispatch on the variant.
///
/// # Panics
///
/// Panics if `App::build()` hasn't run or the registered default
/// pool is Postgres.
pub fn pool() -> SqlitePool {
    pool_dispatched().sqlite_or_panic().clone()
}

/// Return the default connection pool as a typed [`DbPool`].
///
/// This is the backend-dispatched surface the migration engine and
/// queryset use; it works on both SQLite and Postgres. Prefer it over
/// the legacy [`pool`] accessor in new code.
///
/// # Panics
///
/// Panics if `App::build()` hasn't run.
pub fn pool_dispatched() -> &'static DbPool {
    POOLS
        .get()
        .expect("umbral: db pool not initialised — did you call App::build()?")
        .get("default")
        .expect("umbral: no default database registered")
}

/// Like [`pool_dispatched`] but returns `None` instead of panicking
/// when no pool is registered yet (`App::build()` hasn't run, or this
/// is a pure SQL-building call such as `QuerySet::to_sql` in a test with
/// no app booted). Used by runtime advisory paths that must not crash a
/// query-builder call — see the RIGHT-JOIN-on-old-SQLite warning.
pub fn try_pool_dispatched() -> Option<&'static DbPool> {
    POOLS.get().and_then(|pools| pools.get("default"))
}

/// Whether any build-time pool is Postgres. `false` before `App::build()` has run (nothing is
/// configured yet), so it never panics. Used by `block_on_ready` to refuse a current-thread runtime
/// whose Postgres connections it would starve (gaps8 #42).
pub(crate) fn has_postgres_pool() -> bool {
    POOLS
        .get()
        .is_some_and(|pools| pools.values().any(|p| matches!(p, DbPool::Postgres(_))))
}

/// Return a named connection pool, typed as a [`SqlitePool`].
///
/// # Panics
///
/// Panics if `App::build()` hasn't run, the alias isn't registered,
/// or the registered pool is Postgres.
pub fn pool_for(alias: &str) -> SqlitePool {
    pool_for_dispatched(alias).sqlite_or_panic().clone()
}

/// Return a named connection pool as a typed [`DbPool`]. Phase 2
/// surface; see [`pool_dispatched`].
///
/// Resolution order: the build-time `POOLS` map first, then the runtime
/// [`register_tenant_pool`] registry (database-per-tenant). Panics only when
/// the alias is in neither.
pub fn pool_for_dispatched(alias: &str) -> &'static DbPool {
    if let Some(p) = POOLS.get().and_then(|pools| pools.get(alias)) {
        return p;
    }
    if let Some(p) = DYNAMIC_POOLS.get().and_then(|reg| {
        reg.read()
            .unwrap_or_else(|e| e.into_inner())
            .get(alias)
            .copied()
    }) {
        return p;
    }
    if POOLS.get().is_none() {
        panic!("umbral: db pool not initialised — did you call App::build()?");
    }
    panic!("umbral: no database registered under alias '{alias}'");
}

/// Register a database pool under `alias` at runtime — the database-per-tenant
/// seam. Unlike the build-time `App::builder().database(alias, pool)` (which
/// fills the static pool map), this may be called any time after `App::build()`
/// as tenants are onboarded. First-write-wins: re-registering an existing alias
/// is a no-op (a re-resolution of the same tenant won't churn its pool) and the
/// surplus pool is dropped without leaking. The stored pool is leaked to
/// `&'static` because tenant pools are process-lifetime.
///
/// A [`DatabaseRouter`](crate::db::router::DatabaseRouter) whose
/// `db_for_read`/`db_for_write` returns `alias` for a tenant request then routes
/// that tenant's queries to this pool.
pub fn register_tenant_pool(alias: impl Into<String>, pool: DbPool) {
    let alias = alias.into();
    let mut guard = DYNAMIC_POOLS
        .get_or_init(|| std::sync::RwLock::new(HashMap::new()))
        .write()
        .unwrap_or_else(|e| e.into_inner());
    if guard.contains_key(&alias) {
        return; // first-write-wins; `pool` is dropped here, not leaked
    }
    let leaked: &'static DbPool = Box::leak(Box::new(pool));
    guard.insert(alias, leaked);
}

/// True if `alias` resolves to a registered pool — build-time `POOLS` or the
/// runtime tenant registry. A router can use this to fall back to the default
/// pool for a tenant whose database hasn't been onboarded yet.
pub fn pool_alias_registered(alias: &str) -> bool {
    POOLS.get().is_some_and(|p| p.contains_key(alias))
        || DYNAMIC_POOLS
            .get()
            .map(|reg| {
                reg.read()
                    .unwrap_or_else(|e| e.into_inner())
                    .contains_key(alias)
            })
            .unwrap_or(false)
}

/// Ping the default database pool with a backend-appropriate liveness
/// query (`SELECT 1`).
///
/// Resolves the ambient pool via [`pool_dispatched`] and dispatches:
///
/// - **SQLite** — `SELECT 1` via the sqlite driver.
/// - **Postgres** — `SELECT 1` via the postgres driver.
///
/// Returns `Ok(())` when the pool is reachable. Returns
/// `Err(sqlx::Error)` on any connection or query failure so callers
/// can map it to a wire-friendly string without exposing the full sqlx
/// error type.
///
/// # Panics
///
/// Panics if `App::build()` hasn't run (same contract as
/// [`pool_dispatched`]).
pub async fn ping() -> Result<(), sqlx::Error> {
    match pool_dispatched() {
        DbPool::Sqlite(p) => sqlx::query("SELECT 1").execute(p).await.map(|_| ()),
        DbPool::Postgres(p) => sqlx::query("SELECT 1").execute(p).await.map(|_| ()),
    }
}

/// features #73 — recompute a materialized view's stored rows.
///
/// A `#[umbral(materialized_view = "...")]` model serves rows that were computed
/// once, at `CREATE MATERIALIZED VIEW` time. They do not update when the underlying
/// tables change: that staleness IS the feature, and this is the call that ends it.
///
/// ```ignore
/// umbral::db::refresh_view::<TeamStandings>().await?;
/// ```
///
/// # Scheduling it
///
/// There is deliberately no `#[umbral(materialized_view = "...", refresh = "1h")]`.
/// `umbral-core` cannot depend on `umbral-tasks` — that arrow points outward, and
/// the whole crate graph exists to make that impossible. But you do not need it to:
/// the scheduler is already a plugin, and this is a function, so
///
/// ```ignore
/// #[task]
/// async fn refresh_standings() -> Result<(), TaskError> {
///     umbral::db::refresh_view::<TeamStandings>().await?;
///     Ok(())
/// }
///
/// TasksPlugin::new().periodic_task::<RefreshStandings>(Schedule::every_hours(1))
/// ```
///
/// composes the two without either crate knowing the other exists. An attribute
/// would have bought you nothing but a dependency edge pointing the wrong way.
///
/// # Errors
///
/// Returns an error on SQLite, which has no materialized views. In practice you
/// cannot get here — the `model.materialized_view` system check fails the boot first
/// — but a caller that reaches it should be told why rather than silently no-op.
///
/// # Panics
///
/// Panics if `App::build()` hasn't run (same contract as [`pool_dispatched`]).
pub async fn refresh_view<M: crate::orm::Model>() -> Result<(), sqlx::Error> {
    if !M::MATERIALIZED {
        return Err(sqlx::Error::Protocol(format!(
            "umbral::db::refresh_view::<{}>: only a `#[umbral(materialized_view = ...)]` \
             model can be refreshed. A plain view recomputes on every read, so there is \
             nothing to refresh; a table is not a view at all.",
            M::NAME,
        )));
    }
    match pool_dispatched() {
        DbPool::Postgres(p) => sqlx::query(sqlx::AssertSqlSafe(format!(
            "REFRESH MATERIALIZED VIEW \"{}\"",
            M::TABLE
        )))
        .execute(p)
        .await
        .map(|_| ()),
        DbPool::Sqlite(_) => Err(sqlx::Error::Protocol(format!(
            "umbral::db::refresh_view::<{}>: SQLite has no materialized views. The \
             `model.materialized_view` system check should have failed this boot.",
            M::NAME,
        ))),
    }
}

/// List every registered pool alias, sorted alphabetically.
///
/// Used by the migration engine to walk each DB in deterministic
/// order so per-DB tracking tables get created and per-DB diffs run
/// against the right model subset. The `"default"` alias is always
/// present after `App::build()` succeeds and lands wherever
/// alphabetical sort puts it (typically first).
///
/// # Panics
///
/// Panics if `App::build()` hasn't run.
pub fn registered_aliases() -> Vec<String> {
    let mut aliases: Vec<String> = POOLS
        .get()
        .expect("umbral: db pool not initialised — did you call App::build()?")
        .keys()
        .cloned()
        .collect();
    aliases.sort();
    aliases
}

/// Open a new connection pool for the given database URL.
///
/// Dispatches on the URL scheme:
///
/// - `sqlite://...` or `sqlite::memory:` returns a
///   [`DbPool::Sqlite`].
/// - `postgres://...` / `postgresql://...` returns a
///   [`DbPool::Postgres`].
///
/// Any other scheme surfaces as an `sqlx::Error::Configuration`.
/// For callers that already have a typed pool, [`From`] impls on
/// [`DbPool`] convert directly: `let dp: DbPool = sqlite_pool.into();`.
pub async fn connect(url: &str) -> Result<DbPool, sqlx::Error> {
    let scheme = url
        .split("://")
        .next()
        .and_then(|s| s.split(':').next())
        .unwrap_or(url);
    match scheme {
        "sqlite" => Ok(DbPool::Sqlite(connect_sqlite(url).await?)),
        "postgres" | "postgresql" => Ok(DbPool::Postgres(connect_postgres(url).await?)),
        other => Err(sqlx::Error::Configuration(
            format!(
                "umbral::db::connect: unsupported URL scheme `{other}://`. \
                 Phase 1 supports `sqlite://` and `postgres://`."
            )
            .into(),
        )),
    }
}

/// Open a pool LAZILY from a URL — synchronous, connects on first use (audit_2
/// H17). This is what `App::build()` uses to open the pools declared in
/// `settings.databases`, which it can't do with the async [`connect`] because
/// `build()` is a sync fn. Same backend dispatch and pool config as [`connect`].
pub fn connect_lazy(url: &str) -> Result<DbPool, sqlx::Error> {
    let scheme = url
        .split("://")
        .next()
        .and_then(|s| s.split(':').next())
        .unwrap_or(url);
    match scheme {
        "sqlite" => Ok(DbPool::Sqlite(connect_sqlite_lazy(url)?)),
        "postgres" | "postgresql" => Ok(DbPool::Postgres(connect_postgres_lazy(url)?)),
        other => Err(sqlx::Error::Configuration(
            format!("umbral::db::connect_lazy: unsupported URL scheme `{other}://`.").into(),
        )),
    }
}

/// The effective pool configuration, resolved from [`crate::settings`]
/// when installed and falling back to the documented production defaults
/// otherwise (a pool can be opened before settings are installed). Shared
/// by [`connect_postgres`] and [`connect_sqlite`] so both backends honour
/// the same `UMBRAL_DB_*` knobs (gaps2 #91).
struct PoolConfig {
    max_connections: u32,
    min_connections: u32,
    acquire_timeout_secs: u64,
    idle_timeout_secs: Option<u64>,
    max_lifetime_secs: Option<u64>,
    test_before_acquire: bool,
}

impl PoolConfig {
    fn from_settings(s: &crate::settings::Settings) -> Self {
        PoolConfig {
            max_connections: s.db_max_connections,
            min_connections: s.db_min_connections,
            acquire_timeout_secs: s.db_acquire_timeout_secs,
            idle_timeout_secs: s.db_idle_timeout_secs,
            max_lifetime_secs: s.db_max_lifetime_secs,
            test_before_acquire: s.db_test_before_acquire,
        }
    }

    fn resolve() -> Self {
        // Prefer the ambient settings once published by `App::build()`.
        if let Some(s) = crate::settings::get_opt() {
            return PoolConfig::from_settings(s);
        }
        // audit_2 H16: the default pool is opened via `db::connect()` BEFORE
        // `App::build()` in every documented boot path, so at this point the
        // ambient settings aren't published yet. Re-read the `UMBRAL_DB_*` knobs
        // straight from the environment (same figment parse `build()` uses) so
        // an operator's `UMBRAL_DB_MAX_CONNECTIONS=100` isn't silently discarded
        // for the pool that serves ALL traffic. Only if the env can't be parsed
        // do we fall back to the hardcoded production defaults.
        match crate::settings::Settings::from_env() {
            Ok(s) => PoolConfig::from_settings(&s),
            // Defaults mirror the `default_db_*` fns in `settings`.
            Err(_) => PoolConfig {
                max_connections: 10,
                min_connections: 0,
                acquire_timeout_secs: 30,
                idle_timeout_secs: Some(600),
                max_lifetime_secs: Some(1800),
                test_before_acquire: true,
            },
        }
    }

    /// Emit one operator-facing line describing the pool that's about to
    /// be built, so the effective config is visible in the boot log.
    fn log(&self, backend: &str) {
        tracing::info!(
            backend,
            max_connections = self.max_connections.max(1),
            min_connections = self.min_connections,
            acquire_timeout_secs = self.acquire_timeout_secs,
            idle_timeout_secs = ?self.idle_timeout_secs,
            max_lifetime_secs = ?self.max_lifetime_secs,
            test_before_acquire = self.test_before_acquire,
            "umbral: opening database pool"
        );
    }
}

/// Open a Postgres pool from a URL with umbral's pool configuration.
///
/// Set true the first time any request populates `RouteContext` session vars,
/// so the Postgres `before_acquire` hook only pays the reset+set round-trips
/// for apps that actually use them (RLS / per-connection GUCs). Apps that never
/// set a session var never flip it → zero added overhead. audit_2 C2/R2.
static SESSION_VARS_IN_USE: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// gaps4 #16 + improvments #2: every GUC name umbra has ever set via a
/// `RouteContext` session var, stored as a copy-on-write `Arc<[String]>` behind
/// a `RwLock`. On the steady-state hot path (once the app's 1–3 GUC names like
/// `app.user_id` / `app.tenant_id` are registered), every connection acquire
/// takes a shared read lock with ZERO heap allocations and ZERO write
/// contention — avoiding the per-acquire global `Mutex` + `HashSet` churn.
static UMBRAL_GUC_NAMES: std::sync::LazyLock<std::sync::RwLock<std::sync::Arc<[String]>>> =
    std::sync::LazyLock::new(|| std::sync::RwLock::new(std::sync::Arc::from(Vec::new())));

/// Compute the subset of tracked umbral GUCs that are stale for this request
/// (`vars` does not re-set them), registering any previously unseen GUC names
/// on the cold path. Steady state allocates NOTHING when no GUC is stale.
fn stale_and_register_gucs(vars: &[(String, String)]) -> Vec<String> {
    // Fast path: shared read lock, linear scan over the small slice (typically
    // 1–3 entries). Zero allocations when every var is already registered and
    // no tracked GUC is stale.
    {
        let guard = UMBRAL_GUC_NAMES.read().unwrap_or_else(|p| p.into_inner());
        let all_known = vars
            .iter()
            .all(|(name, _)| guard.iter().any(|seen| seen == name));
        if all_known {
            let mut stale = Vec::new();
            for seen in guard.iter() {
                if !vars.iter().any(|(n, _)| n == seen) {
                    stale.push(seen.clone());
                }
            }
            return stale;
        }
    }

    // Cold path: a new GUC name appeared for the first time in this process.
    let mut guard = UMBRAL_GUC_NAMES.write().unwrap_or_else(|p| p.into_inner());
    let mut stale = Vec::new();
    for seen in guard.iter() {
        if !vars.iter().any(|(n, _)| n == seen) {
            stale.push(seen.clone());
        }
    }
    let mut updated = guard.to_vec();
    let mut changed = false;
    for (name, _) in vars {
        if !updated.iter().any(|seen| seen == name) {
            updated.push(name.clone());
            changed = true;
        }
    }
    if changed {
        *guard = std::sync::Arc::from(updated);
    }
    stale
}

/// Apply all `(name, value)` Postgres session variables in ONE single SQL
/// round-trip (`is_local = false` for session scope, `is_local = true` for
/// transaction-local `SET LOCAL` scope).
///
/// - 0 vars → 0 round-trips.
/// - 1 var → `SELECT set_config($1, $2, $3)` (single cached statement).
/// - N > 1 vars → `SELECT set_config(u.k, u.v, $3) FROM unnest($1::text[], $2::text[]) AS u(k, v)`
///   (one single round-trip AND one single prepared statement regardless of N).
async fn exec_batched_set_config(
    conn: &mut sqlx::PgConnection,
    vars: &[(String, String)],
    is_local: bool,
) -> Result<(), sqlx::Error> {
    for (name, _) in vars {
        if !is_valid_guc_name(name) {
            return Err(sqlx::Error::Configuration(
                format!("umbral: invalid Postgres GUC name `{name}`").into(),
            ));
        }
    }
    match vars {
        [] => Ok(()),
        [(name, value)] => {
            sqlx::query("SELECT set_config($1, $2, $3)")
                .bind(name)
                .bind(value)
                .bind(is_local)
                .execute(&mut *conn)
                .await?;
            Ok(())
        }
        many => {
            let mut names: Vec<&str> = Vec::with_capacity(many.len());
            let mut values: Vec<&str> = Vec::with_capacity(many.len());
            for (k, v) in many {
                names.push(k.as_str());
                values.push(v.as_str());
            }
            sqlx::query(
                "SELECT set_config(u.k, u.v, $3) \
                 FROM unnest($1::text[], $2::text[]) AS u(k, v)",
            )
            .bind(&names)
            .bind(&values)
            .bind(is_local)
            .execute(&mut *conn)
            .await?;
            Ok(())
        }
    }
}

/// Apply Postgres session variables with transaction-local scope
/// (`set_config(..., true)`, equivalent to `SET LOCAL`) in ONE round-trip
/// (improvments #2). Postgres automatically discards transaction-local GUCs on
/// `COMMIT` / `ROLLBACK`, eliminating stale-GUC leak risk and `RESET`
/// round-trips on pooled connections.
pub async fn apply_session_vars_local(
    conn: &mut sqlx::PgConnection,
    vars: &[(String, String)],
) -> Result<(), sqlx::Error> {
    exec_batched_set_config(conn, vars, true).await
}

tokio::task_local! {
    /// Set by `begin_pg_with_session_vars` so `before_acquire` clears any
    /// stale session-scoped GUCs from prior non-tx requests without issuing
    /// a redundant session-level `set_config` right before `BEGIN` + `SET LOCAL`.
    static RESET_ONLY_IN_BEFORE_ACQUIRE: bool;
}

/// Begin a Postgres transaction on `pool` with the current task's
/// `RouteContext` session variables applied transaction-locally in ONE single
/// round-trip (improvments #2). Use this when a handler issues multiple
/// RLS-protected queries on the same request and wants to pin them to a single
/// pooled connection without repeated `before_acquire` round-trips.
pub async fn begin_pg_with_session_vars(
    pool: &PgPool,
) -> Result<sqlx::Transaction<'static, sqlx::Postgres>, sqlx::Error> {
    let mut tx = RESET_ONLY_IN_BEFORE_ACQUIRE
        .scope(true, pool.begin())
        .await?;
    let ctx = route_context::current();
    let vars = ctx.session_vars();
    if !vars.is_empty() {
        apply_session_vars_local(&mut tx, vars).await?;
    }
    Ok(tx)
}

/// A GUC name is safe to interpolate into `RESET <name>` (sqlx can't bind an
/// identifier). Names come from framework code, never user input, but validate
/// anyway: letters/digits/underscore, one optional `namespace.` prefix.
fn is_valid_guc_name(name: &str) -> bool {
    fn ident(s: &str) -> bool {
        !s.is_empty()
            && s.bytes()
                .next()
                .is_some_and(|b| b.is_ascii_alphabetic() || b == b'_')
            && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
    }
    match name.split_once('.') {
        Some((ns, key)) => ident(ns) && ident(key),
        None => ident(name),
    }
}

/// PERF-5 / gaps2 #91: bare `PgPool::connect` uses sqlx's defaults with
/// **no acquire timeout**, so a saturated pool blocks request tasks
/// forever. We always apply the full set of pool knobs — `max_connections`,
/// `min_connections`, a bounded `acquire_timeout` (fail fast),
/// `idle_timeout`, `max_lifetime`, and `test_before_acquire` — read from
/// [`crate::settings`] when available (falling back to the documented
/// production defaults if the pool is opened before settings are
/// installed). A `None` for `idle_timeout`/`max_lifetime` (env `0`/empty) turns that
/// recycling OFF: it is passed to sqlx as `None`, because sqlx's own default (10
/// minutes idle, 30 minutes lifetime) would otherwise stay on (gaps8 #103).
pub async fn connect_postgres(url: &str) -> Result<PgPool, sqlx::Error> {
    pg_pool_options()
        .connect_with(pg_connect_options(url)?)
        .await
}

/// Postgres connect options with the shared, pool-independent knobs applied.
/// Statement logging is wired to the same `UMBRAL_DB_LOG_STATEMENTS` knob as
/// SQLite so both backends observe identically (previously PG silently rode
/// sqlx's Debug default while SQLite was Off).
fn pg_connect_options(url: &str) -> Result<sqlx::postgres::PgConnectOptions, sqlx::Error> {
    use std::str::FromStr;
    Ok(sqlx::postgres::PgConnectOptions::from_str(url)?.log_statements(statement_log_level()))
}

/// Open a Postgres pool LAZILY (audit_2 H17): the pool object is created
/// synchronously and connects on first use. This is what lets `App::build()`
/// (a sync fn) open the pools declared in `settings.databases` without an async
/// context. Same [`PoolConfig`] knobs and the same RLS `before_acquire` GUC
/// hook as the eager [`connect_postgres`].
pub fn connect_postgres_lazy(url: &str) -> Result<PgPool, sqlx::Error> {
    Ok(pg_pool_options().connect_lazy_with(pg_connect_options(url)?))
}

/// Apply the current task's `RouteContext` Postgres session variables (GUCs)
/// to a connection, resetting only umbral-owned GUCs that a prior request set
/// and this request does not re-set. Called from both `after_connect` (fresh
/// connections) and `before_acquire` (reused pooled connections) — sqlx 0.8 and 0.9
/// skip `before_acquire` on newly opened connections (gaps8 #6 / A1).
async fn apply_session_vars(conn: &mut sqlx::PgConnection) -> Result<(), sqlx::Error> {
    let ctx = route_context::current();
    let vars = ctx.session_vars();
    for (name, _) in vars {
        if !is_valid_guc_name(name) {
            return Err(sqlx::Error::Configuration(
                format!("umbral: invalid Postgres GUC name `{name}`").into(),
            ));
        }
    }
    if !vars.is_empty() {
        SESSION_VARS_IN_USE.store(true, std::sync::atomic::Ordering::Release);
    }
    // review_3: this flag gates whether a pooled connection's leaked GUCs get
    // cleared before reuse — a cross-tenant RLS leak if a request skips the
    // reset. Acquire/Release (not Relaxed) gives the happens-before edge so
    // the `true` a prior request stored is always observed by the next
    // acquisition on a weakly-ordered CPU.
    if SESSION_VARS_IN_USE.load(std::sync::atomic::Ordering::Acquire) {
        // gaps4 #16 + improvments #2 + gaps9 #7: clear only umbral's OWN stale
        // GUCs via parameterized `set_config(u.k, NULL, false)` (never SQL
        // interpolation), then apply all active GUCs in ONE batched round-trip
        // via `set_config` + `unnest`.
        let stale = stale_and_register_gucs(vars);
        if !stale.is_empty() {
            let stale_refs: Vec<&str> = stale.iter().map(String::as_str).collect();
            sqlx::query("SELECT set_config(u.k, NULL, false) FROM unnest($1::text[]) AS u(k)")
                .bind(&stale_refs)
                .execute(&mut *conn)
                .await?;
        }
        let skip_set = RESET_ONLY_IN_BEFORE_ACQUIRE
            .try_with(|v| *v)
            .unwrap_or(false);
        if !skip_set {
            exec_batched_set_config(conn, vars, false).await?;
        }
    }
    Ok(())
}

/// Shared `PgPoolOptions` builder for the eager + lazy connect paths, so the
/// pool knobs and the RLS session-var hook never drift between them.
fn pg_pool_options() -> sqlx::postgres::PgPoolOptions {
    use std::time::Duration;
    let cfg = PoolConfig::resolve();
    cfg.log("postgres");

    let opts = sqlx::postgres::PgPoolOptions::new()
        .max_connections(cfg.max_connections.max(1))
        .min_connections(cfg.min_connections)
        .acquire_timeout(Duration::from_secs(cfg.acquire_timeout_secs))
        .test_before_acquire(cfg.test_before_acquire)
        // audit_2 C2/R2 + gaps8 #6 / A1 — apply request-scoped Postgres GUCs
        // on both newly opened (`after_connect`) and reused (`before_acquire`)
        // connections; sqlx 0.8 and 0.9 skip `before_acquire` on new connections.
        .after_connect(|conn, _meta| Box::pin(async move { apply_session_vars(conn).await }))
        .before_acquire(|conn, _meta| {
            Box::pin(async move {
                apply_session_vars(conn).await?;
                Ok(true)
            })
        });
    apply_recycling(opts, &cfg)
}

/// Apply the recycling knobs (`idle_timeout`, `max_lifetime`) to a pool's options, for
/// either backend (gaps8 #103).
///
/// The `Option` goes to sqlx AS IT IS. sqlx's own defaults are `Some(10 min)` and
/// `Some(30 min)`, so a `None` that is not passed on (the operator's `0` or empty
/// `UMBRAL_DB_*_SECS`) leaves the reaper running with those defaults: the pool the operator
/// believed they had turned off. `None` is also what makes sqlx start no maintenance
/// task at all (`pool/inner.rs`, `spawn_maintenance_tasks`: both `None` with
/// `min_connections == 0` spawns nothing, on 0.8.6 and on 0.9.1). On 0.8.6 that was also
/// the only way to avoid the idle-counter underflow (gaps8 #94); sqlx 0.9.1 fixed it, so
/// that is no longer a reason to switch recycling off.
fn apply_recycling<DB: sqlx::Database>(
    opts: sqlx::pool::PoolOptions<DB>,
    cfg: &PoolConfig,
) -> sqlx::pool::PoolOptions<DB> {
    opts.idle_timeout(cfg.idle_timeout_secs.map(Duration::from_secs))
        .max_lifetime(cfg.max_lifetime_secs.map(Duration::from_secs))
}

/// Open a SQLite-backed pool from a URL.
///
/// Applies the standard production PRAGMAs to every connection in the
/// pool: WAL journal, NORMAL synchronous, a 5-second busy-timeout, and
/// foreign-key enforcement on. Without these, a fresh `SqlitePool` ends
/// up in `journal_mode = DELETE` + `synchronous = FULL` — the safe
/// SQLite defaults that cost ~1-4 seconds per concurrent INSERT once
/// any other connection touches the file (the rollback-journal lock
/// serialises writers).
///
/// | PRAGMA | Value | Why |
/// |---|---|---|
/// | `journal_mode` | `WAL` | Readers don't block writers; a single writer at a time but no full-file lock. Order-of-magnitude faster for any concurrent workload — typically the session/auth/audit tables fanning out. |
/// | `synchronous` | `NORMAL` | Skips the per-commit fsync of the rollback journal; safe with WAL since the WAL log is fsynced on checkpoint. The official SQLite docs call this the right pairing with WAL for "most applications". |
/// | `busy_timeout` | `5000ms` | Wait up to 5 s for a contended writer to release the lock before raising `SQLITE_BUSY`. Without this, two concurrent writers immediately race to error. |
/// | `foreign_keys` | `ON` | sqlite turns FK enforcement off by default. The ORM emits `REFERENCES` clauses assuming they're respected — turning it on per connection makes the FK contract real. |
///
/// **In-memory URLs are backed by a process-unique temp file.** A bare
/// `sqlite::memory:` gives every connection in the pool its OWN private,
/// empty database, so a table created on one connection is invisible to a
/// query that lands on another — and a shared in-memory database doesn't
/// survive the connection (or the tokio runtime) that created it being
/// dropped. Both surface as a flaky "no such table" whenever a pool is
/// reused across queries or test cases. Routing in-memory URLs through a
/// small temp file (which every connection sees and which persists for the
/// process) sidesteps both — the same approach `umbral-testing::TempPool`
/// already documents. File-backed (`sqlite://app.db`) and Postgres URLs are
/// untouched.
pub async fn connect_sqlite(url: &str) -> Result<SqlitePool, sqlx::Error> {
    let (pool_opts, opts) = sqlite_options(url)?;
    pool_opts.connect_with(opts).await
}

/// Open a SQLite pool LAZILY (audit_2 H17): the pool is created synchronously
/// and connects on first use, so `App::build()` can open `settings.databases`
/// entries without an async context. Same PRAGMAs and [`PoolConfig`] knobs as
/// the eager [`connect_sqlite`].
pub fn connect_sqlite_lazy(url: &str) -> Result<SqlitePool, sqlx::Error> {
    let (pool_opts, opts) = sqlite_options(url)?;
    Ok(pool_opts.connect_lazy_with(opts))
}

/// Per-statement logging level for every backend's connections.
///
/// Env: `UMBRAL_DB_LOG_STATEMENTS` = `off` (default) | `error` | `warn` |
/// `info` | `debug` | `trace`. Unknown values warn and fall back to `off`.
///
/// Default is `off` because sqlx's statement logger reads every statement
/// (summary extraction) before execution — a measurable per-query cost
/// under load. Profiling tools opt in with `debug`: sqlx then emits one
/// `tracing` event at target `sqlx::query` per executed statement (fields
/// `summary`, `db.statement`, `elapsed`, `rows_*`), which is the seam the
/// bench harness's layer attribution and `tests/query_counts.rs` read.
/// The `slow statement` WARN at the 1-second threshold is a separate sqlx
/// setting and stays on regardless.
fn statement_log_level() -> tracing::log::LevelFilter {
    use tracing::log::LevelFilter;
    match std::env::var("UMBRAL_DB_LOG_STATEMENTS") {
        Ok(v) => match v.trim().to_ascii_lowercase().as_str() {
            "off" => LevelFilter::Off,
            "error" => LevelFilter::Error,
            "warn" => LevelFilter::Warn,
            "info" => LevelFilter::Info,
            "debug" => LevelFilter::Debug,
            "trace" => LevelFilter::Trace,
            other => {
                eprintln!(
                    "umbral: unknown UMBRAL_DB_LOG_STATEMENTS value `{other}` \
                     (off|error|warn|info|debug|trace); using `off`"
                );
                LevelFilter::Off
            }
        },
        Err(_) => LevelFilter::Off,
    }
}

/// Create a private `0700` temp directory holding a `0600` SQLite file for an
/// in-memory URL (gaps9 #8). Avoids predictable `umbral_mem_{pid}_{n}.sqlite`
/// names in a shared temp directory and keeps zero new dependencies.
fn create_private_mem_sqlite_file() -> Result<std::path::PathBuf, sqlx::Error> {
    let dir_name = format!("umbral_mem_{}", uuid::Uuid::new_v4());
    let dir_path = std::env::temp_dir().join(dir_name);
    let mut dir_builder = std::fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        dir_builder.mode(0o700);
    }
    dir_builder.create(&dir_path).map_err(sqlx::Error::Io)?;

    let db_path = dir_path.join("db.sqlite");
    let mut file_opts = std::fs::OpenOptions::new();
    file_opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        file_opts.mode(0o600);
    }
    file_opts.open(&db_path).map_err(sqlx::Error::Io)?;

    // Track private temp dirs so `close()` (and tests) can clean them up.
    MEM_SQLITE_DIRS
        .get_or_init(|| std::sync::Mutex::new(Vec::new()))
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .push(dir_path);

    Ok(db_path)
}

static MEM_SQLITE_DIRS: OnceLock<std::sync::Mutex<Vec<std::path::PathBuf>>> = OnceLock::new();

/// Remove any private temp dirs created for in-memory SQLite pools.
fn cleanup_mem_sqlite_dirs() {
    if let Some(dirs) = MEM_SQLITE_DIRS.get() {
        let mut guard = dirs.lock().unwrap_or_else(|e| e.into_inner());
        for dir in guard.drain(..) {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}

/// Shared SQLite options builder (pool knobs + connection PRAGMAs + in-memory
/// temp-file handling) for the eager + lazy connect paths, so they never drift.
fn sqlite_options(url: &str) -> Result<(SqlitePoolOptions, SqliteConnectOptions), sqlx::Error> {
    let lower = url.to_ascii_lowercase();
    let in_memory = lower.contains(":memory:") || lower.contains("mode=memory");

    let opts = if in_memory {
        let path = create_private_mem_sqlite_file()?;
        SqliteConnectOptions::new()
            .filename(&path)
            .create_if_missing(true)
    } else {
        SqliteConnectOptions::from_str(url)?
    };
    let opts = opts
        .journal_mode(sqlx::sqlite::SqliteJournalMode::Wal)
        .synchronous(SqliteSynchronous::Normal)
        .busy_timeout(Duration::from_secs(5))
        .foreign_keys(true)
        // Core read-performance PRAGMAs: 16 MiB page cache, in-memory temp
        // tables, and 64 MiB mmap to cut `pread` syscalls on reads.
        .pragma("cache_size", "-16384")
        .pragma("temp_store", "MEMORY")
        .pragma("mmap_size", "67108864")
        // Disable per-statement logging — sqlx's statement logger reads
        // every statement before execution, which adds a measurable
        // per-query overhead under load. Profilers opt in with
        // `UMBRAL_DB_LOG_STATEMENTS=debug` (see `statement_log_level`).
        // The `slow statement` WARN at the 1-second threshold goes via a
        // separate setting and stays on.
        .log_statements(statement_log_level());

    // gaps2 #91: apply the same settings-driven pool knobs as Postgres so
    // a single `UMBRAL_DB_*` configuration governs every backend. SQLite is
    // effectively single-writer (WAL serialises writers behind one lock),
    // so a large `max_connections` mainly buys concurrent *readers*; the
    // knob is still honoured rather than hardcoding a divergent SQLite path.
    let cfg = PoolConfig::resolve();
    cfg.log("sqlite");
    let pool_opts = SqlitePoolOptions::new()
        .max_connections(cfg.max_connections.max(1))
        .min_connections(cfg.min_connections)
        .acquire_timeout(Duration::from_secs(cfg.acquire_timeout_secs))
        .test_before_acquire(cfg.test_before_acquire);
    let pool_opts = apply_recycling(pool_opts, &cfg);
    Ok((pool_opts, opts))
}

/// Gracefully close the ambient default database pool (gaps2 #91).
///
/// Call this once during shutdown — after the HTTP server has stopped
/// accepting connections — to let sqlx flush in-flight work and close
/// every pooled connection cleanly rather than having them dropped
/// abruptly when the process exits. For SQLite this also lets WAL
/// checkpoint; for Postgres it sends a clean `Terminate` so the server
/// doesn't log the connections as unexpectedly lost.
///
/// Closing is terminal: the ambient [`OnceLock`] is left in place (it
/// can't be unset), so the pool object remains registered but is closed.
/// Acquiring from a closed pool errors, which is the intended post-
/// shutdown behaviour. A no-op if no pool was ever registered.
///
/// ```rust,ignore
/// // in your shutdown handler, after the server stops:
/// umbral::db::close().await;
/// ```
pub async fn close() {
    if let Some(pools) = POOLS.get() {
        for db in pools.values() {
            match db {
                DbPool::Sqlite(p) => p.close().await,
                DbPool::Postgres(p) => p.close().await,
            }
        }
    }
    // gaps7 #56 / CORE-27: also drain runtime tenant pools registered via
    // `register_tenant_pool`. Collect under the lock so we never hold a
    // std::sync::RwLock guard across `.await`.
    let dynamic: Vec<&'static DbPool> = DYNAMIC_POOLS
        .get()
        .map(|m| {
            m.read()
                .unwrap_or_else(|e| e.into_inner())
                .values()
                .copied()
                .collect()
        })
        .unwrap_or_default();
    for db in dynamic {
        match db {
            DbPool::Sqlite(p) => p.close().await,
            DbPool::Postgres(p) => p.close().await,
        }
    }
    cleanup_mem_sqlite_dirs();
}

// =============================================================================
// Transaction support
// =============================================================================

/// An active database transaction, typed by backend.
///
/// `Transaction` wraps either a `sqlx::Transaction<'static, sqlx::Sqlite>` or
/// a `sqlx::Transaction<'static, sqlx::Postgres>` and provides the executor
/// surface needed by the ORM's query terminals.
///
/// ## How to obtain one
///
/// The typical path is through the top-level closure helpers:
///
/// ```rust,ignore
/// use umbral::db::transaction;
///
/// let order = transaction(|tx| async move {
///     let o = Order::objects().on_tx(tx).create(new_order).await?;
///     Inventory::objects().on_tx(tx).filter(...).update_values(...).await?;
///     Ok::<_, MyError>(o)
/// }).await?;
/// ```
///
/// For manual control (committing or rolling back yourself) call
/// [`begin`] / [`begin_sqlite`] / [`begin_pg`] directly.
///
/// ## Executor contract
///
/// The `as_sqlite_mut` / `as_pg_mut` accessors return a mutable reference to
/// the underlying sqlx transaction so ORM internals can call
/// `sqlx::query(...).execute(&mut *inner)`. Both the `QuerySet::on_tx` and
/// `Manager::create_in_tx` methods receive `&mut Transaction` and dispatch
/// through these accessors.
pub struct Transaction {
    inner: TransactionInner,
    pending_signals: Vec<PendingSignal>,
}

enum TransactionInner {
    Sqlite(sqlx::Transaction<'static, sqlx::Sqlite>),
    Postgres(sqlx::Transaction<'static, sqlx::Postgres>),
}

/// A buffered signal emit, queued by an `on_tx()` write terminal and run
/// only after the owning transaction commits (gaps6 #15). Boxed as a
/// closure — rather than a `(name, payload)` pair — so the buffered work
/// calls the SAME `crate::signals::emit_*` helpers the non-tx path uses:
/// no second, drift-prone reimplementation of payload shaping or
/// `SIGNAL_SKIP_FIELDS` redaction.
type PendingSignal =
    Box<dyn FnOnce() -> Pin<Box<dyn std::future::Future<Output = ()> + Send>> + Send>;

impl Transaction {
    /// Queue a signal to run after this transaction commits. Called by
    /// `on_tx()` write terminals (`orm::queryset::tx`); never run if the
    /// transaction rolls back instead — see [`Self::take_pending_signals`].
    pub(crate) fn push_pending_signal(&mut self, sig: PendingSignal) {
        self.pending_signals.push(sig);
    }

    /// Drain the buffered signals. The `transaction*` runners call this
    /// BEFORE `commit()` (buffering doesn't survive the consuming call) and
    /// only await the drained closures AFTER `commit()` succeeds. On the
    /// rollback path the runners never call this — the buffer, and the
    /// `Transaction` that owns it, are simply dropped, so nothing fires.
    pub(crate) fn take_pending_signals(&mut self) -> Vec<PendingSignal> {
        std::mem::take(&mut self.pending_signals)
    }

    /// Return a mutable reference to the inner SQLite transaction, or `None`
    /// when this is a Postgres transaction.
    pub fn as_sqlite_mut(&mut self) -> Option<&mut sqlx::Transaction<'static, sqlx::Sqlite>> {
        match &mut self.inner {
            TransactionInner::Sqlite(tx) => Some(tx),
            TransactionInner::Postgres(_) => None,
        }
    }

    /// Return a mutable reference to the inner Postgres transaction, or `None`
    /// when this is a SQLite transaction.
    pub fn as_pg_mut(&mut self) -> Option<&mut sqlx::Transaction<'static, sqlx::Postgres>> {
        match &mut self.inner {
            TransactionInner::Sqlite(_) => None,
            TransactionInner::Postgres(tx) => Some(tx),
        }
    }

    /// The backend name — `"sqlite"` or `"postgres"`. Mirrors
    /// [`DbPool::backend_name`] so shared dispatch helpers can use the same
    /// match arm.
    pub fn backend_name(&self) -> &'static str {
        match &self.inner {
            TransactionInner::Sqlite(_) => "sqlite",
            TransactionInner::Postgres(_) => "postgres",
        }
    }

    /// Run a raw transaction-control statement (`SAVEPOINT` / `RELEASE
    /// SAVEPOINT` / `ROLLBACK TO SAVEPOINT`) on the inner connection.
    ///
    /// This is the narrow tx-control escape hatch: the ORM models row-level
    /// operations, not savepoints, so a savepoint has to be issued as raw SQL
    /// (both backends speak the same `SAVEPOINT` grammar). Used by the
    /// in-transaction audit path (gaps6 #18) to isolate a failed audit insert
    /// so it can't abort the caller's Postgres transaction (`25P02`). `name`
    /// must be a trusted, static identifier — never caller-supplied text, which sqlx 0.9
    /// now makes the type's job: only a `&'static str` is accepted.
    pub(crate) async fn exec_control(&mut self, sql: &'static str) -> Result<(), sqlx::Error> {
        match &mut self.inner {
            TransactionInner::Sqlite(tx) => sqlx::query(sql).execute(&mut **tx).await.map(|_| ()),
            TransactionInner::Postgres(tx) => sqlx::query(sql).execute(&mut **tx).await.map(|_| ()),
        }
    }

    /// Commit the transaction explicitly.
    ///
    /// The closure-based helpers ([`transaction`] / [`transaction_sqlite`] /
    /// [`transaction_pg`]) call this automatically on `Ok`. Use this only
    /// when you obtained the transaction via [`begin`] / [`begin_sqlite`] /
    /// [`begin_pg`] and are driving the lifecycle yourself.
    pub async fn commit(self) -> Result<(), sqlx::Error> {
        match self.inner {
            TransactionInner::Sqlite(tx) => tx.commit().await,
            TransactionInner::Postgres(tx) => tx.commit().await,
        }
    }

    /// Roll back the transaction explicitly.
    ///
    /// The closure-based helpers call this automatically on `Err`. Use this
    /// only in the manual-control pattern.
    pub async fn rollback(self) -> Result<(), sqlx::Error> {
        match self.inner {
            TransactionInner::Sqlite(tx) => tx.rollback().await,
            TransactionInner::Postgres(tx) => tx.rollback().await,
        }
    }
}

/// Begin a transaction against the ambient pool.
///
/// The `Transaction` is dropped-and-rolled-back if neither `commit` nor
/// `rollback` is called before it goes out of scope (sqlx's drop impl).
/// Most callers use the higher-level [`transaction`] / [`transaction_sqlite`]
/// / [`transaction_pg`] closures instead.
///
/// # Panics
///
/// Panics if `App::build()` hasn't run.
pub async fn begin() -> Result<Transaction, sqlx::Error> {
    match pool_dispatched() {
        DbPool::Sqlite(pool) => {
            // `BEGIN IMMEDIATE`: acquire the write lock at BEGIN so a contending
            // writer WAITS (busy_timeout) instead of hitting the deferred-upgrade
            // SQLITE_BUSY (SQLite skips the busy handler for a read→write upgrade
            // to avoid deadlock). Postgres keeps the default (deferred) begin.
            let tx = pool.begin_with("BEGIN IMMEDIATE").await?;
            Ok(Transaction {
                inner: TransactionInner::Sqlite(tx),
                pending_signals: Vec::new(),
            })
        }
        DbPool::Postgres(pool) => {
            let tx = pool.begin().await?;
            Ok(Transaction {
                inner: TransactionInner::Postgres(tx),
                pending_signals: Vec::new(),
            })
        }
    }
}

/// Begin a transaction against the pool registered under `alias` (audit_2
/// core-app-config #5).
///
/// [`begin`] / [`transaction`] always target the `"default"` pool — they
/// consult neither the [`DatabaseRouter`] nor per-model aliases nor the tenant
/// route context. In a multi-DB or DB-per-tenant app, a model routed to a
/// replica/tenant alias run inside a plain `transaction()` would execute its
/// SQL on the DEFAULT database — a silent wrong-database write. Use this to
/// pin the transaction to the intended pool; `Model::objects().on_tx(&mut tx)`
/// then runs every statement on `alias`'s pool regardless of the model's own
/// routing.
///
/// # Panics
///
/// Panics if `App::build()` hasn't run, or if no pool is registered under
/// `alias` (same contract as [`pool_for_dispatched`]).
pub async fn begin_for(alias: &str) -> Result<Transaction, sqlx::Error> {
    match pool_for_dispatched(alias) {
        DbPool::Sqlite(pool) => Ok(Transaction {
            // BEGIN IMMEDIATE for SQLite — see `begin()`.
            inner: TransactionInner::Sqlite(pool.begin_with("BEGIN IMMEDIATE").await?),
            pending_signals: Vec::new(),
        }),
        DbPool::Postgres(pool) => Ok(Transaction {
            inner: TransactionInner::Postgres(pool.begin().await?),
            pending_signals: Vec::new(),
        }),
    }
}

/// Begin a transaction against an explicit SQLite pool.
pub async fn begin_sqlite(pool: &sqlx::SqlitePool) -> Result<Transaction, sqlx::Error> {
    // BEGIN IMMEDIATE for SQLite — see `begin()`.
    let tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    Ok(Transaction {
        inner: TransactionInner::Sqlite(tx),
        pending_signals: Vec::new(),
    })
}

/// Begin a transaction against an explicit Postgres pool.
pub async fn begin_pg(pool: &sqlx::PgPool) -> Result<Transaction, sqlx::Error> {
    let tx = pool.begin().await?;
    Ok(Transaction {
        inner: TransactionInner::Postgres(tx),
        pending_signals: Vec::new(),
    })
}

/// Pinned, boxed `Future` with a lifetime parameter.
///
/// This is the required shape for the closure argument to
/// [`transaction`] / [`transaction_sqlite`] / [`transaction_pg`].
/// The lifetime `'a` ties the future to the `&'a mut Transaction`
/// reference so the borrow checker can verify that the transaction
/// outlives the async work being done inside it.
///
/// Call sites construct this by calling `.boxed()` or wrapping the
/// `async move` block:
///
/// ```rust,ignore
/// use futures::FutureExt;
/// use umbral::db::{transaction, TxFuture};
///
/// transaction(|tx| {
///     Box::pin(async move {
///         Post::objects().on_tx(tx).create(new_post).await?;
///         Ok::<_, MyError>(())
///     })
/// }).await?;
/// ```
///
/// The `async move { ... }` block captures the `&mut Transaction` by
/// move and the `Box::pin(...)` wrapper satisfies the HRTB bound.
pub type TxFuture<'a, T, E> = Pin<Box<dyn std::future::Future<Output = Result<T, E>> + Send + 'a>>;

/// Run an async closure inside a database transaction against the ambient pool.
///
/// The closure receives `&mut Transaction`. On `Ok` the transaction is
/// committed; on `Err` it is rolled back. Returns the closure's `Ok` value
/// on success.
///
/// The closure must return a `TxFuture` (a `Pin<Box<dyn Future>>`).
/// Use `Box::pin(async move { ... })`:
///
/// ```rust,ignore
/// use umbral::db::transaction;
///
/// let order = transaction(|tx| Box::pin(async move {
///     let o = Order::objects().on_tx(tx).create(new_order).await?;
///     Inventory::objects()
///         .on_tx(tx)
///         .filter(inv::PRODUCT_ID.eq(sku))
///         .update_values(delta)
///         .await?;
///     Ok::<_, MyError>(o)
/// })).await?;
/// ```
///
/// # Panics
///
/// Panics if `App::build()` hasn't run.
/// Run `f` inside `tx`, owning the commit→fire-signals protocol (gaps6 #15,
/// gaps7 #55). On `Ok`, buffered signals are drained before commit and fired
/// only after `commit()` succeeds. On `Err`, the transaction is rolled back
/// best-effort and any buffered signals are dropped with `tx` so a rolled-back
/// write fires nothing.
async fn run_in_tx<F, T, E>(mut tx: Transaction, f: F) -> Result<T, E>
where
    for<'a> F: FnOnce(&'a mut Transaction) -> TxFuture<'a, T, E>,
    E: From<sqlx::Error>,
{
    match f(&mut tx).await {
        Ok(val) => {
            let pending = tx.take_pending_signals();
            tx.commit().await.map_err(E::from)?;
            for sig in pending {
                sig().await;
            }
            Ok(val)
        }
        Err(e) => {
            let _ = tx.rollback().await;
            Err(e)
        }
    }
}

pub async fn transaction<F, T, E>(f: F) -> Result<T, E>
where
    for<'a> F: FnOnce(&'a mut Transaction) -> TxFuture<'a, T, E>,
    E: From<sqlx::Error>,
{
    let tx = begin().await.map_err(E::from)?;
    run_in_tx(tx, f).await
}

/// Run an async closure inside a transaction against the pool registered under
/// `alias` (audit_2 core-app-config #5) — the alias-aware sibling of
/// [`transaction`]. Use this for a multi-DB / DB-per-tenant app so the
/// transaction (and every `on_tx` statement inside it) runs on the RIGHT
/// database instead of silently on `"default"`. See [`begin_for`] for the
/// routing rationale and panics.
///
/// ```rust,ignore
/// use umbral::db::transaction_on;
///
/// transaction_on("replica_writes", |tx| Box::pin(async move {
///     Ledger::objects().on_tx(tx).create(entry).await?;
///     Ok::<_, MyError>(())
/// })).await?;
/// ```
pub async fn transaction_on<F, T, E>(alias: &str, f: F) -> Result<T, E>
where
    for<'a> F: FnOnce(&'a mut Transaction) -> TxFuture<'a, T, E>,
    E: From<sqlx::Error>,
{
    let tx = begin_for(alias).await.map_err(E::from)?;
    run_in_tx(tx, f).await
}

/// Run an async closure inside a SQLite transaction against an explicit pool.
///
/// The SQLite-specific variant of [`transaction`] for callers that want to
/// pin to SQLite regardless of what the ambient pool is, or that are running
/// outside of `App::build()` (e.g. tests).
///
/// See [`transaction`] for the closure shape.
pub async fn transaction_sqlite<F, T, E>(pool: &sqlx::SqlitePool, f: F) -> Result<T, E>
where
    for<'a> F: FnOnce(&'a mut Transaction) -> TxFuture<'a, T, E>,
    E: From<sqlx::Error>,
{
    let tx = begin_sqlite(pool).await.map_err(E::from)?;
    run_in_tx(tx, f).await
}

/// Run an async closure inside a Postgres transaction against an explicit pool.
///
/// The Postgres-specific variant of [`transaction`] for callers that want to
/// pin to Postgres or run outside `App::build()`.
///
/// See [`transaction`] for the closure shape.
pub async fn transaction_pg<F, T, E>(pool: &sqlx::PgPool, f: F) -> Result<T, E>
where
    for<'a> F: FnOnce(&'a mut Transaction) -> TxFuture<'a, T, E>,
    E: From<sqlx::Error>,
{
    let tx = begin_pg(pool).await.map_err(E::from)?;
    run_in_tx(tx, f).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn valid_guc_names_are_accepted_and_injection_is_rejected() {
        // gaps4 #16 — these names get interpolated into `RESET <name>`, so the
        // validator is the safety boundary. Real framework GUC names pass;
        // anything that could break out is refused.
        assert!(is_valid_guc_name("app.user_id"));
        assert!(is_valid_guc_name("app.tenant"));
        assert!(is_valid_guc_name("my_var"));
        // Injection / malformed shapes must fail.
        assert!(!is_valid_guc_name("app.user_id; DROP TABLE users"));
        assert!(!is_valid_guc_name("app.user_id, other"));
        assert!(!is_valid_guc_name("app.user id"));
        assert!(!is_valid_guc_name("a.b.c"));
        assert!(!is_valid_guc_name(""));
        assert!(!is_valid_guc_name("1bad"));
        assert!(!is_valid_guc_name("app."));
    }

    // `pool` and `pool_for` read the process-wide `POOLS` `OnceLock`, which
    // can only be set once per process. Under cargo test's parallel runner
    // that makes them unreliable to cover directly without `serial_test` or
    // a refactor, so they're intentionally out of scope here. Same reason
    // the "pool() panics before init" path isn't exercised: another test in
    // the same process may have already populated the lock.
    //
    // Mirrors the settings module's stance on its own `init`/`get` pair.

    /// `connect` hands back a SQLite pool wrapped in `DbPool::Sqlite` we
    /// can actually run queries through.
    #[tokio::test]
    async fn connect_returns_a_working_pool_against_in_memory_sqlite() {
        let pool = connect("sqlite::memory:")
            .await
            .expect("in-memory sqlite should always connect");

        let sqlite = pool.as_sqlite().expect("should be Sqlite variant");
        let (one,): (i64,) = sqlx::query_as("SELECT 1")
            .fetch_one(sqlite)
            .await
            .expect("SELECT 1 should succeed on a fresh pool");

        assert_eq!(one, 1);
    }

    /// A URL sqlx can't parse surfaces as a plain `sqlx::Error`. We don't
    /// pin the variant — the family is the contract.
    #[tokio::test]
    async fn connect_errors_on_malformed_url() {
        let result = connect("not-a-real-url").await;
        assert!(
            result.is_err(),
            "expected sqlx to reject a malformed url, got Ok"
        );
    }

    /// MySQL and similar schemes that umbral hasn't shipped yet
    /// surface as a clear configuration error rather than a
    /// driver-internal one.
    #[tokio::test]
    async fn connect_rejects_unsupported_scheme() {
        let result = connect("mysql://user:pass@host/db").await;
        match result {
            Err(sqlx::Error::Configuration(msg)) => {
                assert!(msg.to_string().contains("mysql"));
            }
            other => panic!("expected Configuration error, got {other:?}"),
        }
    }

    /// `From<SqlitePool>` and the variant accessors round-trip.
    #[tokio::test]
    async fn sqlite_pool_round_trips_through_dbpool() {
        let sp = SqlitePool::connect("sqlite::memory:").await.unwrap();
        let dp: DbPool = sp.clone().into();
        assert_eq!(dp.backend_name(), "sqlite");
        assert!(dp.as_sqlite().is_some());
        assert!(dp.as_postgres().is_none());
    }

    #[test]
    fn stale_guc_tracking_detects_cross_request_and_anonymous_stale_vars() {
        // Use unique test-local GUC names so parallel tests don't collide.
        let guc_a = "umbral_test.guc_a".to_string();
        let guc_b = "umbral_test.guc_b".to_string();

        // Request 1 sets guc_a and guc_b.
        let _ =
            stale_and_register_gucs(&[(guc_a.clone(), "t1".into()), (guc_b.clone(), "u1".into())]);

        // Steady state: Request 2 sets the exact same pair -> neither is stale.
        let stale2 =
            stale_and_register_gucs(&[(guc_a.clone(), "t2".into()), (guc_b.clone(), "u2".into())]);
        assert!(!stale2.contains(&guc_a));
        assert!(!stale2.contains(&guc_b));

        // Request 3 sets only guc_a -> guc_b must be marked stale for RESET.
        let stale3 = stale_and_register_gucs(&[(guc_a.clone(), "t3".into())]);
        assert!(!stale3.contains(&guc_a));
        assert!(stale3.contains(&guc_b));

        // Request 4 is anonymous (empty vars) -> both guc_a and guc_b are stale.
        let stale4 = stale_and_register_gucs(&[]);
        assert!(stale4.contains(&guc_a));
        assert!(stale4.contains(&guc_b));
    }

    #[test]
    fn an_idle_count_within_the_size_is_reported_as_it_is() {
        for idle in 0..=5_u32 {
            assert_eq!(settled_idle(usize::try_from(idle).unwrap(), 5), idle);
        }
    }

    #[test]
    fn idle_never_exceeds_the_size_it_was_read_with() {
        // `size` and the idle counter are read one after the other: a connection opened
        // and returned in between makes the counter one higher than that size.
        assert_eq!(settled_idle(6, 5), 5);
        // A count too large for a u32 is capped the same way and is not turned into
        // `u32::MAX`.
        assert_eq!(settled_idle(usize::MAX / 2, 5), 5);
    }
}
