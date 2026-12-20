//! umbral-testing — test helpers for umbral apps.
//!
//! Test-case + client ergonomics, in the Rust shape. The
//! repeated work in every plugin's `tests/integration.rs` was four
//! things: spin up a fresh sqlite pool, build the router, send
//! requests, read the response. This crate collapses those into:
//!
//! - [`TempPool`] — a tempfile-backed SQLite pool that's dropped
//!   when the guard goes out of scope.
//! - [`TestClient`] — wraps an [`axum::Router`] with HTTP-verb-
//!   shaped methods, a per-client cookie jar (so a session set on
//!   one request rides on the next), and JSON helpers.
//! - [`TestResponse`] — owns the response bytes and headers and
//!   exposes assertion helpers (`assert_status`, `body_json`,
//!   `assert_body_contains`).
//!
//! This crate is **NOT** a plugin. It's a sibling utility library
//! consumed by test code — drop `umbral-testing` into a crate's
//! `[dev-dependencies]` and you don't carry it into release builds.
//!
//! ```ignore
//! use umbral_testing::{TempPool, TestClient};
//!
//! #[tokio::test]
//! async fn list_endpoint_returns_seeded_rows() {
//!     let pool = TempPool::new().await;
//!     // ... build router using pool.handle() ...
//!     let client = TestClient::new(router);
//!     let resp = client.get("/api/notes").await;
//!     resp.assert_status_ok();
//!     let notes: Vec<Note> = resp.body_json();
//!     assert_eq!(notes.len(), 2);
//! }
//! ```

use std::sync::Mutex;

use axum::Router;
use axum::body::Body;
use http::header::{COOKIE, HeaderName, HeaderValue, SET_COOKIE};
use http::{HeaderMap, Method, Request, StatusCode};
use http_body_util::BodyExt;
use serde::Serialize;
use serde::de::DeserializeOwned;
use sqlx::SqlitePool;
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
use tempfile::TempDir;
use tower::ServiceExt;

/// A tempfile-backed SQLite pool. Holding the [`TempPool`] keeps the
/// underlying directory alive; dropping it deletes the database file
/// and every WAL artefact alongside.
///
/// In-memory SQLite (`sqlite::memory:`) would be the obvious choice
/// but it isolates per-connection: pool size > 1 means different
/// connections see different databases. The tempfile path
/// sidesteps that completely.
pub struct TempPool {
    pool: SqlitePool,
    _dir: TempDir,
}

impl TempPool {
    /// Build a fresh pool with `max_connections = 5`.
    pub async fn new() -> Self {
        Self::with_max_connections(5).await
    }

    pub async fn with_max_connections(n: u32) -> Self {
        let dir = tempfile::tempdir().expect("tempdir for TempPool");
        let path = dir.path().join("umbral_test.sqlite");
        let pool = SqlitePoolOptions::new()
            .max_connections(n)
            .connect_with(
                SqliteConnectOptions::new()
                    .filename(&path)
                    .create_if_missing(true)
                    // Mirrors the production PRAGMAs `connect_sqlite` applies
                    // (`WAL`, `NORMAL`, 5s `busy_timeout`, `foreign_keys = ON`)
                    // so FK-dependent tests match production behaviour instead
                    // of silently passing with FK enforcement disabled.
                    .journal_mode(sqlx::sqlite::SqliteJournalMode::Wal)
                    .synchronous(sqlx::sqlite::SqliteSynchronous::Normal)
                    .busy_timeout(std::time::Duration::from_secs(5))
                    .foreign_keys(true),
            )
            .await
            .expect("connect to tempfile sqlite");
        Self { pool, _dir: dir }
    }

    /// Borrow the underlying pool. Clone for ownership.
    pub fn handle(&self) -> &SqlitePool {
        &self.pool
    }

    /// Clone the pool out. Each clone shares the same backing
    /// connection pool.
    pub fn clone_handle(&self) -> SqlitePool {
        self.pool.clone()
    }
}

/// A simple cookie jar: a flat list of `name=value` pairs. Good
/// enough for end-to-end test flows that exchange session and CSRF
/// cookies; not RFC 6265 compliant (no domain, path, or expiry
/// tracking).
#[derive(Default)]
struct CookieJar {
    cookies: Vec<(String, String)>,
}

impl CookieJar {
    fn set_from_header(&mut self, header: &str) {
        // Server `Set-Cookie` shape: `name=value; Path=/; ...`. Take
        // the bit before the first `;` as the name=value pair.
        let pair = header.split(';').next().unwrap_or("").trim();
        if let Some((name, value)) = pair.split_once('=') {
            self.cookies.retain(|(n, _)| n != name);
            self.cookies.push((name.to_string(), value.to_string()));
        }
    }

    fn cookie_header(&self) -> Option<String> {
        if self.cookies.is_empty() {
            return None;
        }
        Some(
            self.cookies
                .iter()
                .map(|(n, v)| format!("{n}={v}"))
                .collect::<Vec<_>>()
                .join("; "),
        )
    }

    fn get(&self, name: &str) -> Option<&str> {
        self.cookies
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.as_str())
    }
}

/// A test client over an axum [`Router`]. Stateful: cookies set on
/// one response automatically ride on the next request.
pub struct TestClient {
    router: Router,
    jar: Mutex<CookieJar>,
    default_headers: Mutex<HeaderMap>,
}

impl TestClient {
    pub fn new(router: Router) -> Self {
        Self {
            router,
            jar: Mutex::new(CookieJar::default()),
            default_headers: Mutex::new(HeaderMap::new()),
        }
    }

    /// Add a header that rides on every subsequent request. Useful
    /// for setting an `Authorization` once per test.
    pub fn set_default_header(&self, name: HeaderName, value: HeaderValue) {
        self.default_headers
            .lock()
            .expect("default headers poisoned")
            .insert(name, value);
    }

    /// Read a cookie the server has set on the jar.
    pub fn cookie(&self, name: &str) -> Option<String> {
        self.jar
            .lock()
            .expect("cookie jar poisoned")
            .get(name)
            .map(str::to_string)
    }

    pub async fn get(&self, uri: &str) -> TestResponse {
        self.request(Method::GET, uri, Body::empty(), None).await
    }

    pub async fn post(&self, uri: &str, body: Body) -> TestResponse {
        self.request(Method::POST, uri, body, None).await
    }

    /// POST a value serialized to JSON with `Content-Type:
    /// application/json`.
    pub async fn post_json<T: Serialize + ?Sized>(&self, uri: &str, body: &T) -> TestResponse {
        let bytes = serde_json::to_vec(body).expect("serialize body");
        self.request(
            Method::POST,
            uri,
            Body::from(bytes),
            Some(("content-type", "application/json")),
        )
        .await
    }

    pub async fn put_json<T: Serialize + ?Sized>(&self, uri: &str, body: &T) -> TestResponse {
        let bytes = serde_json::to_vec(body).expect("serialize body");
        self.request(
            Method::PUT,
            uri,
            Body::from(bytes),
            Some(("content-type", "application/json")),
        )
        .await
    }

    pub async fn delete(&self, uri: &str) -> TestResponse {
        self.request(Method::DELETE, uri, Body::empty(), None).await
    }

    /// Send a fully-formed request. Use for verbs without a typed
    /// helper or for unusual headers.
    pub async fn send(&self, method: Method, uri: &str, body: Body) -> TestResponse {
        self.request(method, uri, body, None).await
    }

    async fn request(
        &self,
        method: Method,
        uri: &str,
        body: Body,
        content_type: Option<(&str, &str)>,
    ) -> TestResponse {
        let mut builder = Request::builder().method(method).uri(uri);

        // Replay default headers.
        for (k, v) in self.default_headers.lock().expect("dh").iter() {
            builder = builder.header(k, v);
        }
        if let Some((k, v)) = content_type {
            builder = builder.header(k, v);
        }
        if let Some(c) = self.jar.lock().expect("jar").cookie_header() {
            builder = builder.header(COOKIE, c);
        }

        let req = builder.body(body).expect("build request");
        let resp = self
            .router
            .clone()
            .oneshot(req)
            .await
            .expect("router oneshot");

        // Harvest set-cookies into the jar before stripping the body.
        let status = resp.status();
        let headers = resp.headers().clone();
        for v in headers.get_all(SET_COOKIE) {
            if let Ok(s) = v.to_str() {
                self.jar.lock().expect("jar set").set_from_header(s);
            }
        }
        let bytes = resp
            .into_body()
            .collect()
            .await
            .expect("collect body")
            .to_bytes();

        TestResponse {
            status,
            headers,
            body: bytes.to_vec(),
        }
    }
}

/// The result of one round trip. Owns the response bytes so the
/// caller can read them more than once (e.g. snapshot the raw body
/// before parsing JSON, then assert).
pub struct TestResponse {
    pub status: StatusCode,
    pub headers: HeaderMap,
    pub body: Vec<u8>,
}

impl TestResponse {
    pub fn status(&self) -> StatusCode {
        self.status
    }

    pub fn headers(&self) -> &HeaderMap {
        &self.headers
    }

    pub fn body_bytes(&self) -> &[u8] {
        &self.body
    }

    pub fn body_text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }

    /// Parse the body as JSON. Panics with the raw body in the
    /// message on a parse error — much friendlier in a failing test
    /// than a bare serde error.
    pub fn body_json<T: DeserializeOwned>(&self) -> T {
        serde_json::from_slice(&self.body).unwrap_or_else(|e| {
            panic!(
                "body_json: failed to parse response as JSON ({e}). raw body:\n{}",
                self.body_text()
            )
        })
    }

    /// Read the value of a single response header. None if missing
    /// or non-UTF-8.
    pub fn header(&self, name: &str) -> Option<String> {
        self.headers
            .get(name)
            .and_then(|v| v.to_str().ok())
            .map(str::to_string)
    }

    pub fn assert_status(&self, expected: StatusCode) -> &Self {
        assert_eq!(
            self.status,
            expected,
            "expected status {expected}, got {} with body:\n{}",
            self.status,
            self.body_text()
        );
        self
    }

    pub fn assert_status_ok(&self) -> &Self {
        self.assert_status(StatusCode::OK)
    }

    pub fn assert_body_contains(&self, needle: &str) -> &Self {
        let body = self.body_text();
        assert!(
            body.contains(needle),
            "expected body to contain {needle:?}\n--- got ---\n{body}\n-----------"
        );
        self
    }

    pub fn assert_header(&self, name: &str, expected: &str) -> &Self {
        let actual = self.header(name);
        assert_eq!(
            actual.as_deref(),
            Some(expected),
            "expected header {name} to be {expected:?}, got {actual:?}"
        );
        self
    }
}

// =========================================================================
// Factory — realistic test data (feature #79).
// =========================================================================

/// Re-export of the [`fake`] crate so factories can reach its generators
/// (`umbral_testing::fake::faker::...`, the `Fake` trait) without adding a
/// direct dependency of their own.
pub use fake;

use std::sync::atomic::{AtomicU64, Ordering};

/// A process-wide monotonic counter for unique values within a test run.
/// Use it to keep `unique` columns (slugs, emails, crate names) from
/// colliding across a `create_batch`:
///
/// ```ignore
/// slug: format!("plugin-{}", umbral_testing::seq()),
/// ```
pub fn seq() -> u64 {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    SEQ.fetch_add(1, Ordering::Relaxed) + 1
}

/// Error from a [`Factory`] persistence call.
#[derive(Debug)]
pub enum FactoryError {
    /// The ORM write failed (constraint violation, missing table, an FK
    /// that doesn't exist yet, …).
    Write(umbral::orm::write::WriteError),
}

impl std::fmt::Display for FactoryError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FactoryError::Write(e) => write!(f, "factory write failed: {e}"),
        }
    }
}

impl std::error::Error for FactoryError {}

impl From<umbral::orm::write::WriteError> for FactoryError {
    fn from(e: umbral::orm::write::WriteError) -> Self {
        FactoryError::Write(e)
    }
}

/// A factory for producing realistic instances of a model — the
/// factory_boy / FactoryBot shape, in Rust.
///
/// You define a zero-sized marker type and point it at a [`Model`] through
/// the associated type. The orphan rule is why the impl lives on a marker
/// rather than on the model: in a downstream test crate both the model and
/// this trait are foreign, so `impl Factory for Plugin` wouldn't compile —
/// but `impl Factory for PluginFactory` (a local marker) does.
///
/// ```no_run
/// # use serde::{Deserialize, Serialize};
/// # #[derive(Debug, Default, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
/// # struct DemoItem { pub id: i64, pub name: String, pub slug: String }
/// use umbral_testing::{Factory, seq};
///
/// struct DemoItemFactory;
/// impl Factory for DemoItemFactory {
///     type Model = DemoItem;
///     fn build() -> DemoItem {
///         let mut item = DemoItem::default();
///         item.name = format!("Item {}", seq());
///         item.slug = format!("item-{}", seq());
///         item
///     }
/// }
///
/// # async fn example() -> Result<(), umbral_testing::FactoryError> {
/// let _one   = DemoItemFactory::create().await?;
/// let _many  = DemoItemFactory::create_batch(5).await?;
/// let _named = DemoItemFactory::create_with(|p| p.name = "Custom".into()).await?;
/// # Ok(())
/// # }
/// # fn main() {}
/// ```
///
/// [`build`](Factory::build) is pure (no I/O); the `create*` methods
/// persist through the ORM against the ambient pool, so a built app must
/// be in scope. Combine with [`TestClient`] to then exercise a handler
/// against the rows the factory produced.
///
/// [`Model`]: umbral::orm::Model
#[async_trait::async_trait]
pub trait Factory {
    /// The model this factory produces. The bound set matches the standard
    /// model derive stack (`#[derive(Model, sqlx::FromRow, Serialize)]`, where
    /// `Model` supplies `Model + HydrateRelated` and the sibling derives supply
    /// `FromRow` and `Serialize`), so in practice you only write
    /// `type Model = YourModel;`.
    type Model: umbral::orm::Model
        + serde::Serialize
        + for<'r> sqlx::FromRow<'r, sqlx::sqlite::SqliteRow>
        + for<'r> sqlx::FromRow<'r, sqlx::postgres::PgRow>
        + umbral::orm::HydrateRelated;

    /// A fresh, unsaved instance with realistic fake values. Pure — no
    /// database I/O. Override `unique` fields with [`seq`] so a batch
    /// doesn't collide.
    fn build() -> Self::Model;

    /// Build and persist one row through the ORM.
    async fn create() -> Result<Self::Model, FactoryError> {
        Self::create_with(|_| {}).await
    }

    /// Build one row, apply `tweak` to override specific fields, then
    /// persist. This is the `create(featured = true)` override hook.
    async fn create_with<F>(tweak: F) -> Result<Self::Model, FactoryError>
    where
        F: FnOnce(&mut Self::Model) + Send,
    {
        let mut instance = Self::build();
        tweak(&mut instance);
        umbral::orm::Manager::<Self::Model>::default()
            .create(instance)
            .await
            .map_err(FactoryError::Write)
    }

    /// Build and persist `n` rows.
    async fn create_batch(n: usize) -> Result<Vec<Self::Model>, FactoryError> {
        let mut out = Vec::with_capacity(n);
        for _ in 0..n {
            out.push(Self::create().await?);
        }
        Ok(out)
    }
}

// =========================================================================
// Schema — build the test database from the models themselves (feature #79)
// =========================================================================

/// Create a table for every registered model, deriving the schema from the
/// models themselves.
///
/// A thin alias for [`umbral::migrate::create_tables_for_tests`], which is where
/// the implementation lives — the migration engine already knows how to turn a
/// `ModelMeta` into DDL, and umbral-core's own test suite needs the same helper
/// without a dev-dependency cycle back through this crate.
///
/// **This is the one that stops your tests lying to you.** The alternative is a
/// hand-written `CREATE TABLE` in the test file: a *second source of truth* for
/// the schema, which drifts the moment a model grows a column. The ORM then
/// queries a column that isn't there, and any error-swallowing on the path (an
/// `unwrap_or(false)`) turns that into a test that PASSES WITH THE WRONG ANSWER.
///
/// ```ignore
/// umbral::App::builder()
///     .settings(settings)
///     .database("default", pool.clone_handle())
///     .model::<Note>()
///     .build()?;
///
/// umbral_testing::create_tables().await?;   // schema == your models. always.
/// ```
///
/// Idempotent, and works on both backends. Most tests want [`boot`], which calls
/// this for you.
#[allow(clippy::result_large_err)]
pub async fn create_tables() -> Result<(), umbral::migrate::MigrateError> {
    umbral::migrate::create_tables_for_tests().await.map(|_| ())
}

// =========================================================================
// boot — one app per test process, without the OnceCell dance (feature #79)
// =========================================================================

/// Boot a throwaway app for a test binary: in-memory SQLite, your models and
/// plugins, and a schema derived from those models.
///
/// `App::build()` initialises process-wide state (settings, the ambient pool,
/// the model registry) and **panics if it runs twice**. Every test file in this
/// repo therefore reinvents the same `OnceCell` + `Mutex` dance, and gets it
/// subtly wrong in different ways. This is that dance, once, in the library:
/// the first call builds, every later call is a no-op, so each `#[tokio::test]`
/// can just say what it needs at the top.
///
/// ```ignore
/// use umbral_testing::{boot, Factory};
///
/// #[tokio::test]
/// async fn a_note_can_be_created() {
///     boot(|b| b.model::<Note>()).await;      // safe to call from every test
///     let note = NoteFactory::create().await.unwrap();
///     assert_eq!(Note::objects().count().await.unwrap(), 1);
/// }
/// ```
///
/// The closure receives the [`AppBuilder`] mid-flight, so plugins, models and
/// settings tweaks all go in there:
///
/// ```ignore
/// boot(|b| b.plugin(AuthPlugin::<AuthUser>::default()).model::<Note>()).await;
/// ```
///
/// The schema is created by [`create_tables`], so it is the models' schema — no
/// hand-written `CREATE TABLE` to drift out of sync.
///
/// Rows persist for the life of the test binary (one database per process). Tests
/// in the same file share it, so make your fixtures distinct — [`seq`] is there
/// for exactly that — or assert on rows you created rather than on global counts.
///
/// [`AppBuilder`]: umbral::AppBuilder
static BOOTED_APP: tokio::sync::OnceCell<umbral::App> = tokio::sync::OnceCell::const_new();

/// True once [`boot`] or [`boot_app`] has initialized the process-wide test app.
pub fn booted() -> bool {
    BOOTED_APP.initialized()
}

/// Return a clone of the booted test app's [`Router`], or `None` if [`boot`] /
/// [`boot_app`] has not run yet (gaps7 #85 / TESTING-2). Lets tests compose
/// `boot(...)` with `TestClient::new(booted_router().unwrap())`.
pub fn booted_router() -> Option<Router> {
    BOOTED_APP.get().map(umbral::App::router)
}

/// Boot the process-wide test app once and return a shared reference to it so
/// later callers can inspect what was actually configured (gaps7 #28 / TESTING-1).
pub async fn boot_app<F>(configure: F) -> &'static umbral::App
where
    F: FnOnce(umbral::AppBuilder) -> umbral::AppBuilder,
{
    if BOOTED_APP.initialized() {
        eprintln!(
            "umbral-testing: warning: boot() called more than once in this test binary; \
             the later configure closure is ignored — inspect boot_app() if needed"
        );
    }
    BOOTED_APP
        .get_or_init(|| async {
            let pool = umbral::db::connect_sqlite("sqlite::memory:")
                .await
                .expect("umbral-testing: in-memory sqlite pool");
            let mut settings =
                umbral::Settings::from_env().expect("umbral-testing: settings from env");
            settings.database_url = "sqlite::memory:".to_string();

            let builder = umbral::App::builder()
                .settings(settings)
                .database("default", pool);

            let app = configure(builder)
                .build()
                .expect("umbral-testing: App::build");

            create_tables()
                .await
                .expect("umbral-testing: create the test schema");
            app
        })
        .await
}

pub async fn boot<F>(configure: F)
where
    F: FnOnce(umbral::AppBuilder) -> umbral::AppBuilder,
{
    let _ = boot_app(configure).await;
}
