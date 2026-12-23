//! umbral-cache — pluggable cache for umbral.
//!
//! A cache framework, the slice that matters for production:
//! a [`Cache`] handle over a [`CacheBackend`] trait, three built-in
//! backends (in-memory, SQLite, Redis), and a [`cache_page`] view
//! middleware that caches full GET responses.
//!
//! ```ignore
//! // Boot wiring (App::builder)
//! let cache = Cache::memory();
//! // … or for Redis in production:
//! // let cache = Cache::redis("redis://localhost:6379/0").await?;
//! CachePlugin::init(cache.clone());
//!
//! // In a handler — explicit cache access
//! cache.set("homepage:html", &rendered, Some(Duration::from_secs(60))).await;
//! if let Some(html) = cache.get::<String>("homepage:html").await {
//!     return Ok(Html(html));
//! }
//!
//! // View-level caching (wraps a Router subtree)
//! use umbral_cache::cache_page;
//! let public = Router::new()
//!     .route("/", get(home))
//!     .layer(cache_page(Duration::from_secs(60)));
//! ```
//!
//! ## Surface
//!
//! - [`CacheBackend`] — the trait. Bytes in, bytes out, async.
//! - [`CacheError`] — unified error type for backends that can fail.
//! - [`Cache`] — the handle. Generic-over-T methods wrap the backend
//!   with serde encoding so callers traffic in their own types.
//! - [`MemoryBackend`] — `tokio::sync::Mutex<HashMap>` with per-key
//!   expiry. Lost on process exit. Default choice for development
//!   and single-process deployments.
//! - [`SqliteBackend`] — table-backed, durable across restarts.
//!   Expired rows are lazily skipped on read and cleared on a
//!   background pass when [`SqliteBackend::sweep`] is called.
//! - [`RedisBackend`] — (feature = `"redis"`) production backend via
//!   `redis::aio::ConnectionManager`. Handles reconnect transparently.
//! - [`cache_page`] — tower [`Layer`] that caches full GET/HEAD responses.
//!   Only status 200 is cached; skips when `Cache-Control: no-store`
//!   or `Set-Cookie` appears on the response.
//! - [`CachePlugin`] — empty Plugin impl so other plugins can name
//!   "cache" as a dependency.
//!
//! ## Deferred past v0
//!
//! - `get_or_set` helper that fills on miss inside a single round-trip.
//! - Versioned keys + `incr/decr` atomic ops.
//! - Memcached backend.
//! - Distributed cache invalidation (tag-based).
//! - ETag / 304 conditional caching inside `cache_page` — the current
//!   implementation always serves the cached body in full.

use std::collections::HashMap;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use http::header::{CACHE_CONTROL, HeaderValue, VARY};
use serde::{Serialize, de::DeserializeOwned};
use sqlx::SqlitePool;
use tokio::sync::Mutex;
use tower_http::compression::CompressionLayer;
use tower_http::set_header::SetResponseHeaderLayer;
use umbral::prelude::*;

pub mod cache_page;
pub use cache_page::cache_page;

// ── Ambient cache handle ─────────────────────────────────────────────────────

/// Process-wide ambient cache, set once during `App::build()` (or manually
/// by calling [`CachePlugin::init`]). `cache_page` reads this automatically.
static AMBIENT_CACHE: OnceLock<Cache> = OnceLock::new();

/// Return the ambient cache, or `None` if [`CachePlugin::init`] hasn't run.
pub fn ambient() -> Option<&'static Cache> {
    AMBIENT_CACHE.get()
}

// ── Error type ───────────────────────────────────────────────────────────────

/// Error variants emitted by cache backends that can fail (Redis, SQLite).
/// `MemoryBackend` is infallible — its methods are fire-and-forget.
#[derive(Debug)]
pub enum CacheError {
    /// A Redis-level error (connection, protocol, server).
    #[cfg(feature = "redis")]
    Redis(redis::RedisError),
    /// A SQLite-level error.
    Sqlx(sqlx::Error),
    /// Any other I/O or configuration error.
    Other(String),
}

impl std::fmt::Display for CacheError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            #[cfg(feature = "redis")]
            CacheError::Redis(e) => write!(f, "cache redis error: {e}"),
            CacheError::Sqlx(e) => write!(f, "cache sqlite error: {e}"),
            CacheError::Other(s) => write!(f, "cache error: {s}"),
        }
    }
}

impl std::error::Error for CacheError {}

#[cfg(feature = "redis")]
impl From<redis::RedisError> for CacheError {
    fn from(e: redis::RedisError) -> Self {
        CacheError::Redis(e)
    }
}

impl From<sqlx::Error> for CacheError {
    fn from(e: sqlx::Error) -> Self {
        CacheError::Sqlx(e)
    }
}

// ── CacheBackend trait ───────────────────────────────────────────────────────

/// Bytes-in / bytes-out backend. All methods are async because the
/// SQLite and Redis implementations need to be.
///
/// `get_bytes` / `set_bytes` / `delete` / `clear` are infallible at the
/// trait level — backends swallow errors internally and log them rather
/// than propagating. Constructors (`new`, `connect`) surface errors via
/// [`CacheError`] so misconfiguration is caught at boot.
#[async_trait]
pub trait CacheBackend: Send + Sync {
    async fn get(&self, key: &str) -> Option<Vec<u8>>;
    async fn set(&self, key: &str, value: Vec<u8>, ttl: Option<Duration>);
    async fn delete(&self, key: &str);
    async fn clear(&self);

    /// Store a value AND index its key under each tag for later `bust_tag`.
    /// Default: ignore tags (TTL-only invalidation).
    async fn set_tagged(&self, key: &str, value: Vec<u8>, ttl: Option<Duration>, _tags: &[String]) {
        self.set(key, value, ttl).await;
    }
    /// Delete every key indexed under `tag`, then the tag itself.
    /// Default: no-op (backend relies on TTL).
    async fn bust_tag(&self, _tag: &str) {}
}

/// Result of a `get_or_compute_tagged` miss-compute.
pub struct Computed<T> {
    pub value: T,
    /// `None` opts this value out of caching (e.g. a volatile decision).
    pub store: Option<StoreSpec>,
}

pub struct StoreSpec {
    pub tags: Vec<String>,
    pub ttl: Option<Duration>,
}

// ── Cache handle ─────────────────────────────────────────────────────────────

/// Upper bound on the number of per-tag entries `BustLog.last` keeps (gaps6
/// #19). The map is compacted down to this many most-recently-busted tags once
/// it grows past twice this, so a long-lived process with high-cardinality
/// tags (`media:doc:<id>`) can't leak memory one-entry-per-tag-ever-busted.
const BUST_LOG_CAP: usize = 8192;

/// Process-wide bust bookkeeping shared by every clone of a [`Cache`] handle,
/// used to detect a `bust_tag` that races a miss-compute (gaps6 #12). A single
/// monotonic `counter` advances on each bust; `last` remembers, per tag, the
/// epoch at which it was most recently busted. The map is the source of truth
/// for the staleness decision (read under its own lock); the counter only hands
/// out the "epoch" a caller captures before computing a cacheable decision.
#[derive(Default)]
struct BustLog {
    counter: std::sync::atomic::AtomicU64,
    last: Mutex<HashMap<String, u64>>,
}

impl BustLog {
    fn current(&self) -> u64 {
        self.counter.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// Advance the epoch and stamp `tag` with it. Called BEFORE the backend
    /// evicts the tag's keys, so a concurrent guarded store re-checking the log
    /// can never observe the eviction without also observing the epoch bump.
    async fn record(&self, tag: &str) {
        let e = self
            .counter
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst)
            + 1;
        let mut last = self.last.lock().await;
        last.insert(tag.to_string(), e);
        // gaps6 #19: bound the map. Once it grows past twice the cap, keep only
        // the `BUST_LOG_CAP` most-recently-busted tags (largest epochs). Dropping
        // older entries can, in the astronomically unlikely worst case (a store
        // whose compute window outlived `BUST_LOG_CAP` distinct busts), miss one
        // invalidation — bounded by that decision's TTL, the documented backstop.
        // Amortized O(1): one O(n) compaction per `BUST_LOG_CAP` inserts.
        if last.len() > BUST_LOG_CAP * 2 {
            let mut entries: Vec<(String, u64)> = last.drain().collect();
            entries.sort_unstable_by_key(|e| std::cmp::Reverse(e.1));
            entries.truncate(BUST_LOG_CAP);
            *last = entries.into_iter().collect();
        }
    }

    /// True if any of `tags` was busted at an epoch after `since`.
    async fn busted_since(&self, tags: &[String], since: u64) -> bool {
        let last = self.last.lock().await;
        tags.iter().any(|t| last.get(t).is_some_and(|&e| e > since))
    }
}

/// Public handle. Owns its backend behind an Arc so views can clone
/// it freely (typically stashed in the request context or accessed via
/// the ambient [`AMBIENT_CACHE`]).
#[derive(Clone)]
pub struct Cache {
    backend: Arc<dyn CacheBackend>,
    /// Shared across every clone so a bust on one handle is visible to a
    /// guarded store on another (they're all the same process-wide cache).
    bust_log: Arc<BustLog>,
}

impl Cache {
    /// Build a cache backed by a freshly-allocated [`MemoryBackend`].
    pub fn memory() -> Self {
        Self::with_backend(Arc::new(MemoryBackend::default()))
    }

    /// Build a cache backed by a SQLite table. The constructor
    /// creates the table on first call; it's idempotent.
    pub async fn sqlite(pool: SqlitePool) -> Result<Self, CacheError> {
        let backend = SqliteBackend::new(pool).await?;
        Ok(Self::with_backend(Arc::new(backend)))
    }

    /// Build a cache backed by Redis.
    ///
    /// `url` is a Redis connection string: `redis://[user:pass@]host:port/[db]`.
    /// Examples: `redis://localhost:6379/0`, `redis://:password@redis.example.com:6379`.
    ///
    /// The underlying [`redis::aio::ConnectionManager`] reconnects automatically
    /// on dropped connections so the handle is safe to clone and reuse for the
    /// lifetime of the process.
    #[cfg(feature = "redis")]
    pub async fn redis(url: &str) -> Result<Self, CacheError> {
        let backend = RedisBackend::connect(url).await?;
        Ok(Self::with_backend(Arc::new(backend)))
    }

    /// Wrap an arbitrary backend.
    pub fn with_backend(backend: Arc<dyn CacheBackend>) -> Self {
        Self {
            backend,
            bust_log: Arc::new(BustLog::default()),
        }
    }

    /// Look up a key, deserialise to T. Returns None on miss, on
    /// expiry, or on a decode error (the entry is treated as
    /// poisoned and ignored rather than crashing the caller).
    pub async fn get<T: DeserializeOwned>(&self, key: &str) -> Option<T> {
        let bytes = self.backend.get(key).await?;
        serde_json::from_slice(&bytes).ok()
    }

    /// Set a key. The value is serialised with serde_json. `ttl =
    /// None` means no expiry.
    pub async fn set<T: Serialize + ?Sized>(
        &self,
        key: &str,
        value: &T,
        ttl: Option<Duration>,
    ) -> Result<(), serde_json::Error> {
        let bytes = serde_json::to_vec(value)?;
        self.backend.set(key, bytes, ttl).await;
        Ok(())
    }

    pub async fn delete(&self, key: &str) {
        self.backend.delete(key).await;
    }

    pub async fn clear(&self) {
        self.backend.clear().await;
    }

    pub async fn bust_tag(&self, tag: &str) {
        // gaps6 #12: stamp the bust epoch BEFORE evicting, so a guarded store
        // racing this bust observes the epoch bump.
        self.bust_log.record(tag).await;
        self.backend.bust_tag(tag).await;
    }

    pub async fn get_or_compute_tagged<T, Fut>(&self, key: &str, compute: impl FnOnce() -> Fut) -> T
    where
        T: Serialize + DeserializeOwned,
        Fut: std::future::Future<Output = Computed<T>>,
    {
        if let Some(hit) = self.get::<T>(key).await {
            return hit;
        }
        // gaps7 #33 / CACHE-1: capture bust epoch BEFORE computing and re-check
        // before+after storing so a concurrent bust never gets overwritten by
        // a stale computed value.
        let since_epoch = self.bust_log.current();
        let c = compute().await;
        if let Some(spec) = c.store {
            if !self.bust_log.busted_since(&spec.tags, since_epoch).await {
                if let Ok(bytes) = serde_json::to_vec(&c.value) {
                    self.backend
                        .set_tagged(key, bytes, spec.ttl, &spec.tags)
                        .await;
                    if self.bust_log.busted_since(&spec.tags, since_epoch).await {
                        self.backend.delete(key).await;
                    }
                }
            }
        }
        c.value
    }

    // ── Raw bytes access for cache_page (avoids double-serialisation) ──

    pub(crate) async fn get_bytes_raw(&self, key: &str) -> Option<Vec<u8>> {
        self.backend.get(key).await
    }

    pub(crate) async fn set_bytes_raw(&self, key: &str, bytes: Vec<u8>, ttl: Option<Duration>) {
        self.backend.set(key, bytes, ttl).await;
    }
}

/// Implements the core `umbral::cache::TaggedCache` contract so other
/// plugins (e.g. umbral-storage) can reach a tagged cache ambiently
/// without depending on this crate.
#[async_trait]
impl umbral::cache::TaggedCache for Cache {
    async fn get_bool(&self, key: &str) -> Option<bool> {
        self.get::<bool>(key).await
    }

    async fn set_tagged_bool(
        &self,
        key: &str,
        value: bool,
        ttl: Option<Duration>,
        tags: &[String],
    ) {
        if let Ok(bytes) = serde_json::to_vec(&value) {
            self.backend.set_tagged(key, bytes, ttl, tags).await;
        }
    }

    async fn bust_tag(&self, tag: &str) {
        // gaps6 #12: record the bust epoch before evicting (see the inherent
        // `Cache::bust_tag`).
        self.bust_log.record(tag).await;
        self.backend.bust_tag(tag).await;
    }

    async fn bust_epoch(&self) -> u64 {
        self.bust_log.current()
    }

    /// Guarded store closing the miss-compute/bust write-skew race (gaps6 #12).
    ///
    /// A pre-check skips the store outright when a relevant bust already
    /// landed. The store then runs, and a POST-check compensates for a bust
    /// that raced the store itself: because `bust_tag` stamps the epoch before
    /// it evicts, any bust whose eviction could have missed our not-yet-written
    /// value is guaranteed to be visible to this post-check, which then deletes
    /// the value we just wrote. Either the racing bust's own eviction removed
    /// it, or this does — so a decision invalidated between epoch capture and
    /// store never survives to its TTL.
    async fn set_tagged_bool_guarded(
        &self,
        key: &str,
        value: bool,
        ttl: Option<Duration>,
        tags: &[String],
        since_epoch: u64,
    ) -> bool {
        if self.bust_log.busted_since(tags, since_epoch).await {
            return false;
        }
        let Ok(bytes) = serde_json::to_vec(&value) else {
            return false;
        };
        self.backend.set_tagged(key, bytes, ttl, tags).await;
        if self.bust_log.busted_since(tags, since_epoch).await {
            self.backend.delete(key).await;
            return false;
        }
        true
    }
}

// ── MemoryBackend ────────────────────────────────────────────────────────────

struct MemoryEntry {
    value: Vec<u8>,
    expires_at: Option<DateTime<Utc>>,
}

fn expiry(ttl: Option<Duration>) -> Option<DateTime<Utc>> {
    ttl.and_then(|d| {
        chrono::Duration::from_std(d)
            .ok()
            .and_then(|cd| Utc::now().checked_add_signed(cd))
    })
}

#[derive(Default)]
struct MemoryState {
    values: HashMap<String, MemoryEntry>,
    tags: HashMap<String, std::collections::HashSet<String>>,
}

impl MemoryState {
    /// Remove `key` from every tag set that references it, dropping any
    /// tag entry left empty. Keeps `bust_tag` accurate after a delete,
    /// clear, or re-tag.
    fn untag(&mut self, key: &str) {
        self.tags.retain(|_, keys| {
            keys.remove(key);
            !keys.is_empty()
        });
    }
}

#[derive(Default)]
pub struct MemoryBackend {
    inner: Mutex<MemoryState>,
}

#[async_trait]
impl CacheBackend for MemoryBackend {
    async fn get(&self, key: &str) -> Option<Vec<u8>> {
        let mut st = self.inner.lock().await;
        if let Some(entry) = st.values.get(key) {
            if let Some(exp) = entry.expires_at {
                if Utc::now() >= exp {
                    st.values.remove(key);
                    return None;
                }
            }
            return Some(entry.value.clone());
        }
        None
    }

    async fn set(&self, key: &str, value: Vec<u8>, ttl: Option<Duration>) {
        let expires_at = expiry(ttl);
        let mut st = self.inner.lock().await;
        st.values
            .insert(key.to_string(), MemoryEntry { value, expires_at });
        // gaps7 #151: plain `set` overwrites any prior tagged entry, so prune
        // stale tag memberships to avoid a later `bust_tag` on an old tag
        // evicting the newly-stored untagged value.
        st.untag(key);
    }

    async fn delete(&self, key: &str) {
        let mut st = self.inner.lock().await;
        st.values.remove(key);
        st.untag(key);
    }

    async fn clear(&self) {
        let mut st = self.inner.lock().await;
        st.values.clear();
        st.tags.clear();
    }

    async fn set_tagged(&self, key: &str, value: Vec<u8>, ttl: Option<Duration>, tags: &[String]) {
        let expires_at = expiry(ttl);
        let mut st = self.inner.lock().await;
        st.values
            .insert(key.to_string(), MemoryEntry { value, expires_at });
        st.untag(key);
        for t in tags {
            st.tags
                .entry(t.clone())
                .or_default()
                .insert(key.to_string());
        }
    }

    async fn bust_tag(&self, tag: &str) {
        let mut st = self.inner.lock().await;
        if let Some(keys) = st.tags.remove(tag) {
            for k in keys {
                st.values.remove(&k);
            }
        }
    }
}

// ── SqliteBackend ────────────────────────────────────────────────────────────
//
// CLAUDE.md exception — backend-specific raw SQL is allowed here.
//
// The original blockers (no `Vec<u8>` field type, no `upsert`
// terminal) both shipped in subsequent commits — see
// `SqlType::Bytes` and `Manager::upsert`. The remaining reason this
// backend keeps `sqlx::query(...)` calls:
//
//   `SqliteBackend` takes an EXPLICIT `SqlitePool` by design (not
//   the framework's ambient pool). The ORM's `Manager` terminals
//   read `umbral::db::pool()` for ambient routing; binding them to
//   a different pool requires an `Manager::upsert_with(&pool, ...)`
//   escape hatch that doesn't yet exist. Adding it lands when the
//   first non-ambient-pool consumer asks for it.
//
// `Cache::sqlite(pool)` is the explicit-pool entry point — a user
// who calls it opted into SQLite by name AND into a pool that may
// be separate from the framework's main pool (cache I/O frequently
// runs against its own smaller, dedicated pool). The Redis backend
// below handles the non-SQLite case; an eventual `PgBackend` would
// be its own sibling.

/// SQLite-backed cache. Table: `umbral_cache(key TEXT PRIMARY KEY,
/// value BLOB NOT NULL, expires_at TIMESTAMP NULL)`. Expired rows
/// are skipped on read and removed by [`SqliteBackend::sweep`] for
/// periodic cleanup.
pub struct SqliteBackend {
    pool: SqlitePool,
}

impl SqliteBackend {
    pub async fn new(pool: SqlitePool) -> Result<Self, CacheError> {
        sqlx::query(
            "CREATE TABLE IF NOT EXISTS umbral_cache (
                key        TEXT PRIMARY KEY,
                value      BLOB NOT NULL,
                expires_at TIMESTAMP NULL
            )",
        )
        .execute(&pool)
        .await
        .map_err(CacheError::Sqlx)?;
        sqlx::query(
            "CREATE TABLE IF NOT EXISTS umbral_cache_tag (
                tag TEXT NOT NULL,
                key TEXT NOT NULL,
                PRIMARY KEY (tag, key)
            )",
        )
        .execute(&pool)
        .await
        .map_err(CacheError::Sqlx)?;
        Ok(Self { pool })
    }

    /// Remove every expired row. Call from a periodic task; reads
    /// already skip expired rows so a call is never required for
    /// correctness, only for keeping the table small.
    pub async fn sweep(&self) -> Result<u64, CacheError> {
        let result = sqlx::query(
            "DELETE FROM umbral_cache WHERE expires_at IS NOT NULL AND expires_at <= ?",
        )
        .bind(Utc::now())
        .execute(&self.pool)
        .await
        .map_err(CacheError::Sqlx)?;
        Ok(result.rows_affected())
    }

    async fn upsert_value(&self, key: &str, value: Vec<u8>, ttl: Option<Duration>) {
        let expires_at = ttl.and_then(|d| {
            chrono::Duration::from_std(d)
                .ok()
                .and_then(|cd| Utc::now().checked_add_signed(cd))
        });
        // BROKEN-12: log swallowed write errors. A cache backend is
        // best-effort (a failed write must not break the request), but a
        // locked SQLite / dead pool that no-ops every write forever should
        // not be invisible — the trait doc promised "and log them".
        if let Err(e) = sqlx::query(
            "INSERT INTO umbral_cache (key, value, expires_at) VALUES (?, ?, ?)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value, expires_at = excluded.expires_at",
        )
        .bind(key)
        .bind(value)
        .bind(expires_at)
        .execute(&self.pool)
        .await
        {
            tracing::warn!(error = %e, key, "umbral-cache: SQLite cache set failed (swallowed)");
        }
    }

    async fn untag_key(&self, key: &str) {
        if let Err(e) = sqlx::query("DELETE FROM umbral_cache_tag WHERE key = ?")
            .bind(key)
            .execute(&self.pool)
            .await
        {
            tracing::warn!(error = %e, key, "umbral-cache: SQLite cache tag index prune failed (swallowed)");
        }
    }
}

#[async_trait]
impl CacheBackend for SqliteBackend {
    async fn get(&self, key: &str) -> Option<Vec<u8>> {
        let row: Option<(Vec<u8>, Option<DateTime<Utc>>)> = match sqlx::query_as(
            "SELECT value, expires_at FROM umbral_cache WHERE key = ?",
        )
        .bind(key)
        .fetch_optional(&self.pool)
        .await
        {
            Ok(r) => r,
            Err(e) => {
                // gaps7 #149: log swallowed read errors so a locked or broken
                // SQLite cache doesn't silently degrade to 100% misses.
                tracing::warn!(error = %e, key, "umbral-cache: SQLite cache get failed (swallowed)");
                return None;
            }
        };
        let (value, expires_at) = row?;
        if let Some(exp) = expires_at {
            if Utc::now() >= exp {
                return None;
            }
        }
        Some(value)
    }

    async fn set(&self, key: &str, value: Vec<u8>, ttl: Option<Duration>) {
        self.upsert_value(key, value, ttl).await;
        // gaps7 #151: prune prior tag memberships on plain overwrite.
        self.untag_key(key).await;
    }

    async fn delete(&self, key: &str) {
        if let Err(e) = sqlx::query("DELETE FROM umbral_cache WHERE key = ?")
            .bind(key)
            .execute(&self.pool)
            .await
        {
            tracing::warn!(error = %e, key, "umbral-cache: SQLite cache delete failed (swallowed)");
        }
        // Prune the tag index too, mirroring MemoryBackend::untag. Otherwise
        // a stale (tag, key) row can survive a delete and, if the key name
        // is later reused untagged (or under a different tag), a bust_tag on
        // the old tag would wrongly evict the reused key's live value.
        self.untag_key(key).await;
    }

    async fn clear(&self) {
        if let Err(e) = sqlx::query("DELETE FROM umbral_cache")
            .execute(&self.pool)
            .await
        {
            tracing::warn!(error = %e, "umbral-cache: SQLite cache clear failed (swallowed)");
        }
        if let Err(e) = sqlx::query("DELETE FROM umbral_cache_tag")
            .execute(&self.pool)
            .await
        {
            tracing::warn!(error = %e, "umbral-cache: SQLite cache tag index clear failed (swallowed)");
        }
    }

    async fn set_tagged(&self, key: &str, value: Vec<u8>, ttl: Option<Duration>, tags: &[String]) {
        self.upsert_value(key, value, ttl).await;
        // Prune the key's prior tag rows before inserting the current set,
        // mirroring MemoryBackend::untag — otherwise a re-tag leaves the key
        // indexed under its old tags too, and a bust_tag on a now-stale tag
        // would wrongly evict a value that was re-tagged away from it.
        self.untag_key(key).await;
        for t in tags {
            if let Err(e) = sqlx::query(
                "INSERT INTO umbral_cache_tag (tag, key) VALUES (?, ?) ON CONFLICT DO NOTHING",
            )
            .bind(t)
            .bind(key)
            .execute(&self.pool)
            .await
            {
                tracing::warn!(error = %e, key, tag = %t, "umbral-cache: SQLite cache tag index insert failed (swallowed)");
            }
        }
    }

    async fn bust_tag(&self, tag: &str) {
        if let Err(e) = sqlx::query(
            "DELETE FROM umbral_cache WHERE key IN (SELECT key FROM umbral_cache_tag WHERE tag = ?)",
        )
        .bind(tag)
        .execute(&self.pool)
        .await
        {
            tracing::warn!(error = %e, tag, "umbral-cache: SQLite cache bust_tag value delete failed (swallowed)");
        }
        if let Err(e) = sqlx::query("DELETE FROM umbral_cache_tag WHERE tag = ?")
            .bind(tag)
            .execute(&self.pool)
            .await
        {
            tracing::warn!(error = %e, tag, "umbral-cache: SQLite cache bust_tag index delete failed (swallowed)");
        }
    }
}

// ── RedisBackend ─────────────────────────────────────────────────────────────

/// Redis-backed cache. Requires the `redis` cargo feature.
///
/// Uses `redis::aio::ConnectionManager` for automatic reconnection. TTL
/// is stored natively via Redis `PSETEX` (millisecond precision, matching
/// Memory/SQLite for sub-second TTLs) when a duration is supplied, so
/// expiry is handled server-side and does not require a background sweep.
///
/// gaps4 #21: every key is namespaced under [`Self::DEFAULT_PREFIX`], and
/// `clear()` deletes only keys under that prefix (via `SCAN` + `UNLINK`) — NOT
/// `FLUSHDB`, which would wipe every co-tenant of a shared Redis (sessions,
/// rate limits, queues, another app). Point the backend at its own logical DB
/// too if you can, but the prefix means a shared DB is no longer a data-loss
/// footgun.
#[cfg(feature = "redis")]
pub struct RedisBackend {
    client: redis::aio::ConnectionManager,
    prefix: String,
}

#[cfg(feature = "redis")]
impl RedisBackend {
    /// Connect to Redis at `url`. Returns a ready-to-use backend or a
    /// [`CacheError::Redis`] if the initial connection fails.
    ///
    /// `url` form: `redis://[user:pass@]host:port/[db]`
    /// Example: `redis://localhost:6379/0`
    pub async fn connect(url: &str) -> Result<Self, CacheError> {
        Self::connect_with_prefix(url, Self::DEFAULT_PREFIX).await
    }

    /// The key namespace. Every entry is stored as `<prefix><key>`, and
    /// `clear()` deletes exactly `<prefix>*`.
    pub const DEFAULT_PREFIX: &'static str = "umbral:cache:";

    /// [`Self::connect`] with a custom key prefix — set one per app when
    /// several umbral apps share one Redis DB so their caches don't collide
    /// and each `clear()` stays scoped to its own app.
    pub async fn connect_with_prefix(url: &str, prefix: &str) -> Result<Self, CacheError> {
        let client = redis::Client::open(url).map_err(CacheError::Redis)?;
        // gaps8 #43: bound the connect. redis-rs 0.27's default
        // `ConnectionManagerConfig` retries with `factor = 100` (a tokio-retry
        // millisecond leftover that backon reads as a MULTIPLIER) on top of a 1 s
        // minimum delay, six times, with no connection or response timeout, so an
        // unreachable Redis takes five to ten minutes to produce its first error
        // and the boot looks hung. Factor 2 and two retries give a refused port
        // roughly 1 s + 2 s before the error; the timeouts bound a blackholed host.
        let config = redis::aio::ConnectionManagerConfig::new()
            .set_factor(2)
            .set_number_of_retries(2)
            .set_connection_timeout(std::time::Duration::from_secs(5))
            .set_response_timeout(std::time::Duration::from_secs(5));
        let manager = redis::aio::ConnectionManager::new_with_config(client, config)
            .await
            .map_err(|e| {
                // Keep the redis error type (callers match on `CacheError::Redis`),
                // and say which server, with any password in the URL masked.
                CacheError::Redis(redis::RedisError::from((
                    redis::ErrorKind::IoError,
                    "Redis unreachable",
                    format!("{}: {e}", umbral::settings::redact_url_userinfo(url)),
                )))
            })?;
        Ok(Self {
            client: manager,
            prefix: prefix.to_string(),
        })
    }

    /// Namespace a caller key under this backend's prefix.
    fn k(&self, key: &str) -> String {
        format!("{}{key}", self.prefix)
    }

    /// The reverse-index key holding `key`'s current tag set (gaps6 #11).
    fn keytags_key(&self, key: &str) -> String {
        self.k(&format!("ukeytags:{key}"))
    }

    /// Strip this backend's prefix off a namespaced member, recovering the
    /// raw key (gaps6 #11 — `bust_tag` only has namespaced members from
    /// `SMEMBERS`, but the reverse index is keyed by the raw key).
    fn unprefixed<'a>(&self, member: &'a str) -> &'a str {
        member.strip_prefix(&self.prefix).unwrap_or(member)
    }

    async fn set_value_only(&self, key: &str, value: Vec<u8>, ttl: Option<Duration>) {
        use redis::AsyncCommands;
        let mut conn = self.client.clone();
        let namespaced = self.k(key);
        // BROKEN-12: log swallowed errors — a dead Redis that no-ops every
        // write should not be silent (the trait doc promised "and log them").
        // gaps7 #150: use PSETEX (millisecond precision) so sub-second TTLs
        // match Memory/SQLite instead of rounding up to 1s.
        let res: Result<(), _> = if let Some(dur) = ttl {
            let ms = u64::try_from(dur.as_millis()).unwrap_or(u64::MAX).max(1);
            conn.pset_ex(&namespaced, value, ms).await
        } else {
            conn.set(&namespaced, value).await
        };
        if let Err(e) = res {
            tracing::warn!(error = %e, key = %namespaced, "umbral-cache: Redis cache set failed (swallowed)");
        }
    }

    async fn untag_key(&self, key: &str) {
        use redis::AsyncCommands;
        let mut conn = self.client.clone();
        let member = self.k(key);
        let keytags_key = self.keytags_key(key);
        let old_tags: Vec<String> = match conn.smembers(&keytags_key).await {
            Ok(v) => v,
            Err(e) => {
                tracing::warn!(error = %e, key, "umbral-cache: Redis cache keytags SMEMBERS failed (swallowed)");
                Vec::new()
            }
        };
        for t in &old_tags {
            let tag_key = self.k(&format!("utag:{t}"));
            if let Err(e) = conn.srem::<_, _, ()>(&tag_key, &member).await {
                tracing::warn!(error = %e, key, tag = %t, "umbral-cache: Redis cache tag index SREM (prune) failed (swallowed)");
            }
        }
        if !old_tags.is_empty() {
            if let Err(e) = conn.del::<_, ()>(&keytags_key).await {
                tracing::warn!(error = %e, key, "umbral-cache: Redis cache keytags DEL failed (swallowed)");
            }
        }
    }
}

#[cfg(feature = "redis")]
#[async_trait]
impl CacheBackend for RedisBackend {
    async fn get(&self, key: &str) -> Option<Vec<u8>> {
        use redis::AsyncCommands;
        let mut conn = self.client.clone();
        match conn.get::<_, Option<Vec<u8>>>(self.k(key)).await {
            Ok(v) => v,
            Err(e) => {
                // gaps7 #149: log swallowed read errors so a dead Redis doesn't
                // silently degrade to 100% misses.
                tracing::warn!(error = %e, key, "umbral-cache: Redis cache get failed (swallowed)");
                None
            }
        }
    }

    async fn set(&self, key: &str, value: Vec<u8>, ttl: Option<Duration>) {
        self.set_value_only(key, value, ttl).await;
        // gaps7 #151: prune prior tag memberships on plain overwrite.
        self.untag_key(key).await;
    }

    async fn delete(&self, key: &str) {
        use redis::AsyncCommands;
        let mut conn = self.client.clone();
        let member = self.k(key);
        // Prune the reverse index too (gaps6 #11), mirroring
        // Memory/SqliteBackend — otherwise a stale (tag, key) membership
        // survives and a later bust_tag on the old tag wrongly evicts a
        // reused key name.
        self.untag_key(key).await;
        if let Err(e) = conn.del::<_, ()>(&member).await {
            tracing::warn!(error = %e, key, "umbral-cache: Redis cache delete failed (swallowed)");
        }
    }

    async fn clear(&self) {
        // gaps4 #21: delete only THIS cache's keys, never `FLUSHDB`. SCAN the
        // keyspace for `<prefix>*` in batches and UNLINK (non-blocking DEL) each
        // batch, so a Redis DB shared with sessions / rate-limits / another app
        // keeps its unrelated keys.
        use redis::AsyncCommands;
        let mut conn = self.client.clone();
        let pattern = format!("{}*", self.prefix);
        let mut cursor: u64 = 0;
        loop {
            let scan: redis::RedisResult<(u64, Vec<String>)> = redis::cmd("SCAN")
                .arg(cursor)
                .arg("MATCH")
                .arg(&pattern)
                .arg("COUNT")
                .arg(512)
                .query_async(&mut conn)
                .await;
            let (next, keys) = match scan {
                Ok(v) => v,
                Err(e) => {
                    tracing::warn!(error = %e, "umbral-cache: Redis cache clear SCAN failed (swallowed)");
                    return;
                }
            };
            if !keys.is_empty() {
                if let Err(e) = conn.unlink::<_, ()>(keys).await {
                    tracing::warn!(error = %e, "umbral-cache: Redis cache clear UNLINK failed (swallowed)");
                }
            }
            cursor = next;
            if cursor == 0 {
                break;
            }
        }
    }

    // gaps6 #11: `ukeytags:<key>` is a per-key reverse index of its current
    // tags, kept in sync so delete/clear/retag can prune the key out of
    // every `utag:<tag>` set it used to belong to — mirroring
    // Memory/SqliteBackend::untag. Without it a stale (tag, key) membership
    // could survive a retag and a later bust_tag on the old tag would
    // wrongly evict a reused key name.
    async fn set_tagged(&self, key: &str, value: Vec<u8>, ttl: Option<Duration>, tags: &[String]) {
        use redis::AsyncCommands;
        let mut conn = self.client.clone();
        let member = self.k(key);
        let keytags_key = self.keytags_key(key);

        self.untag_key(key).await;
        self.set_value_only(key, value, ttl).await;
        for t in tags {
            let tag_key = self.k(&format!("utag:{t}"));
            if let Err(e) = conn.sadd::<_, _, ()>(&tag_key, &member).await {
                tracing::warn!(error = %e, key, tag = %t, "umbral-cache: Redis cache tag index SADD failed (swallowed)");
            }
            if let Err(e) = conn.sadd::<_, _, ()>(&keytags_key, t).await {
                tracing::warn!(error = %e, key, tag = %t, "umbral-cache: Redis cache keytags SADD failed (swallowed)");
            }
        }
    }

    async fn bust_tag(&self, tag: &str) {
        use redis::AsyncCommands;
        let mut conn = self.client.clone();
        let set_key = self.k(&format!("utag:{tag}"));
        let members: Vec<String> = match conn.smembers(&set_key).await {
            Ok(m) => m,
            Err(e) => {
                tracing::warn!(error = %e, tag, "umbral-cache: Redis cache bust_tag SMEMBERS failed (swallowed)");
                Vec::new()
            }
        };
        // Members are already namespaced (stored via self.k(key) in set_tagged
        // above) — delete them directly, do NOT re-apply self.k here.
        for m in &members {
            // gaps6 #11: also prune this key out of any OTHER tag sets it
            // still belongs to, so a dangling reference to an evicted key
            // can't linger under a different tag.
            let raw_key = self.unprefixed(m);
            let keytags_key = self.keytags_key(raw_key);
            let other_tags: Vec<String> = match conn.smembers(&keytags_key).await {
                Ok(v) => v,
                Err(e) => {
                    tracing::warn!(error = %e, tag, member = %m, "umbral-cache: Redis cache bust_tag keytags SMEMBERS failed (swallowed)");
                    Vec::new()
                }
            };
            for t in &other_tags {
                if t == tag {
                    continue;
                }
                let other_tag_key = self.k(&format!("utag:{t}"));
                if let Err(e) = conn.srem::<_, _, ()>(&other_tag_key, m).await {
                    tracing::warn!(error = %e, tag = %t, member = %m, "umbral-cache: Redis cache bust_tag cross-tag SREM failed (swallowed)");
                }
            }
            if let Err(e) = conn.del::<_, ()>(&keytags_key).await {
                tracing::warn!(error = %e, member = %m, "umbral-cache: Redis cache bust_tag keytags DEL failed (swallowed)");
            }
            if let Err(e) = conn.del::<_, ()>(m).await {
                tracing::warn!(error = %e, tag, member = %m, "umbral-cache: Redis cache bust_tag DEL member failed (swallowed)");
            }
        }
        if let Err(e) = conn.del::<_, ()>(&set_key).await {
            tracing::warn!(error = %e, tag, "umbral-cache: Redis cache bust_tag DEL tag set failed (swallowed)");
        }
    }
}

// ── CacheHeaders config ──────────────────────────────────────────────────────

/// Opt-in HTTP response-header config for `CachePlugin`.
///
/// Both knobs are **off by default** — wiring a `CachePlugin` without calling
/// [`CachePlugin::with_compression`] or [`CachePlugin::cache_control`] leaves
/// the response pipeline unchanged.
///
/// They are independent of and composable with the server-side `cache_page`
/// store: `cache_page` caches full response bodies, while these knobs emit
/// HTTP headers that tell downstream clients and proxies how to treat responses.
///
/// # Example
///
/// ```ignore
/// App::builder()
///     .plugin(
///         CachePlugin::new(Cache::memory())
///             .with_compression()
///             .cache_control("public, max-age=3600")
///             .vary("Accept-Encoding"),
///     )
///     .build()
///     .await?;
/// ```
#[derive(Debug, Clone, Default)]
pub struct CacheHeaders {
    /// When `true`, applies `tower_http::compression::CompressionLayer` to the
    /// router. The layer negotiates encoding with the client via
    /// `Accept-Encoding` and compresses responses with gzip, brotli, deflate,
    /// or zstd as available.
    pub compression: bool,
    /// When `Some(value)`, emits a `Cache-Control` response header on every
    /// response (using `SetResponseHeaderLayer::overriding`). The value is the
    /// raw directive string, e.g. `"public, max-age=3600"` or `"no-store"`.
    pub cache_control: Option<String>,
    /// When `Some(value)`, emits a `Vary` response header. Common value:
    /// `"Accept-Encoding"` to tell caches that responses differ by encoding.
    pub vary: Option<String>,
}

// ── CachePlugin ──────────────────────────────────────────────────────────────

/// The plugin. Carries no models, no routes — just a `Cache` handle it
/// installs as the ambient cache at boot, so `cache_page` and any handler
/// that calls [`ambient()`] find it without explicit dependency injection.
///
/// Idiomatic registration (the carried cache is wired in `on_ready`):
///
/// ```ignore
/// App::builder()
///     .plugin(CachePlugin::new(Cache::memory()))
///     // or: CachePlugin::new(Cache::redis("redis://localhost:6379/0").await?)
///     .build()?;
/// ```
///
/// `CachePlugin::init(cache)` remains for manual/test wiring outside the
/// plugin lifecycle.
///
/// ## Opt-in compression and Cache-Control headers
///
/// ```ignore
/// CachePlugin::new(Cache::memory())
///     .with_compression()               // enables gzip/br/zstd negotiation
///     .cache_control("public, max-age=3600")
///     .vary("Accept-Encoding")
/// ```
#[derive(Default)]
pub struct CachePlugin {
    /// Cache to install as the ambient handle in [`Plugin::on_ready`].
    /// `None` for the legacy unit-style registration (where the ambient
    /// cache is wired separately via [`CachePlugin::init`]).
    cache: Option<Cache>,
    /// Opt-in HTTP header + compression config. Default: nothing applied.
    headers: CacheHeaders,
}

impl CachePlugin {
    /// Build the plugin carrying `cache`. The idiomatic
    /// `App::builder().plugin(CachePlugin::new(Cache::memory()))` then
    /// installs it as the ambient handle at boot (BROKEN-9) — no separate
    /// `init` call, so `cache_page` actually caches.
    pub fn new(cache: Cache) -> Self {
        Self {
            cache: Some(cache),
            headers: CacheHeaders::default(),
        }
    }

    /// Store `cache` as the ambient handle directly, outside the plugin
    /// lifecycle. Prefer [`CachePlugin::new`] in app code; this stays for
    /// manual / test wiring. Calling it twice panics (same contract as
    /// `settings::init`).
    pub fn init(cache: Cache) {
        umbral::cache::set_ambient_tagged_cache(std::sync::Arc::new(cache.clone()));
        if AMBIENT_CACHE.set(cache).is_err() {
            panic!("CachePlugin::init called more than once");
        }
    }

    /// Enable response compression. Applies `tower_http::compression::CompressionLayer`
    /// to the router; negotiates gzip / brotli / deflate / zstd via `Accept-Encoding`.
    /// Default: off.
    pub fn with_compression(mut self) -> Self {
        self.headers.compression = true;
        self
    }

    /// Emit a `Cache-Control` header on every response. `value` is the raw
    /// directive string (e.g. `"public, max-age=3600"`, `"no-store"`).
    /// Default: not set.
    pub fn cache_control(mut self, value: impl Into<String>) -> Self {
        self.headers.cache_control = Some(value.into());
        self
    }

    /// Emit a `Vary` header on every response. Typically paired with
    /// [`with_compression`][Self::with_compression]: `"Accept-Encoding"` tells
    /// caches that different encodings are distinct variants of the same URL.
    /// Default: not set.
    pub fn vary(mut self, value: impl Into<String>) -> Self {
        self.headers.vary = Some(value.into());
        self
    }
}

impl Plugin for CachePlugin {
    fn name(&self) -> &'static str {
        "cache"
    }

    fn wrap_router(&self, router: Router) -> Router {
        let h = &self.headers;
        let mut router = router;

        // Cache-Control header (overriding — the plugin's policy takes
        // precedence over whatever a handler set).
        if let Some(ref val) = h.cache_control {
            if let Ok(hv) = HeaderValue::from_str(val) {
                router = router.layer(SetResponseHeaderLayer::overriding(CACHE_CONTROL, hv));
            } else {
                tracing::warn!(
                    value = %val,
                    "CachePlugin: cache_control value contains invalid header characters; \
                     Cache-Control header will NOT be emitted"
                );
            }
        }

        // Vary header (overriding).
        if let Some(ref val) = h.vary {
            if let Ok(hv) = HeaderValue::from_str(val) {
                router = router.layer(SetResponseHeaderLayer::overriding(VARY, hv));
            } else {
                tracing::warn!(
                    value = %val,
                    "CachePlugin: vary value contains invalid header characters; \
                     Vary header will NOT be emitted"
                );
            }
        }

        // Compression (outermost so the body is already compressed before any
        // header-setter above runs on the response on the way out).
        if h.compression {
            router = router.layer(CompressionLayer::new());
        }

        router
    }

    fn on_ready(
        &self,
        _ctx: &umbral::plugin::AppContext,
    ) -> Result<(), umbral::plugin::PluginError> {
        // BROKEN-9: registering the plugin must actually wire the cache,
        // otherwise `cache_page` silently no-ops on every request. If a
        // cache was supplied via `new`, install it as the ambient handle.
        match &self.cache {
            Some(cache) => {
                umbral::cache::set_ambient_tagged_cache(std::sync::Arc::new(cache.clone()));
                if AMBIENT_CACHE.set(cache.clone()).is_err() {
                    tracing::warn!(
                        "CachePlugin::new: an ambient cache was already installed (via \
                         CachePlugin::init or another CachePlugin); ignoring this one."
                    );
                }
            }
            None if AMBIENT_CACHE.get().is_none() => {
                tracing::warn!(
                    "CachePlugin registered with no cache and none set via CachePlugin::init — \
                     cache_page layers will silently no-op. Use \
                     CachePlugin::new(Cache::memory())."
                );
            }
            None => {}
        }
        Ok(())
    }
}

#[cfg(test)]
mod bust_log_tests {
    use super::{BUST_LOG_CAP, BustLog};

    /// gaps6 #19: `BustLog.last` must stay bounded no matter how many distinct
    /// tags are ever busted — otherwise a long-lived process leaks one entry
    /// per revoked `media:doc:<id>` forever.
    #[tokio::test]
    async fn bust_log_last_is_bounded_under_many_distinct_tags() {
        let log = BustLog::default();
        for i in 0..(BUST_LOG_CAP * 2 + 1) {
            log.record(&format!("media:doc:{i}")).await;
        }
        let len = log.last.lock().await.len();
        assert!(
            len <= BUST_LOG_CAP,
            "BustLog.last must compact to at most BUST_LOG_CAP ({BUST_LOG_CAP}); got {len}",
        );
    }

    /// Compaction keeps the MOST-RECENTLY-busted tags (largest epochs): a tag
    /// busted just before the compaction must still be detectable afterward.
    #[tokio::test]
    async fn compaction_retains_the_most_recent_busts() {
        let log = BustLog::default();
        // Fill to just under the compaction threshold.
        for i in 0..(BUST_LOG_CAP * 2 - 1) {
            log.record(&format!("old:{i}")).await;
        }
        let before = log.current();
        // Bust a fresh tag, then push past the threshold to trigger compaction.
        log.record("fresh:tag").await;
        for i in 0..5 {
            log.record(&format!("filler:{i}")).await;
        }
        // The fresh bust (epoch > `before`) must survive compaction.
        assert!(
            log.busted_since(&["fresh:tag".to_string()], before).await,
            "a recent bust must not be evicted by compaction",
        );
    }

    /// gaps7 #151: overwriting a tagged entry with a plain `set` must prune
    /// old tag memberships so a later `bust_tag` on the old tag does not evict
    /// the newly stored untagged value.
    #[tokio::test]
    async fn plain_set_prunes_prior_tag_membership_memory_and_sqlite() {
        use super::{CacheBackend, MemoryBackend, SqliteBackend};

        // MemoryBackend
        let mem = MemoryBackend::default();
        mem.set_tagged("k", b"v1".to_vec(), None, &["old".to_string()])
            .await;
        mem.set("k", b"v2".to_vec(), None).await;
        mem.bust_tag("old").await;
        assert_eq!(mem.get("k").await, Some(b"v2".to_vec()));

        // SqliteBackend
        let pool = sqlx::SqlitePool::connect("sqlite::memory:").await.unwrap();
        let sql = SqliteBackend::new(pool).await.unwrap();
        sql.set_tagged("k", b"v1".to_vec(), None, &["old".to_string()])
            .await;
        sql.set("k", b"v2".to_vec(), None).await;
        sql.bust_tag("old").await;
        assert_eq!(sql.get("k").await, Some(b"v2".to_vec()));
    }
}
