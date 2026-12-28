//! `POST <admin base>/api/login` and `POST <admin base>/api/logout`: signing in
//! and out of the admin as JSON, for the single-page admin that cannot use the
//! classic HTML form.
//!
//! Login follows the classic form's code path, in the same order: verify the
//! CSRF token, throttle per (ip, username) BEFORE touching the password, verify
//! the password with argon2, then require staff. What differs is the answer:
//!
//! - one generic `401 invalid_credentials` for a wrong password, an unknown user
//!   AND a valid account that is not staff (the classic form tells a non-staff
//!   user so; here it must not, or the response reveals which accounts exist);
//! - a failed attempt is never allowed to reset the throttle, so a valid
//!   non-staff account is counted like any other failure;
//! - success returns the `bootstrap` document, so the client lands in the app.
//!
//! The session id is rotated on success: `login_with_request` destroys any
//! anonymous session the request carried before issuing the authenticated one
//! (session-fixation defense).

use std::collections::BTreeMap;

use axum::body::Bytes;
use serde::Deserialize;
use umbral::web::{HeaderMap, IntoResponse, Json, Response, StatusCode};

use super::bootstrap;
use super::csrf;
use super::error::ApiError;

#[derive(Deserialize)]
struct Credentials {
    #[serde(default)]
    username: Option<String>,
    #[serde(default)]
    password: Option<String>,
}

pub(crate) async fn login(headers: HeaderMap, body: Bytes) -> Result<Response, ApiError> {
    csrf::verify(&headers)?;

    let creds: Credentials = serde_json::from_slice(&body).map_err(|e| {
        tracing::warn!(error = %e, "umbral-admin: api login: malformed JSON body");
        ApiError::BadRequest("The request body must be a JSON object.".to_string())
    })?;

    // Blank fields are a form mistake, reported per field, and they must not
    // spend a throttle attempt.
    let username = creds.username.as_deref().map(str::trim).unwrap_or("");
    let password = creds.password.as_deref().unwrap_or("");
    let mut fields: BTreeMap<String, Vec<String>> = BTreeMap::new();
    if username.is_empty() {
        fields.insert("username".into(), vec!["This field is required.".into()]);
    }
    if password.is_empty() {
        fields.insert("password".into(), vec!["This field is required.".into()]);
    }
    if !fields.is_empty() {
        return Err(ApiError::Validation {
            fields,
            non_field: Vec::new(),
        });
    }

    // Throttle first: once limited, even the correct password is refused, so a
    // guesser learns nothing. The check also records the attempt.
    let ip = umbral_auth::client_ip(&headers);
    let decision = umbral_auth::login_throttle_check_decision(&ip, username);
    if !decision.allowed {
        let retry_after = decision
            .retry_after
            .map(|wait| (wait.as_secs() + u64::from(wait.subsec_nanos() > 0)).max(1));
        return Err(ApiError::RateLimited { retry_after });
    }

    let user = match umbral_auth::authenticate::<umbral_auth::AuthUser>(username, password).await {
        Ok(user) => user,
        Err(umbral_auth::AuthError::InvalidCredentials) => {
            return Err(ApiError::InvalidCredentials);
        }
        // Anything else (a database or hashing failure) is OUR failure, not a
        // wrong password; reporting it as one would hide the outage.
        Err(e) => {
            tracing::error!(error = ?e, "umbral-admin: api login: authenticate failed");
            return Err(ApiError::Internal);
        }
    };
    if !user.is_staff {
        return Err(ApiError::InvalidCredentials);
    }
    umbral_auth::login_throttle_clear(&ip, username);

    let grant = csrf::grant(&headers);
    let document = bootstrap::payload(&user, &grant).await?;
    let mut response = Json(document).into_response();
    umbral_auth::login_with_request(&headers, response.headers_mut(), &user)
        .await
        .map_err(|e| {
            tracing::error!(error = ?e, "umbral-admin: api login: creating the session failed");
            ApiError::Internal
        })?;
    // Appended after the session cookie: the session helper replaces the
    // Set-Cookie header, so attaching first would lose this one.
    grant.attach(&mut response);
    Ok(response)
}

pub(crate) async fn logout(headers: HeaderMap) -> Result<Response, ApiError> {
    csrf::verify(&headers)?;
    let mut response = StatusCode::NO_CONTENT.into_response();
    umbral_sessions::logout(&headers, response.headers_mut())
        .await
        .map_err(|e| {
            tracing::error!(error = ?e, "umbral-admin: api logout: destroying the session failed");
            ApiError::Internal
        })?;
    Ok(response)
}
