//! `GET <admin base>/api/bootstrap` — everything the single-page admin needs
//! before it can render its first screen.
//!
//! One call returns who is signed in, where the admin and its API live, what
//! the viewer may do, the CSRF token to send on mutations, their saved
//! preferences, and the branding the developer configured. Nothing here is
//! invented: each value comes from the session, the `AdminPlugin`
//! configuration, or the viewer's stored preference row.
//!
//! The same document is what `POST /api/login` answers with, so the client
//! lands straight in the app after signing in; [`payload`] builds it for both.

use serde_json::{Value, json};
use umbral::web::{HeaderMap, IntoResponse, Json, Response};

use super::csrf::{self, Grant};
use super::error::ApiError;
use super::gate;

pub(crate) async fn bootstrap(headers: HeaderMap) -> Result<Response, ApiError> {
    let user = gate::staff(&headers).await?;
    // One owner for the CSRF token: with SecurityPlugin mounted the ambient
    // token is its middleware's (and the middleware already set the cookie, so
    // there is nothing to attach); without it, this mints the token and the
    // response sets the cookie so the API's own header-vs-cookie check works.
    let grant = csrf::grant(&headers);
    let body = payload(&user, &grant).await?;
    let mut response = Json(body).into_response();
    grant.attach(&mut response);
    Ok(response)
}

/// The bootstrap document for `user`, with `grant` as its CSRF token.
pub(crate) async fn payload(
    user: &umbral_auth::AuthUser,
    grant: &Grant,
) -> Result<Value, ApiError> {
    let brand = crate::branding::current();

    let user_id = user.id.to_string();
    let avatar_url = crate::branding::resolve_user_avatars(std::slice::from_ref(&user_id), user.id)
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
    let codenames = crate::permcheck::viewer_codenames(user).await;
    let all = codenames.is_none();
    let audit_log = crate::permcheck::can_read_audit_log(codenames.as_ref());
    let mut held: Vec<String> = codenames
        .map(|s| s.into_iter().collect())
        .unwrap_or_default();
    held.sort();

    Ok(json!({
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
        // What to draw, so a client never infers it from `is_superuser`:
        // `audit_log` is "may open the Audit log", `system` is the superuser-only
        // System screens (plugins, migrations, databases).
        "capabilities": {
            "audit_log": audit_log,
            "system": user.is_superuser,
        },
        "csrf": grant.json(),
        "prefs": {
            "theme": prefs.theme,
            "density": prefs.density,
            "sidebar_collapsed": prefs.sidebar_collapsed,
            "hidden_columns": crate::models::hidden_columns_of(&prefs),
        },
        "branding": {
            "site_title": brand.site_title,
            "site_description": brand.site_description,
            "brand_color": brand.brand_color,
            "version_label": brand.version_label,
        },
    }))
}
