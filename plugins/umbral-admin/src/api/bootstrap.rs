//! `GET <admin base>/api/bootstrap` — everything the single-page admin needs
//! before it can render its first screen.
//!
//! One call returns who is signed in, where the admin and its API live, what
//! the viewer may do, the CSRF token to send on mutations, their saved
//! preferences, and the branding the developer configured. Nothing here is
//! invented: each value comes from the session, the `AdminPlugin`
//! configuration, or the viewer's stored preference row.

use serde_json::json;
use umbral::web::{HeaderMap, IntoResponse, Json, Response};

use super::error::ApiError;
use super::gate;

/// The header the SPA sends the CSRF token in. Matches `umbral-security`'s
/// `X-CSRF-Token` so the same token satisfies its middleware when mounted.
const CSRF_HEADER: &str = "X-CSRF-Token";

pub(crate) async fn bootstrap(headers: HeaderMap) -> Result<Response, ApiError> {
    let user = gate::staff(&headers).await?;
    let brand = crate::branding::current();

    let user_id = user.id.to_string();
    let avatar_url = crate::branding::resolve_user_avatars(std::slice::from_ref(&user_id))
        .await
        .remove(&user_id);

    let prefs = crate::models::fetch_or_default(user.id)
        .await
        .map_err(|e| {
            tracing::error!(error = %e, "umbral-admin: api bootstrap: prefs load failed");
            ApiError::Internal
        })?;

    // `None` = every codename is allowed (no PermissionsPlugin, or a
    // superuser): the client gets `all: true` and no list to enumerate.
    let codenames = crate::permcheck::viewer_codenames(&user).await;
    let all = codenames.is_none();
    let mut held: Vec<String> = codenames
        .map(|s| s.into_iter().collect())
        .unwrap_or_default();
    held.sort();

    // One owner for the CSRF token: with SecurityPlugin mounted the ambient
    // token is its middleware's (and the middleware already set the cookie,
    // so `new_cookie` is `None`); without it, this mints the token and hands
    // back the cookie to set so the API's own header-vs-cookie check works.
    let (csrf_token, new_cookie) = crate::auth::ensure_csrf_token(&headers);

    let body = json!({
        "admin_base": brand.base_path,
        "api_base": format!("{}/api", brand.base_path),
        "user": {
            "id": user.id,
            "username": user.username,
            "email": user.email,
            "is_staff": user.is_staff,
            "is_superuser": user.is_superuser,
            "avatar": {
                "url": avatar_url,
                "monogram": crate::branding::avatar_monogram(&user.username),
            },
        },
        "perms": {
            "enforced": crate::permcheck::permissions_installed(),
            "all": all,
            "codenames": held,
        },
        "csrf": { "token": csrf_token, "header": CSRF_HEADER },
        "prefs": {
            "theme": prefs.theme,
            "density": prefs.density,
            "sidebar_collapsed": prefs.sidebar_collapsed,
        },
        "branding": {
            "site_title": brand.site_title,
            "site_description": brand.site_description,
            "brand_color": brand.brand_color,
            "version_label": brand.version_label,
        },
    });

    let mut response = Json(body).into_response();
    if let Some(cookie) = new_cookie {
        // The token is hex and the attributes are fixed, so this cannot fail
        // for a well-formed cookie. If it ever did, answering 200 without the
        // cookie would hand the client a token its mutations can never
        // satisfy, so fail loudly instead.
        let value = cookie.parse::<axum::http::HeaderValue>().map_err(|e| {
            tracing::error!(error = %e, "umbral-admin: api bootstrap: csrf cookie is not a valid header value");
            ApiError::Internal
        })?;
        response
            .headers_mut()
            .append(umbral::web::header::SET_COOKIE, value);
    }
    Ok(response)
}
