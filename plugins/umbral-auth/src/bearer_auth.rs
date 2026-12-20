//! `BearerAuthentication` — the bearer-token authenticator.
//!
//! Reads `Authorization: Bearer <key>` from the request headers,
//! hashes the plaintext, looks the digest up in [`AuthToken`], then
//! hydrates an [`Identity`] from the owning [`AuthUser`].
//!
//! This class produces the same [`Identity`] shape every other
//! authentication backend produces, so the permission classes in
//! `umbral-rest` (`IsAuthenticated`, `IsStaff`, …) compose with it
//! without any extra code.
//!
//! ## Wiring
//!
//! ```ignore
//! use umbral_auth::BearerAuthentication;
//! use umbral_rest::RestPlugin;
//!
//! RestPlugin::default()
//!     .authenticate(BearerAuthentication::default())
//! ```
//!
//! Stack with `SessionAuthentication` if you want browsers to send
//! a cookie and curl to send a token:
//!
//! ```ignore
//! use umbral::auth::ChainAuthentication;
//! use std::sync::Arc;
//!
//! let auth = ChainAuthentication::new(vec![
//!     Arc::new(umbral_sessions::SessionAuthentication::default()),
//!     Arc::new(BearerAuthentication::default()),
//! ]);
//! RestPlugin::default().authenticate(auth);
//! ```
//!
//! ## What an unrecognised token does
//!
//! Returns `None`, the same as "no `Authorization` header at all".
//! The permission class then sees an anonymous request and produces
//! 401 / 403 as it would otherwise. The contract in `umbral-rest`
//! deliberately keeps `Authentication` from leaking "your token is
//! invalid" vs "you sent no token" — that would let an attacker
//! distinguish "the system knows about this user" from "the system
//! knows nothing about you", which is a credential-enumeration
//! leak.

use crate::{AuthUser, auth_user, token::AuthToken};
use async_trait::async_trait;
use umbral::auth::{Authentication, Identity};
use umbral::web::{HeaderMap, header};

/// The bearer-token authenticator. Stateless — every request reads
/// the header, looks up the token row, hydrates the user. The
/// per-request DB cost is two indexed lookups (token by digest, user
/// by PK) plus one best-effort `last_used_at` update.
#[derive(Debug, Default, Clone, Copy)]
pub struct BearerAuthentication;

impl BearerAuthentication {
    /// Convenience constructor; identical to `Default::default()`.
    pub fn new() -> Self {
        Self
    }
}

/// Parse `Authorization: Bearer <key>`. Returns the trimmed key on
/// match, `None` on a missing header, missing scheme, or malformed
/// value. Public so test code and custom auth backends can re-use
/// the same parser shape.
pub fn parse_bearer_header(headers: &HeaderMap) -> Option<&str> {
    let raw = headers.get(header::AUTHORIZATION)?.to_str().ok()?;
    let rest = raw
        .strip_prefix("Bearer ")
        .or_else(|| raw.strip_prefix("bearer "))?;
    let trimmed = rest.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed)
    }
}

#[async_trait]
impl Authentication for BearerAuthentication {
    async fn authenticate(&self, headers: &HeaderMap) -> Option<Identity> {
        if let Some(cached) = umbral::auth::request_memo::get_bearer_identity(headers) {
            return cached;
        }
        let Some(plaintext) = parse_bearer_header(headers) else {
            umbral::auth::request_memo::set_bearer_identity(headers, None);
            return None;
        };
        let Some(token) = AuthToken::lookup(plaintext).await.ok().flatten() else {
            umbral::auth::request_memo::set_bearer_identity(headers, None);
            return None;
        };
        let uid_str = token.user_id.id().to_string();
        let identity = if let Some(proj) =
            crate::user_cache::get(<AuthUser as umbral::orm::Model>::TABLE, &uid_str)
        {
            if proj.is_active {
                token.touch_last_used().await;
                Some(
                    Identity::user(proj.id)
                        .with_staff(proj.is_staff)
                        .with_superuser(proj.is_superuser)
                        .with_extra("auth", serde_json::json!("bearer"))
                        .with_extra("token_id", serde_json::json!(token.id)),
                )
            } else {
                None
            }
        } else {
            match AuthUser::objects()
                .filter(auth_user::ID.eq(token.user_id.id()) & auth_user::IS_ACTIVE.eq(true))
                .first()
                .await
                .ok()
                .flatten()
            {
                Some(user) => {
                    let id_str = crate::UserModel::id_string(&user);
                    crate::user_cache::insert(
                        <AuthUser as umbral::orm::Model>::TABLE,
                        crate::user_cache::CachedUserProjection {
                            id: id_str.clone(),
                            is_active: true,
                            is_staff: user.is_staff,
                            is_superuser: user.is_superuser,
                        },
                    );
                    token.touch_last_used().await;
                    Some(
                        Identity::user(id_str)
                            .with_staff(user.is_staff)
                            .with_superuser(user.is_superuser)
                            .with_extra("auth", serde_json::json!("bearer"))
                            .with_extra("token_id", serde_json::json!(token.id)),
                    )
                }
                None => None,
            }
        };
        umbral::auth::request_memo::set_bearer_identity(headers, identity.clone());
        identity
    }

    fn security_scheme(&self) -> Option<(String, serde_json::Value)> {
        // Standard "bearer token in the Authorization header" shape.
        // `bearerFormat = "umbral"` signals our opaque-token format
        // (the `umbral_` prefix + 43 url-safe base64 chars) so
        // generated clients know not to try parsing as JWT.
        Some((
            "BearerAuth".to_string(),
            serde_json::json!({
                "type": "http",
                "scheme": "bearer",
                "bearerFormat": "umbral",
                "description": "umbral bearer token. Header: `Authorization: Bearer umbral_<token>`."
            }),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use umbral::web::HeaderMap;

    fn h(value: &str) -> HeaderMap {
        let mut m = HeaderMap::new();
        m.insert(header::AUTHORIZATION, value.parse().unwrap());
        m
    }

    #[test]
    fn parses_canonical_bearer() {
        assert_eq!(
            parse_bearer_header(&h("Bearer umbral_abc")),
            Some("umbral_abc")
        );
    }

    #[test]
    fn parses_lowercase_scheme() {
        // Some clients lowercase the scheme. RFC 7235 §2.1 says the
        // scheme is case-insensitive; we accept both casings.
        assert_eq!(
            parse_bearer_header(&h("bearer umbral_abc")),
            Some("umbral_abc")
        );
    }

    #[test]
    fn rejects_basic_scheme() {
        assert_eq!(parse_bearer_header(&h("Basic dXNlcjpwYXNz")), None);
    }

    #[test]
    fn rejects_missing_header() {
        let m = HeaderMap::new();
        assert_eq!(parse_bearer_header(&m), None);
    }

    #[test]
    fn rejects_empty_token() {
        assert_eq!(parse_bearer_header(&h("Bearer ")), None);
        assert_eq!(parse_bearer_header(&h("Bearer    ")), None);
    }
}
