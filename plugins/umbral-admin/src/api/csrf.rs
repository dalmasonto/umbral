//! CSRF for the JSON API.
//!
//! One rule decides who verifies a mutation's token:
//!
//! - **`SecurityPlugin` mounted:** its middleware owns the cookie and does the
//!   verification (including the signed-token mode), then scopes the token
//!   around the handler. The API trusts that and does not verify a second
//!   time, so the two can never disagree.
//! - **Not mounted:** nothing else protects the request, so the API checks the
//!   `X-CSRF-Token` header against the `umbral_csrf_token` cookie itself, in
//!   constant time. The admin stays self-protecting without `SecurityPlugin`.
//!
//! The token a client is told to send comes from the same single source
//! ([`ensure_csrf_token`]): the middleware's ambient token when there is
//! one, else the cookie the browser already holds, else a freshly minted one
//! whose cookie the response must set.

use serde_json::{Value, json};
use umbral::web::{HeaderMap, Response};

use super::error::ApiError;

/// The header the client sends the token in. Matches `umbral-security`'s, so
/// the same token satisfies its middleware when it is mounted.
pub(crate) const HEADER: &str = "X-CSRF-Token";

/// The token a client should send, plus the cookie to set if this response is
/// the one that minted it.
#[derive(Debug, Clone)]
pub(crate) struct Grant {
    pub token: String,
    /// A complete `Set-Cookie` value, present only when nothing (neither the
    /// middleware nor the browser's existing cookie) already supplied the token.
    pub set_cookie: Option<String>,
}

impl Grant {
    /// The `{ token, header }` object clients read.
    pub(crate) fn json(&self) -> Value {
        json!({ "token": self.token, "header": HEADER })
    }

    /// Append the cookie to `response` when this grant minted one. Appended,
    /// never inserted: a handler may already have set a session cookie.
    pub(crate) fn attach(&self, response: &mut Response) {
        let Some(cookie) = &self.set_cookie else {
            return;
        };
        match cookie.parse::<axum::http::HeaderValue>() {
            Ok(value) => {
                response
                    .headers_mut()
                    .append(umbral::web::header::SET_COOKIE, value);
            }
            // The token is hex and the attributes are fixed, so this cannot
            // happen for a well-formed cookie. If it ever did, the client
            // would hold a token its mutations can never satisfy; say so.
            Err(e) => tracing::error!(
                error = %e,
                "umbral-admin: api: csrf cookie is not a valid header value"
            ),
        }
    }
}

/// Resolve the CSRF token the single-page admin sends back on its writes.
///
/// 1. Ambient (`umbral::templates::current_csrf()`): `SecurityPlugin`
///    is mounted — its middleware already minted (and, on first visit,
///    set) the token before this handler ran. The middleware owns the
///    cookie; the admin sets nothing.
/// 2. Cookie fallback, then self-mint: no `SecurityPlugin`. The admin
///    stays self-protecting — [`verify`]'s own comparison is the
///    only validator in this mode, so the mint here is what makes the
///    login and every write work at all.
pub(crate) fn ensure_csrf_token(headers: &HeaderMap) -> (String, Option<String>) {
    if let Some(tok) = umbral::templates::current_csrf() {
        return (tok, None);
    }
    if let Some(tok) = umbral_security::current_csrf_token(headers) {
        return (tok, None);
    }
    let tok = umbral_security::generate_token();
    // AUTH-5: when the admin mints its own CSRF cookie (no SecurityPlugin
    // mounted), still set `Secure` in prod so it isn't sent over plain
    // HTTP — mirroring SecurityPlugin's `csrf_cookie_secure || is_prod`.
    // Dev stays non-Secure so the cookie works over HTTP localhost.
    let is_prod = matches!(
        umbral::settings::get_opt().map(|s| &s.environment),
        Some(umbral::Environment::Prod)
    );
    let mut cookie = format!("umbral_csrf_token={tok}; Path=/; SameSite=Lax");
    if is_prod {
        cookie.push_str("; Secure");
    }
    (tok, Some(cookie))
}

/// The grant for this request (see the module docs for where the token comes
/// from).
pub(crate) fn grant(headers: &HeaderMap) -> Grant {
    let (token, set_cookie) = ensure_csrf_token(headers);
    Grant { token, set_cookie }
}

/// Require a valid CSRF token on a mutation.
///
/// Returns `Ok` immediately when `SecurityPlugin`'s middleware is in charge
/// (it has already verified the request, or the request would not be here).
/// Otherwise the header must equal the cookie, and neither may be empty.
pub(crate) fn verify(headers: &HeaderMap) -> Result<(), ApiError> {
    if umbral::templates::current_csrf().is_some() {
        return Ok(());
    }
    let sent = headers
        .get(HEADER)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let cookie = umbral_security::current_csrf_token(headers).unwrap_or_default();
    if !sent.is_empty() && !cookie.is_empty() && umbral_security::tokens_match(sent, &cookie) {
        Ok(())
    } else {
        Err(ApiError::CsrfFailed)
    }
}

#[cfg(test)]
mod csrf_tests {
    use super::*;

    #[tokio::test]
    async fn ensure_csrf_token_prefers_the_ambient_token() {
        let headers = HeaderMap::new();
        let (tok, cookie) =
            umbral::templates::with_current_csrf(Some("ambient-token".to_string()), async {
                ensure_csrf_token(&headers)
            })
            .await;
        assert_eq!(tok, "ambient-token");
        assert!(
            cookie.is_none(),
            "middleware owns the cookie; admin must not set one"
        );
    }

    #[tokio::test]
    async fn ensure_csrf_token_self_mints_without_middleware() {
        let headers = HeaderMap::new();
        let (tok, cookie) = ensure_csrf_token(&headers);
        assert!(!tok.is_empty());
        assert!(
            cookie.is_some(),
            "no middleware, no cookie: admin must self-mint"
        );
    }
}
