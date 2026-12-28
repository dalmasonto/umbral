//! Opt-in TOTP two-factor authentication (RFC 6238, HMAC-SHA1, 6 digits,
//! 30-second step, ±1 step clock-skew window) compatible with Google
//! Authenticator, Authy, 1Password, and standard authenticator apps.
//!
//! Zero extra crate dependencies: SHA-1 (FIPS 180-4), HMAC (RFC 2104), and
//! Base32 (RFC 4648) are implemented directly in this module and verified
//! against the official RFC 6238 Appendix B and FIPS 180-4 test vectors.
//!
//! QR code rendering is intentionally kept out of `umbral-auth` (no heavy
//! graphics dependencies): setup returns both `otpauth_uri` (standard
//! `otpauth://totp/...` URI ready for any client/server QR encoder) and
//! `secret_base32` (for manual entry).

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use chrono::{DateTime, Utc};
use rand::RngCore;
use serde::{Deserialize, Serialize};
use std::time::Duration;
use umbral::orm::ForeignKey;

use crate::AuthUser;
use crate::challenge::{AuthChallenge, PURPOSE_TOTP_LOGIN, PURPOSE_TOTP_RESET};
use crate::mailer::{MailKind, OutgoingMail, active_mailer};

/// Standard TOTP time-step period in seconds (RFC 6238 / Google Authenticator).
pub const TOTP_PERIOD_SECS: u64 = 30;
/// Standard TOTP code length.
pub const TOTP_DIGITS: u32 = 6;
/// Accepted clock skew in steps on each side of the current step (±30 s).
pub const TOTP_WINDOW: i64 = 1;
/// Default number of single-use recovery codes issued on enrollment/regeneration.
pub const DEFAULT_RECOVERY_CODE_COUNT: usize = 8;
/// Lifetime of the pending 2FA challenge token returned after password login.
pub const TOTP_LOGIN_CHALLENGE_TTL: Duration = Duration::from_secs(5 * 60);
/// Lifetime of the email-based 2FA reset token.
pub const TOTP_RESET_CHALLENGE_TTL: Duration = Duration::from_secs(30 * 60);
/// Max failed TOTP/recovery attempts on a single login challenge before burning it.
pub const MAX_TOTP_CHALLENGE_ATTEMPTS: i32 = 5;

const BASE32_ALPHABET: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
const RECOVERY_ALPHABET: &[u8; 32] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";

// =========================================================================
// DB Models (internal by default; secrets excluded from REST & signals)
// =========================================================================

/// Per-user TOTP enrollment state.
#[derive(Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(internal)]
pub struct AuthTotp {
    pub id: i64,
    #[umbral(unique, on_delete = "cascade")]
    pub user_id: ForeignKey<AuthUser>,
    /// Base32-encoded 160-bit shared secret (RFC 4648, no padding).
    /// Marked `secret` and `signal_skip` so it never reaches REST/GraphQL/signals.
    #[umbral(max_length = 128, secret, signal_skip)]
    pub secret_base32: String,
    #[umbral(default = "false")]
    pub enabled: bool,
    /// Last accepted TOTP time-step counter (`unix_secs / 30`) for replay protection.
    pub last_used_step: Option<i64>,
    pub confirmed_at: Option<DateTime<Utc>>,
    /// Timestamp when the user explicitly chose to skip 2FA enrollment after signup.
    pub skipped_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl std::fmt::Debug for AuthTotp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AuthTotp")
            .field("id", &self.id)
            .field("user_id", &self.user_id)
            .field("secret_base32", &"***")
            .field("enabled", &self.enabled)
            .field("last_used_step", &self.last_used_step)
            .field("confirmed_at", &self.confirmed_at)
            .field("skipped_at", &self.skipped_at)
            .field("created_at", &self.created_at)
            .field("updated_at", &self.updated_at)
            .finish()
    }
}

/// Single-use hashed recovery code (HMAC-SHA256) for a 2FA-enabled user.
#[derive(Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(internal)]
pub struct AuthRecoveryCode {
    pub id: i64,
    #[umbral(on_delete = "cascade")]
    pub user_id: ForeignKey<AuthUser>,
    #[umbral(max_length = 64, secret, signal_skip)]
    pub code_hash: String,
    pub used_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
}

impl std::fmt::Debug for AuthRecoveryCode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AuthRecoveryCode")
            .field("id", &self.id)
            .field("user_id", &self.user_id)
            .field("code_hash", &"***")
            .field("used_at", &self.used_at)
            .field("created_at", &self.created_at)
            .finish()
    }
}

// =========================================================================
// Ambient config (sealed once in AuthPlugin::on_ready)
// =========================================================================

static TOTP_ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
static TOTP_ISSUER: std::sync::OnceLock<String> = std::sync::OnceLock::new();

pub(crate) fn seal_totp_config(enabled: bool, issuer: Option<String>) {
    let _ = TOTP_ENABLED.set(enabled);
    if let Some(iss) = issuer {
        let _ = TOTP_ISSUER.set(iss);
    }
}

/// Whether TOTP 2FA was opted into on the active `AuthPlugin`.
pub fn totp_enabled() -> bool {
    *TOTP_ENABLED.get().unwrap_or(&false)
}

/// Configured issuer label embedded in `otpauth://` URIs (defaults to `"umbral"`).
pub fn totp_issuer() -> String {
    TOTP_ISSUER
        .get()
        .cloned()
        .unwrap_or_else(|| "umbral".to_string())
}

// =========================================================================
// Pure-Rust RFC 6238 TOTP / RFC 2104 HMAC-SHA1 / RFC 4648 Base32
// =========================================================================

/// Generate a fresh 160-bit (20-byte) CSPRNG TOTP secret.
pub fn generate_secret() -> Vec<u8> {
    let mut secret = vec![0u8; 20];
    rand::rngs::OsRng.fill_bytes(&mut secret);
    secret
}

/// Encode bytes as uppercase RFC 4648 Base32 with no padding.
pub fn base32_encode(data: &[u8]) -> String {
    if data.is_empty() {
        return String::new();
    }
    let mut out = String::with_capacity((data.len() * 8).div_ceil(5));
    let mut buffer: u32 = 0;
    let mut bits_left: u32 = 0;
    for &byte in data {
        buffer = (buffer << 8) | u32::from(byte);
        bits_left += 8;
        while bits_left >= 5 {
            let index = ((buffer >> (bits_left - 5)) & 0x1F) as usize;
            out.push(BASE32_ALPHABET[index] as char);
            bits_left -= 5;
        }
    }
    if bits_left > 0 {
        let index = ((buffer << (5 - bits_left)) & 0x1F) as usize;
        out.push(BASE32_ALPHABET[index] as char);
    }
    out
}

/// Decode RFC 4648 Base32 (case-insensitive, ignores spaces, hyphens, and `=` padding).
pub fn base32_decode(encoded: &str) -> Result<Vec<u8>, String> {
    let mut out = Vec::with_capacity(encoded.len() * 5 / 8);
    let mut buffer: u32 = 0;
    let mut bits_left: u32 = 0;
    for ch in encoded.chars() {
        if matches!(ch, ' ' | '-' | '=') {
            continue;
        }
        let val: u32 = match ch.to_ascii_uppercase() {
            'A'..='Z' => (ch.to_ascii_uppercase() as u32) - ('A' as u32),
            '2'..='7' => (ch as u32) - ('2' as u32) + 26,
            _ => return Err(format!("invalid base32 character: {ch:?}")),
        };
        buffer = (buffer << 5) | val;
        bits_left += 5;
        if bits_left >= 8 {
            out.push(((buffer >> (bits_left - 8)) & 0xFF) as u8);
            bits_left -= 8;
        }
    }
    Ok(out)
}

/// Compute the 6-digit HOTP/TOTP code for a given `secret` and time-step `counter`.
pub fn totp_code(secret: &[u8], counter: u64) -> String {
    let msg = counter.to_be_bytes();
    let mac = hmac_sha1(secret, &msg);
    let offset = (mac[19] & 0x0F) as usize;
    let binary = ((u32::from(mac[offset]) & 0x7F) << 24)
        | (u32::from(mac[offset + 1]) << 16)
        | (u32::from(mac[offset + 2]) << 8)
        | u32::from(mac[offset + 3]);
    let modulo = 10u32.pow(TOTP_DIGITS);
    format!("{:0width$}", binary % modulo, width = TOTP_DIGITS as usize)
}

/// Verify a submitted 6-digit TOTP code against `secret` at `now_unix_secs`
/// using a ±[`TOTP_WINDOW`] step tolerance and replay protection.
///
/// Returns `Some(matched_step)` when valid and strictly greater than
/// `last_used_step`; returns `None` otherwise.
pub fn verify_totp(
    secret: &[u8],
    code: &str,
    now_unix_secs: u64,
    last_used_step: Option<i64>,
) -> Option<i64> {
    let cleaned: String = code.chars().filter(|c| !c.is_whitespace()).collect();
    if cleaned.len() != TOTP_DIGITS as usize || !cleaned.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let current_step = (now_unix_secs / TOTP_PERIOD_SECS) as i64;
    let mut matched: Option<i64> = None;
    for offset in -TOTP_WINDOW..=TOTP_WINDOW {
        let step = current_step + offset;
        if step < 0 {
            continue;
        }
        let expected = totp_code(secret, step as u64);
        if ct_eq(&expected, &cleaned) {
            matched = Some(step);
        }
    }
    let step = matched?;
    if let Some(last) = last_used_step
        && step <= last
    {
        return None;
    }
    Some(step)
}

/// Build an authenticator-app-compatible `otpauth://totp/...` URI.
pub fn build_otpauth_uri(issuer: &str, account: &str, secret_base32: &str) -> String {
    let label = format!("{issuer}:{account}");
    let enc_label = percent_encode(&label);
    let enc_issuer = percent_encode(issuer);
    format!(
        "otpauth://totp/{enc_label}?secret={secret_base32}&issuer={enc_issuer}&algorithm=SHA1&digits={TOTP_DIGITS}&period={TOTP_PERIOD_SECS}"
    )
}

/// Generate `count` human-readable single-use recovery codes (`XXXX-XXXX-XXXX-XXXX`,
/// 80 bits of CSPRNG entropy per code).
pub fn generate_recovery_codes(count: usize) -> Vec<String> {
    let mut codes = Vec::with_capacity(count);
    let mut bytes = [0u8; 16];
    for _ in 0..count {
        rand::rngs::OsRng.fill_bytes(&mut bytes);
        let mut s = String::with_capacity(19);
        for (i, b) in bytes.iter().enumerate() {
            if i == 4 || i == 8 || i == 12 {
                s.push('-');
            }
            // Alphabet length is 32 (power of 2), so `& 0x1F` is completely unbiased.
            s.push(RECOVERY_ALPHABET[(b & 0x1F) as usize] as char);
        }
        codes.push(s);
    }
    codes
}

/// Normalize and hash a recovery code with server-peppered, domain-separated
/// HMAC-SHA256 (using `settings.secret_key` when initialized, falling back
/// cleanly in pure unit tests where ambient settings are unset).
pub fn hash_recovery_code(code: &str) -> String {
    let canonical: String = code
        .chars()
        .filter(|c| !matches!(c, ' ' | '-'))
        .map(|c| c.to_ascii_uppercase())
        .collect();
    let pepper = umbral::settings::get_opt()
        .map(|s| s.secret_key.as_bytes().to_vec())
        .filter(|k| !k.is_empty())
        .unwrap_or_else(|| b"umbral-recovery-code-dev-fallback".to_vec());
    let mac = hmac_sha256(
        &pepper,
        format!("umbral:recovery-code:v1:{canonical}").as_bytes(),
    );
    URL_SAFE_NO_PAD.encode(mac)
}

/// RFC 2104 HMAC-SHA256.
fn hmac_sha256(key: &[u8], message: &[u8]) -> [u8; 32] {
    use sha2::{Digest, Sha256};
    const BLOCK_SIZE: usize = 64;
    let mut k_block = [0u8; BLOCK_SIZE];
    if key.len() > BLOCK_SIZE {
        let digest = Sha256::digest(key);
        k_block[..32].copy_from_slice(&digest);
    } else {
        k_block[..key.len()].copy_from_slice(key);
    }

    let mut ipad = [0x36u8; BLOCK_SIZE];
    let mut opad = [0x5Cu8; BLOCK_SIZE];
    for i in 0..BLOCK_SIZE {
        ipad[i] ^= k_block[i];
        opad[i] ^= k_block[i];
    }

    let mut inner = Sha256::new();
    inner.update(ipad);
    inner.update(message);
    let inner_digest = inner.finalize();

    let mut outer = Sha256::new();
    outer.update(opad);
    outer.update(inner_digest);
    let outer_digest = outer.finalize();

    let mut out = [0u8; 32];
    out.copy_from_slice(&outer_digest);
    out
}

/// Constant-time string comparison.
pub(crate) fn ct_eq(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

/// Escape HTML special characters for safe embedding in email markup.
pub(crate) fn html_escape(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#x27;"),
            _ => out.push(ch),
        }
    }
    out
}

fn percent_encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for byte in input.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char);
            }
            _ => {
                out.push('%');
                out.push_str(&format!("{byte:02X}"));
            }
        }
    }
    out
}

/// RFC 2104 HMAC-SHA1.
fn hmac_sha1(key: &[u8], message: &[u8]) -> [u8; 20] {
    const BLOCK_SIZE: usize = 64;
    let mut k_block = [0u8; BLOCK_SIZE];
    if key.len() > BLOCK_SIZE {
        let hashed = sha1(key);
        k_block[..20].copy_from_slice(&hashed);
    } else {
        k_block[..key.len()].copy_from_slice(key);
    }

    let mut ipad = [0x36u8; BLOCK_SIZE];
    let mut opad = [0x5Cu8; BLOCK_SIZE];
    for i in 0..BLOCK_SIZE {
        ipad[i] ^= k_block[i];
        opad[i] ^= k_block[i];
    }

    let mut inner = Vec::with_capacity(BLOCK_SIZE + message.len());
    inner.extend_from_slice(&ipad);
    inner.extend_from_slice(message);
    let inner_hash = sha1(&inner);

    let mut outer = [0u8; BLOCK_SIZE + 20];
    outer[..BLOCK_SIZE].copy_from_slice(&opad);
    outer[BLOCK_SIZE..].copy_from_slice(&inner_hash);
    sha1(&outer)
}

/// FIPS 180-4 SHA-1.
fn sha1(data: &[u8]) -> [u8; 20] {
    let mut h0: u32 = 0x67452301;
    let mut h1: u32 = 0xEFCDAB89;
    let mut h2: u32 = 0x98BADCFE;
    let mut h3: u32 = 0x10325476;
    let mut h4: u32 = 0xC3D2E1F0;

    let bit_len = (data.len() as u64) * 8;
    let mut msg = data.to_vec();
    msg.push(0x80);
    while (msg.len() % 64) != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());

    for chunk in msg.chunks_exact(64) {
        let mut w = [0u32; 80];
        for (i, word) in chunk.chunks_exact(4).enumerate() {
            w[i] = u32::from_be_bytes([word[0], word[1], word[2], word[3]]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }

        let (mut a, mut b, mut c, mut d, mut e) = (h0, h1, h2, h3, h4);
        for (i, &wi) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | ((!b) & d), 0x5A827999u32),
                20..=39 => (b ^ c ^ d, 0x6ED9EBA1u32),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1BBCDCu32),
                _ => (b ^ c ^ d, 0xCA62C1D6u32),
            };
            let temp = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(wi);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = temp;
        }
        h0 = h0.wrapping_add(a);
        h1 = h1.wrapping_add(b);
        h2 = h2.wrapping_add(c);
        h3 = h3.wrapping_add(d);
        h4 = h4.wrapping_add(e);
    }

    let mut out = [0u8; 20];
    out[0..4].copy_from_slice(&h0.to_be_bytes());
    out[4..8].copy_from_slice(&h1.to_be_bytes());
    out[8..12].copy_from_slice(&h2.to_be_bytes());
    out[12..16].copy_from_slice(&h3.to_be_bytes());
    out[16..20].copy_from_slice(&h4.to_be_bytes());
    out
}

// =========================================================================
// High-level async helpers (used by HTTP handlers & custom app code)
// =========================================================================

/// Returned by [`begin_totp_setup`].
#[derive(Clone, Serialize)]
pub struct TotpSetup {
    pub secret_base32: String,
    pub otpauth_uri: String,
    pub issuer: String,
    pub account: String,
}

impl std::fmt::Debug for TotpSetup {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TotpSetup")
            .field("secret_base32", &"***")
            .field("otpauth_uri", &"***")
            .field("issuer", &self.issuer)
            .field("account", &self.account)
            .finish()
    }
}

/// Returned by [`get_totp_status`].
#[derive(Debug, Clone, Serialize)]
pub struct TotpStatus {
    pub enabled: bool,
    pub skipped: bool,
    pub recovery_codes_remaining: u64,
}

/// Find the `AuthTotp` record for `user_id`, if any.
pub async fn find_totp_for_user(user_id: i64) -> Result<Option<AuthTotp>, crate::AuthError> {
    Ok(AuthTotp::objects()
        .filter(auth_totp::USER_ID.eq(user_id))
        .first()
        .await?)
}

/// True if `user_id` currently has TOTP 2FA enabled.
pub async fn is_totp_enabled_for_user(user_id: i64) -> Result<bool, crate::AuthError> {
    Ok(find_totp_for_user(user_id)
        .await?
        .is_some_and(|r| r.enabled))
}

/// Read the current 2FA status for `user_id`.
pub async fn get_totp_status(user_id: i64) -> Result<TotpStatus, crate::AuthError> {
    let row = find_totp_for_user(user_id).await?;
    let enabled = row.as_ref().is_some_and(|r| r.enabled);
    let skipped = row
        .as_ref()
        .is_some_and(|r| !r.enabled && r.skipped_at.is_some());
    let recovery_codes_remaining = if enabled {
        AuthRecoveryCode::objects()
            .filter(auth_recovery_code::USER_ID.eq(user_id) & auth_recovery_code::USED_AT.is_null())
            .count()
            .await?
            .max(0) as u64
    } else {
        0
    };
    Ok(TotpStatus {
        enabled,
        skipped,
        recovery_codes_remaining,
    })
}

/// Record that the user chose to skip 2FA setup after signup.
pub async fn skip_totp_enrollment(user_id: i64) -> Result<(), crate::AuthError> {
    let now = Utc::now();
    if let Some(existing) = find_totp_for_user(user_id).await? {
        if existing.enabled {
            return Ok(());
        }
        let mut delta = serde_json::Map::new();
        delta.insert("skipped_at".to_string(), serde_json::json!(now));
        delta.insert("updated_at".to_string(), serde_json::json!(now));
        AuthTotp::objects()
            .filter(auth_totp::ID.eq(existing.id) & auth_totp::ENABLED.eq(false))
            .update_values(delta)
            .await?;
    } else {
        AuthTotp::objects()
            .create(AuthTotp {
                id: 0,
                user_id: ForeignKey::new(user_id),
                secret_base32: String::new(),
                enabled: false,
                last_used_step: None,
                confirmed_at: None,
                skipped_at: Some(now),
                created_at: now,
                updated_at: now,
            })
            .await?;
    }
    Ok(())
}

/// Start (or restart) unconfirmed TOTP enrollment for `user`.
///
/// Generates a fresh secret, persists it with `enabled = false`, and returns
/// the `otpauth_uri` + `secret_base32`. Returns `Err(AuthError::InvalidChallenge)`
/// when already enabled (caller should check or return `409 already_enabled`).
pub async fn begin_totp_setup(user: &AuthUser) -> Result<TotpSetup, crate::AuthError> {
    let now = Utc::now();
    let secret = generate_secret();
    let secret_base32 = base32_encode(&secret);
    let issuer = totp_issuer();
    let account = user.email.clone();
    let otpauth_uri = build_otpauth_uri(&issuer, &account, &secret_base32);

    if let Some(existing) = find_totp_for_user(user.id).await? {
        if existing.enabled {
            return Err(crate::AuthError::InvalidChallenge);
        }
        let mut delta = serde_json::Map::new();
        delta.insert(
            "secret_base32".to_string(),
            serde_json::json!(&secret_base32),
        );
        delta.insert("enabled".to_string(), serde_json::json!(false));
        delta.insert("last_used_step".to_string(), serde_json::Value::Null);
        delta.insert("confirmed_at".to_string(), serde_json::Value::Null);
        delta.insert("updated_at".to_string(), serde_json::json!(now));
        let affected = AuthTotp::objects()
            .filter(auth_totp::ID.eq(existing.id) & auth_totp::ENABLED.eq(false))
            .update_values(delta)
            .await?;
        if affected != 1 {
            return Err(crate::AuthError::InvalidChallenge);
        }
    } else {
        AuthTotp::objects()
            .create(AuthTotp {
                id: 0,
                user_id: ForeignKey::new(user.id),
                secret_base32: secret_base32.clone(),
                enabled: false,
                last_used_step: None,
                confirmed_at: None,
                skipped_at: None,
                created_at: now,
                updated_at: now,
            })
            .await?;
    }

    Ok(TotpSetup {
        secret_base32,
        otpauth_uri,
        issuer,
        account,
    })
}

/// Confirm a pending TOTP setup with a valid 6-digit code. Enables 2FA,
/// records `last_used_step` for replay protection, replaces any old recovery
/// codes, and returns the plaintext recovery codes ONCE.
pub async fn confirm_totp_setup(user_id: i64, code: &str) -> Result<Vec<String>, crate::AuthError> {
    confirm_totp_setup_at(user_id, code, Utc::now().timestamp().max(0) as u64).await
}

/// Like [`confirm_totp_setup`], with an explicit Unix timestamp (for deterministic tests).
pub async fn confirm_totp_setup_at(
    user_id: i64,
    code: &str,
    now_unix_secs: u64,
) -> Result<Vec<String>, crate::AuthError> {
    let user_key = format!("user:{user_id}");
    if !crate::throttle::totp_attempts::allowed(&user_key) {
        return Err(crate::AuthError::InvalidChallenge);
    }
    let Some(row) = find_totp_for_user(user_id).await? else {
        crate::throttle::totp_attempts::fail(&user_key);
        return Err(crate::AuthError::InvalidChallenge);
    };
    if row.enabled || row.secret_base32.is_empty() {
        return Err(crate::AuthError::InvalidChallenge);
    }
    let secret =
        base32_decode(&row.secret_base32).map_err(|_| crate::AuthError::InvalidChallenge)?;
    let Some(step) = verify_totp(&secret, code, now_unix_secs, None) else {
        crate::throttle::totp_attempts::fail(&user_key);
        return Err(crate::AuthError::InvalidChallenge);
    };
    let now = Utc::now();
    let row_id = row.id;
    let plaintexts = generate_recovery_codes(DEFAULT_RECOVERY_CODE_COUNT);
    let plaintexts_for_tx = plaintexts.clone();
    umbral::db::transaction(|tx| {
        Box::pin(async move {
            let mut delta = serde_json::Map::new();
            delta.insert("enabled".to_string(), serde_json::json!(true));
            delta.insert("last_used_step".to_string(), serde_json::json!(step));
            delta.insert("confirmed_at".to_string(), serde_json::json!(now));
            delta.insert("skipped_at".to_string(), serde_json::Value::Null);
            delta.insert("updated_at".to_string(), serde_json::json!(now));
            let affected = AuthTotp::objects()
                .filter(auth_totp::ID.eq(row_id) & auth_totp::ENABLED.eq(false))
                .on_tx(tx)
                .update_values(delta)
                .await?;
            if affected != 1 {
                return Err(crate::AuthError::InvalidChallenge);
            }
            AuthRecoveryCode::objects()
                .filter(auth_recovery_code::USER_ID.eq(user_id))
                .on_tx(tx)
                .delete()
                .await?;
            for code in &plaintexts_for_tx {
                AuthRecoveryCode::objects()
                    .on_tx(tx)
                    .create(AuthRecoveryCode {
                        id: 0,
                        user_id: ForeignKey::new(user_id),
                        code_hash: hash_recovery_code(code),
                        used_at: None,
                        created_at: now,
                    })
                    .await?;
            }
            Ok::<_, crate::AuthError>(())
        })
    })
    .await?;

    Ok(plaintexts)
}

/// Delete all existing recovery codes for `user_id` and generate `count` new ones.
/// Returns the plaintext codes ONCE.
pub async fn replace_recovery_codes(
    user_id: i64,
    count: usize,
) -> Result<Vec<String>, crate::AuthError> {
    let plaintexts = generate_recovery_codes(count);
    let plaintexts_for_tx = plaintexts.clone();
    let now = Utc::now();
    umbral::db::transaction(|tx| {
        Box::pin(async move {
            AuthRecoveryCode::objects()
                .filter(auth_recovery_code::USER_ID.eq(user_id))
                .on_tx(tx)
                .delete()
                .await?;
            for code in &plaintexts_for_tx {
                AuthRecoveryCode::objects()
                    .on_tx(tx)
                    .create(AuthRecoveryCode {
                        id: 0,
                        user_id: ForeignKey::new(user_id),
                        code_hash: hash_recovery_code(code),
                        used_at: None,
                        created_at: now,
                    })
                    .await?;
            }
            Ok::<_, crate::AuthError>(())
        })
    })
    .await?;
    Ok(plaintexts)
}

/// Issue a short-lived pending 2FA challenge token for `user_id` (after password login).
/// Invalidates any prior active `PURPOSE_TOTP_LOGIN` challenges for `user_id`.
pub async fn issue_totp_login_challenge(user_id: i64) -> Result<String, crate::AuthError> {
    let token = crate::challenge::generate_reset_token();
    let now = Utc::now();
    let expires_at = now
        + chrono::Duration::from_std(TOTP_LOGIN_CHALLENGE_TTL)
            .unwrap_or_else(|_| chrono::Duration::minutes(5));
    let secret_hash = crate::challenge::hash_secret(&token);
    umbral::db::transaction(|tx| {
        let secret_hash = secret_hash.clone();
        Box::pin(async move {
            let mut burn = serde_json::Map::new();
            burn.insert("used_at".to_string(), serde_json::json!(now));
            AuthChallenge::objects()
                .filter(
                    crate::challenge::auth_challenge::USER_ID.eq(user_id)
                        & crate::challenge::auth_challenge::PURPOSE.eq(PURPOSE_TOTP_LOGIN)
                        & crate::challenge::auth_challenge::USED_AT.is_null(),
                )
                .on_tx(tx)
                .update_values(burn)
                .await?;
            AuthChallenge::objects()
                .on_tx(tx)
                .create(AuthChallenge {
                    id: 0,
                    user_id: ForeignKey::new(user_id),
                    purpose: PURPOSE_TOTP_LOGIN.to_string(),
                    secret_hash,
                    expires_at,
                    attempts: 0,
                    used_at: None,
                    created_at: now,
                })
                .await?;
            Ok::<_, crate::AuthError>(())
        })
    })
    .await?;
    Ok(token)
}

/// Verify a TOTP code (with replay protection) OR a single-use recovery code
/// for `user_id`. Returns `Ok(true)` if a recovery code was consumed, `Ok(false)`
/// if a TOTP code was accepted, or `Err(AuthError::InvalidChallenge)`.
pub async fn verify_user_second_factor(
    user_id: i64,
    code: &str,
    allow_recovery_code: bool,
) -> Result<bool, crate::AuthError> {
    verify_user_second_factor_at(
        user_id,
        code,
        Utc::now().timestamp().max(0) as u64,
        allow_recovery_code,
    )
    .await
}

/// Like [`verify_user_second_factor`], with an explicit Unix timestamp.
pub async fn verify_user_second_factor_at(
    user_id: i64,
    code: &str,
    now_unix_secs: u64,
    allow_recovery_code: bool,
) -> Result<bool, crate::AuthError> {
    let Some(row) = find_totp_for_user(user_id).await? else {
        return Err(crate::AuthError::InvalidChallenge);
    };
    if !row.enabled || row.secret_base32.is_empty() {
        return Err(crate::AuthError::InvalidChallenge);
    }

    // 1. Try TOTP code with atomic replay protection (`last_used_step < step`).
    if let Ok(secret) = base32_decode(&row.secret_base32)
        && let Some(step) = verify_totp(&secret, code, now_unix_secs, row.last_used_step)
    {
        let mut delta = serde_json::Map::new();
        delta.insert("last_used_step".to_string(), serde_json::json!(step));
        delta.insert("updated_at".to_string(), serde_json::json!(Utc::now()));
        let affected = AuthTotp::objects()
            .filter(
                auth_totp::ID.eq(row.id)
                    & auth_totp::ENABLED.eq(true)
                    & (auth_totp::LAST_USED_STEP.is_null() | auth_totp::LAST_USED_STEP.lt(step)),
            )
            .update_values(delta)
            .await?;
        if affected == 1 {
            return Ok(false);
        }
    }

    // 2. Fallback to atomic single-use hashed recovery code when allowed.
    if allow_recovery_code {
        let digest = hash_recovery_code(code);
        let mut delta = serde_json::Map::new();
        delta.insert("used_at".to_string(), serde_json::json!(Utc::now()));
        let affected = AuthRecoveryCode::objects()
            .filter(
                auth_recovery_code::USER_ID.eq(user_id)
                    & auth_recovery_code::CODE_HASH.eq(&digest)
                    & auth_recovery_code::USED_AT.is_null(),
            )
            .update_values(delta)
            .await?;
        if affected == 1 {
            return Ok(true);
        }
    }

    Err(crate::AuthError::InvalidChallenge)
}

/// Complete a pending 2FA login challenge. Returns `(user_id, used_recovery_code)`.
pub async fn complete_totp_login(
    challenge_token: &str,
    code: &str,
) -> Result<(i64, bool), crate::AuthError> {
    let Some(challenge) =
        AuthChallenge::find_active_by_secret(challenge_token, PURPOSE_TOTP_LOGIN).await?
    else {
        return Err(crate::AuthError::InvalidChallenge);
    };
    let user_id = challenge.user_id.id();
    let user_key = format!("user:{user_id}");
    if !crate::throttle::totp_attempts::allowed(&user_key) {
        return Err(crate::AuthError::InvalidChallenge);
    }
    // Atomically reserve an attempt slot before verifying so concurrent requests
    // cannot exceed MAX_TOTP_CHALLENGE_ATTEMPTS.
    if !challenge
        .reserve_attempt(MAX_TOTP_CHALLENGE_ATTEMPTS)
        .await?
    {
        return Err(crate::AuthError::InvalidChallenge);
    }
    match verify_user_second_factor(user_id, code, true).await {
        Ok(used_recovery) => {
            if !challenge.mark_used_if_active().await? {
                return Err(crate::AuthError::InvalidChallenge);
            }
            Ok((user_id, used_recovery))
        }
        Err(_) => {
            crate::throttle::totp_attempts::fail(&user_key);
            Err(crate::AuthError::InvalidChallenge)
        }
    }
}

/// Disable 2FA for `user_id`, clearing the secret and deleting all recovery codes.
pub async fn disable_totp(user_id: i64) -> Result<(), crate::AuthError> {
    let now = Utc::now();
    if let Some(existing) = find_totp_for_user(user_id).await? {
        let mut delta = serde_json::Map::new();
        delta.insert("secret_base32".to_string(), serde_json::json!(""));
        delta.insert("enabled".to_string(), serde_json::json!(false));
        delta.insert("last_used_step".to_string(), serde_json::Value::Null);
        delta.insert("confirmed_at".to_string(), serde_json::Value::Null);
        delta.insert("updated_at".to_string(), serde_json::json!(now));
        AuthTotp::objects()
            .filter(auth_totp::ID.eq(existing.id))
            .update_values(delta)
            .await?;
    }
    AuthRecoveryCode::objects()
        .filter(auth_recovery_code::USER_ID.eq(user_id))
        .delete()
        .await?;
    Ok(())
}

/// Start an email-based 2FA recovery/reset flow. Silent on unknown email or
/// users without 2FA enabled (anti-enumeration).
pub async fn start_totp_reset(email: &str, reset_url_base: &str) -> Result<(), crate::AuthError> {
    let Some(user) = AuthUser::objects()
        .filter(crate::auth_user::EMAIL.eq(crate::normalize_email(email)))
        .first()
        .await?
    else {
        return Ok(());
    };
    if !is_totp_enabled_for_user(user.id).await? {
        return Ok(());
    }
    let token = crate::challenge::generate_reset_token();
    AuthChallenge::issue(
        user.id,
        PURPOSE_TOTP_RESET,
        &token,
        TOTP_RESET_CHALLENGE_TTL,
    )
    .await?;
    let reset_url = format!("{reset_url_base}?token={token}");
    let text = format!(
        "Hello {},\n\nUse this link to reset two-factor authentication on your account:\n{reset_url}\n\nIf you did not request this, you can ignore this email.\n",
        user.username
    );
    let escaped_username = html_escape(&user.username);
    let escaped_url = html_escape(&reset_url);
    let html = format!(
        "<p>Hello {escaped_username},</p><p>Use this link to reset two-factor authentication on your account:</p><p><a href=\"{escaped_url}\">{escaped_url}</a></p><p>If you did not request this, you can ignore this email.</p>"
    );
    let mail = OutgoingMail {
        to: user.email.clone(),
        username: user.username.clone(),
        kind: MailKind::TotpReset { reset_url },
        subject: "Reset two-factor authentication".into(),
        html,
        text,
    };
    // Offload mail dispatch so inline mailer latency does not create an
    // account-existence timing oracle on `/2fa/forgot`.
    let mailer = active_mailer();
    tokio::spawn(async move {
        if let Err(e) = mailer.send(mail).await {
            tracing::warn!(error = %e, "totp reset: failed to dispatch email");
        }
    });
    Ok(())
}

/// Consume an email-based 2FA reset token, disable 2FA, remove recovery codes,
/// and revoke all existing sessions and bearer tokens for the user.
pub async fn reset_totp(token: &str) -> Result<i64, crate::AuthError> {
    let Some(challenge) = AuthChallenge::find_active_by_secret(token, PURPOSE_TOTP_RESET).await?
    else {
        return Err(crate::AuthError::InvalidChallenge);
    };
    let user_id = challenge.user_id.id();
    let challenge_id = challenge.id;
    let now = Utc::now();
    umbral::db::transaction(|tx| {
        Box::pin(async move {
            let mut mark = serde_json::Map::new();
            mark.insert("used_at".to_string(), serde_json::json!(now));
            let affected = AuthChallenge::objects()
                .filter(
                    crate::challenge::auth_challenge::ID.eq(challenge_id)
                        & crate::challenge::auth_challenge::USED_AT.is_null(),
                )
                .on_tx(tx)
                .update_values(mark)
                .await?;
            if affected != 1 {
                return Err(crate::AuthError::InvalidChallenge);
            }
            let mut delta = serde_json::Map::new();
            delta.insert("secret_base32".to_string(), serde_json::json!(""));
            delta.insert("enabled".to_string(), serde_json::json!(false));
            delta.insert("last_used_step".to_string(), serde_json::Value::Null);
            delta.insert("confirmed_at".to_string(), serde_json::Value::Null);
            delta.insert("updated_at".to_string(), serde_json::json!(now));
            AuthTotp::objects()
                .filter(auth_totp::USER_ID.eq(user_id))
                .on_tx(tx)
                .update_values(delta)
                .await?;
            AuthRecoveryCode::objects()
                .filter(auth_recovery_code::USER_ID.eq(user_id))
                .on_tx(tx)
                .delete()
                .await?;
            Ok::<_, crate::AuthError>(())
        })
    })
    .await?;

    // Best-effort revocation of all existing sessions & bearer tokens on reset.
    if let Err(e) = crate::token::AuthToken::objects()
        .filter(crate::token::auth_token::USER_ID.eq(user_id))
        .delete()
        .await
    {
        tracing::error!(user_id, error = %e, "totp reset: failed to revoke bearer tokens");
    }
    if let Err(e) = umbral_sessions::revoke_user_sessions(&user_id.to_string()).await {
        tracing::error!(user_id, error = %e, "totp reset: failed to revoke sessions");
    }
    Ok(user_id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha1_matches_fips_180_4_vector() {
        let digest = sha1(b"abc");
        let hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(hex, "a9993e364706816aba3e25717850c26c9cd0d89d");
    }

    #[test]
    fn hmac_sha1_matches_rfc_2202_vector() {
        let mac = hmac_sha1(b"key", b"The quick brown fox jumps over the lazy dog");
        let hex: String = mac.iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(hex, "de7c9b85b8b78aa6bc8a7a36f70a90701c9db4d9");
    }

    #[test]
    fn totp_matches_rfc_6238_appendix_b_vectors() {
        // RFC 6238 test secret (ASCII "12345678901234567890"), truncated to 6 digits.
        let secret = b"12345678901234567890";
        assert_eq!(totp_code(secret, 59 / 30), "287082");
        assert_eq!(totp_code(secret, 1_111_111_109 / 30), "081804");
        assert_eq!(totp_code(secret, 1_111_111_111 / 30), "050471");
        assert_eq!(totp_code(secret, 1_234_567_890 / 30), "005924");
        assert_eq!(totp_code(secret, 2_000_000_000 / 30), "279037");
    }

    #[test]
    fn base32_round_trips_and_ignores_separators() {
        let raw = b"12345678901234567890";
        let encoded = base32_encode(raw);
        assert_eq!(encoded, "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ");
        let decoded = base32_decode("gezd gnbv-gy3t qojq gezd gnbv gy3t qojq").unwrap();
        assert_eq!(decoded, raw);
    }

    #[test]
    fn verify_totp_respects_window_and_replay_protection() {
        let secret = b"12345678901234567890";
        let step = 1_234_567_890 / 30;
        let code = totp_code(secret, step);
        let now = step * 30 + 10;

        // Exact step succeeds.
        assert_eq!(verify_totp(secret, &code, now, None), Some(step as i64));
        // Replay at same or earlier step is rejected.
        assert_eq!(verify_totp(secret, &code, now, Some(step as i64)), None);
        // ±1 step skew succeeds.
        let prev = totp_code(secret, step - 1);
        let next = totp_code(secret, step + 1);
        assert_eq!(
            verify_totp(secret, &prev, now, None),
            Some((step - 1) as i64)
        );
        assert_eq!(
            verify_totp(secret, &next, now, None),
            Some((step + 1) as i64)
        );
        // ±2 step is rejected.
        let old = totp_code(secret, step - 2);
        assert_eq!(verify_totp(secret, &old, now, None), None);
    }

    #[test]
    fn otpauth_uri_is_standard_and_encoded() {
        let uri = build_otpauth_uri("My App", "alice@example.com", "JBSWY3DPEHPK3PXP");
        assert!(uri.starts_with("otpauth://totp/My%20App%3Aalice%40example.com?"));
        assert!(uri.contains("secret=JBSWY3DPEHPK3PXP"));
        assert!(uri.contains("issuer=My%20App"));
        assert!(uri.contains("algorithm=SHA1"));
        assert!(uri.contains("digits=6"));
        assert!(uri.contains("period=30"));
    }

    #[test]
    fn recovery_code_hash_normalizes_case_and_hyphens() {
        let codes = generate_recovery_codes(4);
        assert_eq!(codes.len(), 4);
        for c in &codes {
            assert_eq!(c.len(), 19);
            assert_eq!(c.as_bytes()[4], b'-');
            assert_eq!(c.as_bytes()[9], b'-');
            assert_eq!(c.as_bytes()[14], b'-');
            let lower_no_dash = c.to_ascii_lowercase().replace('-', "");
            assert_eq!(hash_recovery_code(c), hash_recovery_code(&lower_no_dash));
        }
    }

    #[test]
    fn html_escape_encodes_special_chars() {
        assert_eq!(
            html_escape("<script>alert(\"x\" & 'y')</script>"),
            "&lt;script&gt;alert(&quot;x&quot; &amp; &#x27;y&#x27;)&lt;/script&gt;"
        );
    }
}
