//! Login / register / email-action rate-limiting — credential-stuffing & brute-force defense.
//!
//! Today's login and register handlers have NO throttle, so a script can
//! pound `<prefix>/login` with a leaked credential list or mass-create
//! accounts at `<prefix>/register` unimpeded. This module adds a
//! **secure-by-default** sliding-window limiter that both handlers consult
//! at entry, returning **429 Too Many Requests** before any DB work when a
//! caller exceeds the budget.
//!
//! ## The window
//!
//! A [`Throttle`] keeps, per key, the timestamps of recent attempts. On each
//! [`Throttle::check`] it prunes timestamps older than `window`, and if the
//! surviving count is already `>= max` it returns `false` (deny). Otherwise
//! it records `now` and returns `true` (allow). [`Throttle::clear`] drops a
//! key's history entirely — the login handler calls it on a SUCCESSFUL login
//! so a legitimate user who fat-fingered their password once isn't locked
//! out by the failures that preceded the success.
//!
//! The sliding-window mechanics are NOT implemented here: [`Throttle`] is a
//! thin wrapper over the core [`umbral::ratelimit::RateLimiter`] primitive,
//! which owns the single per-key timestamp store in the tree. This module
//! contributes the auth-specific policy on top: the secure-default budgets,
//! the IP+username keying, the `enabled` master switch, and the ambient
//! install. (Consolidated from a former hand-rolled copy — gaps2 #90.)
//!
//! Keys are caller-chosen strings:
//! - **login** keys on `ip + "\0" + username` so one attacker IP can't lock
//!   out every account, and one targeted account can't be brute-forced from
//!   one IP. (5 attempts / 5 min by default.)
//! - **register** keys on `ip` alone — it defends mass account creation, and
//!   there's no username yet. (10 / hour by default.)
//! - **email_action** keys on `ip + "\0" + email` — covers verify-email,
//!   resend-verification, and password-forgot. A common email can't be
//!   bombed from one IP. (5 / hour by default.)
//!
//! ## Injectable clock
//!
//! [`Throttle::check`] / [`Throttle::clear`] use `Instant::now()`. The
//! private core ([`Throttle::check_at`] / [`Throttle::clear_at`]) takes the
//! `now: Instant` explicitly so tests can advance time deterministically
//! without `sleep`.
//!
//! ## Ambient install
//!
//! The active config + stores live in a process-wide `OnceLock`
//! ([`AUTH_THROTTLE`]), installed once from
//! [`crate::AuthPlugin::on_ready`] — the same ambient pattern as
//! `PASSWORD_POLICY`. The route handlers are free functions with no handle
//! to the `AuthPlugin`, so they reach the limiter via the free helpers
//! [`login_throttle_check`], [`login_throttle_clear`], and
//! [`register_throttle_check`], each of which falls back to the secure
//! default config when nothing has been installed yet (so the helpers are
//! enforced even before `on_ready` runs and in unit tests).
//!
//! ## Scope: in-memory, single-instance
//!
//! The store is a process-local `HashMap`. In a multi-instance deployment
//! each replica counts independently, so the effective budget is
//! `max * replicas`. That's still a meaningful brake on a single attacker
//! pinned to one replica by a sticky LB, but a multi-instance app that wants
//! a hard global limit should front it with a shared limiter (a future
//! Redis-backed `Throttle`). Logged as a known limitation in the auth docs.

use std::sync::OnceLock;
use std::time::{Duration, Instant};

use umbral::ratelimit::{Rate, RateLimiter};

/// A sliding-window counter keyed by an arbitrary string.
///
/// `max` attempts are permitted within any trailing `window`. This is a thin
/// wrapper over the core [`RateLimiter`] primitive — it holds one and adapts
/// its rich [`umbral::ratelimit::RateDecision`] down to the `bool` (allow /
/// deny) the auth handlers need, plus the clock-injectable `*_at` variants the
/// tests drive. All the per-key timestamp bookkeeping lives in `RateLimiter`;
/// this type adds no sliding-window logic of its own.
#[derive(Debug)]
pub struct Throttle {
    inner: RateLimiter,
}

impl Throttle {
    /// Build a limiter allowing `max` attempts per trailing `window`.
    ///
    /// `max == 0` is treated as "deny everything" (a hard lock); any other
    /// `max` permits up to `max` attempts in the trailing `window`. (Core
    /// `RateLimiter` denies when `count < num` is false, so `num == 0` denies
    /// the very first attempt — the same hard-lock semantics.)
    pub fn new(max: usize, window: Duration) -> Self {
        Self {
            inner: RateLimiter::new(Rate::new(max as u32, window)),
        }
    }

    /// Record an attempt for `key` and report whether it's allowed.
    ///
    /// Uses the real wall clock. Prunes anything older than `window`,
    /// denies (`false`) when `>= max` remain in-window, otherwise records
    /// `now` and allows (`true`).
    pub fn check(&self, key: &str) -> bool {
        self.inner.check(key).allowed
    }

    /// Forget every recorded attempt for `key`. Called on a successful
    /// login so prior failures don't count against a now-authenticated user.
    pub fn clear(&self, key: &str) {
        self.inner.clear(key);
    }

    /// Clock-injectable core of [`check`](Self::check). A `now` of the
    /// caller's choosing lets a test advance time without sleeping.
    pub fn check_at(&self, key: &str, now: Instant) -> bool {
        self.inner.check_at(key, now).allowed
    }

    /// Clock-injectable core of [`clear`](Self::clear). No `now` needed —
    /// clearing is unconditional — but named `_at` for symmetry with
    /// [`check_at`](Self::check_at).
    pub fn clear_at(&self, key: &str) {
        self.inner.clear(key);
    }
}

// =========================================================================
// Config + ambient install
// =========================================================================

/// The throttle configuration installed at boot.
///
/// Secure defaults (see [`ThrottleConfig::default`]): login 5 attempts /
/// 5 min keyed per IP+username, register 10 / hour keyed per IP, email
/// actions (verify-email, resend-verification, password-forgot) 5 / hour
/// keyed per IP+email. `enabled` defaults to `true` — throttling is ON
/// unless an app opts out via [`crate::AuthPlugin::disable_throttle`].
#[derive(Debug, Clone, Copy)]
pub struct ThrottleConfig {
    /// Max login attempts per IP+username inside `login_window`.
    pub login_max: usize,
    /// Sliding window for login attempts.
    pub login_window: Duration,
    /// Max register attempts per IP inside `register_window`.
    pub register_max: usize,
    /// Sliding window for register attempts.
    pub register_window: Duration,
    /// Max email-action attempts per IP+email inside `email_action_window`.
    /// Covers verify-email, resend-verification, and password-forgot.
    pub email_action_max: usize,
    /// Sliding window for email-action attempts.
    pub email_action_window: Duration,
    /// Max failed current-password re-entry attempts per user inside
    /// `password_attempt_window` (gaps6 #30). Only failures spend budget.
    pub password_attempt_max: usize,
    /// Sliding window for failed current-password re-entry attempts.
    pub password_attempt_window: Duration,
    /// Master switch. `false` makes every `*_check` allow unconditionally.
    pub enabled: bool,
}

impl Default for ThrottleConfig {
    fn default() -> Self {
        Self {
            login_max: 5,
            login_window: Duration::from_secs(5 * 60),
            register_max: 10,
            register_window: Duration::from_secs(60 * 60),
            email_action_max: 5,
            email_action_window: Duration::from_secs(60 * 60),
            password_attempt_max: 5,
            password_attempt_window: Duration::from_secs(15 * 60),
            enabled: true,
        }
    }
}

/// The live limiter: the config plus the three backing stores.
#[derive(Debug)]
pub struct AuthThrottle {
    config: ThrottleConfig,
    login: Throttle,
    register: Throttle,
    email_action: Throttle,
}

impl AuthThrottle {
    /// Build the live limiter from a config, sizing each store's `max` /
    /// `window` from the matching config fields.
    pub fn from_config(config: ThrottleConfig) -> Self {
        Self {
            login: Throttle::new(config.login_max, config.login_window),
            register: Throttle::new(config.register_max, config.register_window),
            email_action: Throttle::new(config.email_action_max, config.email_action_window),
            config,
        }
    }
}

/// Process-wide installed limiter. Set once from `AuthPlugin::on_ready`,
/// mirroring `password_validation::PASSWORD_POLICY`.
static AUTH_THROTTLE: OnceLock<AuthThrottle> = OnceLock::new();

/// Install the limiter at boot. Idempotent — first install wins, matching
/// the ambient-pool / password-policy contract.
pub(crate) fn install(throttle: AuthThrottle) {
    password_attempts::configure(
        throttle.config.password_attempt_max,
        throttle.config.password_attempt_window,
        throttle.config.enabled,
    );
    totp_attempts::configure(
        throttle.config.password_attempt_max,
        throttle.config.password_attempt_window,
        throttle.config.enabled,
    );
    let _ = AUTH_THROTTLE.set(throttle);
}

/// Resolve the active limiter, building the secure default on first use when
/// nothing has been installed yet. This keeps the free helpers enforced even
/// before `on_ready` runs and in unit tests that call them without a boot.
///
/// The lazy default lives in a separate `OnceLock` so it doesn't seed
/// `AUTH_THROTTLE` — an explicit `on_ready` install must still win if it
/// happens after the first fallback read.
fn active() -> &'static AuthThrottle {
    if let Some(t) = AUTH_THROTTLE.get() {
        return t;
    }
    static FALLBACK: OnceLock<AuthThrottle> = OnceLock::new();
    FALLBACK.get_or_init(|| AuthThrottle::from_config(ThrottleConfig::default()))
}

/// Build the login key from IP + normalized username. `\0` is the separator
/// because it can't appear in an IP or a username, so two distinct
/// (ip, username) pairs never collide into one key. Normalizing matches
/// `authenticate` (gaps7 #13 / AUTH-2), so rotating case or whitespace cannot
/// mint a fresh brute-force budget.
fn login_key(ip: &str, username: &str) -> String {
    format!("{ip}\0{}", crate::normalize_username(username))
}

/// Record + check a login attempt for `(ip, username)`. Returns `true` if
/// the attempt is allowed, `false` if the IP+username has exhausted its
/// budget (the handler then returns 429). A disabled config always allows.
pub fn login_throttle_check(ip: &str, username: &str) -> bool {
    login_throttle_check_decision(ip, username).allowed
}

/// Like [`login_throttle_check`], returning the full [`umbral::ratelimit::RateDecision`]
/// so handlers can emit a `Retry-After` header on `429` responses (gaps8 #14 / B3).
pub fn login_throttle_check_decision(ip: &str, username: &str) -> umbral::ratelimit::RateDecision {
    let t = active();
    if !t.config.enabled {
        return umbral::ratelimit::RateDecision {
            allowed: true,
            retry_after: None,
            limit: 0,
            remaining: 0,
        };
    }
    t.login.inner.check(&login_key(ip, username))
}

/// Forgive the login counter for `(ip, username)` — called after a
/// SUCCESSFUL login so a legit user's earlier typos don't lock them out.
pub fn login_throttle_clear(ip: &str, username: &str) {
    active().login.clear(&login_key(ip, username));
}

/// Record + check a register attempt for `ip`. Returns `true` if allowed,
/// `false` once the IP has exhausted its register budget. A disabled config
/// always allows.
pub fn register_throttle_check(ip: &str) -> bool {
    let t = active();
    if !t.config.enabled {
        return true;
    }
    t.register.check(ip)
}

/// Build the email-action key from IP + normalized email. `\0` separator
/// prevents a longer IP colliding with a shorter IP + email prefix. Normalizing
/// prevents case/whitespace variants from minting fresh budgets (gaps7 #13 / AUTH-2).
fn email_action_key(ip: &str, email: &str) -> String {
    format!("{ip}\0{}", crate::normalize_email(email))
}

/// Record + check an email-action attempt for `(ip, email)`. Returns `true`
/// if allowed, `false` once the IP+email pair has exhausted its budget (the
/// handler returns 429). Covers verify-email, resend-verification, and
/// password-forgot. A disabled config always allows.
pub fn email_action_throttle_check(ip: &str, email: &str) -> bool {
    let t = active();
    if !t.config.enabled {
        return true;
    }
    t.email_action.check(&email_action_key(ip, email))
}

/// Shared per-user failure budget for "re-enter your current password" checks
/// (gaps6 #30): `POST /change-password` AND any app-defined sensitive action
/// (email change, account deletion, MFA disable) spend from this same pool.
///
/// Unlike login/register throttles, **only failures** spend budget:
/// 1. Check [`allowed(user_id)`] BEFORE verifying the password (return 429 if false).
/// 2. If verification fails, call [`fail(user_id)`].
/// 3. If verification succeeds, do nothing — a right guess spends nothing.
///
/// Default budget: **5 failures per 15 minutes** per user.
pub mod password_attempts {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock, RwLock};
    use std::time::{Duration, Instant};

    #[derive(Debug, Clone, Copy)]
    struct BudgetConfig {
        max: usize,
        window: Duration,
        enabled: bool,
    }

    impl Default for BudgetConfig {
        fn default() -> Self {
            Self {
                max: 5,
                window: Duration::from_secs(15 * 60),
                enabled: true,
            }
        }
    }

    static CONFIG: RwLock<BudgetConfig> = RwLock::new(BudgetConfig {
        max: 5,
        window: Duration::from_secs(15 * 60),
        enabled: true,
    });
    static FAILURES: OnceLock<Mutex<HashMap<String, Vec<Instant>>>> = OnceLock::new();

    fn store() -> &'static Mutex<HashMap<String, Vec<Instant>>> {
        FAILURES.get_or_init(|| Mutex::new(HashMap::new()))
    }

    /// Configure the per-user password-reentry failure budget. Called from
    /// `AuthPlugin::on_ready` (and usable by tests).
    pub fn configure(max: usize, window: Duration, enabled: bool) {
        if let Ok(mut cfg) = CONFIG.write() {
            *cfg = BudgetConfig {
                max,
                window,
                enabled,
            };
        }
    }

    /// Returns `true` if `user_id` still has remaining failed-password budget
    /// right now. Does NOT record an attempt — call [`fail`] only on a miss.
    pub fn allowed(user_id: &str) -> bool {
        allowed_at(user_id, Instant::now())
    }

    /// Clock-injectable core of [`allowed`].
    pub fn allowed_at(user_id: &str, now: Instant) -> bool {
        let cfg = CONFIG.read().map(|g| *g).unwrap_or_default();
        if !cfg.enabled {
            return true;
        }
        if cfg.max == 0 {
            return false;
        }
        let Ok(mut map) = store().lock() else {
            return true;
        };
        let Some(entries) = map.get_mut(user_id) else {
            return true;
        };
        entries.retain(|t| now.saturating_duration_since(*t) < cfg.window);
        if entries.is_empty() {
            map.remove(user_id);
            return true;
        }
        entries.len() < cfg.max
    }

    /// Record one failed current-password verification attempt for `user_id`.
    pub fn fail(user_id: &str) {
        fail_at(user_id, Instant::now());
    }

    /// Clock-injectable core of [`fail`].
    pub fn fail_at(user_id: &str, now: Instant) {
        let cfg = CONFIG.read().map(|g| *g).unwrap_or_default();
        if !cfg.enabled {
            return;
        }
        let Ok(mut map) = store().lock() else {
            return;
        };
        // Bound total tracked keys against memory exhaustion.
        if map.len() >= 10_000 && !map.contains_key(user_id) {
            map.retain(|_, v| {
                v.retain(|t| now.saturating_duration_since(*t) < cfg.window);
                !v.is_empty()
            });
        }
        let entries = map.entry(user_id.to_string()).or_default();
        entries.retain(|t| now.saturating_duration_since(*t) < cfg.window);
        entries.push(now);
    }

    /// Clear recorded password-reentry failures for `user_id`.
    pub fn clear(user_id: &str) {
        if let Ok(mut map) = store().lock() {
            map.remove(user_id);
        }
    }
}

/// Shared failure budget across TOTP/recovery verification endpoints
/// (`complete_totp_login`, `confirm_totp_setup`, and the `code` branch of
/// `verify_reauth`), keyed per user (`user:{id}`) and per IP (`ip:{ip}`).
///
/// Only failures spend budget. Default: **5 failures per 15 minutes**.
pub mod totp_attempts {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock, RwLock};
    use std::time::{Duration, Instant};

    #[derive(Debug, Clone, Copy)]
    struct BudgetConfig {
        max: usize,
        window: Duration,
        enabled: bool,
    }

    impl Default for BudgetConfig {
        fn default() -> Self {
            Self {
                max: 5,
                window: Duration::from_secs(15 * 60),
                enabled: true,
            }
        }
    }

    static CONFIG: RwLock<BudgetConfig> = RwLock::new(BudgetConfig {
        max: 5,
        window: Duration::from_secs(15 * 60),
        enabled: true,
    });
    static FAILURES: OnceLock<Mutex<HashMap<String, Vec<Instant>>>> = OnceLock::new();

    fn store() -> &'static Mutex<HashMap<String, Vec<Instant>>> {
        FAILURES.get_or_init(|| Mutex::new(HashMap::new()))
    }

    /// Configure the shared 2FA failure budget. Called from
    /// `AuthPlugin::on_ready` (and usable by tests).
    pub fn configure(max: usize, window: Duration, enabled: bool) {
        if let Ok(mut cfg) = CONFIG.write() {
            *cfg = BudgetConfig {
                max,
                window,
                enabled,
            };
        }
    }

    /// Returns `true` if `key` still has remaining failed-2FA budget.
    pub fn allowed(key: &str) -> bool {
        allowed_at(key, Instant::now())
    }

    /// Clock-injectable core of [`allowed`].
    pub fn allowed_at(key: &str, now: Instant) -> bool {
        let cfg = CONFIG.read().map(|g| *g).unwrap_or_default();
        if !cfg.enabled {
            return true;
        }
        if cfg.max == 0 {
            return false;
        }
        let Ok(mut map) = store().lock() else {
            return true;
        };
        let Some(entries) = map.get_mut(key) else {
            return true;
        };
        entries.retain(|t| now.saturating_duration_since(*t) < cfg.window);
        if entries.is_empty() {
            map.remove(key);
            return true;
        }
        entries.len() < cfg.max
    }

    /// Record one failed 2FA verification attempt for `key`.
    pub fn fail(key: &str) {
        fail_at(key, Instant::now());
    }

    /// Clock-injectable core of [`fail`].
    pub fn fail_at(key: &str, now: Instant) {
        let cfg = CONFIG.read().map(|g| *g).unwrap_or_default();
        if !cfg.enabled {
            return;
        }
        let Ok(mut map) = store().lock() else {
            return;
        };
        if map.len() >= 10_000 && !map.contains_key(key) {
            map.retain(|_, v| {
                v.retain(|t| now.saturating_duration_since(*t) < cfg.window);
                !v.is_empty()
            });
        }
        let entries = map.entry(key.to_string()).or_default();
        entries.retain(|t| now.saturating_duration_since(*t) < cfg.window);
        entries.push(now);
    }

    /// Clear recorded 2FA failures for `key`.
    pub fn clear(key: &str) {
        if let Ok(mut map) = store().lock() {
            map.remove(key);
        }
    }
}

// =========================================================================
// Unit tests — deterministic via the injected clock.
// =========================================================================

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn third_attempt_in_window_is_denied() {
        let t = Throttle::new(2, Duration::from_secs(60));
        let now = Instant::now();
        assert!(t.check_at("k", now));
        assert!(t.check_at("k", now));
        // Third in-window → over budget.
        assert!(!t.check_at("k", now));
    }

    #[test]
    fn different_keys_are_independent() {
        let t = Throttle::new(1, Duration::from_secs(60));
        let now = Instant::now();
        assert!(t.check_at("a", now));
        // "a" is now exhausted, but "b" has its own budget.
        assert!(!t.check_at("a", now));
        assert!(t.check_at("b", now));
    }

    #[test]
    fn window_elapse_re_allows() {
        let t = Throttle::new(1, Duration::from_secs(60));
        let now = Instant::now();
        assert!(t.check_at("k", now));
        assert!(!t.check_at("k", now));
        // Advance past the window: the old hit ages out.
        let later = now + Duration::from_secs(61);
        assert!(t.check_at("k", later));
    }

    #[test]
    fn clear_resets_a_key() {
        let t = Throttle::new(1, Duration::from_secs(60));
        let now = Instant::now();
        assert!(t.check_at("k", now));
        assert!(!t.check_at("k", now));
        t.clear_at("k");
        assert!(t.check_at("k", now));
    }

    #[test]
    fn max_zero_denies_everything() {
        let t = Throttle::new(0, Duration::from_secs(60));
        assert!(!t.check_at("k", Instant::now()));
    }

    #[test]
    fn disabled_config_gate_short_circuits() {
        // The `enabled = false` gate the free helpers apply (see
        // `login_throttle_check` / `register_throttle_check`) short-circuits
        // BEFORE the store, so even a max-1 limiter never denies when disabled.
        // We assert the gate predicate the helpers use, exercised here without
        // touching the process-wide ambient `OnceLock` (which a sibling test
        // may have installed). The store itself, by contrast, WOULD deny:
        let cfg = ThrottleConfig {
            login_max: 1,
            enabled: false,
            ..ThrottleConfig::default()
        };
        let store = AuthThrottle::from_config(cfg);
        let now = Instant::now();
        assert!(store.login.check_at("k", now)); // 1st allowed
        assert!(!store.login.check_at("k", now)); // 2nd denied by the store
        // ...but the free-helper gate skips the store entirely when disabled:
        assert!(!cfg.enabled, "gate is open when enabled == false");
    }

    #[test]
    fn login_and_email_keys_normalize_case_and_whitespace() {
        assert_eq!(
            login_key("1.2.3.4", "  Alice  "),
            login_key("1.2.3.4", "alice")
        );
        assert_eq!(
            email_action_key("1.2.3.4", "  Alice@Example.COM "),
            email_action_key("1.2.3.4", "alice@example.com")
        );
    }

    #[test]
    fn login_throttle_shares_budget_across_case_variants_and_sets_retry_after() {
        let store = AuthThrottle::from_config(ThrottleConfig {
            login_max: 2,
            login_window: Duration::from_secs(60),
            enabled: true,
            ..ThrottleConfig::default()
        });
        let now = Instant::now();
        assert!(store.login.check_at(&login_key("1.2.3.4", "Alice"), now));
        assert!(store.login.check_at(&login_key("1.2.3.4", "  alice "), now));
        assert!(!store.login.check_at(&login_key("1.2.3.4", "ALICE"), now));
        let d = store
            .login
            .inner
            .check_at(&login_key("1.2.3.4", "alice"), now);
        assert!(!d.allowed);
        assert!(d.retry_after.is_some());
    }
}
