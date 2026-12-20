//! Signal-invalidated, bounded, TTL-backed slim user identity projection cache
//! (improvments #1).
//!
//! Mirrors `umbral_sessions::CachedDbStore` (Cycle F): caches the slim
//! `(id, is_active, is_staff, is_superuser)` projection for an authenticated
//! user so hot read paths (`db_session_var_layer`, `SessionAuthentication`)
//! avoid repeating `SELECT * FROM auth_user WHERE id = $1 AND is_active = true`
//! on every request.
//!
//! Two invalidation layers keep security invariants intact:
//! 1. **ORM signals (instant, in-process):** subscribes synchronously to
//!    `post_save:<table>`, `post_delete:<table>`, `bulk_post_save:<table>`,
//!    and `bulk_post_delete:<table>` so deactivation (`is_active = false`),
//!    role changes, password changes, and deletions evict immediately.
//! 2. **TTL (cross-process bound):** caps staleness against out-of-process or
//!    raw-SQL mutations.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, LazyLock, Mutex, RwLock};
use std::time::{Duration, Instant};

/// Configuration for the slim user-identity projection cache.
#[derive(Debug, Clone, Copy)]
pub struct UserIdentityCacheConfig {
    /// Maximum age of a cached entry before re-fetching from the database.
    pub ttl: Duration,
    /// Maximum number of cached user projections in memory.
    pub max_entries: usize,
}

impl Default for UserIdentityCacheConfig {
    fn default() -> Self {
        Self {
            ttl: Duration::from_secs(60),
            max_entries: 10_000,
        }
    }
}

/// The slim fields needed to construct an [`umbral::auth::Identity`] and
/// enforce `is_active` without hydrating the full user row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CachedUserProjection {
    pub id: String,
    pub is_active: bool,
    pub is_staff: bool,
    pub is_superuser: bool,
}

#[derive(Debug, Clone)]
struct Entry {
    projection: CachedUserProjection,
    valid_until: Instant,
}

#[derive(Debug)]
struct UserIdentityCache {
    config: UserIdentityCacheConfig,
    entries: Mutex<HashMap<(&'static str, String), Entry>>,
}

impl UserIdentityCache {
    fn new(config: UserIdentityCacheConfig) -> Self {
        Self {
            config,
            entries: Mutex::new(HashMap::new()),
        }
    }

    fn get(&self, table: &'static str, user_id: &str) -> Option<CachedUserProjection> {
        let now = Instant::now();
        let mut guard = self.entries.lock().unwrap_or_else(|p| p.into_inner());
        let key = (table, user_id.to_string());
        match guard.get(&key) {
            Some(e) if e.valid_until > now => Some(e.projection.clone()),
            Some(_) => {
                guard.remove(&key);
                None
            }
            None => None,
        }
    }

    fn insert(&self, table: &'static str, projection: CachedUserProjection) {
        let now = Instant::now();
        let valid_until = now + self.config.ttl;
        let mut guard = self.entries.lock().unwrap_or_else(|p| p.into_inner());
        if guard.len() >= self.config.max_entries {
            guard.retain(|_, e| e.valid_until > now);
            if guard.len() >= self.config.max_entries {
                let excess = guard.len() / 8 + 1;
                let victims: Vec<(&'static str, String)> =
                    guard.keys().take(excess).cloned().collect();
                for k in victims {
                    guard.remove(&k);
                }
            }
        }
        guard.insert(
            (table, projection.id.clone()),
            Entry {
                projection,
                valid_until,
            },
        );
    }

    fn evict(&self, table: &'static str, user_id: &str) {
        let mut guard = self.entries.lock().unwrap_or_else(|p| p.into_inner());
        guard.remove(&(table, user_id.to_string()));
    }

    fn clear_table(&self, table: &'static str) {
        let mut guard = self.entries.lock().unwrap_or_else(|p| p.into_inner());
        guard.retain(|(t, _), _| *t != table);
    }

    fn len(&self) -> usize {
        self.entries.lock().unwrap_or_else(|p| p.into_inner()).len()
    }
}

static ACTIVE_CACHE: LazyLock<RwLock<Option<Arc<UserIdentityCache>>>> =
    LazyLock::new(|| RwLock::new(None));
static SUBSCRIBED_TABLES: LazyLock<Mutex<HashSet<&'static str>>> =
    LazyLock::new(|| Mutex::new(HashSet::new()));

/// Install (or replace) the process-wide slim user-identity projection cache
/// and subscribe to ORM mutation signals for `table`.
pub fn install(config: UserIdentityCacheConfig, table: &'static str) {
    {
        let mut guard = ACTIVE_CACHE.write().unwrap_or_else(|p| p.into_inner());
        *guard = Some(Arc::new(UserIdentityCache::new(config)));
    }
    subscribe_table(table);
}

/// Disable and clear the user-identity projection cache (primarily for tests).
pub fn disable() {
    let mut guard = ACTIVE_CACHE.write().unwrap_or_else(|p| p.into_inner());
    *guard = None;
}

/// True when the user-identity projection cache is active.
pub fn is_enabled() -> bool {
    ACTIVE_CACHE
        .read()
        .unwrap_or_else(|p| p.into_inner())
        .is_some()
}

/// Number of entries currently cached (for diagnostics & tests).
pub fn cached_len() -> usize {
    ACTIVE_CACHE
        .read()
        .unwrap_or_else(|p| p.into_inner())
        .as_ref()
        .map(|c| c.len())
        .unwrap_or(0)
}

/// Ensure ORM signals (`post_save`, `post_delete`, `bulk_post_save`,
/// `bulk_post_delete`) evict cached projections for `table`. Idempotent.
pub fn subscribe_table(table: &'static str) {
    let inserted = {
        let mut guard = SUBSCRIBED_TABLES.lock().unwrap_or_else(|p| p.into_inner());
        guard.insert(table)
    };
    if !inserted {
        return;
    }

    let pk_to_string = |val: &serde_json::Value| -> Option<String> {
        match val {
            serde_json::Value::String(s) => Some(s.clone()),
            serde_json::Value::Number(n) => Some(n.to_string()),
            _ => None,
        }
    };

    for event in ["post_save", "post_delete"] {
        umbral::signals::subscribe(&format!("{event}:{table}"), move |payload| {
            let Some(cache) = active() else { return };
            if let Some(id_val) = payload.get("instance").and_then(|i| i.get("id"))
                && let Some(id) = pk_to_string(id_val)
            {
                cache.evict(table, &id);
            } else {
                // Unknown PK column shape -> fail safe by clearing the table.
                cache.clear_table(table);
            }
        });
    }

    for event in ["bulk_post_save", "bulk_post_delete"] {
        umbral::signals::subscribe(&format!("{event}:{table}"), move |payload| {
            let Some(cache) = active() else { return };
            if let Some(ids) = payload.get("ids").and_then(|v| v.as_array()) {
                for id_val in ids {
                    if let Some(id) = pk_to_string(id_val) {
                        cache.evict(table, &id);
                    }
                }
            } else {
                cache.clear_table(table);
            }
        });
    }
}

fn active() -> Option<Arc<UserIdentityCache>> {
    ACTIVE_CACHE
        .read()
        .unwrap_or_else(|p| p.into_inner())
        .clone()
}

/// Probe the cache for `(table, user_id)`. Returns `None` on miss or when the
/// cache is disabled.
pub fn get(table: &'static str, user_id: &str) -> Option<CachedUserProjection> {
    active()?.get(table, user_id)
}

/// Store a user projection in the cache (if enabled), ensuring signal
/// invalidation is subscribed for `table`.
pub fn insert(table: &'static str, projection: CachedUserProjection) {
    if let Some(cache) = active() {
        subscribe_table(table);
        cache.insert(table, projection);
    }
}

/// Explicitly evict one user from the cache (e.g. after a password reset or
/// deactivation helper).
pub fn evict(table: &'static str, user_id: &str) {
    if let Some(cache) = active() {
        cache.evict(table, user_id);
    }
}
