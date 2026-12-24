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

/// One part of a `multipart/form-data` request: a text part when `filename` is
/// `None`, a file part otherwise.
pub struct Part<'a> {
    pub name: &'a str,
    pub filename: Option<&'a str>,
    pub content_type: Option<&'a str>,
    pub bytes: &'a [u8],
}

impl<'a> Part<'a> {
    /// The `body` part of a record write: the JSON object a plain request sends.
    pub fn json(body: &'a str) -> Self {
        Part {
            name: "body",
            filename: None,
            content_type: None,
            bytes: body.as_bytes(),
        }
    }

    /// A file part named after its field.
    pub fn file(name: &'a str, filename: &'a str, content_type: &'a str, bytes: &'a [u8]) -> Self {
        Part {
            name,
            filename: Some(filename),
            content_type: Some(content_type),
            bytes,
        }
    }
}

const BOUNDARY: &str = "----umbral-admin-test-boundary";

/// Issue one `multipart/form-data` request against the router.
pub async fn call_multipart(
    router: &axum::Router,
    method: Method,
    uri: &str,
    cookie: Option<&str>,
    headers: &[(&str, &str)],
    parts: &[Part<'_>],
) -> Reply {
    let mut body: Vec<u8> = Vec::new();
    for part in parts {
        body.extend_from_slice(format!("--{BOUNDARY}\r\n").as_bytes());
        match part.filename {
            Some(filename) => body.extend_from_slice(
                format!(
                    "Content-Disposition: form-data; name=\"{}\"; filename=\"{filename}\"\r\n",
                    part.name
                )
                .as_bytes(),
            ),
            None => body.extend_from_slice(
                format!("Content-Disposition: form-data; name=\"{}\"\r\n", part.name).as_bytes(),
            ),
        }
        if let Some(content_type) = part.content_type {
            body.extend_from_slice(format!("Content-Type: {content_type}\r\n").as_bytes());
        }
        body.extend_from_slice(b"\r\n");
        body.extend_from_slice(part.bytes);
        body.extend_from_slice(b"\r\n");
    }
    body.extend_from_slice(format!("--{BOUNDARY}--\r\n").as_bytes());

    let mut builder = Request::builder().method(method).uri(uri).header(
        header::CONTENT_TYPE,
        format!("multipart/form-data; boundary={BOUNDARY}"),
    );
    if let Some(c) = cookie {
        builder = builder.header(header::COOKIE, c);
    }
    for (k, v) in headers {
        builder = builder.header(*k, *v);
    }
    let resp = router
        .clone()
        .oneshot(builder.body(Body::from(body)).expect("request"))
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

// ---------------------------------------------------------------------------
// A signed-in browser, the way the single-page admin behaves.
// ---------------------------------------------------------------------------

/// A signed-in client holding a session cookie AND a CSRF token (header plus
/// the matching cookie), obtained the way the SPA does: the token comes from the
/// 401 grant of an unauthenticated request, so it works for any user, staff or
/// not, and with or without `SecurityPlugin`.
pub struct Browser {
    cookie: String,
    token: String,
}

/// Create `username` with the given flags and return a [`Browser`] signed in as
/// them. Usernames must be unique per test binary.
pub async fn signed_in(
    router: &axum::Router,
    username: &str,
    is_staff: bool,
    is_superuser: bool,
) -> Browser {
    let (_, session) = session_for(username, is_staff, is_superuser).await;
    let grant = get(router, "/admin/api/bootstrap", None).await;
    let token = grant.body["error"]["csrf"]["token"]
        .as_str()
        .unwrap_or_else(|| panic!("the 401 carries no csrf grant: {}", grant.raw))
        .to_string();
    Browser {
        cookie: format!("{session}; umbral_csrf_token={token}"),
        token,
    }
}

impl Browser {
    /// `GET uri` with the session.
    pub async fn get(&self, router: &axum::Router, uri: &str) -> Reply {
        call(router, Method::GET, uri, Some(&self.cookie), &[], None).await
    }

    /// A mutation, with the CSRF header the SPA sends.
    pub async fn send(
        &self,
        router: &axum::Router,
        method: Method,
        uri: &str,
        body: Option<serde_json::Value>,
    ) -> Reply {
        call(
            router,
            method,
            uri,
            Some(&self.cookie),
            &[("X-CSRF-Token", self.token.as_str())],
            body,
        )
        .await
    }

    /// A multipart mutation, with the CSRF header the SPA sends.
    pub async fn send_multipart(
        &self,
        router: &axum::Router,
        method: Method,
        uri: &str,
        parts: &[Part<'_>],
    ) -> Reply {
        call_multipart(
            router,
            method,
            uri,
            Some(&self.cookie),
            &[("X-CSRF-Token", self.token.as_str())],
            parts,
        )
        .await
    }

    /// A multipart mutation that carries the cookie but NOT the CSRF header.
    pub async fn send_multipart_without_csrf(
        &self,
        router: &axum::Router,
        method: Method,
        uri: &str,
        parts: &[Part<'_>],
    ) -> Reply {
        call_multipart(router, method, uri, Some(&self.cookie), &[], parts).await
    }

    /// A mutation that carries the cookie but NOT the CSRF header.
    pub async fn send_without_csrf(
        &self,
        router: &axum::Router,
        method: Method,
        uri: &str,
        body: Option<serde_json::Value>,
    ) -> Reply {
        call(router, method, uri, Some(&self.cookie), &[], body).await
    }
}

/// Grant `user_id` the permission `<plugin>.<verb>_<table>`, creating the
/// content-type and permission rows if they do not exist yet. Test setup only:
/// it writes the permissions tables directly, like the existing permission
/// suites do.
pub async fn grant_perm(
    pool: &sqlx::SqlitePool,
    user_id: i64,
    plugin: &str,
    verb: &str,
    table: &str,
) {
    sqlx::query("INSERT OR IGNORE INTO permissions_contenttype (app_label, model) VALUES (?, ?)")
        .bind(plugin)
        .bind(table)
        .execute(pool)
        .await
        .expect("insert content type");
    let content_type: i64 = sqlx::query_scalar(
        "SELECT id FROM permissions_contenttype WHERE app_label = ? AND model = ?",
    )
    .bind(plugin)
    .bind(table)
    .fetch_one(pool)
    .await
    .expect("content type id");
    let codename = format!("{plugin}.{verb}_{table}");
    sqlx::query(
        "INSERT OR IGNORE INTO permissions_permission (codename, content_type_id, name) \
         VALUES (?, ?, ?)",
    )
    .bind(&codename)
    .bind(content_type)
    .bind(format!("Can {verb} {table}"))
    .execute(pool)
    .await
    .expect("insert permission");
    sqlx::query(
        "INSERT OR IGNORE INTO permissions_userpermission (user_id, permission_id) VALUES (?, ?)",
    )
    .bind(user_id.to_string())
    .bind(&codename)
    .execute(pool)
    .await
    .unwrap_or_else(|e| panic!("grant {codename}: {e}"));
}

// ---------------------------------------------------------------------------
// Contract fixtures
// ---------------------------------------------------------------------------

/// Collects the API's real answers as the contract fixtures the single-page
/// admin's tests parse (`ui/src/__contracts__/<name>.json`).
///
/// A server test that asserts the server's own shape and a client test that
/// asserts the client's own types can both stay green while the two disagree
/// (a facet's `values`, an action's `variant`). A fixture is the shared witness:
/// this side proves the server STILL answers exactly this, the client side
/// proves its real types and parsers accept exactly this.
///
/// By default a fixture that differs from, or is missing next to, the real
/// answer FAILS the test. `UPDATE_CONTRACTS=1` rewrites them instead, so a
/// deliberate change to the wire shows up as a reviewable diff of the fixture.
/// Only what is volatile is normalised: a timestamp becomes `"<timestamp>"`, a
/// CSRF token `"<token>"` and the `exp` and `sig` of a signed file URL
/// `<exp>` and `<sig>`; keys are sorted so the files do not depend on how
/// `serde_json` was built. A resolved filter's `active_start` / `active_end`, a
/// request's own `start` / `end` and every id are kept: they are the contract.
pub struct Contracts {
    dir: std::path::PathBuf,
    update: bool,
    problems: Vec<String>,
}

impl Default for Contracts {
    fn default() -> Self {
        Self::new()
    }
}

impl Contracts {
    pub fn new() -> Self {
        Self {
            dir: std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("ui/src/__contracts__"),
            update: std::env::var("UPDATE_CONTRACTS").is_ok_and(|v| v == "1"),
            problems: Vec::new(),
        }
    }

    /// Record `reply` as the contract `name`. `expect` is the status the
    /// exchange is MEANT to have; any other is a mistake in the generator and is
    /// reported, never written as if it were the contract. `request` is the
    /// human-readable `METHOD /path` line stored beside the answer.
    pub fn record(&mut self, name: &str, request: &str, expect: u16, reply: &Reply) {
        if reply.status.as_u16() != expect {
            self.problems.push(format!(
                "{name}: `{request}` answered {} where {expect} was meant: {}",
                reply.status.as_u16(),
                reply.raw
            ));
            return;
        }
        if expect != 204 && !reply.is_json() {
            self.problems
                .push(format!("{name}: `{request}` is not JSON: {}", reply.raw));
            return;
        }
        let mut body = reply.body.clone();
        scrub(&mut body, None);
        let fixture = sorted(serde_json::json!({
            "request": request,
            "status": expect,
            "body": body,
        }));
        let text = serde_json::to_string_pretty(&fixture).expect("fixture json") + "\n";
        let path = self.dir.join(format!("{name}.json"));
        if self.update {
            std::fs::create_dir_all(&self.dir).expect("create the contracts directory");
            std::fs::write(&path, text).unwrap_or_else(|e| panic!("write {path:?}: {e}"));
            return;
        }
        match std::fs::read_to_string(&path) {
            Ok(existing) if existing == text => {}
            Ok(existing) => self.problems.push(format!(
                "{name}: the API's answer no longer matches {}\n    {}",
                path.display(),
                first_difference(&existing, &text)
            )),
            Err(_) => self.problems.push(format!(
                "{name}: no fixture at {}; run with UPDATE_CONTRACTS=1 to write it",
                path.display()
            )),
        }
    }

    /// Fail with every problem found, not just the first.
    pub fn finish(self) {
        assert!(
            self.problems.is_empty(),
            "{} contract problem(s) (UPDATE_CONTRACTS=1 rewrites the fixtures after a deliberate change):\n\n{}",
            self.problems.len(),
            self.problems.join("\n\n")
        );
    }
}

/// The first line where two texts differ, for a readable failure.
fn first_difference(existing: &str, actual: &str) -> String {
    for (n, (a, b)) in existing.lines().zip(actual.lines()).enumerate() {
        if a != b {
            return format!(
                "line {}: fixture `{}` vs answer `{}`",
                n + 1,
                a.trim(),
                b.trim()
            );
        }
    }
    format!(
        "one has more lines ({} in the fixture, {} in the answer)",
        existing.lines().count(),
        actual.lines().count()
    )
}

/// Replace what is volatile with a fixed marker.
fn scrub(value: &mut serde_json::Value, key: Option<&str>) {
    match value {
        serde_json::Value::Object(map) => {
            for (k, v) in map.iter_mut() {
                scrub(v, Some(k.as_str()));
            }
        }
        serde_json::Value::Array(items) => {
            for v in items {
                scrub(v, key);
            }
        }
        serde_json::Value::String(s) => {
            if key == Some("token") {
                *s = "<token>".to_string();
            } else if key == Some("url")
                && let Some(i) = s.find("?exp=")
                && s[..i].contains("/api/files/")
            {
                // A signed file URL (gaps8 #112): the path is the contract; the
                // expiry and the signature change with the clock.
                s.truncate(i);
                s.push_str("?exp=<exp>&sig=<sig>");
            } else if !matches!(key, Some("active_start" | "active_end" | "start" | "end"))
                && looks_like_a_timestamp(s)
            {
                *s = "<timestamp>".to_string();
            }
        }
        _ => {}
    }
}

fn looks_like_a_timestamp(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() >= 19
        && b[..4].iter().all(u8::is_ascii_digit)
        && b[4] == b'-'
        && b[7] == b'-'
        && b[10] == b'T'
        && b[13] == b':'
        && b[16] == b':'
}

/// The same value with every object's keys in sorted order.
fn sorted(value: serde_json::Value) -> serde_json::Value {
    match value {
        serde_json::Value::Object(map) => {
            let mut keys: Vec<String> = map.keys().cloned().collect();
            keys.sort();
            let mut out = serde_json::Map::new();
            for k in keys {
                let v = map.get(&k).cloned().unwrap_or(serde_json::Value::Null);
                out.insert(k, sorted(v));
            }
            serde_json::Value::Object(out)
        }
        serde_json::Value::Array(items) => {
            serde_json::Value::Array(items.into_iter().map(sorted).collect())
        }
        other => other,
    }
}
