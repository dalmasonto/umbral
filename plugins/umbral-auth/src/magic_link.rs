//! Opt-in passwordless magic-link login built on [`AuthChallenge`].
//!
//! Disabled by default; opt in via [`crate::AuthPlugin::with_magic_link`].
//! Follows the same security invariants as password reset and TOTP 2FA:
//! - 256-bit CSPRNG token, stored only as SHA-256 hash (`AuthChallenge::secret_hash`).
//! - Short TTL (15 minutes), single-use via atomic `mark_used_if_active`.
//! - Prior active `PURPOSE_MAGIC_LINK` challenges for the user are invalidated on reissue.
//! - Non-blocking `tokio::spawn` mail dispatch so `/magic-link/request` returns a
//!   uniform `202` without an account-existence timing oracle.
//! - HTML-escaped email content.
//! - If opt-in TOTP 2FA is enabled for the user, the verify route still gates
//!   login on a `PURPOSE_TOTP_LOGIN` challenge (no 2FA bypass).

use crate::challenge::{AuthChallenge, PURPOSE_MAGIC_LINK, auth_challenge, hash_secret};
use crate::mailer::{MailKind, OutgoingMail, active_mailer};
use crate::totp::html_escape;
use crate::{AuthError, AuthUser, auth_user};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use chrono::{DateTime, Utc};
use rand::RngCore;
use std::sync::OnceLock;
use std::time::Duration;
use umbral::orm::ForeignKey;

/// Lifetime of a magic-link login token (15 minutes).
pub const MAGIC_LINK_TTL: Duration = Duration::from_secs(15 * 60);

static MAGIC_LINK_ENABLED: OnceLock<bool> = OnceLock::new();

/// Seal the opt-in magic-link flag during `AuthPlugin::on_ready`.
pub(crate) fn seal_magic_link_config(enabled: bool) {
    let _ = MAGIC_LINK_ENABLED.set(enabled);
}

/// Whether opt-in magic-link / passwordless login is enabled.
pub fn magic_link_enabled() -> bool {
    MAGIC_LINK_ENABLED.get().copied().unwrap_or(false)
}

/// Errors produced by magic-link login verification.
#[derive(Debug)]
pub enum MagicLinkError {
    /// Token is missing, unknown, expired, already used, or the user is inactive.
    InvalidOrExpired,
    /// Underlying auth / database error.
    Auth(AuthError),
}

impl std::fmt::Display for MagicLinkError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidOrExpired => write!(f, "magic link is invalid or expired"),
            Self::Auth(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for MagicLinkError {}

impl From<AuthError> for MagicLinkError {
    fn from(e: AuthError) -> Self {
        Self::Auth(e)
    }
}

impl From<sqlx::Error> for MagicLinkError {
    fn from(e: sqlx::Error) -> Self {
        Self::Auth(AuthError::from(e))
    }
}

impl From<umbral::orm::WriteError> for MagicLinkError {
    fn from(e: umbral::orm::WriteError) -> Self {
        Self::Auth(AuthError::from(e))
    }
}

fn generate_magic_token() -> String {
    let mut bytes = [0u8; 32];
    rand::rngs::OsRng.fill_bytes(&mut bytes);
    URL_SAFE_NO_PAD.encode(bytes)
}

/// Issue a magic-link challenge for the active user matching `email` and
/// dispatch it asynchronously via the configured [`crate::AuthMailer`].
///
/// Always returns `Ok(())` when `email` does not match an active account so
/// callers never leak account existence.
pub async fn start_magic_link(email: &str, login_url_base: &str) -> Result<(), AuthError> {
    let normalized = email.trim().to_ascii_lowercase();
    if normalized.is_empty() {
        return Ok(());
    }
    let user = AuthUser::objects()
        .filter(auth_user::EMAIL.eq(normalized.as_str()) & auth_user::IS_ACTIVE.eq(true))
        .first()
        .await?;
    let Some(user) = user else {
        return Ok(());
    };

    let token = generate_magic_token();
    let token_hash = hash_secret(&token);
    let now = Utc::now();
    let expires_at: DateTime<Utc> =
        now + chrono::Duration::from_std(MAGIC_LINK_TTL).unwrap_or(chrono::Duration::minutes(15));

    let uid = user.id;
    let hash_for_tx = token_hash.clone();
    umbral::db::transaction(|tx| {
        let hash_for_tx = hash_for_tx.clone();
        Box::pin(async move {
            let mut invalidate = serde_json::Map::new();
            invalidate.insert("used_at".into(), serde_json::json!(now));
            AuthChallenge::objects()
                .filter(
                    auth_challenge::USER_ID.eq(uid)
                        & auth_challenge::PURPOSE.eq(PURPOSE_MAGIC_LINK)
                        & auth_challenge::USED_AT.is_null(),
                )
                .on_tx(tx)
                .update_values(invalidate)
                .await?;

            let row = AuthChallenge {
                id: 0,
                user_id: ForeignKey::new(uid),
                purpose: PURPOSE_MAGIC_LINK.to_string(),
                secret_hash: hash_for_tx,
                expires_at,
                attempts: 0,
                used_at: None,
                created_at: now,
            };
            AuthChallenge::objects().on_tx(tx).create(row).await?;
            Ok::<(), AuthError>(())
        })
    })
    .await?;

    let sep = if login_url_base.contains('?') {
        '&'
    } else {
        '?'
    };
    let login_url = format!("{login_url_base}{sep}token={token}");
    let safe_url = html_escape(&login_url);
    let safe_username = html_escape(&user.username);
    let mail = OutgoingMail {
        to: user.email.clone(),
        username: user.username.clone(),
        kind: MailKind::MagicLink {
            login_url: login_url.clone(),
        },
        subject: "Your sign-in link".to_string(),
        html: format!(
            "<p>Hi {safe_username},</p>\
             <p>Use this link to sign in (valid for 15 minutes, single-use):</p>\
             <p><a href=\"{safe_url}\">{safe_url}</a></p>"
        ),
        text: format!(
            "Hi {},\n\nUse this link to sign in (valid for 15 minutes, single-use):\n{}\n",
            user.username, login_url
        ),
    };
    tokio::spawn(async move {
        if let Err(e) = active_mailer().send(mail).await {
            tracing::warn!(error = %e, "umbral-auth: magic link mail send failed");
        }
    });
    Ok(())
}

/// Atomically consume a magic-link token and return the active [`AuthUser`].
///
/// Marks `email_verified_at` if it was previously `None`, because clicking a
/// link delivered to the user's inbox proves control of that address.
pub async fn consume_magic_link(token: &str) -> Result<AuthUser, MagicLinkError> {
    let trimmed = token.trim();
    if trimmed.is_empty() {
        return Err(MagicLinkError::InvalidOrExpired);
    }
    let token_hash = hash_secret(trimmed);
    let now = Utc::now();

    let challenge = AuthChallenge::objects()
        .filter(
            auth_challenge::PURPOSE.eq(PURPOSE_MAGIC_LINK)
                & auth_challenge::SECRET_HASH.eq(token_hash.as_str())
                & auth_challenge::USED_AT.is_null(),
        )
        .first()
        .await?;
    let Some(challenge) = challenge else {
        return Err(MagicLinkError::InvalidOrExpired);
    };
    if challenge.expires_at < now || !crate::totp::ct_eq(&challenge.secret_hash, &token_hash) {
        return Err(MagicLinkError::InvalidOrExpired);
    }
    if !challenge.mark_used_if_active().await? {
        return Err(MagicLinkError::InvalidOrExpired);
    }

    let user = AuthUser::objects()
        .filter(auth_user::ID.eq(challenge.user_id.id()) & auth_user::IS_ACTIVE.eq(true))
        .first()
        .await?;
    let Some(mut user) = user else {
        return Err(MagicLinkError::InvalidOrExpired);
    };

    if user.email_verified_at.is_none() {
        let mut delta = serde_json::Map::new();
        delta.insert("email_verified_at".into(), serde_json::json!(now));
        AuthUser::objects()
            .filter(auth_user::ID.eq(user.id))
            .update_values(delta)
            .await?;
        user.email_verified_at = Some(now);
    }

    Ok(user)
}
