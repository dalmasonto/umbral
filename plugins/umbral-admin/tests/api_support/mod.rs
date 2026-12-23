//! Shared HTTP harness for the JSON Admin Data API suites (`tests/api_*.rs`).
//!
//! Every API test drives the REAL router (`App::into_router()`) with real
//! sessions and a real SQLite file, the way the React admin will: no handler
//! is called directly and nothing is mocked. `Reply` keeps the raw body next
//! to the parsed JSON so a test can tell "the endpoint returned the wrong
//! JSON" apart from "the endpoint returned HTML / plain text", which is the
//! failure mode the one-error-envelope contract exists to rule out.

#![allow(dead_code)]

use axum::body::Body;
use axum::http::{HeaderMap, Method, Request, StatusCode, header};
use http_body_util::BodyExt;
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
use tower::ServiceExt;

use umbral_auth::create_user_with_flags;

/// One HTTP exchange, decoded.
pub struct Reply {
    pub status: StatusCode,
    pub headers: HeaderMap,
    /// The body exactly as received.
    pub raw: String,
    /// The body parsed as JSON, or `Value::Null` when it is not JSON.
    pub body: serde_json::Value,
}

impl Reply {
    /// True when the response declares `application/json`.
    pub fn is_json(&self) -> bool {
        self.headers
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|ct| ct.starts_with("application/json"))
    }

    /// Every `Set-Cookie` header value, in order.
    pub fn set_cookies(&self) -> Vec<String> {
        self.headers
            .get_all(header::SET_COOKIE)
            .iter()
            .filter_map(|v| v.to_str().ok().map(str::to_string))
            .collect()
    }

    /// The value of the `Set-Cookie` for `name`, if the response sets one.
    pub fn set_cookie_value(&self, name: &str) -> Option<String> {
        let prefix = format!("{name}=");
        self.set_cookies().into_iter().find_map(|c| {
            c.strip_prefix(&prefix)
                .map(|rest| rest.split(';').next().unwrap_or("").to_string())
        })
    }
}

/// A fresh SQLite file pool (the file lives for the whole test process).
pub async fn sqlite_pool(name: &str) -> sqlx::SqlitePool {
    let tmp = tempfile::tempdir().expect("tempdir");
    let path = tmp.path().join(format!("{name}.sqlite"));
    std::mem::forget(tmp);
    SqlitePoolOptions::new()
        .max_connections(5)
        .connect_with(
            SqliteConnectOptions::new()
                .busy_timeout(std::time::Duration::from_secs(5))
                .filename(&path)
                .create_if_missing(true),
        )
        .await
        .expect("sqlite pool")
}

/// Issue one request against the router.
pub async fn call(
    router: &axum::Router,
    method: Method,
    uri: &str,
    cookie: Option<&str>,
    headers: &[(&str, &str)],
    json: Option<serde_json::Value>,
) -> Reply {
    let mut builder = Request::builder().method(method).uri(uri);
    if let Some(c) = cookie {
        builder = builder.header(header::COOKIE, c);
    }
    for (k, v) in headers {
        builder = builder.header(*k, *v);
    }
    let body = match json {
        Some(v) => {
            builder = builder.header(header::CONTENT_TYPE, "application/json");
            Body::from(v.to_string())
        }
        None => Body::empty(),
    };
    let resp = router
        .clone()
        .oneshot(builder.body(body).expect("request"))
        .await
        .expect("oneshot");
    let status = resp.status();
    let headers = resp.headers().clone();
    let bytes = resp
        .into_body()
        .collect()
        .await
        .expect("collect body")
        .to_bytes();
    let raw = String::from_utf8_lossy(&bytes).into_owned();
    let body = serde_json::from_str(&raw).unwrap_or(serde_json::Value::Null);
    Reply {
        status,
        headers,
        raw,
        body,
    }
}

/// `GET uri`, optionally with a `Cookie` header.
pub async fn get(router: &axum::Router, uri: &str, cookie: Option<&str>) -> Reply {
    call(router, Method::GET, uri, cookie, &[], None).await
}

/// Create `username` (email `<username>@example.com`) with the given flags
/// and return `(user id, Cookie header value)`, the cookie carrying a real
/// session. Usernames must be unique per test binary.
pub async fn session_for(username: &str, is_staff: bool, is_superuser: bool) -> (i64, String) {
    let user = create_user_with_flags(
        username,
        &format!("{username}@example.com"),
        "pass123",
        is_staff,
        is_superuser,
    )
    .await
    .unwrap_or_else(|e| panic!("create user {username}: {e}"));
    let token = umbral_sessions::create_session(Some(user.id.to_string()), None)
        .await
        .expect("create session");
    (user.id, format!("umbral_session={token}"))
}

/// The password every harness-created user has.
pub const PASSWORD: &str = "pass123";

/// Create `username` (email `<username>@example.com`, password [`PASSWORD`])
/// with the given flags and return its id. No session is created, so the user
/// is signed out until a test logs them in.
pub async fn make_user(username: &str, is_staff: bool, is_superuser: bool) -> i64 {
    create_user_with_flags(
        username,
        &format!("{username}@example.com"),
        PASSWORD,
        is_staff,
        is_superuser,
    )
    .await
    .unwrap_or_else(|e| panic!("create user {username}: {e}"))
    .id
}

/// [`session_for`] when the test only needs the cookie.
pub async fn session_cookie(username: &str, is_staff: bool, is_superuser: bool) -> String {
    session_for(username, is_staff, is_superuser).await.1
}
