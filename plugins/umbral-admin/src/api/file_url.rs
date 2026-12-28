//! `GET <admin base>/api/files/{*key}`: a stored file, from this origin, for the
//! person it was signed for (gaps8 #112).
//!
//! The admin must never hand the browser a storage backend's absolute URL. An S3
//! or CDN origin is blocked by a strict `default-src 'self'` policy (the browser
//! draws a broken image), and it also skips the admin's own idea of who may see
//! the file. So a descriptor's `url` is one of two things:
//!
//! - the backend's own URL **when it is a same-origin path** (`/media/<key>`, the
//!   filesystem backend), so `ServeDir` keeps serving it with ranges and caching;
//! - otherwise a signed URL to this route, which streams the bytes through the
//!   ambient [`Storage`](umbral::storage::Storage), whatever the backend is.
//!
//! ## The signature is the access decision
//!
//! A descriptor exists only because the viewer could read the record it came
//! from, so that decision is made once, when the URL is minted, not again on
//! every thumbnail (a list of 50 image cells would otherwise cost 50 scans of
//! every file column of every model). The URL carries
//! `?exp=<unix>&sig=<hex>`, where `sig` is
//! `hex(HMAC-SHA256(secret_key, key 0x00 user_id 0x00 exp))`. The route accepts a
//! request only when it has a staff session, the `exp` has not passed, and the
//! signature matches the key, the **session's** user and the expiry (a
//! constant-time comparison). Another person's URL, a changed key and a changed
//! expiry all fail the same check.
//!
//! A URL lives for at least an hour. `exp` is rounded up to the next ten
//! minutes, so every read inside one window mints the same URL for a file and
//! the browser's cache is useful; the cost is a lifetime of up to an hour and ten
//! minutes.
//!
//! The route serves what a person looks at as itself and everything else as a
//! download: only a raster image is `inline`, never SVG or HTML, and every answer
//! is `nosniff` and `private`.

use std::collections::HashMap;

use axum::Router;
use axum::extract::{Path, Query};
use axum::http::{HeaderValue, StatusCode, header};
use axum::routing::get;
use hmac::{Hmac, Mac};
use sha2::Sha256;
use subtle::ConstantTimeEq;
use umbral::routes::RouteSpec;
use umbral::web::{HeaderMap, IntoResponse, Response};

use super::error::ApiError;
use super::{gate, uploads};
use crate::AdminState;
use crate::util::urlencoding_simple;

/// How long a URL lives at least.
const TTL_SECS: i64 = 3600;
/// `exp` is rounded up to a multiple of this, so a window of reads shares a URL.
const BUCKET_SECS: i64 = 600;
/// How long a browser may keep a file (well inside the URL's own lifetime).
const CACHE_SECS: u32 = 300;
/// The longest key the route looks up. Keys are `<uuid>-<name>`; this is a bound
/// against a request, not a limit on stored names.
const MAX_KEY_LEN: usize = 1024;

/// The raster types served `inline`. SVG and HTML are deliberately not here: they
/// can carry script, so they download.
const INLINE_TYPES: &[&str] = &["image/png", "image/jpeg", "image/gif", "image/webp"];

/// Mount the route onto the admin router.
pub(crate) fn mount(router: Router<AdminState>, base: &str) -> Router<AdminState> {
    router.route(&format!("{base}/api/files/{{*key}}"), get(serve))
}

/// This module's route for the dev-mode route list (the companion of [`mount`]).
pub(crate) fn route_specs(base: &str) -> Vec<RouteSpec> {
    vec![RouteSpec::new(
        format!("{base}/api/files/{{key}}"),
        vec!["GET"],
    )]
}

/// The app's signing secret, or `None` before settings exist or when empty /
/// whitespace-only (fail closed; gaps9 #42).
fn secret() -> Option<String> {
    umbral::settings::get_opt()
        .map(|s| s.secret_key.clone())
        .filter(|s| !s.trim().is_empty())
}

/// `hex(HMAC-SHA256(secret, key NUL user_id NUL exp))`. NUL cannot occur in a
/// valid key, so the three parts cannot be shifted into one another.
fn sign(secret: &str, key: &str, user_id: i64, exp: i64) -> String {
    let mut mac =
        <Hmac<Sha256>>::new_from_slice(secret.as_bytes()).expect("HMAC accepts any key length");
    mac.update(key.as_bytes());
    mac.update(b"\0");
    mac.update(user_id.to_string().as_bytes());
    mac.update(b"\0");
    mac.update(exp.to_string().as_bytes());
    hex::encode(mac.finalize().into_bytes())
}

/// `true` for a URL the browser would load from this origin: an absolute path.
/// `//host/x` is protocol-relative (another origin) and `\` is read as `/`.
fn is_same_origin_path(url: &str) -> bool {
    url.starts_with('/') && !url.starts_with("//") && !url.contains('\\')
}

/// The route's path for `key`, without a signature.
fn path_for(key: &str) -> String {
    let encoded: Vec<String> = key.split('/').map(urlencoding_simple).collect();
    format!(
        "{}/api/files/{}",
        crate::admin_base_path(),
        encoded.join("/")
    )
}

/// The URL a client may load the stored file `key` from, for `viewer`.
///
/// `backend_url` is what the storage backend says (`Storage::url(key)`). A
/// same-origin path is kept as it is; anything else (an absolute CDN or S3 URL,
/// or a bare object key a backend with no public base returns) becomes a signed
/// URL to this origin's [`serve`] route.
pub(crate) fn browser_url(key: &str, backend_url: &str, viewer: i64) -> String {
    if is_same_origin_path(backend_url) {
        return backend_url.to_string();
    }
    let path = path_for(key);
    let Some(secret) = secret() else {
        // Unsigned, the route refuses it: a missing secret never forges a grant.
        tracing::error!("umbral-admin: api files: no settings, a file URL is left unsigned");
        return path;
    };
    let now = chrono::Utc::now().timestamp();
    let exp = (now + TTL_SECS).div_euclid(BUCKET_SECS) * BUCKET_SECS + BUCKET_SECS;
    format!("{path}?exp={exp}&sig={}", sign(&secret, key, viewer, exp))
}

/// `true` when `key` is a plain storage key this route may look up: what the file rules
/// accept (`FileField::value_problem`: no absolute path, `..`, backslash, control character or
/// leading or trailing whitespace), and not a link. A minted key is `<uuid>-<name>` and never
/// holds `://`, so a value that does is a URL someone pasted, which this route does not fetch.
///
/// The rule is asked for by name. This used to rely on `FileField`'s `Deserialize` refusing a bad
/// key, which stopped being true when reading was made not to judge (gaps8 #116): a security
/// check must not depend on how a value is decoded.
pub(crate) fn is_plain_key(key: &str) -> bool {
    !key.is_empty()
        && key.len() <= MAX_KEY_LEN
        && !key.contains("://")
        && umbral::orm::FileField::value_problem(key).is_none()
}

/// Whether the query carries a live signature for `key` and `viewer`.
fn grant_ok(query: &HashMap<String, String>, key: &str, viewer: i64) -> Result<(), ApiError> {
    let (Some(exp), Some(sig)) = (
        query.get("exp").and_then(|v| v.parse::<i64>().ok()),
        query.get("sig"),
    ) else {
        return Err(ApiError::Forbidden("This file link is not valid."));
    };
    if exp < chrono::Utc::now().timestamp() {
        return Err(ApiError::Forbidden("This file link has expired."));
    }
    let Some(secret) = secret() else {
        tracing::error!("umbral-admin: api files: no settings, cannot check a file link");
        return Err(ApiError::Internal);
    };
    let expected = sign(&secret, key, viewer, exp);
    if bool::from(expected.as_bytes().ct_eq(sig.as_bytes())) {
        Ok(())
    } else {
        Err(ApiError::Forbidden("This file link is not valid."))
    }
}

/// The type a download is labelled with, from the file's name.
fn content_type_of(key: &str) -> &'static str {
    uploads::guess_mime(key.rsplit('/').next().unwrap_or(key))
}

/// `GET files/{*key}`, see the module documentation.
///
/// Errors, in order: 401 with no staff session; 404 for a key that is not a plain
/// storage key (a link, `..`) or that the backend does not hold; 403 for a
/// missing, expired or mismatched signature.
pub(crate) async fn serve(
    headers: HeaderMap,
    Path(key): Path<String>,
    Query(query): Query<HashMap<String, String>>,
) -> Result<Response, ApiError> {
    let user = gate::staff(&headers).await?;
    if !is_plain_key(&key) {
        return Err(ApiError::NotFound("No such file.".to_string()));
    }
    grant_ok(&query, &key, user.id)?;

    let Some(storage) = umbral::storage::storage_opt() else {
        return Err(ApiError::NotFound("No such file.".to_string()));
    };
    let stream = match storage.retrieve_stream(&key).await {
        Ok(stream) => stream,
        Err(umbral::storage::StorageError::NotFound) => {
            return Err(ApiError::NotFound("No such file.".to_string()));
        }
        Err(e) => {
            tracing::error!(key = %key, error = %e, "umbral-admin: api files: retrieve failed");
            return Err(ApiError::Internal);
        }
    };

    let mime = content_type_of(&key);
    let name = key.rsplit('/').next().unwrap_or(&key);
    let disposition = if INLINE_TYPES.contains(&mime) {
        "inline".to_string()
    } else {
        format!("attachment; filename*=UTF-8''{}", urlencoding_simple(name))
    };
    let mut response = Response::new(axum::body::Body::from_stream(stream));
    *response.status_mut() = StatusCode::OK;
    let h = response.headers_mut();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static(mime));
    h.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    h.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_str(&format!("private, max-age={CACHE_SECS}"))
            .unwrap_or_else(|_| HeaderValue::from_static("private")),
    );
    if let Ok(value) = HeaderValue::from_str(&disposition) {
        h.insert(header::CONTENT_DISPOSITION, value);
    }
    Ok(response.into_response())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_absolute_path_is_the_same_origin() {
        assert!(is_same_origin_path("/media/a.png"));
        assert!(is_same_origin_path("/media/a%20b.png?exp=1&sig=ab"));
        assert!(!is_same_origin_path("https://cdn.example.com/a.png"));
        assert!(!is_same_origin_path("//cdn.example.com/a.png"));
        assert!(!is_same_origin_path("/\\evil.example/a.png"));
        assert!(!is_same_origin_path("uploads/a.png"));
        assert!(!is_same_origin_path(""));
    }

    #[test]
    fn a_plain_key_is_accepted_and_a_link_or_traversal_is_not() {
        assert!(is_plain_key("ab12-photo.jpg"));
        assert!(is_plain_key("posts/ab12-photo.jpg"));
        assert!(is_plain_key("a b.png"));
        for bad in [
            "",
            "https://example.com/a.png",
            "http://example.com/a.png",
            "../secret.png",
            "a/../../b.png",
            "/etc/passwd",
            "a\\b.png",
            "a\nb.png",
        ] {
            assert!(!is_plain_key(bad), "{bad:?} must not be a plain key");
        }
        assert!(!is_plain_key(&"a".repeat(MAX_KEY_LEN + 1)));
    }

    #[test]
    fn a_signature_binds_the_key_the_person_and_the_expiry() {
        let sig = sign("secret", "a.png", 7, 1_000);
        assert_eq!(
            sig,
            sign("secret", "a.png", 7, 1_000),
            "it is deterministic"
        );
        assert_ne!(sig, sign("secret", "b.png", 7, 1_000), "another file");
        assert_ne!(sig, sign("secret", "a.png", 8, 1_000), "another person");
        assert_ne!(sig, sign("secret", "a.png", 7, 1_001), "another expiry");
        assert_ne!(sig, sign("other", "a.png", 7, 1_000), "another secret");
        // The parts cannot be shifted into one another.
        assert_ne!(sign("s", "a", 12, 3), sign("s", "a1", 2, 3));
    }

    #[test]
    fn a_path_encodes_each_segment_and_keeps_the_separators() {
        let path = path_for("posts/a b#1.png");
        assert!(
            path.ends_with("/api/files/posts/a%20b%231.png"),
            "got {path}"
        );
    }

    #[test]
    fn a_download_is_labelled_from_its_name() {
        assert_eq!(content_type_of("posts/uuid-a.png"), "image/png");
        assert_eq!(content_type_of("uuid-a.pdf"), "application/pdf");
        assert_eq!(content_type_of("uuid-a.html"), "application/octet-stream");
        assert!(INLINE_TYPES.contains(&"image/png"));
        assert!(!INLINE_TYPES.contains(&"image/svg+xml"));
    }
}
