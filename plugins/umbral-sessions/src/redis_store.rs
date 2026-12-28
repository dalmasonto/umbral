//! `RedisStore` — a feature-gated, Redis-backed [`SessionStore`] (Phase 2c).
//!
//! ## Design
//!
//! `RedisStore` is a **keyed store** like [`DbStore`]: the raw token lives only
//! in the browser cookie; the server holds the record under a hashed key.
//! Unlike `DbStore`, storage is Redis rather than SQL — `GET` / `SET` /
//! `DEL` with a server-side TTL so Redis auto-evicts expired sessions without a
//! scheduled cleanup job.
//!
//! ```text
//!   save:  record --serde_json--> JSON string
//!          SET umbral:session:<sha256hex(token)>  <json>  EX <ttl_secs>
//!   load:  GET umbral:session:<sha256hex(token)>
//!          -> None (nil reply, or expires_at < now)
//!          -> Some(serde_json::from_str(json))
//!   destroy: DEL umbral:session:<sha256hex(token)>
//! ```
//!
//! ## Expiry
//!
//! `save` calls `SET … EX <seconds>` where the TTL is derived from
//! `record.expires_at - now()`. Redis auto-evicts the key when the TTL
//! fires, so there is no equivalent of `clearsessions` needed for Redis.
//! `load` also double-checks the in-record `expires_at` (clocks can drift
//! between processes) and issues a `DEL` if the record is past its time
//! even though Redis hasn't evicted it yet.
//!
//! ## Connection
//!
//! Uses `redis::aio::ConnectionManager` (the same pattern as `umbral-cache`'s
//! `RedisBackend`). The manager handles reconnection transparently and is
//! cheap to clone (internally Arc-backed), so each command clones it without
//! allocating a new connection.
//!
//! ## Feature gate
//!
//! This module is compiled only when the `redis` cargo feature is active.
//! Enable with:
//!
//! ```toml
//! umbral-sessions = { …, features = ["redis"] }
//! ```
//!
//! Install the store at boot:
//!
//! ```ignore
//! let store = RedisStore::connect("redis://localhost:6379/0").await?;
//! App::builder()
//!     .plugin(SessionsPlugin::default().store(store))
//!     .build()
//!     .await?;
//! ```

use chrono::Utc;

use crate::{
    SessionError,
    store::{SessionRecord, SessionStore, hash_token},
};

/// Key prefix for all session keys in Redis. Namespaces umbral sessions
/// away from other data in the same Redis database.
const KEY_PREFIX: &str = "umbral:session:";
/// Prefix for the per-user session-index SET (audit_2 H7 — enables
/// `destroy_user` / "log out everywhere" on Redis).
const USER_KEY_PREFIX: &str = "umbral:user-sessions:";

// =========================================================================
// RedisStore
// =========================================================================

/// Redis-backed session store. Requires the `redis` cargo feature.
///
/// Sessions are stored as JSON strings under keys of the form
/// `umbral:session:<sha256hex(token)>` with a native Redis TTL derived
/// from `record.expires_at`. Redis auto-evicts expired keys server-side,
/// eliminating the need for a `clearsessions` sweep job.
///
/// `RedisStore` implements [`SessionStore`] exactly like [`DbStore`]:
/// it is a **keyed store** — the raw session token lives only in the
/// cookie; the JSON record lives in Redis under its hash. `save` returns
/// the raw `token` unchanged (the cookie value stays the opaque token).
///
/// Construct via [`RedisStore::connect`] (async) or the
/// [`RedisStore::from_env`] convenience that reads `UMBRAL_REDIS_URL`.
#[derive(Clone)]
pub struct RedisStore {
    client: redis::aio::ConnectionManager,
}

/// `ConnectionManager` doesn't implement `Debug` (it wraps internal async
/// machinery). We implement it manually so `RedisStore` satisfies the
/// `SessionStore: Debug` bound without exposing internal Redis state.
impl std::fmt::Debug for RedisStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RedisStore")
            .field("client", &"redis::aio::ConnectionManager")
            .finish()
    }
}

impl RedisStore {
    /// Connect to Redis at `url`. Returns a ready-to-use store, or a
    /// [`SessionError::Redis`] if the initial connection fails.
    ///
    /// `url` form: `redis://[user:pass@]host:port/[db]`
    /// Example: `redis://localhost:6379/0`
    ///
    /// The underlying [`redis::aio::ConnectionManager`] reconnects
    /// automatically on dropped connections, so the handle is safe to clone
    /// and reuse for the lifetime of the process.
    pub async fn connect(url: &str) -> Result<Self, SessionError> {
        let client = redis::Client::open(url).map_err(|e| SessionError::Redis(e.to_string()))?;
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
                SessionError::Redis(format!(
                    "Redis unreachable at {}: {e}",
                    umbral::settings::redact_url_userinfo(url)
                ))
            })?;
        Ok(Self { client: manager })
    }

    /// Convenience: reads the Redis URL from the `UMBRAL_REDIS_URL`
    /// environment variable and calls [`RedisStore::connect`].
    ///
    /// Returns a [`SessionError::Redis`] when the variable is absent or the
    /// connection fails.
    pub async fn from_env() -> Result<Self, SessionError> {
        let url = std::env::var("UMBRAL_REDIS_URL").map_err(|_| {
            SessionError::Redis("UMBRAL_REDIS_URL environment variable not set".to_string())
        })?;
        Self::connect(&url).await
    }

    /// The Redis key for a raw session token.
    fn key(token: &str) -> String {
        format!("{}{}", KEY_PREFIX, hash_token(token))
    }

    /// The Redis key for a user's session-index SET (audit_2 H7). Each member
    /// is a session-token hash owned by `user_id`, so `destroy_user` can find
    /// and DEL every one. The set is refreshed with the same TTL as the
    /// longest-lived session on each save, and stale members (whose session key
    /// already expired) are harmless — `destroy_user`'s DEL is a no-op on them.
    fn user_key(user_id: &str) -> String {
        format!("{}{}", USER_KEY_PREFIX, user_id)
    }
}

#[async_trait::async_trait]
impl SessionStore for RedisStore {
    /// Load the session record for a raw cookie token.
    ///
    /// 1. Compute the Redis key: `umbral:session:<sha256(token)>`.
    /// 2. `GET` the key. `nil` reply → `Ok(None)`.
    /// 3. `serde_json::from_str::<SessionRecord>` the value.
    /// 4. If `expires_at < now()` (clock drift / late eviction), `DEL`
    ///    the key and return `Ok(None)`.
    /// 5. Otherwise return `Ok(Some(record))`.
    async fn load(&self, token: &str) -> Result<Option<SessionRecord>, SessionError> {
        use redis::AsyncCommands;
        let key = Self::key(token);
        let mut conn = self.client.clone();
        let raw: Option<String> = conn
            .get(&key)
            .await
            .map_err(|e| SessionError::Redis(e.to_string()))?;
        let json = match raw {
            None => return Ok(None),
            Some(s) => s,
        };
        let record: SessionRecord = serde_json::from_str(&json).map_err(SessionError::Json)?;
        // Double-check: Redis TTL may not have fired yet (clock skew).
        if record.expires_at < Utc::now() {
            let _: () = conn
                .del(&key)
                .await
                .map_err(|e| SessionError::Redis(e.to_string()))?;
            return Ok(None);
        }
        Ok(Some(record))
    }

    /// Create-or-update the full record under `token`.
    ///
    /// Serialises `record` to JSON, then calls
    /// `SET umbral:session:<hash> <json> EX <ttl_secs>`.
    /// The TTL is `max(0, expires_at - now())` seconds; if it is zero
    /// (the record has already expired) we still write a 1-second key so
    /// the subsequent `load` sees it, applies the expiry branch, and
    /// DELs it — consistent with `DbStore`'s lazy-cleanup behaviour.
    ///
    /// Returns `token` unchanged; the cookie value stays the opaque token.
    async fn save(&self, token: &str, record: &SessionRecord) -> Result<String, SessionError> {
        use redis::AsyncCommands;
        let key = Self::key(token);
        let json = serde_json::to_string(record).map_err(SessionError::Json)?;
        let ttl_secs = (record.expires_at - Utc::now()).num_seconds().max(1) as u64; // at least 1s so Redis accepts the EXPIRE
        let mut conn = self.client.clone();
        conn.set_ex::<_, _, ()>(&key, json, ttl_secs)
            .await
            .map_err(|e| SessionError::Redis(e.to_string()))?;
        // audit_2 H7: index the session under its owner so `destroy_user` can
        // revoke every session on password reset. Only for authenticated
        // sessions — anonymous ones have no user to revoke. `SADD` the token
        // hash, then push the set's TTL out to at least this session's TTL so
        // the index outlives its members (a stale member is a harmless no-op
        // DEL later).
        if let Some(user_id) = &record.user_id {
            let user_key = Self::user_key(user_id);
            let member = hash_token(token);
            conn.sadd::<_, _, ()>(&user_key, &member)
                .await
                .map_err(|e| SessionError::Redis(e.to_string()))?;
            // Only extend `user_key` TTL — never shorten it (a shorter-lived
            // session must not evict longer-lived siblings from the index).
            let current_ttl: i64 = conn
                .ttl(&user_key)
                .await
                .map_err(|e| SessionError::Redis(e.to_string()))?;
            if current_ttl < ttl_secs as i64 {
                conn.expire::<_, ()>(&user_key, ttl_secs as i64)
                    .await
                    .map_err(|e| SessionError::Redis(e.to_string()))?;
            }
        }
        Ok(token.to_string())
    }

    /// Update an existing session key in Redis using `SET ... XX EX`, so a
    /// concurrently destroyed/revoked session is never resurrected.
    async fn update_existing(
        &self,
        token: &str,
        record: &SessionRecord,
    ) -> Result<Option<String>, SessionError> {
        let key = Self::key(token);
        let json = serde_json::to_string(record).map_err(SessionError::Json)?;
        let ttl_secs = (record.expires_at - Utc::now()).num_seconds().max(1) as u64;
        let mut conn = self.client.clone();
        let reply: Option<String> = redis::cmd("SET")
            .arg(&key)
            .arg(&json)
            .arg("XX")
            .arg("EX")
            .arg(ttl_secs)
            .query_async(&mut conn)
            .await
            .map_err(|e| SessionError::Redis(e.to_string()))?;
        Ok(reply.map(|_| token.to_string()))
    }

    /// Delete the session from Redis and remove its hash from the owner's
    /// session-index SET. Idempotent — `DEL` on a non-existent key is a no-op.
    async fn destroy(&self, token: &str) -> Result<(), SessionError> {
        use redis::AsyncCommands;
        let key = Self::key(token);
        let mut conn = self.client.clone();
        if let Ok(Some(raw)) = conn.get::<_, Option<String>>(&key).await
            && let Ok(record) = serde_json::from_str::<SessionRecord>(&raw)
            && let Some(user_id) = &record.user_id
        {
            let user_key = Self::user_key(user_id);
            let member = hash_token(token);
            let _: () = conn
                .srem(&user_key, &member)
                .await
                .map_err(|e| SessionError::Redis(e.to_string()))?;
        }
        conn.del::<_, ()>(&key)
            .await
            .map_err(|e| SessionError::Redis(e.to_string()))?;
        Ok(())
    }

    /// Delete every session owned by `user_id` (audit_2 H7). Reads the user's
    /// session-index SET, DELs each token's session key, then DELs the index
    /// itself. Returns the count of session keys actually removed (stale
    /// members whose key already expired don't count). Idempotent: an unknown
    /// user (empty/absent set) removes nothing and returns 0.
    async fn destroy_user(&self, user_id: &str) -> Result<u64, SessionError> {
        use redis::AsyncCommands;
        let user_key = Self::user_key(user_id);
        let mut conn = self.client.clone();
        let members: Vec<String> = conn
            .smembers(&user_key)
            .await
            .map_err(|e| SessionError::Redis(e.to_string()))?;
        let mut removed: u64 = 0;
        for member in &members {
            let session_key = format!("{KEY_PREFIX}{member}");
            let n: u64 = conn
                .del(&session_key)
                .await
                .map_err(|e| SessionError::Redis(e.to_string()))?;
            removed += n;
        }
        // Drop the index itself so a later save starts clean.
        conn.del::<_, ()>(&user_key)
            .await
            .map_err(|e| SessionError::Redis(e.to_string()))?;
        Ok(removed)
    }

    /// Delete every session owned by `user_id` EXCEPT `keep_token` (gaps8 #32),
    /// the "log out every other device" step of a password change.
    ///
    /// Without this override the trait default answered
    /// `Err(RevocationUnsupported)` for any `Some(keep_token)`, and
    /// `change_password_keeping` swallowed exactly that error, so with Redis
    /// sessions a stolen session survived a password change.
    ///
    /// Reads the user's session-index SET, then for every member other than the
    /// hashed `keep_token` deletes the session key and removes the member from the
    /// index. The kept session stays indexed, so a later "log out everywhere"
    /// (`destroy_user`) still finds it. A `keep_token` that names no live session
    /// (a stale cookie) matches no member, so every session is revoked: the
    /// fail-safe answer, and the one `DbStore` gives (its `id != keep` predicate
    /// matches every row). Returns the number of session keys actually removed
    /// (stale index members whose key already expired don't count). `None` is
    /// plain [`SessionStore::destroy_user`].
    async fn destroy_user_except(
        &self,
        user_id: &str,
        keep_token: Option<&str>,
    ) -> Result<u64, SessionError> {
        use redis::AsyncCommands;
        let Some(keep_token) = keep_token else {
            return self.destroy_user(user_id).await;
        };
        let keep_member = hash_token(keep_token);
        let user_key = Self::user_key(user_id);
        let mut conn = self.client.clone();
        let members: Vec<String> = conn
            .smembers(&user_key)
            .await
            .map_err(|e| SessionError::Redis(e.to_string()))?;
        let mut removed: u64 = 0;
        for member in members.iter().filter(|m| **m != keep_member) {
            let session_key = format!("{KEY_PREFIX}{member}");
            let n: u64 = conn
                .del(&session_key)
                .await
                .map_err(|e| SessionError::Redis(e.to_string()))?;
            removed += n;
            // Trim the index too, so it only lists sessions that can still exist. A
            // crash between the DEL and this SREM leaves a stale member, which is a
            // harmless no-op DEL the next time around (same as `save`'s note).
            conn.srem::<_, _, ()>(&user_key, member)
                .await
                .map_err(|e| SessionError::Redis(e.to_string()))?;
        }
        Ok(removed)
    }
}
