//! Opaque DB-backed bearer tokens.
//!
//! A user can hold any number of named tokens (laptop, CI, iOS, …).
//! Each token is a long random string with a `umbral_` prefix; only
//! its SHA-256 digest hits the database. Plaintext is shown ONCE at
//! creation; lookups go plaintext → digest → row, so a database leak
//! does not surrender live tokens.
//!
//! ## Lifecycle
//!
//! 1. [`AuthToken::create_for`] generates a token, persists the
//!    digest, returns the model row + the plaintext key.
//! 2. The caller stores the plaintext somewhere (cookie, response
//!    body, env file). The plaintext is never recoverable from the
//!    row alone.
//! 3. Every request that authenticates via `Authorization: Bearer
//!    <key>` runs through [`AuthToken::lookup`]: digest the bearer,
//!    look up by the unique `key_hash` index, return the row.
//! 4. [`AuthToken::revoke`] deletes the row; the next request with
//!    that plaintext fails the lookup and the caller is treated as
//!    anonymous.
//!
//! ## Why hash at rest
//!
//! Classic token tables store plaintext. The modern recommendation is to
//! hash the token so a DB read leak (backup, SQL injection, exposed dump)
//! doesn't hand
//! the attacker live API keys. The lookup cost is one SHA-256 per
//! request, which is microseconds. The only ergonomic loss is "show
//! me my token again" — which is the security boundary working as
//! intended.
//!
//! ## Reserved table name
//!
//! `AuthToken` owns the database table **`auth_token`** (and [`AuthUser`] owns
//! **`auth_user`**). If your application defines its own token model while
//! `AuthPlugin` is registered, annotate your model with
//! `#[umbral(table = "my_app_token")]` — `App::build()` rejects table-name
//! collisions at boot with `BuildError::DuplicateTableName`.
//!
//! ## Custom user models
//!
//! `AuthToken` FKs against [`crate::AuthUser`]. Apps using a custom
//! `UserModel` need their own token model + their own
//! `Authentication` impl. The [`crate::BearerAuthentication`] class
//! and this model are convenience defaults for the built-in user.

use crate::AuthUser;
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use chrono::{DateTime, Utc};
use rand::RngCore;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use umbral::orm::ForeignKey;

/// The token prefix. Lets a developer eyeball that a 50-char string
/// is an umbral bearer token (the same trick GitHub uses with `ghp_`).
/// Also lets log scrubbers grep for accidentally-committed tokens.
pub const TOKEN_PREFIX: &str = "umbral_";

/// One row per active bearer token. A user can hold any number of
/// these (one per device / per environment / per CI runner). The
/// `name` column is the human label shown in admin / management
/// listings; it has no functional role.
///
/// The `key_hash` column carries `base64(sha256(plaintext))` (43
/// chars, URL-safe, no padding) under a UNIQUE index so a digest
/// collision is forbidden. The plaintext lives only in memory at
/// creation time and in whatever client storage the caller chose.
///
/// `last_used_at` is updated best-effort on every successful lookup
/// (a failure to write does not fail the auth). Useful for "this
/// token has not been used in 90 days, prune it" cleanup jobs.
#[derive(Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
// gaps8 #31: who holds a credential, its label and when it was last used are
// credential metadata, closed to REST by default.
#[umbral(internal)]
pub struct AuthToken {
    pub id: i64,
    /// Owning user. FK against `auth_user.id`. `ON DELETE CASCADE`
    /// — when a user row is deleted, every token they hold goes
    /// with them. Otherwise revoking a user would leave orphan
    /// tokens that no longer match any user via the auth lookup,
    /// silently failing 401 instead of cleanly disappearing.
    #[umbral(on_delete = "cascade")]
    pub user_id: ForeignKey<AuthUser>,
    /// `base64(sha256(plaintext))` — 43 chars, URL-safe, no pad. The
    /// UNIQUE constraint protects against the (cryptographically
    /// negligible) chance of two random keys hashing to the same
    /// digest, and lets the lookup path stop at the first match.
    ///
    /// `secret` (gaps8 #31): the digest never leaves the server. Every
    /// serializer (REST, GraphQL, the admin data API, OpenAPI, nested writes)
    /// strips it, and it cannot be filtered, searched or ordered on, which
    /// would otherwise leak it one prefix at a time.
    #[umbral(max_length = 64, unique, secret, signal_skip)]
    pub key_hash: String,
    /// Human label. Shown in admin listings and the management
    /// CLI; never used for lookup. Defaults to "default" when the
    /// caller does not name the token.
    #[umbral(max_length = 80)]
    pub name: String,
    pub created_at: DateTime<Utc>,
    /// Last time this token authenticated a request. NULL until
    /// the first successful lookup.
    pub last_used_at: Option<DateTime<Utc>>,
    /// Optional expiration timestamp (gaps7 #32). `None` means the token
    /// never expires; when `Some(t)` and `t <= Utc::now()`, [`Self::lookup`]
    /// treats the token as invalid and lazily deletes the expired row.
    pub expires_at: Option<DateTime<Utc>>,
}

impl std::fmt::Debug for AuthToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AuthToken")
            .field("id", &self.id)
            .field("user_id", &self.user_id)
            .field("key_hash", &"***")
            .field("name", &self.name)
            .field("created_at", &self.created_at)
            .field("last_used_at", &self.last_used_at)
            .field("expires_at", &self.expires_at)
            .finish()
    }
}

/// Default bearer-token lifetime when `AuthPlugin::token_ttl` is not
/// overridden (30 days, gaps7 #32).
pub const DEFAULT_TOKEN_TTL_DAYS: i64 = 30;

static TOKEN_TTL_OVERRIDE: std::sync::RwLock<Option<Option<chrono::Duration>>> =
    std::sync::RwLock::new(None);
static TOKEN_IDLE_OVERRIDE: std::sync::RwLock<Option<chrono::Duration>> =
    std::sync::RwLock::new(None);

pub(crate) fn set_token_ttl(ttl: Option<chrono::Duration>) {
    if let Ok(mut g) = TOKEN_TTL_OVERRIDE.write() {
        *g = Some(ttl);
    }
}

/// Configure the optional idle timeout for bearer tokens (gaps6 #26).
/// A token whose `last_used_at.unwrap_or(created_at)` is older than `idle` is
/// rejected at [`AuthToken::lookup`] time and lazily deleted.
pub fn set_token_idle_timeout(idle: Option<chrono::Duration>) {
    if let Ok(mut g) = TOKEN_IDLE_OVERRIDE.write() {
        *g = idle;
    }
}

/// Configured idle timeout for bearer tokens (`None` = no idle limit).
pub fn configured_token_idle_timeout() -> Option<chrono::Duration> {
    TOKEN_IDLE_OVERRIDE.read().ok().and_then(|g| *g)
}

/// Configured default lifetime for newly minted [`AuthToken`] rows.
/// Defaults to [`DEFAULT_TOKEN_TTL_DAYS`] days unless overridden via
/// [`crate::AuthPlugin::token_ttl`] or [`crate::AuthPlugin::token_lifetime`].
pub fn configured_token_ttl() -> Option<chrono::Duration> {
    TOKEN_TTL_OVERRIDE
        .read()
        .ok()
        .and_then(|g| *g)
        .unwrap_or(Some(chrono::Duration::days(DEFAULT_TOKEN_TTL_DAYS)))
}

/// The plaintext key returned at creation time. Wraps the raw
/// string so a caller sees the type and remembers this value is
/// not recoverable from the database.
#[derive(Clone)]
pub struct PlaintextToken(pub String);

impl std::fmt::Debug for PlaintextToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("PlaintextToken").field(&"***").finish()
    }
}

impl std::fmt::Display for PlaintextToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// Generate a random opaque bearer token. 32 bytes of OS-provided
/// randomness, URL-safe base64 encoded, with the `umbral_` prefix.
/// The final string is ~50 chars and contains no `=` padding so it
/// drops straight into `Authorization: Bearer …` without escaping.
fn generate_plaintext() -> String {
    let mut buf = [0u8; 32];
    rand::rngs::OsRng.fill_bytes(&mut buf);
    format!("{TOKEN_PREFIX}{}", URL_SAFE_NO_PAD.encode(buf))
}

/// SHA-256 the plaintext and encode the digest in URL-safe base64.
/// Public so a caller running `AuthToken::lookup` against a custom
/// query can compute the storage form themselves.
pub fn digest_token(plaintext: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(plaintext.as_bytes());
    URL_SAFE_NO_PAD.encode(hasher.finalize())
}

impl AuthToken {
    /// Mint a new bearer token for `user`. Returns the persisted
    /// row plus the plaintext key — the caller is responsible for
    /// surfacing the plaintext to whoever needs it (response body,
    /// admin "copy this" UI). The plaintext is not recoverable from
    /// the row alone after this call returns.
    ///
    /// `name` is a free-form label shown in admin and management
    /// listings. Pass `""` to default to `"default"`.
    pub async fn create_for(
        user: &AuthUser,
        name: &str,
    ) -> Result<(Self, PlaintextToken), crate::AuthError> {
        Self::create_for_with_ttl(user, name, configured_token_ttl()).await
    }

    /// Mint a new bearer token for `user` with an explicit lifetime `ttl`
    /// (`None` = non-expiring; `Some(d)` = expires at `Utc::now() + d`).
    pub async fn create_for_with_ttl(
        user: &AuthUser,
        name: &str,
        ttl: Option<chrono::Duration>,
    ) -> Result<(Self, PlaintextToken), crate::AuthError> {
        let plaintext = generate_plaintext();
        let key_hash = digest_token(&plaintext);
        let label = if name.is_empty() { "default" } else { name };
        let now = Utc::now();
        let expires_at = ttl.map(|d| now + d);
        let row = AuthToken::objects()
            .create(AuthToken {
                id: 0, // ignored; the ORM assigns
                user_id: ForeignKey::new(user.id),
                key_hash,
                name: label.to_string(),
                created_at: now,
                last_used_at: None,
                expires_at,
            })
            .await?;
        Ok((row, PlaintextToken(plaintext)))
    }

    /// Delete every expired token row belonging to `user_id` (gaps7 #32).
    /// Called best-effort on login so expired rows do not accumulate.
    pub async fn prune_expired_for_user(user_id: i64) -> Result<u64, crate::AuthError> {
        let now = Utc::now();
        let deleted = AuthToken::objects()
            .filter(auth_token::USER_ID.eq(user_id) & auth_token::EXPIRES_AT.le(now))
            .delete()
            .await?;
        Ok(deleted)
    }

    /// Delete every expired or idle-timed-out bearer token across all users
    /// (gaps6 #26). Used by the built-in `prune-tokens` management command and
    /// periodic cleanup tasks.
    pub async fn prune_expired() -> Result<u64, crate::AuthError> {
        let now = Utc::now();
        let mut deleted = AuthToken::objects()
            .filter(auth_token::EXPIRES_AT.le(now))
            .delete()
            .await?;
        if let Some(idle) = configured_token_idle_timeout() {
            let cutoff = now - idle;
            let idle_used = AuthToken::objects()
                .filter(auth_token::LAST_USED_AT.le(cutoff))
                .delete()
                .await?;
            let idle_unused = AuthToken::objects()
                .filter(auth_token::LAST_USED_AT.is_null() & auth_token::CREATED_AT.le(cutoff))
                .delete()
                .await?;
            deleted += idle_used + idle_unused;
        }
        Ok(deleted)
    }

    /// Delete every bearer token owned by `user_id` EXCEPT `keep_token_id`
    /// (if `Some`), used when a user changes their password (gaps6 #26).
    pub async fn revoke_other_for_user(
        user_id: i64,
        keep_token_id: Option<i64>,
    ) -> Result<u64, crate::AuthError> {
        let deleted = match keep_token_id {
            Some(keep_id) => {
                AuthToken::objects()
                    .filter(auth_token::USER_ID.eq(user_id) & auth_token::ID.ne(keep_id))
                    .delete()
                    .await?
            }
            None => {
                AuthToken::objects()
                    .filter(auth_token::USER_ID.eq(user_id))
                    .delete()
                    .await?
            }
        };
        Ok(deleted)
    }

    /// True if `self` has exceeded its absolute `expires_at` OR the configured
    /// idle timeout at `now`.
    pub fn is_expired_at(&self, now: DateTime<Utc>, idle: Option<chrono::Duration>) -> bool {
        if self.expires_at.is_some_and(|exp| exp <= now) {
            return true;
        }
        if let Some(idle_limit) = idle {
            let last_activity = self.last_used_at.unwrap_or(self.created_at);
            if now.signed_duration_since(last_activity) >= idle_limit {
                return true;
            }
        }
        false
    }

    /// Look up the token row a plaintext key resolves to. Returns
    /// `Ok(None)` for an unrecognised, expired, or idle-timed-out token
    /// (stale rows are lazily deleted best-effort); `Err` only on a DB failure.
    pub async fn lookup(plaintext: &str) -> Result<Option<Self>, crate::AuthError> {
        let key_hash = digest_token(plaintext);
        let row = AuthToken::objects()
            .filter(auth_token::KEY_HASH.eq(key_hash))
            .first()
            .await?;
        if let Some(ref tok) = row
            && tok.is_expired_at(Utc::now(), configured_token_idle_timeout())
        {
            let _ = tok.revoke().await;
            return Ok(None);
        }
        Ok(row)
    }

    /// Revoke this token by deleting its row. The next request that
    /// carries this plaintext fails [`AuthToken::lookup`] and is
    /// treated as anonymous.
    pub async fn revoke(&self) -> Result<(), crate::AuthError> {
        AuthToken::objects()
            .filter(auth_token::ID.eq(self.id))
            .delete()
            .await?;
        Ok(())
    }

    /// How stale `last_used_at` must be before a bump actually writes.
    ///
    /// gaps4 #15: without this, every authenticated bearer request issued a
    /// `last_used_at` UPDATE — a write on every read, and the hottest write in
    /// a token-auth API. The column exists so cleanup jobs can prune stale
    /// tokens; minute-granularity is ample for that, and coalescing turns
    /// "a write per request" into "at most one write per minute per token".
    const TOUCH_COALESCE: chrono::Duration = chrono::Duration::seconds(60);

    /// Best-effort `last_used_at` bump. Called by
    /// [`crate::BearerAuthentication`] after a successful lookup so
    /// the column is fresh for cleanup jobs. Failures here are
    /// swallowed — a stat update should never fail the request that
    /// triggered it.
    ///
    /// Coalesced (gaps4 #15): the write is skipped when the stored value is
    /// already within [`Self::TOUCH_COALESCE`] of now, so a busy token isn't
    /// re-written on every request.
    pub(crate) async fn touch_last_used(&self) {
        let now = Utc::now();
        if let Some(prev) = self.last_used_at
            && now.signed_duration_since(prev) < Self::TOUCH_COALESCE
        {
            return;
        }
        let mut delta = serde_json::Map::new();
        delta.insert("last_used_at".to_string(), serde_json::json!(now));
        let _ = AuthToken::objects()
            .filter(auth_token::ID.eq(self.id))
            .update_values(delta)
            .await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generated_plaintext_has_prefix_and_decent_length() {
        let t = generate_plaintext();
        assert!(t.starts_with(TOKEN_PREFIX), "missing prefix: {t}");
        // prefix (6) + base64(32 bytes, no padding) = 6 + 43 = 49
        assert_eq!(t.len(), TOKEN_PREFIX.len() + 43, "unexpected length: {t}");
    }

    #[test]
    fn generated_plaintext_is_unique_per_call() {
        let a = generate_plaintext();
        let b = generate_plaintext();
        assert_ne!(
            a, b,
            "two consecutive tokens collided (statistically impossible)"
        );
    }

    #[test]
    fn digest_is_deterministic_and_unique() {
        let a = digest_token("umbral_AAAAA");
        let b = digest_token("umbral_AAAAA");
        let c = digest_token("umbral_BBBBB");
        assert_eq!(a, b, "digest is supposed to be deterministic");
        assert_ne!(a, c, "different inputs must produce different digests");
        // Base64 of 32 bytes, no padding -> 43 chars.
        assert_eq!(a.len(), 43, "unexpected digest length: {a}");
    }
}
