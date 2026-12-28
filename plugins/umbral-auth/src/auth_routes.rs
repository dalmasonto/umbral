//! Built-in `/auth` HTTP surface — login, logout, me, register.
//!
//! Mounted by [`crate::AuthPlugin::with_default_routes`] (only
//! available on `AuthPlugin<AuthUser>` because the handlers FK
//! into `AuthUser` directly via `AuthToken`). Apps that want a
//! custom user model bring their own routes.
//!
//! ## Surface
//!
//! | Method | Path | Body | Returns |
//! |---|---|---|---|
//! | POST | `<prefix>/register` | `{username, email, password}` | the new user (no password_hash) |
//! | POST | `<prefix>/login` | `{username, password}` | `{user, token}` and a Set-Cookie |
//! | POST | `<prefix>/logout` | — | 204 + clear-cookie |
//! | GET  | `<prefix>/me` | — | the current user (session OR bearer) |
//! | POST | `<prefix>/change-password` | `{current_password, new_password}` | 204 (authenticated; rotates the hash) |
//! | POST | `<prefix>/verify-email` / `resend-verification` / `password-forgot` / `password-reset` | see handlers | the email-verification + password-reset flow |
//!
//! Every POST body is content-negotiated by [`JsonOrForm`]: a JSON body (REST)
//! **or** an `application/x-www-form-urlencoded` body (a plain HTML `<form>`
//! submit) both work against the same route. JSON is the default.
//!
//! Prefix defaults to `/api/auth`; override via
//! [`crate::AuthPlugin::with_default_routes_at`].
//!
//! ## What login returns
//!
//! Both shapes at once: a `Set-Cookie` for browsers AND a fresh
//! bearer token in the JSON body for CLI / mobile / CI clients.
//! The caller picks which it cares about. The minted token is
//! named `"login"` so it shows up identifiably in admin "your
//! tokens" listings.
//!
//! ## What is deliberately missing
//!
//! - `/token` (issue / list / revoke) — admin surface, separate.
//!
//! (Password reset, email verification, change-password, and login throttling
//! have since landed — see the table above.)

use crate::token::AuthToken;
use crate::{AuthUser, OptionalIdentity, auth_user};
use serde::{Deserialize, Serialize};
use umbral::web::{HeaderMap, IntoResponse, Json, Response, Router, StatusCode, post};

// =========================================================================
// JsonOrForm — accept EITHER a JSON body (REST) or an
// `application/x-www-form-urlencoded` body (an HTML <form> POST).
// =========================================================================

/// A request-body extractor that deserializes `T` from **either** a JSON body
/// or a URL-encoded form body, chosen by `Content-Type`. JSON is the default
/// when no `Content-Type` is set, so existing REST clients are unaffected; a
/// plain HTML `<form method="post">` posting `x-www-form-urlencoded` now works
/// against the same built-in auth endpoint. On a malformed body it renders the
/// same `{error, detail}` envelope the handlers use.
///
/// Body-consuming, so it must be the LAST argument in a handler (after any
/// `FromRequestParts` extractors like `HeaderMap` / `OptionalIdentity`).
pub(crate) struct JsonOrForm<T>(pub T);

impl<T, S> axum::extract::FromRequest<S> for JsonOrForm<T>
where
    T: serde::de::DeserializeOwned + Send + 'static,
    S: Send + Sync,
{
    type Rejection = Response;

    async fn from_request(req: axum::extract::Request, _state: &S) -> Result<Self, Response> {
        let is_form = req
            .headers()
            .get(axum::http::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .map(|s| {
                s.to_ascii_lowercase()
                    .starts_with("application/x-www-form-urlencoded")
            })
            .unwrap_or(false);
        // Cap the buffered body at 1 MiB — credential payloads are tiny; this is
        // just a DoS guard on an unauthenticated endpoint.
        let bytes = match axum::body::to_bytes(req.into_body(), 1024 * 1024).await {
            Ok(b) => b,
            Err(_) => {
                return Err(err(
                    StatusCode::PAYLOAD_TOO_LARGE,
                    "payload_too_large",
                    "request body is too large",
                ));
            }
        };
        let parsed: Result<T, String> = if is_form {
            serde_urlencoded::from_bytes(&bytes).map_err(|e| e.to_string())
        } else {
            serde_json::from_slice(&bytes).map_err(|e| e.to_string())
        };
        match parsed {
            Ok(v) => Ok(JsonOrForm(v)),
            Err(detail) => Err(err(
                StatusCode::BAD_REQUEST,
                "invalid_body",
                format!("could not parse request body: {detail}"),
            )),
        }
    }
}

// =========================================================================
// Wire-shape DTOs. AuthUser carries password_hash; we never want that
// in any response, so register / login / me all serialise via UserOut.
// =========================================================================

#[derive(Debug, Deserialize)]
struct RegisterIn {
    username: String,
    email: String,
    password: String,
}

#[derive(Debug, Deserialize)]
struct LoginIn {
    username: String,
    password: String,
}

#[derive(Debug, Serialize)]
struct UserOut {
    id: i64,
    username: String,
    email: String,
    is_staff: bool,
    is_superuser: bool,
}

impl From<&AuthUser> for UserOut {
    fn from(u: &AuthUser) -> Self {
        Self {
            id: u.id,
            username: u.username.clone(),
            email: u.email.clone(),
            is_staff: u.is_staff,
            is_superuser: u.is_superuser,
        }
    }
}

#[derive(Debug, Serialize)]
struct LoginOut {
    user: UserOut,
    token: String,
}

#[derive(Debug, Serialize)]
struct ErrorOut {
    error: &'static str,
    detail: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    field: Option<&'static str>,
}

/// Success envelope for the accepted-but-async endpoints (`password-forgot`,
/// `resend-verification`). A bare 202 with no body reads like a broken
/// endpoint in a client or the playground; the `detail` key matches the
/// error envelope's, so every non-empty auth response has a human-readable
/// `detail`. The message MUST be identical for known and unknown emails —
/// it is part of the anti-enumeration contract.
#[derive(Debug, Serialize)]
struct DetailOut {
    detail: &'static str,
}

// New DTOs for the verification + password-reset surface (Task 10).
#[derive(Debug, Deserialize)]
struct VerifyEmailIn {
    email: String,
    code: String,
}

#[derive(Debug, Deserialize)]
struct EmailOnlyIn {
    email: String,
}

#[derive(Debug, Deserialize)]
struct ResetIn {
    token: String,
    new_password: String,
}

/// Resolve the client IP under the framework's trusted-proxy-hops policy
/// (audit_2 H9). Delegates to `umbral::settings::client_ip`, which reads ONLY
/// `X-Forwarded-For` (never `X-Real-IP`) and takes the `(hops+1)`-th entry
/// from the RIGHT — the non-forgeable hop just before your `trusted_proxy_hops`
/// proxies — NOT the forgeable leftmost entry. With no trusted proxy configured
/// (`trusted_proxy_hops = 0`) it resolves to `None`, so this falls back to a
/// fixed key: every un-proxied caller shares one bucket, the safe side (it
/// limits, never opens a hole). Mirrors `umbral_logs`'s `resolve_ip`.
pub fn client_ip(headers: &HeaderMap) -> String {
    // audit_2 H9: resolve the client IP under the framework's trusted-proxy
    // policy (`settings.trusted_proxy_hops`) instead of blindly trusting the
    // forgeable leftmost `X-Forwarded-For`. When no trusted proxy is configured
    // (the default) or the chain is spoofed, this yields `None` → the shared
    // "unknown" bucket: every un-attributable caller is limited TOGETHER, which
    // never opens a hole, rather than each getting their own bucket via a header
    // they control.
    umbral::settings::client_ip(headers).unwrap_or_else(|| "unknown".to_string())
}

fn err(status: StatusCode, error: &'static str, detail: impl Into<String>) -> Response {
    (
        status,
        Json(ErrorOut {
            error,
            detail: detail.into(),
            field: None,
        }),
    )
        .into_response()
}

fn err_field(
    status: StatusCode,
    error: &'static str,
    field: &'static str,
    detail: impl Into<String>,
) -> Response {
    (
        status,
        Json(ErrorOut {
            error,
            detail: detail.into(),
            field: Some(field),
        }),
    )
        .into_response()
}

/// 202 + `{"detail": ...}` — see [`DetailOut`].
fn accepted(detail: &'static str) -> Response {
    (StatusCode::ACCEPTED, Json(DetailOut { detail })).into_response()
}

// =========================================================================
// Router construction
// =========================================================================

/// The default path component of the password-reset confirmation page. Owned
/// by the HTML auth surface (Task 14); the emailed reset link points here so
/// the user clicks through to the confirmation form. Joined onto either the
/// configured `settings.app_url` or the request-derived origin.
///
/// Operator-overridable via [`crate::AuthPlugin::reset_path`] (gaps4 #86) —
/// this const remains the value used when the builder is left at its
/// default, so nothing changes for an app that never calls the method.
pub(crate) const RESET_PATH: &str = "/auth/reset";

/// Ambient home for an operator-configured reset path override, sealed by
/// [`crate::AuthPlugin::on_ready`] when [`crate::AuthPlugin::reset_path`] was
/// called. Mirrors the `REQUIRE_VERIFIED` / `HASH_CONCURRENCY` ambient-config
/// pattern elsewhere in this crate: a free function (`reset_url_base`) has no
/// `&self` to read a builder field from, so the value crosses that gap
/// through a `OnceLock` sealed once at boot (first boot wins).
pub(crate) static RESET_PATH_OVERRIDE: std::sync::OnceLock<String> = std::sync::OnceLock::new();

/// Build the base URL the emailed password-reset link hangs off.
///
/// Prefers the operator-configured **public base URL** (`settings.app_url`,
/// gap 81) when set: the reset link is then `{app_url}/auth/reset`, built from
/// the user-facing origin regardless of what `Host` the backend actually saw.
/// This is the correct behaviour whenever a separate frontend/BFF forwards the
/// request server-side — the backend sees an internal `Host`
/// (`localhost:8000`) that must NOT end up in a link the user clicks.
///
/// When `app_url` is unset (the default), falls back to the historical
/// header-derived origin: `X-Forwarded-Proto` (default `"https"`) + the `Host`
/// header → `{proto}://{host}/auth/reset`, or the relative path `"/auth/reset"`
/// when no `Host` header is present (e.g. a bare test client).
///
/// ## Security: why trusting `Host` is safe on the fallback path
///
/// Reading the `Host` header to build an absolute URL is normally a
/// *host-header injection* / *password-reset poisoning* risk (CWE-640): an
/// attacker supplies a `Host: evil.com` header, the server echoes it into the
/// reset link, and the victim's click goes to the attacker's server.
///
/// This risk is eliminated upstream, before this function is ever reached.
/// In **production** mode the framework mounts a host-guard layer during
/// `App::build` (Phase 5.95 in `crates/umbral-core/src/app.rs`): any request
/// whose `Host` header is not listed in `settings.allowed_hosts` is rejected
/// with HTTP 400 before any handler runs. By the time execution reaches
/// `password_forgot_h` → `reset_url_base`, the `Host` value has already been
/// validated against the operator-configured allowlist, so embedding it in the
/// reset URL is safe. Setting `app_url` sidesteps the header entirely and is
/// the recommended posture for any deploy behind a reverse frontend.
///
/// In **non-production** (dev) mode, host validation is intentionally disabled
/// so that `localhost` and `127.0.0.1` work without any extra configuration.
/// The reset URL will reflect whatever `Host` the client sends — acceptable in
/// a local dev environment where the only callers are the developer themselves.
pub(crate) fn reset_url_base(headers: &HeaderMap) -> String {
    // Resolve the ambient public base URL the same way the rest of the auth
    // plugin reads settings — `umbral::settings::get_opt()` (non-panicking; it
    // may run before `App::build` in tests / route-builder helpers).
    let app_url = umbral::settings::get_opt().and_then(|s| s.app_url.clone());
    // Resolve the ambient reset-path override (gaps4 #86, `AuthPlugin::reset_path`),
    // falling back to the historical `RESET_PATH` const when unconfigured.
    let reset_path = RESET_PATH_OVERRIDE
        .get()
        .map(|s| s.as_str())
        .unwrap_or(RESET_PATH);
    reset_url_base_with_path(app_url.as_deref(), headers, reset_path)
}

/// Pure core of [`reset_url_base`] — independent of ambient settings so both
/// branches (configured `app_url` vs. header-derived) are unit-testable
/// without touching the process-global settings `OnceLock`. Always uses the
/// default [`RESET_PATH`]; use [`reset_url_base_with_path`] to also exercise
/// the operator-overridable path (gaps4 #86).
///
/// - `app_url = Some(base)` (non-empty after trimming): returns
///   `{base sans trailing slash}/auth/reset`.
/// - otherwise: the header-derived origin, or the bare `"/auth/reset"` path.
pub fn reset_url_base_with(app_url: Option<&str>, headers: &HeaderMap) -> String {
    reset_url_base_with_path(app_url, headers, RESET_PATH)
}

/// Pure core shared by [`reset_url_base`] and [`reset_url_base_with`], with
/// the path component ([`RESET_PATH`] by default, operator-overridable via
/// [`crate::AuthPlugin::reset_path`], gaps4 #86) taken as a parameter so both
/// the default and a configured path are unit-testable without touching any
/// process-global `OnceLock`.
///
/// - `app_url = Some(base)` (non-empty after trimming): returns
///   `{base sans trailing slash}{reset_path}`.
/// - otherwise: the header-derived origin joined with `reset_path`, or the
///   bare `reset_path` when no `Host` header is present.
pub fn reset_url_base_with_path(
    app_url: Option<&str>,
    headers: &HeaderMap,
    reset_path: &str,
) -> String {
    if let Some(base) = app_url {
        let base = base.trim().trim_end_matches('/');
        if !base.is_empty() {
            return format!("{base}{reset_path}");
        }
    }
    let host = headers
        .get("host")
        .and_then(|v| v.to_str().ok())
        .map(|s| s.trim());
    let Some(host) = host else {
        return reset_path.to_string();
    };
    let trust_forwarded = umbral::settings::get_opt()
        .map(|s| s.trusted_proxy_hops > 0)
        .unwrap_or(false);
    let proto = if trust_forwarded {
        headers
            .get("x-forwarded-proto")
            .and_then(|v| v.to_str().ok())
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|s| s == "http" || s == "https")
            .unwrap_or_else(|| "https".to_string())
    } else {
        "https".to_string()
    };
    format!("{proto}://{host}{reset_path}")
}

#[derive(serde::Deserialize)]
struct ChangePasswordIn {
    current_password: String,
    new_password: String,
}

/// `POST {prefix}/change-password` — `{current_password, new_password}` for the
/// authenticated caller (session OR bearer). Verifies the current password,
/// enforces the strength policy on the new one, rotates the hash, and revokes
/// every OTHER token/session belonging to the user (gaps6 #26). Rate-limited
/// per user on failed current-password attempts via
/// [`crate::password_attempts`] (gaps6 #30): 5 failures / 15 min → `429
/// too_many_attempts`. `204` on success; `401` unauthenticated; `400
/// invalid_credentials` (wrong current) / `400 weak_password` (policy).
async fn change_password_h(
    headers: HeaderMap,
    OptionalIdentity(id): OptionalIdentity,
    JsonOrForm(body): JsonOrForm<ChangePasswordIn>,
) -> Response {
    let Some(id) = id else {
        return err(
            StatusCode::UNAUTHORIZED,
            "not_authenticated",
            "send a session cookie or a Bearer token",
        );
    };
    let Ok(uid) = id.user_id.parse::<i64>() else {
        return err(
            StatusCode::UNAUTHORIZED,
            "not_authenticated",
            "session user id does not match the AuthUser PK shape",
        );
    };
    // gaps6 #30: per-user failure budget BEFORE touching argon2 or the DB.
    if !crate::password_attempts::allowed(&id.user_id) {
        return err(
            StatusCode::TOO_MANY_REQUESTS,
            "too_many_attempts",
            "too many failed password attempts; try again later",
        );
    }
    let user: AuthUser = match AuthUser::objects()
        .filter(auth_user::ID.eq(uid) & auth_user::IS_ACTIVE.eq(true))
        .first()
        .await
    {
        Ok(Some(u)) => u,
        Ok(None) => {
            return err(
                StatusCode::UNAUTHORIZED,
                "not_authenticated",
                "user record went away between auth and lookup",
            );
        }
        Err(e) => {
            tracing::error!(error = %e, "change-password: user lookup failed");
            return err(
                StatusCode::INTERNAL_SERVER_ERROR,
                "server_error",
                "internal error",
            );
        }
    };
    let keep_token_id = match id.extras.get("token_id").and_then(|v| v.as_i64()) {
        Some(tid) => Some(tid),
        None => match crate::parse_bearer_header(&headers) {
            Some(pt) => crate::AuthToken::lookup(pt)
                .await
                .ok()
                .flatten()
                .filter(|t| t.user_id.id() == user.id)
                .map(|t| t.id),
            None => None,
        },
    };
    let keep_session_token = umbral_sessions::cookie_from_headers(&headers);
    match crate::change_password_keeping(
        &user,
        &body.current_password,
        &body.new_password,
        keep_token_id,
        keep_session_token.as_deref(),
    )
    .await
    {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(crate::AuthError::InvalidCredentials) => {
            crate::password_attempts::fail(&id.user_id);
            err(
                StatusCode::BAD_REQUEST,
                "invalid_credentials",
                "current password is incorrect",
            )
        }
        Err(crate::AuthError::WeakPassword(reasons)) => {
            err(StatusCode::BAD_REQUEST, "weak_password", reasons.join(" "))
        }
        Err(e) => {
            tracing::error!(error = %e, "change-password: rotate failed");
            err(
                StatusCode::INTERNAL_SERVER_ERROR,
                "server_error",
                "internal error",
            )
        }
    }
}

/// Build the four-route Router under `prefix`. Called from
/// `AuthPlugin::routes()` when `with_default_routes()` is on.
pub(crate) fn build_router(prefix: &str) -> Router {
    // Register every route at BOTH the bare and trailing-slash form (gaps3
    // #11). REST resources end in `/` and the scaffold turns on
    // `SlashRedirect::Append`, so a client naturally tries `/api/auth/login/`
    // — but Append only redirects a *no-slash* request TO the slash form, so
    // registering only the no-slash form left the slash form 404ing. Binding
    // both makes either path work regardless of the app's redirect policy.
    Router::new()
        .route(&format!("{prefix}/register"), post(register))
        .route(&format!("{prefix}/register/"), post(register))
        .route(&format!("{prefix}/login"), post(login))
        .route(&format!("{prefix}/login/"), post(login))
        .route(&format!("{prefix}/logout"), post(logout))
        .route(&format!("{prefix}/logout/"), post(logout))
        .route(&format!("{prefix}/me"), umbral::web::get(me))
        .route(&format!("{prefix}/me/"), umbral::web::get(me))
        .route(
            &format!("{prefix}/change-password"),
            post(change_password_h),
        )
        .route(
            &format!("{prefix}/change-password/"),
            post(change_password_h),
        )
        .route(&format!("{prefix}/verify-email"), post(verify_email_h))
        .route(&format!("{prefix}/verify-email/"), post(verify_email_h))
        .route(
            &format!("{prefix}/resend-verification"),
            post(resend_verification_h),
        )
        .route(
            &format!("{prefix}/resend-verification/"),
            post(resend_verification_h),
        )
        .route(
            &format!("{prefix}/password-forgot"),
            post(password_forgot_h),
        )
        .route(
            &format!("{prefix}/password-forgot/"),
            post(password_forgot_h),
        )
        .route(&format!("{prefix}/password-reset"), post(password_reset_h))
        .route(&format!("{prefix}/password-reset/"), post(password_reset_h))
}

/// Same as [`build_router`] but also returns the route specs the
/// `AuthPlugin::route_paths()` impl forwards to the dev-mode 404
/// page so the developer sees the auth surface in the route
/// listing.
pub(crate) fn declared_routes(prefix: &str) -> Vec<umbral::routes::RouteSpec> {
    vec![
        ("POST", format!("{prefix}/register")).into(),
        ("POST", format!("{prefix}/login")).into(),
        ("POST", format!("{prefix}/logout")).into(),
        ("GET", format!("{prefix}/me")).into(),
        ("POST", format!("{prefix}/verify-email")).into(),
        ("POST", format!("{prefix}/resend-verification")).into(),
        ("POST", format!("{prefix}/password-forgot")).into(),
        ("POST", format!("{prefix}/password-reset")).into(),
    ]
}

/// OpenAPI Path Item Objects for the eight auth routes (register, login,
/// logout, me, verify-email, resend-verification, password-forgot,
/// password-reset). The shapes are the bare minimum the spec needs to render
/// in Swagger UI: an `operationId`, a `summary`, a `tags` entry to group
/// them under "auth", and response codes. Request bodies are documented as
/// JSON objects with the right `application/json` content type; the inline
/// schemas describe the field shapes so Swagger UI's "Try it out" pane
/// prefills sensible defaults. Closes BUG-20 from `bugs/tests/testBugs.md`.
pub(crate) fn openapi_paths(prefix: &str) -> Vec<(String, serde_json::Value)> {
    use serde_json::json;
    let tag = "auth";
    let register_body = json!({
        "type": "object",
        "required": ["username", "email", "password"],
        "properties": {
            "username": {"type": "string", "example": "alice"},
            "email":    {"type": "string", "format": "email", "example": "alice@example.com"},
            "password": {"type": "string", "format": "password"},
        }
    });
    let login_body = json!({
        "type": "object",
        "required": ["username", "password"],
        "properties": {
            "username": {"type": "string", "example": "alice"},
            "password": {"type": "string", "format": "password"},
        }
    });
    // `required` matters: `UserOut` has no `Option` fields, so serde always
    // emits all five. Omitting `required` under-specified the response and made
    // every field optional to any consumer generating types from this document
    // (`gen-client` would type `user.username` as `string | undefined`).
    let user_response = json!({
        "type": "object",
        "required": ["id", "username", "email", "is_staff", "is_superuser"],
        "properties": {
            "id":           {"type": "integer", "format": "int64"},
            "username":     {"type": "string"},
            "email":        {"type": "string", "format": "email"},
            "is_staff":     {"type": "boolean"},
            "is_superuser": {"type": "boolean"},
        }
    });
    let login_response = json!({
        "type": "object",
        "required": ["user", "token"],
        "properties": {
            "user":  user_response.clone(),
            "token": {"type": "string", "description": "Opaque bearer token. Shown ONCE."},
        }
    });
    let error_response = json!({
        "type": "object",
        "properties": {
            "error":  {"type": "string"},
            "detail": {"type": "string"},
        }
    });
    // Success envelope for the 202 accepted-but-async endpoints; the message
    // is identical for known and unknown emails (anti-enumeration).
    let detail_response = json!({
        "type": "object",
        "properties": {
            "detail": {"type": "string"},
        }
    });

    vec![
        (
            format!("{prefix}/register"),
            json!({
                "post": {
                    "tags": [tag],
                    "operationId": "auth_register",
                    "summary": "Create a new user.",
                    "description": "Returns the user shape (no password_hash). 409 on duplicate username/email; 400 on missing fields.",
                    "requestBody": {
                        "required": true,
                        "content": {"application/json": {"schema": register_body}}
                    },
                    "responses": {
                        "201": {"description": "User created.", "content": {"application/json": {"schema": user_response.clone()}}},
                        "400": {"description": "Invalid input.", "content": {"application/json": {"schema": error_response.clone()}}},
                        "409": {"description": "Username or email already exists.", "content": {"application/json": {"schema": error_response.clone()}}}
                    }
                }
            }),
        ),
        (
            format!("{prefix}/login"),
            json!({
                "post": {
                    "tags": [tag],
                    "operationId": "auth_login",
                    "summary": "Verify credentials, mint a bearer token, set a session cookie.",
                    "description": "Returns `{user, token}` and a `Set-Cookie` header. Browsers can ignore `token`; CLI / mobile can ignore the cookie.",
                    "requestBody": {
                        "required": true,
                        "content": {"application/json": {"schema": login_body}}
                    },
                    "responses": {
                        "200": {"description": "Logged in.", "content": {"application/json": {"schema": login_response}}},
                        "401": {"description": "Invalid credentials.", "content": {"application/json": {"schema": error_response.clone()}}}
                    }
                }
            }),
        ),
        (
            format!("{prefix}/logout"),
            json!({
                "post": {
                    "tags": [tag],
                    "operationId": "auth_logout",
                    "summary": "Clear the session cookie, destroy the session row, and revoke the presented bearer token.",
                    "description": "Revokes the token in this request's `Authorization: Bearer` header (other tokens for the user stay valid). Always 204, even for an anonymous caller.",
                    "responses": {
                        "204": {"description": "Session cleared and presented bearer token revoked."}
                    }
                }
            }),
        ),
        (
            format!("{prefix}/me"),
            json!({
                "get": {
                    "tags": [tag],
                    "operationId": "auth_me",
                    "summary": "Return the current user.",
                    "description": "Resolves via session cookie first, then bearer token. 401 if neither yields an active user.",
                    "responses": {
                        "200": {"description": "Authenticated user.", "content": {"application/json": {"schema": user_response}}},
                        "401": {"description": "Not authenticated.", "content": {"application/json": {"schema": error_response.clone()}}}
                    }
                }
            }),
        ),
        (
            format!("{prefix}/verify-email"),
            json!({
                "post": {
                    "tags": [tag],
                    "operationId": "auth_verify_email",
                    "summary": "Verify an email address with a 6-digit code.",
                    "description": "JSON `{email, code}` → 204 on success. 400 (generic) on any failure (unknown email, no active challenge, wrong code, attempt cap) — no enumeration.",
                    "requestBody": {
                        "required": true,
                        "content": {"application/json": {"schema": json!({
                            "type": "object",
                            "required": ["email", "code"],
                            "properties": {
                                "email": {"type": "string", "format": "email"},
                                "code":  {"type": "string", "example": "483920"}
                            }
                        })}}
                    },
                    "responses": {
                        "204": {"description": "Email verified."},
                        "400": {"description": "Invalid or expired code.", "content": {"application/json": {"schema": error_response.clone()}}}
                    }
                }
            }),
        ),
        (
            format!("{prefix}/resend-verification"),
            json!({
                "post": {
                    "tags": [tag],
                    "operationId": "auth_resend_verification",
                    "summary": "Re-issue an email-verification code.",
                    "description": "JSON `{email}` → always 202. Unknown emails and already-verified users receive the same response as a pending user (no enumeration). The verification mail is sent best-effort.",
                    "requestBody": {
                        "required": true,
                        "content": {"application/json": {"schema": json!({
                            "type": "object",
                            "required": ["email"],
                            "properties": {
                                "email": {"type": "string", "format": "email"}
                            }
                        })}}
                    },
                    "responses": {
                        "202": {"description": "Request accepted (mail sent if the address is known and unverified).", "content": {"application/json": {"schema": detail_response.clone()}}}
                    }
                }
            }),
        ),
        (
            format!("{prefix}/password-forgot"),
            json!({
                "post": {
                    "tags": [tag],
                    "operationId": "auth_password_forgot",
                    "summary": "Issue a password-reset link.",
                    "description": "JSON `{email}` → always 202. Unknown emails receive the same response as known ones (no enumeration). The reset link is sent best-effort.",
                    "requestBody": {
                        "required": true,
                        "content": {"application/json": {"schema": json!({
                            "type": "object",
                            "required": ["email"],
                            "properties": {
                                "email": {"type": "string", "format": "email"}
                            }
                        })}}
                    },
                    "responses": {
                        "202": {"description": "Request accepted (reset link sent if the address matches a known account).", "content": {"application/json": {"schema": detail_response.clone()}}}
                    }
                }
            }),
        ),
        (
            format!("{prefix}/password-reset"),
            json!({
                "post": {
                    "tags": [tag],
                    "operationId": "auth_password_reset",
                    "summary": "Consume a password-reset token.",
                    "description": "JSON `{token, new_password}` → 204 on success. 400 (generic) on any failure (unknown / expired / already-used token, weak password).",
                    "requestBody": {
                        "required": true,
                        "content": {"application/json": {"schema": json!({
                            "type": "object",
                            "required": ["token", "new_password"],
                            "properties": {
                                "token":        {"type": "string", "description": "Opaque reset token from the emailed link."},
                                "new_password": {"type": "string", "format": "password"}
                            }
                        })}}
                    },
                    "responses": {
                        "204": {"description": "Password updated."},
                        "400": {"description": "Invalid, expired, or already-used token; or weak password.", "content": {"application/json": {"schema": error_response}}}
                    }
                }
            }),
        ),
    ]
}

// =========================================================================
// Handlers
// =========================================================================

/// `POST {prefix}/register` — create a new user.
///
/// JSON `{username, email, password}` → 201 with the user shape
/// (no password_hash). 400 on missing fields. 409 on duplicate
/// `username` / `email` — the `UNIQUE` constraints on those
/// columns (gap #65) raise a sqlx error containing the keyword
/// "unique", which this branch translates to the 409 status.
async fn register(headers: HeaderMap, JsonOrForm(body): JsonOrForm<RegisterIn>) -> Response {
    // Throttle BEFORE any DB work — defends mass automated account creation.
    // Keyed per IP (no username yet at register time). 429 once the IP has
    // burned its budget (default 10 / hour).
    let ip = client_ip(&headers);
    if !crate::register_throttle_check(&ip) {
        return err(
            StatusCode::TOO_MANY_REQUESTS,
            "rate_limited",
            "too many registration attempts; try again later",
        );
    }
    if body.username.is_empty() || body.email.is_empty() || body.password.is_empty() {
        return err(
            StatusCode::BAD_REQUEST,
            "invalid_input",
            "username, email and password are required",
        );
    }
    // gaps6 #25: validate username against the configurable pattern
    // (default `^[A-Za-z0-9_.-]{2,40}$`) and email format, returning specific
    // 400 codes with `field` so clients know which input to fix.
    if let Err(msg) = crate::validate_username(&body.username) {
        return err_field(StatusCode::BAD_REQUEST, "invalid_username", "username", msg);
    }
    if let Err(msg) = crate::validate_email(&body.email) {
        return err_field(StatusCode::BAD_REQUEST, "invalid_email", "email", msg);
    }
    // Enforce the password-strength policy HERE, at the registration boundary —
    // this is the untrusted surface (a client submitting a password) and the
    // single point we validate (routes / views, not `create_user`). The
    // low-level `create_user` is intentionally non-validating so seed scripts
    // and the test suite aren't broken by it. `validate_password` reads the
    // ambiently-installed policy, so `AuthPlugin::disable_password_validation`
    // (which installs an empty policy) makes this a no-op automatically — no
    // separate flag to thread through.
    if let Err(reasons) = crate::validate_password(
        &body.password,
        &crate::PasswordContext::new(Some(&body.username), Some(&body.email)),
    ) {
        // A weak password is a client error, not a server error: 400 with the
        // full list of reasons so a form can render each one.
        return err(StatusCode::BAD_REQUEST, "weak_password", reasons.join(" "));
    }
    // gaps6 #25: case-insensitive uniqueness check inside the throttled region
    // so callers get a specific `username_taken` or `email_taken` 409 naming
    // the conflicting field without leaking raw DB constraint messages.
    let norm_username = crate::normalize_username(&body.username);
    if AuthUser::objects()
        .filter(auth_user::USERNAME.eq(&norm_username))
        .exists()
        .await
        .unwrap_or(false)
    {
        return err_field(
            StatusCode::CONFLICT,
            "username_taken",
            "username",
            "that username is already taken",
        );
    }
    let norm_email = crate::normalize_email(&body.email);
    if AuthUser::objects()
        .filter(auth_user::EMAIL.eq(&norm_email))
        .exists()
        .await
        .unwrap_or(false)
    {
        return err_field(
            StatusCode::CONFLICT,
            "email_taken",
            "email",
            "that email address is already registered",
        );
    }
    match crate::create_user(&body.username, &body.email, &body.password).await {
        Ok(user) => {
            // Auto-send a verification code when the gate is active. Best-effort:
            // a mail failure must NOT fail the registration — the user account is
            // already created and the code can be re-issued via /resend-verification.
            if crate::verified_email_required()
                && let Err(e) = crate::start_email_verification(&user).await
            {
                tracing::warn!(
                    user_id = user.id,
                    "umbral-auth: require_verified_email: auto-send on register failed: {e}"
                );
            }
            (StatusCode::CREATED, Json(UserOut::from(&user))).into_response()
        }
        // audit_2 plugin-auth #4: the argon2 gate shed this registration under
        // load — 503 so the client retries later instead of into the flood.
        Err(crate::AuthError::Overloaded) => err(
            StatusCode::SERVICE_UNAVAILABLE,
            "overloaded",
            "the server is busy; please retry shortly",
        ),
        Err(e) => {
            // Log the raw error server-side; NEVER echo it to the client. The
            // raw `AuthError`/sqlx Display leaks DB driver / schema / column
            // details to an unauthenticated caller (audit plugin-auth #5).
            tracing::error!(error = %e, "umbral-auth: register create_user failed");
            let lower = format!("{e}").to_lowercase();
            if lower.contains("unique") {
                if lower.contains("email") {
                    err_field(
                        StatusCode::CONFLICT,
                        "email_taken",
                        "email",
                        "that email address is already registered",
                    )
                } else if lower.contains("username") {
                    err_field(
                        StatusCode::CONFLICT,
                        "username_taken",
                        "username",
                        "that username is already taken",
                    )
                } else {
                    err(
                        StatusCode::CONFLICT,
                        "create_failed",
                        "could not create account",
                    )
                }
            } else {
                err(
                    StatusCode::BAD_REQUEST,
                    "create_failed",
                    "could not create account",
                )
            }
        }
    }
}

/// `POST {prefix}/login` — verify credentials, set a session
/// cookie, mint a fresh bearer token.
///
/// Returns `{user, token}` plus a Set-Cookie. The token is named
/// `"login"` for admin listings. The session + cookie are written
/// via [`crate::login_with_request`], which delegates to
/// `umbral_sessions::login_user_id` for the cookie + session table
/// and then bumps `auth_user.last_login`. No duplicate session
/// code lives here.
async fn login(headers: HeaderMap, JsonOrForm(body): JsonOrForm<LoginIn>) -> Response {
    // Throttle BEFORE touching the DB — defends credential stuffing / brute
    // force. Keyed per IP + username. The SAME 429 is returned regardless of
    // whether the account exists, so this never leaks account existence. The
    // check ALSO records this attempt; a successful login below forgives the
    // counter so a legit user's earlier typo doesn't lock them out.
    let ip = client_ip(&headers);
    let decision = crate::login_throttle_check_decision(&ip, &body.username);
    if !decision.allowed {
        let mut resp = err(
            StatusCode::TOO_MANY_REQUESTS,
            "rate_limited",
            "too many login attempts; try again later",
        );
        if let Some(wait) = decision.retry_after {
            // Round up to whole seconds (minimum 1) per RFC 9110 Retry-After.
            let secs = wait.as_secs() + u64::from(wait.subsec_nanos() > 0);
            if let Ok(val) = secs.max(1).to_string().parse() {
                resp.headers_mut()
                    .insert(axum::http::header::RETRY_AFTER, val);
            }
        }
        return resp;
    }
    let user: AuthUser = match crate::authenticate(&body.username, &body.password).await {
        Ok(u) => u,
        // audit_2 plugin-auth #4: the argon2 gate shed this request under load.
        // 503 (not 401) so clients back off instead of retrying into the flood.
        Err(crate::AuthError::Overloaded) => {
            return err(
                StatusCode::SERVICE_UNAVAILABLE,
                "overloaded",
                "the server is busy; please retry shortly",
            );
        }
        Err(crate::AuthError::InvalidCredentials) => {
            // The failed attempt is already counted by the check above.
            return err(
                StatusCode::UNAUTHORIZED,
                "invalid_credentials",
                "username or password is incorrect",
            );
        }
        Err(e) => {
            // gaps7 #135: do not collapse DB/hashing failures into a silent
            // 401 — log server-side and return an opaque 500.
            tracing::error!(error = %e, "umbral-auth: login authentication failed");
            return err(
                StatusCode::INTERNAL_SERVER_ERROR,
                "auth_failed",
                "could not complete login",
            );
        }
    };
    // Gate: if require_verified_email is on and the user hasn't verified yet,
    // block login. The 403 (not 401) distinguishes "good credentials, missing
    // step" from "bad credentials", so clients can surface actionable feedback.
    if crate::verified_email_required() && user.email_verified_at.is_none() {
        return err(
            StatusCode::FORBIDDEN,
            "email_not_verified",
            "verify your email before logging in",
        );
    }
    // Gate: if opt-in TOTP 2FA is active and enabled for this user, return a
    // short-lived pending challenge token instead of issuing a session or
    // bearer token. The client completes login via `POST {prefix}/2fa/verify`.
    if crate::totp_enabled() {
        match crate::totp::is_totp_enabled_for_user(user.id).await {
            Ok(true) => match crate::totp::issue_totp_login_challenge(user.id).await {
                Ok(challenge_token) => {
                    return Json(serde_json::json!({
                        "two_factor_required": true,
                        "challenge_token": challenge_token,
                    }))
                    .into_response();
                }
                Err(e) => {
                    tracing::error!(error = %e, "umbral-auth: totp challenge issue failed");
                    return err(
                        StatusCode::INTERNAL_SERVER_ERROR,
                        "totp_challenge_failed",
                        "could not complete login",
                    );
                }
            },
            Ok(false) => {}
            Err(e) => {
                tracing::error!(error = %e, "umbral-auth: totp status check failed");
                return err(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "auth_failed",
                    "could not complete login",
                );
            }
        }
    }
    // Fully authenticated (no pending 2FA step): forgive the login throttle
    // counter so prior typos don't accumulate.
    crate::login_throttle_clear(&ip, &body.username);
    // Best-effort prune expired tokens for this user so login doesn't accumulate
    // dead rows indefinitely (gaps7 #32).
    let _ = AuthToken::prune_expired_for_user(user.id).await;
    let (_token_row, plaintext) = match AuthToken::create_for(&user, "login").await {
        Ok(t) => t,
        Err(e) => {
            // Log server-side; return static text (audit plugin-auth #5).
            tracing::error!(error = %e, "umbral-auth: login token mint failed");
            return err(
                StatusCode::INTERNAL_SERVER_ERROR,
                "token_failed",
                "could not complete login",
            );
        }
    };
    let body = LoginOut {
        user: UserOut::from(&user),
        token: plaintext.0,
    };
    let mut response = Json(body).into_response();
    if let Err(e) = crate::login_with_request(&headers, response.headers_mut(), &user).await {
        // Log server-side; return static text (audit plugin-auth #5).
        tracing::error!(error = %e, "umbral-auth: login session write failed");
        return err(
            StatusCode::INTERNAL_SERVER_ERROR,
            "session_failed",
            "could not complete login",
        );
    }
    response
}

/// `POST {prefix}/logout` — clear the session cookie, destroy the session
/// row, and revoke the bearer token the request presented (if any). 204.
///
/// Delegates to [`crate::logout`], the single reusable logout that both
/// built-in surfaces and custom handlers share. On error the route still
/// returns 204 (the client-side cookie is always cleared) and logs the
/// failure at error level.
async fn logout(headers: HeaderMap) -> Response {
    let mut response = StatusCode::NO_CONTENT.into_response();
    if let Err(e) = crate::logout(&headers, response.headers_mut()).await {
        tracing::error!("umbral-auth: logout error: {e}");
    }
    response
}

/// `GET {prefix}/me` — return the current user.
///
/// Resolves via `OptionalIdentity` (session-first, then bearer).
/// 401 if neither yields an active user; 200 with the user shape
/// otherwise.
async fn me(OptionalIdentity(id): OptionalIdentity) -> Response {
    let Some(id) = id else {
        return err(
            StatusCode::UNAUTHORIZED,
            "not_authenticated",
            "send a session cookie or a Bearer token",
        );
    };
    // Identity::user_id is stringified to keep custom-PK user
    // models working; the default `AuthUser` keys by i64, so parse
    // back here. A non-numeric id means the caller wired a custom
    // user model behind /me — they should mount their own route.
    let Ok(auth_user_id) = id.user_id.parse::<i64>() else {
        return err(
            StatusCode::UNAUTHORIZED,
            "not_authenticated",
            "session user id does not match the AuthUser PK shape",
        );
    };
    let user: AuthUser = match AuthUser::objects()
        .filter(auth_user::ID.eq(auth_user_id) & auth_user::IS_ACTIVE.eq(true))
        .first()
        .await
    {
        Ok(Some(u)) => u,
        Ok(None) => {
            return err(
                StatusCode::UNAUTHORIZED,
                "not_authenticated",
                "user record went away between auth and lookup",
            );
        }
        Err(e) => {
            // Log server-side; return static text (audit plugin-auth #5).
            tracing::error!(error = %e, "umbral-auth: /me user lookup failed");
            return err(
                StatusCode::INTERNAL_SERVER_ERROR,
                "lookup_failed",
                "could not load user",
            );
        }
    };
    Json(UserOut::from(&user)).into_response()
}

// =========================================================================
// Task 10: verify-email, resend-verification, password-forgot, password-reset
// =========================================================================

/// `POST {prefix}/verify-email` — consume a 6-digit email-verification code.
///
/// JSON `{email, code}` → 204 on success; 400 (generic, no enumeration) on
/// any failure (unknown email, no active challenge, wrong code, attempt cap).
/// Throttled per IP+email (default 5 / hour) to stop online code-guessing.
async fn verify_email_h(headers: HeaderMap, JsonOrForm(b): JsonOrForm<VerifyEmailIn>) -> Response {
    let ip = client_ip(&headers);
    if !crate::email_action_throttle_check(&ip, &b.email) {
        return err(
            StatusCode::TOO_MANY_REQUESTS,
            "rate_limited",
            "too many requests; try again later",
        );
    }
    match crate::verify_email(&b.email, &b.code).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(_) => err(
            StatusCode::BAD_REQUEST,
            "invalid_code",
            "verification failed",
        ),
    }
}

/// `POST {prefix}/resend-verification` — re-issue an email-verification code.
///
/// JSON `{email}` → always 202 (no enumeration: unknown emails or already-
/// verified users get the same response as an unverified user who gets the
/// mail). Fires `start_email_verification` best-effort for unverified users.
/// Throttled per IP+email (default 5 / hour) to stop email-bombing.
async fn resend_verification_h(
    headers: HeaderMap,
    JsonOrForm(b): JsonOrForm<EmailOnlyIn>,
) -> Response {
    let ip = client_ip(&headers);
    if !crate::email_action_throttle_check(&ip, &b.email) {
        return err(
            StatusCode::TOO_MANY_REQUESTS,
            "rate_limited",
            "too many requests; try again later",
        );
    }
    // Look up an UNVERIFIED user by email. `is_null()` matches SQL `IS NULL`
    // on the nullable `email_verified_at` column. The filter intentionally
    // excludes already-verified users so the mail is only sent when it
    // matters. All error arms are silently swallowed — the response is always
    // 202 regardless (no account enumeration through this endpoint).
    if let Ok(Some(u)) = AuthUser::objects()
        .filter(
            auth_user::EMAIL.eq(crate::normalize_email(&b.email))
                & auth_user::EMAIL_VERIFIED_AT.is_null(),
        )
        .first()
        .await
    {
        let _ = crate::start_email_verification(&u).await;
    }
    accepted("If the address matches an unverified account, a verification email has been sent.")
}

/// `POST {prefix}/password-forgot` — issue a password-reset link.
///
/// JSON `{email}` → always 202 (no enumeration: unknown emails get the same
/// response as known ones). Fires `start_password_reset` best-effort; the
/// reset URL base is the configured `settings.app_url` when set (gap 81),
/// falling back to the request's `Host` / `X-Forwarded-Proto` headers.
/// Throttled per IP+email (default 5 / hour) to stop email-bombing.
async fn password_forgot_h(headers: HeaderMap, JsonOrForm(b): JsonOrForm<EmailOnlyIn>) -> Response {
    let ip = client_ip(&headers);
    if !crate::email_action_throttle_check(&ip, &b.email) {
        return err(
            StatusCode::TOO_MANY_REQUESTS,
            "rate_limited",
            "too many requests; try again later",
        );
    }
    let base = reset_url_base(&headers);
    let _ = crate::start_password_reset(&b.email, &base).await;
    accepted("If the address matches a known account, a password-reset link has been sent.")
}

/// `POST {prefix}/password-reset` — consume a password-reset token.
///
/// JSON `{token, new_password}` → 204 on success; 400 (generic) on any
/// failure (unknown / expired / already-used token, weak password).
async fn password_reset_h(JsonOrForm(b): JsonOrForm<ResetIn>) -> Response {
    match crate::reset_password(&b.token, &b.new_password).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(_) => err(
            StatusCode::BAD_REQUEST,
            "reset_failed",
            "could not reset password",
        ),
    }
}

// =========================================================================
// Opt-in TOTP 2FA routes (gaps8 #136)
// =========================================================================

pub(crate) fn build_totp_router(prefix: &str) -> Router {
    Router::new()
        .route(
            &format!("{prefix}/2fa/status"),
            umbral::web::get(totp_status_h),
        )
        .route(
            &format!("{prefix}/2fa/status/"),
            umbral::web::get(totp_status_h),
        )
        .route(&format!("{prefix}/2fa/skip"), post(totp_skip_h))
        .route(&format!("{prefix}/2fa/skip/"), post(totp_skip_h))
        .route(&format!("{prefix}/2fa/setup"), post(totp_setup_h))
        .route(&format!("{prefix}/2fa/setup/"), post(totp_setup_h))
        .route(&format!("{prefix}/2fa/confirm"), post(totp_confirm_h))
        .route(&format!("{prefix}/2fa/confirm/"), post(totp_confirm_h))
        .route(&format!("{prefix}/2fa/verify"), post(totp_verify_h))
        .route(&format!("{prefix}/2fa/verify/"), post(totp_verify_h))
        .route(&format!("{prefix}/2fa/disable"), post(totp_disable_h))
        .route(&format!("{prefix}/2fa/disable/"), post(totp_disable_h))
        .route(
            &format!("{prefix}/2fa/recovery-codes/regenerate"),
            post(totp_regenerate_recovery_h),
        )
        .route(
            &format!("{prefix}/2fa/recovery-codes/regenerate/"),
            post(totp_regenerate_recovery_h),
        )
        .route(&format!("{prefix}/2fa/forgot"), post(totp_forgot_h))
        .route(&format!("{prefix}/2fa/forgot/"), post(totp_forgot_h))
        .route(&format!("{prefix}/2fa/reset"), post(totp_reset_h))
        .route(&format!("{prefix}/2fa/reset/"), post(totp_reset_h))
}

#[derive(Debug, Deserialize)]
struct TotpCodeIn {
    code: String,
}

#[derive(Debug, Deserialize)]
struct TotpVerifyIn {
    challenge_token: String,
    code: String,
}

#[derive(Debug, Deserialize)]
struct TotpReauthIn {
    password: Option<String>,
    code: Option<String>,
}

#[derive(Debug, Deserialize)]
struct TotpResetIn {
    token: String,
}

async fn resolve_auth_user(id: Option<umbral::auth::Identity>) -> Result<AuthUser, Response> {
    let Some(id) = id else {
        return Err(err(
            StatusCode::UNAUTHORIZED,
            "not_authenticated",
            "send a session cookie or a Bearer token",
        ));
    };
    let Ok(uid) = id.user_id.parse::<i64>() else {
        return Err(err(
            StatusCode::UNAUTHORIZED,
            "not_authenticated",
            "session user id does not match the AuthUser PK shape",
        ));
    };
    match AuthUser::objects()
        .filter(auth_user::ID.eq(uid) & auth_user::IS_ACTIVE.eq(true))
        .first()
        .await
    {
        Ok(Some(u)) => Ok(u),
        Ok(None) => Err(err(
            StatusCode::UNAUTHORIZED,
            "not_authenticated",
            "user record went away between auth and lookup",
        )),
        Err(e) => {
            tracing::error!(error = %e, "umbral-auth: totp user lookup failed");
            Err(err(
                StatusCode::INTERNAL_SERVER_ERROR,
                "server_error",
                "internal error",
            ))
        }
    }
}

async fn verify_reauth(
    headers: &HeaderMap,
    user: &AuthUser,
    body: &TotpReauthIn,
    allow_recovery_code: bool,
) -> Result<(), Response> {
    if let Some(pw) = body.password.as_deref()
        && !pw.is_empty()
    {
        if !crate::password_attempts::allowed(&user.id.to_string()) {
            return Err(err(
                StatusCode::TOO_MANY_REQUESTS,
                "too_many_attempts",
                "too many failed attempts; try again later",
            ));
        }
        match crate::verify_password_async(pw, &user.password_hash).await {
            Ok(true) => return Ok(()),
            Ok(false) => {
                crate::password_attempts::fail(&user.id.to_string());
                return Err(err(
                    StatusCode::UNAUTHORIZED,
                    "invalid_credentials",
                    "password is incorrect",
                ));
            }
            Err(e) => {
                tracing::error!(error = %e, "umbral-auth: totp reauth password check failed");
                return Err(err(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "server_error",
                    "internal error",
                ));
            }
        }
    }
    if let Some(code) = body.code.as_deref()
        && !code.is_empty()
    {
        let ip = client_ip(headers);
        let user_key = format!("user:{}", user.id);
        let ip_key = format!("ip:{ip}");
        if !crate::throttle::totp_attempts::allowed(&user_key)
            || !crate::throttle::totp_attempts::allowed(&ip_key)
        {
            return Err(err(
                StatusCode::TOO_MANY_REQUESTS,
                "too_many_attempts",
                "too many failed attempts; try again later",
            ));
        }
        return crate::totp::verify_user_second_factor(user.id, code, allow_recovery_code)
            .await
            .map(|_| ())
            .map_err(|_| {
                crate::throttle::totp_attempts::fail(&user_key);
                crate::throttle::totp_attempts::fail(&ip_key);
                err(
                    StatusCode::UNAUTHORIZED,
                    "invalid_code",
                    "verification code is invalid",
                )
            });
    }
    Err(err(
        StatusCode::BAD_REQUEST,
        "reauth_required",
        "provide password or a valid 2FA code",
    ))
}

async fn totp_status_h(OptionalIdentity(id): OptionalIdentity) -> Response {
    let user = match resolve_auth_user(id).await {
        Ok(u) => u,
        Err(resp) => return resp,
    };
    match crate::totp::get_totp_status(user.id).await {
        Ok(status) => Json(status).into_response(),
        Err(e) => {
            tracing::error!(error = %e, "umbral-auth: totp status failed");
            err(
                StatusCode::INTERNAL_SERVER_ERROR,
                "server_error",
                "internal error",
            )
        }
    }
}

async fn totp_skip_h(OptionalIdentity(id): OptionalIdentity) -> Response {
    let user = match resolve_auth_user(id).await {
        Ok(u) => u,
        Err(resp) => return resp,
    };
    match crate::totp::skip_totp_enrollment(user.id).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(e) => {
            tracing::error!(error = %e, "umbral-auth: totp skip failed");
            err(
                StatusCode::INTERNAL_SERVER_ERROR,
                "server_error",
                "internal error",
            )
        }
    }
}

async fn totp_setup_h(OptionalIdentity(id): OptionalIdentity) -> Response {
    let user = match resolve_auth_user(id).await {
        Ok(u) => u,
        Err(resp) => return resp,
    };
    if matches!(
        crate::totp::is_totp_enabled_for_user(user.id).await,
        Ok(true)
    ) {
        return err(
            StatusCode::CONFLICT,
            "already_enabled",
            "two-factor authentication is already enabled",
        );
    }
    match crate::totp::begin_totp_setup(&user).await {
        Ok(setup) => Json(setup).into_response(),
        Err(e) => {
            tracing::error!(error = %e, "umbral-auth: totp setup failed");
            err(
                StatusCode::INTERNAL_SERVER_ERROR,
                "server_error",
                "internal error",
            )
        }
    }
}

async fn totp_confirm_h(
    headers: HeaderMap,
    OptionalIdentity(id): OptionalIdentity,
    JsonOrForm(body): JsonOrForm<TotpCodeIn>,
) -> Response {
    let user = match resolve_auth_user(id).await {
        Ok(u) => u,
        Err(resp) => return resp,
    };
    let ip = client_ip(&headers);
    let user_key = format!("user:{}", user.id);
    let ip_key = format!("ip:{ip}");
    if !crate::throttle::totp_attempts::allowed(&user_key)
        || !crate::throttle::totp_attempts::allowed(&ip_key)
    {
        return err(
            StatusCode::TOO_MANY_REQUESTS,
            "too_many_attempts",
            "too many failed attempts; try again later",
        );
    }
    match crate::totp::confirm_totp_setup(user.id, &body.code).await {
        Ok(recovery_codes) => Json(serde_json::json!({
            "enabled": true,
            "recovery_codes": recovery_codes,
        }))
        .into_response(),
        Err(crate::AuthError::InvalidChallenge) => {
            crate::throttle::totp_attempts::fail(&ip_key);
            err(
                StatusCode::BAD_REQUEST,
                "invalid_code",
                "invalid verification code",
            )
        }
        Err(e) => {
            tracing::error!(error = %e, "umbral-auth: totp confirm failed");
            err(
                StatusCode::INTERNAL_SERVER_ERROR,
                "server_error",
                "internal error",
            )
        }
    }
}

async fn totp_verify_h(headers: HeaderMap, JsonOrForm(body): JsonOrForm<TotpVerifyIn>) -> Response {
    let ip = client_ip(&headers);
    let ip_key = format!("ip:{ip}");
    if !crate::throttle::totp_attempts::allowed(&ip_key) {
        return err(
            StatusCode::TOO_MANY_REQUESTS,
            "too_many_attempts",
            "too many failed attempts; try again later",
        );
    }
    let (user_id, used_recovery_code) =
        match crate::totp::complete_totp_login(&body.challenge_token, &body.code).await {
            Ok(res) => res,
            Err(crate::AuthError::InvalidChallenge) => {
                crate::throttle::totp_attempts::fail(&ip_key);
                return err(
                    StatusCode::UNAUTHORIZED,
                    "invalid_code",
                    "invalid or expired verification code",
                );
            }
            Err(e) => {
                tracing::error!(error = %e, "umbral-auth: totp verify failed");
                return err(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "server_error",
                    "could not complete login",
                );
            }
        };
    let user = match AuthUser::objects()
        .filter(auth_user::ID.eq(user_id) & auth_user::IS_ACTIVE.eq(true))
        .first()
        .await
    {
        Ok(Some(u)) => u,
        _ => {
            return err(
                StatusCode::UNAUTHORIZED,
                "invalid_credentials",
                "account is unavailable",
            );
        }
    };
    crate::login_throttle_clear(&ip, &user.username);
    let _ = AuthToken::prune_expired_for_user(user.id).await;
    let (_token_row, plaintext) = match AuthToken::create_for(&user, "login").await {
        Ok(t) => t,
        Err(e) => {
            tracing::error!(error = %e, "umbral-auth: totp verify token mint failed");
            return err(
                StatusCode::INTERNAL_SERVER_ERROR,
                "token_failed",
                "could not complete login",
            );
        }
    };
    let mut response = Json(serde_json::json!({
        "user": UserOut::from(&user),
        "token": plaintext.0,
        "used_recovery_code": used_recovery_code,
    }))
    .into_response();
    if let Err(e) = crate::login_with_request(&headers, response.headers_mut(), &user).await {
        tracing::error!(error = %e, "umbral-auth: totp verify session write failed");
        return err(
            StatusCode::INTERNAL_SERVER_ERROR,
            "session_failed",
            "could not complete login",
        );
    }
    response
}

async fn totp_disable_h(
    headers: HeaderMap,
    OptionalIdentity(id): OptionalIdentity,
    JsonOrForm(body): JsonOrForm<TotpReauthIn>,
) -> Response {
    let user = match resolve_auth_user(id).await {
        Ok(u) => u,
        Err(resp) => return resp,
    };
    if let Err(resp) = verify_reauth(&headers, &user, &body, true).await {
        return resp;
    }
    match crate::totp::disable_totp(user.id).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(e) => {
            tracing::error!(error = %e, "umbral-auth: totp disable failed");
            err(
                StatusCode::INTERNAL_SERVER_ERROR,
                "server_error",
                "internal error",
            )
        }
    }
}

async fn totp_regenerate_recovery_h(
    headers: HeaderMap,
    OptionalIdentity(id): OptionalIdentity,
    JsonOrForm(body): JsonOrForm<TotpReauthIn>,
) -> Response {
    let user = match resolve_auth_user(id).await {
        Ok(u) => u,
        Err(resp) => return resp,
    };
    if !matches!(
        crate::totp::is_totp_enabled_for_user(user.id).await,
        Ok(true)
    ) {
        return err(
            StatusCode::BAD_REQUEST,
            "totp_not_enabled",
            "two-factor authentication is not enabled",
        );
    }
    if let Err(resp) = verify_reauth(&headers, &user, &body, false).await {
        return resp;
    }
    match crate::totp::replace_recovery_codes(user.id, crate::totp::DEFAULT_RECOVERY_CODE_COUNT)
        .await
    {
        Ok(recovery_codes) => Json(serde_json::json!({
            "recovery_codes": recovery_codes,
        }))
        .into_response(),
        Err(e) => {
            tracing::error!(error = %e, "umbral-auth: totp regenerate recovery codes failed");
            err(
                StatusCode::INTERNAL_SERVER_ERROR,
                "server_error",
                "internal error",
            )
        }
    }
}

async fn totp_forgot_h(headers: HeaderMap, JsonOrForm(b): JsonOrForm<EmailOnlyIn>) -> Response {
    let ip = client_ip(&headers);
    if !crate::email_action_throttle_check(&ip, &b.email) {
        return err(
            StatusCode::TOO_MANY_REQUESTS,
            "rate_limited",
            "too many requests; try again later",
        );
    }
    let app_url = umbral::settings::get_opt().and_then(|s| s.app_url.clone());
    let reset_path = RESET_PATH_OVERRIDE
        .get()
        .map(|s| s.as_str())
        .unwrap_or("/auth/2fa/reset");
    let base = reset_url_base_with_path(app_url.as_deref(), &headers, reset_path);
    let _ = crate::totp::start_totp_reset(&b.email, &base).await;
    accepted("If the address matches an account with 2FA enabled, a reset link has been sent.")
}

async fn totp_reset_h(JsonOrForm(b): JsonOrForm<TotpResetIn>) -> Response {
    match crate::totp::reset_totp(&b.token).await {
        Ok(_) => StatusCode::NO_CONTENT.into_response(),
        Err(_) => err(
            StatusCode::BAD_REQUEST,
            "reset_failed",
            "could not reset two-factor authentication",
        ),
    }
}

// =========================================================================
// Opt-in magic-link / passwordless login routes (gaps5 #14)
// =========================================================================

pub(crate) fn build_magic_link_router(prefix: &str) -> Router {
    Router::new()
        .route(
            &format!("{prefix}/magic-link/request"),
            post(magic_link_request_h),
        )
        .route(
            &format!("{prefix}/magic-link/request/"),
            post(magic_link_request_h),
        )
        .route(
            &format!("{prefix}/magic-link/verify"),
            post(magic_link_verify_h),
        )
        .route(
            &format!("{prefix}/magic-link/verify/"),
            post(magic_link_verify_h),
        )
}

#[derive(Debug, Deserialize)]
struct MagicLinkVerifyIn {
    token: String,
}

async fn magic_link_request_h(
    headers: HeaderMap,
    JsonOrForm(b): JsonOrForm<EmailOnlyIn>,
) -> Response {
    let ip = client_ip(&headers);
    if !crate::email_action_throttle_check(&ip, &b.email) {
        return err(
            StatusCode::TOO_MANY_REQUESTS,
            "rate_limited",
            "too many requests; try again later",
        );
    }
    let app_url = umbral::settings::get_opt().and_then(|s| s.app_url.clone());
    let base = reset_url_base_with_path(app_url.as_deref(), &headers, "/auth/magic-link/verify");
    let _ = crate::magic_link::start_magic_link(&b.email, &base).await;
    accepted("If the address matches an active account, a sign-in link has been sent.")
}

async fn magic_link_verify_h(
    headers: HeaderMap,
    JsonOrForm(b): JsonOrForm<MagicLinkVerifyIn>,
) -> Response {
    let ip = client_ip(&headers);
    if !crate::login_throttle_check(&ip, "magic_link") {
        return err(
            StatusCode::TOO_MANY_REQUESTS,
            "rate_limited",
            "too many attempts; try again later",
        );
    }
    let user = match crate::magic_link::consume_magic_link(&b.token).await {
        Ok(u) => u,
        Err(crate::magic_link::MagicLinkError::InvalidOrExpired) => {
            return err(
                StatusCode::UNAUTHORIZED,
                "invalid_magic_link",
                "magic link is invalid or expired",
            );
        }
        Err(crate::magic_link::MagicLinkError::Auth(e)) => {
            tracing::error!(error = %e, "umbral-auth: magic link consume failed");
            return err(
                StatusCode::INTERNAL_SERVER_ERROR,
                "auth_failed",
                "could not complete login",
            );
        }
    };
    if crate::totp_enabled() {
        match crate::totp::is_totp_enabled_for_user(user.id).await {
            Ok(true) => match crate::totp::issue_totp_login_challenge(user.id).await {
                Ok(challenge_token) => {
                    return Json(serde_json::json!({
                        "two_factor_required": true,
                        "challenge_token": challenge_token,
                    }))
                    .into_response();
                }
                Err(e) => {
                    tracing::error!(error = %e, "umbral-auth: totp challenge issue failed");
                    return err(
                        StatusCode::INTERNAL_SERVER_ERROR,
                        "totp_challenge_failed",
                        "could not complete login",
                    );
                }
            },
            Ok(false) => {}
            Err(e) => {
                tracing::error!(error = %e, "umbral-auth: totp status check failed");
                return err(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "auth_failed",
                    "could not complete login",
                );
            }
        }
    }
    let _ = AuthToken::prune_expired_for_user(user.id).await;
    let (_token_row, plaintext) = match AuthToken::create_for(&user, "magic_link").await {
        Ok(t) => t,
        Err(e) => {
            tracing::error!(error = %e, "umbral-auth: magic link token mint failed");
            return err(
                StatusCode::INTERNAL_SERVER_ERROR,
                "token_failed",
                "could not complete login",
            );
        }
    };
    let body = LoginOut {
        user: UserOut::from(&user),
        token: plaintext.0,
    };
    let mut response = Json(body).into_response();
    if let Err(e) = crate::login_with_request(&headers, response.headers_mut(), &user).await {
        tracing::error!(error = %e, "umbral-auth: magic link session write failed");
        return err(
            StatusCode::INTERNAL_SERVER_ERROR,
            "session_failed",
            "could not complete login",
        );
    }
    response
}
