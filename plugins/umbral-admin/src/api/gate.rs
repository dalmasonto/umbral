//! The staff gate for the JSON API.
//!
//! It resolves the viewer through `umbral_auth::current_user` and applies one
//! rule (an authenticated staff user), and renders a denial as an [`ApiError`]
//! envelope: JSON for a `fetch()`, never a redirect to an HTML page or plain
//! text.

use umbral::web::HeaderMap;

use super::csrf;
use super::error::ApiError;

/// The signed-in staff user, or the envelope that says why not.
///
/// - no session: [`ApiError::Unauthenticated`] (401), carrying the CSRF grant
///   the sign-in request will need;
/// - a session that is not staff: [`ApiError::Forbidden`] (403);
/// - a failed session or user lookup: [`ApiError::Internal`] (500). A
///   transient database error is not the same as "signed out", and folding
///   it into a 401 would log a staff user out on a database hiccup.
pub(crate) async fn staff(headers: &HeaderMap) -> Result<umbral_auth::AuthUser, ApiError> {
    match umbral_auth::current_user(headers).await {
        Ok(Some(user)) if user.is_staff => Ok(user),
        Ok(Some(_)) => Err(ApiError::Forbidden("Staff access required.")),
        Ok(None) => Err(ApiError::Unauthenticated {
            csrf: csrf::grant(headers),
        }),
        Err(e) => {
            tracing::error!(error = %e, "umbral-admin: api: current_user lookup failed");
            Err(ApiError::Internal)
        }
    }
}
