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
//!   constant time. This is the same self-protecting posture the classic login
//!   form has.
//!
//! The token a client is told to send comes from the same single source
//! (`auth::ensure_csrf_token`): the middleware's ambient token when there is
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

/// The grant for this request (see the module docs for where the token comes
/// from).
pub(crate) fn grant(headers: &HeaderMap) -> Grant {
    let (token, set_cookie) = crate::auth::ensure_csrf_token(headers);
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
