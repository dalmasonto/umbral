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

use umbral::web::{IntoResponse, Json, Response, StatusCode};

/// A failure the Admin Data API reports to its client.
#[derive(Debug)]
pub(crate) enum ApiError {
    /// No valid session (401). The body carries `login_url`, derived from the
    /// configured admin base, so a client that knows nothing else yet can
    /// still send the user to the right page.
    Unauthenticated,
    /// Signed in, but not allowed to do this (403).
    Forbidden(&'static str),
    /// The model, row or path does not exist (404).
    NotFound(String),
    /// The server failed (500). The cause is logged where it happened; the
    /// body never carries it, so a response cannot leak SQL or paths.
    Internal,
}

impl ApiError {
    fn status(&self) -> StatusCode {
        match self {
            ApiError::Unauthenticated => StatusCode::UNAUTHORIZED,
            ApiError::Forbidden(_) => StatusCode::FORBIDDEN,
            ApiError::NotFound(_) => StatusCode::NOT_FOUND,
            ApiError::Internal => StatusCode::INTERNAL_SERVER_ERROR,
        }
    }

    fn code(&self) -> &'static str {
        match self {
            ApiError::Unauthenticated => "unauthenticated",
            ApiError::Forbidden(_) => "forbidden",
            ApiError::NotFound(_) => "not_found",
            ApiError::Internal => "internal",
        }
    }

    fn message(&self) -> String {
        match self {
            ApiError::Unauthenticated => "Sign in required.".to_string(),
            ApiError::Forbidden(why) => (*why).to_string(),
            ApiError::NotFound(what) => what.clone(),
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
        if matches!(self, ApiError::Unauthenticated) {
            error["login_url"] = serde_json::Value::String(format!(
                "{}/login",
                crate::branding::current().base_path
            ));
        }
        (self.status(), Json(serde_json::json!({ "error": error }))).into_response()
    }
}
