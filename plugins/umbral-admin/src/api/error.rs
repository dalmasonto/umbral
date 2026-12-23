//! The Admin Data API's one error envelope.
//!
//! Every failure on every `<admin base>/api/…` endpoint is JSON of the same
//! shape, never a redirect and never plain text, so a client has exactly one
//! error path to handle:
//!
//! ```json
//! { "error": { "code": "unauthenticated", "message": "Sign in required.", "login_url": "/admin/login" } }
//! ```
//!
//! The template admin's gate (`auth::require_staff`) answers "not signed in"
//! with a redirect to an HTML page and "not staff" with plain text. That is
//! right for a browser navigating pages and wrong for a `fetch()` from the
//! single-page admin, which is why the API has its own error type instead of
//! reusing [`crate::AdminError`].

use std::collections::BTreeMap;

use axum::http::HeaderValue;
use axum::http::header::RETRY_AFTER;
use umbral::web::{IntoResponse, Json, Response, StatusCode};

use super::csrf::Grant;

/// A failure the Admin Data API reports to its client.
#[derive(Debug)]
pub(crate) enum ApiError {
    /// No valid session (401). The body carries `login_url`, derived from the
    /// configured admin base, and a CSRF grant (`csrf: { token, header }`, with
    /// the cookie set), so a client that knows nothing else yet can send the
    /// user to sign in and can already make that sign-in request.
    Unauthenticated { csrf: Grant },
    /// Signed in, but not allowed to do this (403).
    Forbidden(&'static str),
    /// A mutation without a valid CSRF token (403 `csrf_failed`).
    CsrfFailed,
    /// The model, row or path does not exist (404).
    NotFound(String),
    /// The request itself is malformed, e.g. a body that is not JSON (400).
    BadRequest(String),
    /// The request body is larger than the server takes (413), e.g. an upload
    /// past what the model's file fields accept in all.
    TooLarge(String),
    /// The request is well-formed but the data's current state forbids it, e.g.
    /// deleting a record that other records still reference (409).
    Conflict(String),
    /// Wrong password, unknown user, or an account that is not staff (401
    /// `invalid_credentials`). Deliberately one error for all three, so the
    /// response never reveals which accounts exist.
    InvalidCredentials,
    /// Too many sign-in attempts (429), with the seconds to wait if known.
    RateLimited { retry_after: Option<u64> },
    /// The data was rejected (422): per-field messages plus form-level ones.
    Validation {
        fields: BTreeMap<String, Vec<String>>,
        non_field: Vec<String>,
    },
    /// The server failed (500). The cause is logged where it happened; the
    /// body never carries it, so a response cannot leak SQL or paths.
    Internal,
}

impl ApiError {
    fn status(&self) -> StatusCode {
        match self {
            ApiError::Unauthenticated { .. } | ApiError::InvalidCredentials => {
                StatusCode::UNAUTHORIZED
            }
            ApiError::Forbidden(_) | ApiError::CsrfFailed => StatusCode::FORBIDDEN,
            ApiError::NotFound(_) => StatusCode::NOT_FOUND,
            ApiError::Conflict(_) => StatusCode::CONFLICT,
            ApiError::BadRequest(_) => StatusCode::BAD_REQUEST,
            ApiError::TooLarge(_) => StatusCode::PAYLOAD_TOO_LARGE,
            ApiError::RateLimited { .. } => StatusCode::TOO_MANY_REQUESTS,
            ApiError::Validation { .. } => StatusCode::UNPROCESSABLE_ENTITY,
            ApiError::Internal => StatusCode::INTERNAL_SERVER_ERROR,
        }
    }

    fn code(&self) -> &'static str {
        match self {
            ApiError::Unauthenticated { .. } => "unauthenticated",
            ApiError::Forbidden(_) => "forbidden",
            ApiError::CsrfFailed => "csrf_failed",
            ApiError::NotFound(_) => "not_found",
            ApiError::Conflict(_) => "conflict",
            ApiError::BadRequest(_) => "bad_request",
            ApiError::TooLarge(_) => "payload_too_large",
            ApiError::InvalidCredentials => "invalid_credentials",
            ApiError::RateLimited { .. } => "rate_limited",
            ApiError::Validation { .. } => "validation_failed",
            ApiError::Internal => "internal",
        }
    }

    fn message(&self) -> String {
        match self {
            ApiError::Unauthenticated { .. } => "Sign in required.".to_string(),
            ApiError::Forbidden(why) => (*why).to_string(),
            ApiError::CsrfFailed => {
                "The CSRF token is missing or invalid. Reload and try again.".to_string()
            }
            ApiError::NotFound(what) | ApiError::Conflict(what) => what.clone(),
            ApiError::BadRequest(why) | ApiError::TooLarge(why) => why.clone(),
            ApiError::InvalidCredentials => "The username or password is incorrect.".to_string(),
            ApiError::RateLimited { .. } => {
                "Too many sign-in attempts. Try again later.".to_string()
            }
            ApiError::Validation { .. } => "Some fields need attention.".to_string(),
            ApiError::Internal => "Something went wrong on the server.".to_string(),
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let mut error = serde_json::json!({
            "code": self.code(),
            "message": self.message(),
        });
        match &self {
            ApiError::Unauthenticated { csrf } => {
                error["login_url"] = serde_json::Value::String(format!(
                    "{}/login",
                    crate::branding::current().base_path
                ));
                error["csrf"] = csrf.json();
            }
            ApiError::Validation { fields, non_field } => {
                error["fields"] = serde_json::json!(fields);
                error["non_field"] = serde_json::json!(non_field);
            }
            _ => {}
        }
        let mut response =
            (self.status(), Json(serde_json::json!({ "error": error }))).into_response();
        match &self {
            ApiError::Unauthenticated { csrf } => csrf.attach(&mut response),
            ApiError::RateLimited {
                retry_after: Some(seconds),
            } => {
                response
                    .headers_mut()
                    .insert(RETRY_AFTER, HeaderValue::from(*seconds));
            }
            _ => {}
        }
        response
    }
}
