//! Standalone ablation server for `planning/improvments.md #8` (R0–R6).
//!
//! Mounts the full security-critical Umbral stack:
//!   SecurityPlugin + SessionsPlugin + AuthPlugin::with_db_session_var
//!   + RlsPlugin + RestPlugin + GraphqlPlugin
//!
//! Four routes under measurement:
//!   1. `GET  /api/ping`                                     (middleware floor)
//!   2. `GET  /api/ablation_item/?page=1&page_size=25`       (auth + RLS + page REST)
//!   3. `GET  /api/ablation_item/?cursor=<id>&limit=25`      (auth + RLS + keyset REST)
//!   4. `POST /graphql`                                      (auth + RLS + paginated GQL + FK)
//!
//! Toggleable ablation knobs via environment variables:
//!   - `DATABASE_URL`              (default `sqlite::memory:`; pass `postgres://...` for PG RLS)
//!   - `ABLATION_CACHED_SESSIONS`  (`0` = DbStore [R0], `1` = CachedDbStore [R2+])
//!   - `ABLATION_USER_CACHE`       (`0` = off [R0], `1` = UserIdentityCache [R2+])
//!   - `ABLATION_PAGINATION`       (`page` = PageNumberPagination, `cursor` = CursorPagination)
//!   - `ABLATION_SEED_ITEMS`       (default `500` items per user across 2 users)
//!   - `ABLATION_CONCURRENCY`      (default `32` concurrent workers in `bench` mode)
//!   - `ABLATION_DURATION_SECS`    (default `5` seconds per route in `bench` mode)
//!   - `ABLATION_BIND`             (default `127.0.0.1:0` in `bench`, `127.0.0.1:8088` in `serve`)
//!
//! Compile-time allocator toggle:
//!   - R0 (glibc):    `cargo run --release --no-default-features -- bench`
//!   - R1+ (mimalloc): `cargo run --release -- bench`

#[cfg(feature = "mimalloc-alloc")]
#[global_allocator]
static GLOBAL_ALLOCATOR: mimalloc::MiMalloc = mimalloc::MiMalloc;

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::json;
use umbral::orm::ForeignKey;
use umbral_auth::{AuthPlugin, AuthUser, SessionAuthentication};
use umbral_graphql::GraphqlPlugin;
use umbral_rest::{
    CursorPagination, IsAuthenticated, PageNumberPagination, ResourceConfig, RestPlugin,
};
use umbral_rls::{Action as RlsAction, RlsPlugin};
use umbral_security::SecurityPlugin;
use umbral_sessions::{CachedDbStore, SessionCacheConfig, SessionsPlugin};

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "ablation_category")]
struct AblationCategory {
    id: i64,
    name: String,
    slug: String,
}

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "ablation_item")]
struct AblationItem {
    id: i64,
    title: String,
    body: String,
    price_cents: i64,
    owner_id: i64,
    category: ForeignKey<AblationCategory>,
}

fn env_bool(key: &str, default: bool) -> bool {
    match std::env::var(key).ok().as_deref() {
        Some("1" | "true" | "TRUE" | "yes") => true,
        Some("0" | "false" | "FALSE" | "no") => false,
        _ => default,
    }
}

fn env_u64(key: &str, default: u64) -> u64 {
    std::env::var(key)
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(default)
}

#[derive(Debug, Clone)]
struct AblationConfig {
    database_url: String,
    cached_sessions: bool,
    user_cache: bool,
    cursor_pagination: bool,
    seed_items: u64,
}

impl AblationConfig {
    fn from_env() -> Self {
        let database_url =
            std::env::var("DATABASE_URL").unwrap_or_else(|_| "sqlite::memory:".to_string());
        let pagination =
            std::env::var("ABLATION_PAGINATION").unwrap_or_else(|_| "page".to_string());
        Self {
            database_url,
            cached_sessions: env_bool("ABLATION_CACHED_SESSIONS", true),
            user_cache: env_bool("ABLATION_USER_CACHE", true),
            cursor_pagination: pagination.eq_ignore_ascii_case("cursor"),
            seed_items: env_u64("ABLATION_SEED_ITEMS", 250),
        }
    }
}

async fn boot_app(
    cfg: &AblationConfig,
) -> Result<(axum::Router, String), Box<dyn std::error::Error>> {
    let pool = umbral::db::connect(&cfg.database_url).await?;
    let mut settings = umbral::Settings::from_env()?;
    settings.database_url = cfg.database_url.clone();
    if std::env::var("UMBRAL_SECRET_KEY").is_err() {
        settings.secret_key =
            "umbral-ablation-bench-secret-key-not-for-production-use-0123456789".to_string();
    }
    if settings.allowed_hosts.is_empty() {
        settings.allowed_hosts = vec!["127.0.0.1".to_string(), "localhost".to_string()];
    }

    let sessions = if cfg.cached_sessions {
        SessionsPlugin::default().store(CachedDbStore::new(SessionCacheConfig {
            ttl: Duration::from_secs(60),
            max_entries: 10_000,
        }))
    } else {
        SessionsPlugin::default()
    };

    let mut auth = AuthPlugin::<AuthUser>::default()
        .with_db_session_var("app.user_id")
        .disable_password_validation()
        .disable_throttle();
    if cfg.user_cache {
        auth = auth.with_user_identity_cache();
    }

    let is_postgres = cfg.database_url.starts_with("postgres://")
        || cfg.database_url.starts_with("postgresql://");

    let item_res = if is_postgres {
        ResourceConfig::new("ablation_item")
            .permission(IsAuthenticated)
            .rls_backed()
    } else {
        ResourceConfig::new("ablation_item")
            .permission(IsAuthenticated)
            .owned_by("owner_id")
    };
    let cat_res = ResourceConfig::new("ablation_category")
        .permission(IsAuthenticated)
        .unscoped_ok("shared read-only catalog");

    let rest = RestPlugin::default()
        .include_only(["ablation_item", "ablation_category"])
        .authenticate(SessionAuthentication)
        .default_permission(IsAuthenticated)
        .resource(item_res)
        .resource(cat_res);
    let rest = if cfg.cursor_pagination {
        rest.paginate(CursorPagination::new(25).with_max_limit(100))
    } else {
        rest.paginate(PageNumberPagination::new(25).with_max_page_size(100))
    };

    let graphql = GraphqlPlugin::new()
        .authenticate(SessionAuthentication)
        .expose("ablation_category")
        .expose("ablation_item");

    let security = SecurityPlugin::default().csrf_exempt(["/api/ping", "/graphql"]);

    let extra_routes = umbral::routes::Routes::new().with_router(axum::Router::new().route(
        "/api/ping",
        axum::routing::get(|| async {
            (
                http::StatusCode::OK,
                [(http::header::CONTENT_TYPE, "application/json")],
                r#"{"ok":true}"#,
            )
        }),
    ));

    let mut builder = umbral::App::builder()
        .settings(settings)
        .database("default", pool)
        .model::<AblationCategory>()
        .model::<AblationItem>()
        .plugin(security)
        .plugin(sessions)
        .plugin(auth);
    if is_postgres {
        let rls = RlsPlugin::new().policy(
            "ablation_item",
            "owner_isolation",
            RlsAction::All,
            "owner_id = NULLIF(current_setting('app.user_id', true), '')::bigint",
        );
        builder = builder.plugin(rls);
    }
    // Build deferred so `create_tables_for_tests()` creates `ablation_item`
    // BEFORE `app.ready()` fires `RlsPlugin::on_ready` (`ALTER TABLE ... ENABLE
    // ROW LEVEL SECURITY`).
    let app = builder
        .plugin(rest)
        .plugin(graphql)
        .routes(extra_routes)
        .build_deferred()?;

    umbral::migrate::create_tables_for_tests().await?;
    app.ready()?;

    // Seed 2 users (alice + bob), 5 categories, and `seed_items` items per user.
    let alice = match AuthUser::objects()
        .filter(umbral_auth::auth_user::USERNAME.eq("alice"))
        .first()
        .await?
    {
        Some(u) => u,
        None => {
            umbral_auth::create_user("alice", "alice@ablation.local", "ablation-secret").await?
        }
    };
    let bob = match AuthUser::objects()
        .filter(umbral_auth::auth_user::USERNAME.eq("bob"))
        .first()
        .await?
    {
        Some(u) => u,
        None => umbral_auth::create_user("bob", "bob@ablation.local", "ablation-secret").await?,
    };

    // Check the non-RLS `ablation_category` table: under Postgres `FORCE ROW
    // LEVEL SECURITY` with a non-superuser role, an unauthenticated count on
    // `ablation_item` returns 0 even when rows already exist.
    let existing_categories = AblationCategory::objects().count().await?;
    if existing_categories == 0 {
        let mut cat_ids = Vec::new();
        for c in 1..=5 {
            let cat = AblationCategory::objects()
                .create(AblationCategory {
                    id: 0,
                    name: format!("Category {c}"),
                    slug: format!("cat-{c}"),
                })
                .await?;
            cat_ids.push(cat.id);
        }
        for owner_id in [alice.id, bob.id] {
            let mut batch = Vec::with_capacity(cfg.seed_items as usize);
            for i in 0..cfg.seed_items {
                batch.push(AblationItem {
                    id: 0,
                    title: format!("Item {owner_id}-{i}"),
                    body: format!(
                        "Payload body for item {owner_id}-{i} with realistic text length."
                    ),
                    price_cents: ((i % 100) * 100 + 99) as i64,
                    owner_id,
                    category: ForeignKey::new(cat_ids[(i as usize) % cat_ids.len()]),
                });
            }
            // Scope `app.user_id` during bulk insert so Postgres `FORCE ROW
            // LEVEL SECURITY` accepts each owner's seeded rows.
            let ctx = umbral::db::RouteContext::default()
                .with_session_var("app.user_id", owner_id.to_string());
            umbral::db::route_context::scope(ctx, async {
                AblationItem::objects().bulk_create(batch).await
            })
            .await?;
        }
    }

    let mut hdrs = http::HeaderMap::new();
    umbral_auth::login(&mut hdrs, &alice).await?;
    let cookie = hdrs
        .get(http::header::SET_COOKIE)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.split(';').next())
        .unwrap_or("")
        .to_string();

    Ok((app.into_router(), cookie))
}

struct BenchStats {
    route: &'static str,
    requests: u64,
    errors: u64,
    elapsed_secs: f64,
    p50_us: u64,
    p95_us: u64,
    p99_us: u64,
}

impl BenchStats {
    fn rps(&self) -> f64 {
        self.requests as f64 / self.elapsed_secs.max(1e-6)
    }
}

async fn bench_route(
    route: &'static str,
    url: String,
    cookie: String,
    post_body: Option<String>,
    concurrency: usize,
    duration: Duration,
) -> BenchStats {
    let client = reqwest::Client::builder()
        .pool_max_idle_per_host(concurrency * 2)
        .build()
        .expect("reqwest client");

    // Warm up caches & pools before timing.
    for _ in 0..10 {
        let mut req = if let Some(ref body) = post_body {
            client
                .post(&url)
                .header("content-type", "application/json")
                .body(body.clone())
        } else {
            client.get(&url)
        };
        if !cookie.is_empty() {
            req = req.header("cookie", &cookie);
        }
        let _ = req.send().await;
    }

    let ok_count = Arc::new(AtomicU64::new(0));
    let err_count = Arc::new(AtomicU64::new(0));
    let deadline = Instant::now() + duration;
    let start = Instant::now();

    let mut handles = Vec::with_capacity(concurrency);
    for _ in 0..concurrency {
        let client = client.clone();
        let url = url.clone();
        let cookie = cookie.clone();
        let post_body = post_body.clone();
        let ok_count = ok_count.clone();
        let err_count = err_count.clone();
        handles.push(tokio::spawn(async move {
            let mut lats: Vec<u64> = Vec::with_capacity(2048);
            while Instant::now() < deadline {
                let t0 = Instant::now();
                let mut req = if let Some(ref body) = post_body {
                    client
                        .post(&url)
                        .header("content-type", "application/json")
                        .body(body.clone())
                } else {
                    client.get(&url)
                };
                if !cookie.is_empty() {
                    req = req.header("cookie", &cookie);
                }
                match req.send().await {
                    Ok(resp) if resp.status().is_success() => {
                        let _ = resp.bytes().await;
                        ok_count.fetch_add(1, Ordering::Relaxed);
                        lats.push(t0.elapsed().as_micros() as u64);
                    }
                    _ => {
                        err_count.fetch_add(1, Ordering::Relaxed);
                    }
                }
            }
            lats
        }));
    }

    let mut all_lats = Vec::new();
    for h in handles {
        if let Ok(mut v) = h.await {
            all_lats.append(&mut v);
        }
    }
    let elapsed_secs = start.elapsed().as_secs_f64();
    all_lats.sort_unstable();
    let pct = |p: f64| -> u64 {
        if all_lats.is_empty() {
            return 0;
        }
        let idx = ((all_lats.len() as f64 - 1.0) * p).round() as usize;
        all_lats[idx.min(all_lats.len() - 1)]
    };

    BenchStats {
        route,
        requests: ok_count.load(Ordering::Relaxed),
        errors: err_count.load(Ordering::Relaxed),
        elapsed_secs,
        p50_us: pct(0.50),
        p95_us: pct(0.95),
        p99_us: pct(0.99),
    }
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mode = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "bench".to_string());
    let cfg = AblationConfig::from_env();
    let (router, cookie) = boot_app(&cfg).await?;

    let allocator = if cfg!(feature = "mimalloc-alloc") {
        "mimalloc"
    } else {
        "glibc"
    };

    if mode == "serve" {
        let bind = std::env::var("ABLATION_BIND").unwrap_or_else(|_| "127.0.0.1:8088".to_string());
        let listener = tokio::net::TcpListener::bind(&bind).await?;
        eprintln!(
            "umbral-ablation serving on http://{bind} (allocator={allocator}, cached_sessions={}, user_cache={}, cursor_pagination={})",
            cfg.cached_sessions, cfg.user_cache, cfg.cursor_pagination
        );
        eprintln!("ALICE_COOKIE={cookie}");
        axum::serve(listener, router).await?;
        return Ok(());
    }

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });

    let concurrency = env_u64("ABLATION_CONCURRENCY", 16) as usize;
    let duration = Duration::from_secs(env_u64("ABLATION_DURATION_SECS", 3));
    let base = format!("http://{addr}");

    let rest_list_url = if cfg.cursor_pagination {
        format!("{base}/api/ablation_item/?limit=25")
    } else {
        format!("{base}/api/ablation_item/?page=1&page_size=25")
    };
    let rest_include_url = if cfg.cursor_pagination {
        format!("{base}/api/ablation_item/?limit=25&include=category")
    } else {
        format!("{base}/api/ablation_item/?page=1&page_size=25&include=category")
    };
    let gql_body = json!({
        "query": "{ ablation_items(limit: 25) { id title price_cents category { name } } }"
    })
    .to_string();

    let routes: Vec<(&'static str, String, String, Option<String>)> = vec![
        (
            "GET /api/ping",
            format!("{base}/api/ping"),
            String::new(),
            None,
        ),
        (
            if cfg.cursor_pagination {
                "GET /api/ablation_item/ (cursor,25)"
            } else {
                "GET /api/ablation_item/ (page,25)"
            },
            rest_list_url,
            cookie.clone(),
            None,
        ),
        (
            "GET /api/ablation_item/ (+include=category)",
            rest_include_url,
            cookie.clone(),
            None,
        ),
        (
            "POST /graphql (25 items + category)",
            format!("{base}/graphql"),
            cookie.clone(),
            Some(gql_body),
        ),
    ];

    println!(
        "=== umbral-ablation (allocator={allocator}, db={}, cached_sessions={}, user_cache={}, pagination={}, concurrency={concurrency}, duration={}s) ===",
        if cfg.database_url.starts_with("postgres") {
            "postgres"
        } else {
            "sqlite"
        },
        cfg.cached_sessions,
        cfg.user_cache,
        if cfg.cursor_pagination {
            "cursor"
        } else {
            "page"
        },
        duration.as_secs(),
    );
    println!(
        "{:<44} {:>10} {:>8} {:>9} {:>9} {:>9}",
        "route", "rps", "errors", "p50_us", "p95_us", "p99_us"
    );
    for (label, url, ck, body) in routes {
        let s = bench_route(label, url, ck, body, concurrency, duration).await;
        println!(
            "{:<44} {:>10.1} {:>8} {:>9} {:>9} {:>9}",
            s.route,
            s.rps(),
            s.errors,
            s.p50_us,
            s.p95_us,
            s.p99_us
        );
    }
    println!(
        "graphql_parse_cache_hits={}",
        umbral_graphql::QUERY_PARSE_CACHE_HITS.load(Ordering::Relaxed)
    );

    server.abort();
    Ok(())
}
