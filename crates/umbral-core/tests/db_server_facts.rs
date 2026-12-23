//! `DbPool::stats`, `DbPool::server_version` and `DbPool::installed_extensions`:
//! the read-only facts about a database an admin "Databases" screen reports.
//!
//! They take an explicit pool, so no `App::build()` is needed. The SQLite cases
//! run everywhere. The Postgres case needs a server and is `#[ignore]` like
//! every other live-PG test: set `UMBRAL_TEST_POSTGRES_URL` and run with
//! `--ignored`. Until that has been run against a real server, the Postgres
//! branches of these three methods are read from the code, not exercised.

use sqlx::sqlite::SqlitePoolOptions;
use umbral::db::DbPool;

async fn sqlite(max_connections: u32) -> DbPool {
    SqlitePoolOptions::new()
        .max_connections(max_connections)
        .connect("sqlite::memory:")
        .await
        .expect("in-memory sqlite should always connect")
        .into()
}

/// A version string looks like `3.45.1` / `16.3 (Debian 16.3-1)`: it starts
/// with a digit and has a dot. Anything else is not a version.
fn looks_like_a_version(version: &str) -> bool {
    version.starts_with(|c: char| c.is_ascii_digit()) && version.contains('.')
}

#[tokio::test]
async fn stats_report_the_configured_maximum_and_what_is_open() {
    let pool = sqlite(3).await;
    // Open one connection so `size` has something to count.
    pool.server_version()
        .await
        .expect("a query opens a connection");

    let stats = pool.stats();
    assert_eq!(stats.max, 3, "{stats:?}");
    assert!(
        stats.size >= 1,
        "a used pool has an open connection: {stats:?}"
    );
    assert!(stats.size <= stats.max, "{stats:?}");
    assert!(stats.idle <= stats.size, "{stats:?}");
}

#[tokio::test]
async fn sqlite_reports_the_engines_own_version() {
    let pool = sqlite(1).await;
    let version = pool.server_version().await.expect("version");
    assert!(looks_like_a_version(&version), "{version:?}");

    // It is the engine's answer, not a constant.
    let direct: String = sqlx::query_scalar("SELECT sqlite_version()")
        .fetch_one(pool.as_sqlite().expect("sqlite pool"))
        .await
        .expect("direct");
    assert_eq!(version, direct);
}

#[tokio::test]
async fn sqlite_has_no_extension_catalogue_so_it_reports_none() {
    let pool = sqlite(1).await;
    let extensions = pool.installed_extensions().await.expect("extensions");
    assert!(extensions.is_empty(), "{extensions:?}");
}

#[tokio::test]
#[ignore = "needs UMBRAL_TEST_POSTGRES_URL"]
async fn postgres_reports_its_version_and_installed_extensions() {
    let Ok(url) = std::env::var("UMBRAL_TEST_POSTGRES_URL") else {
        eprintln!("skipping: UMBRAL_TEST_POSTGRES_URL not set");
        return;
    };
    let pool: DbPool = sqlx::PgPool::connect(&url).await.expect("connect").into();

    let version = pool.server_version().await.expect("version");
    assert!(looks_like_a_version(&version), "{version:?}");

    // `plpgsql` is installed in every database by default.
    let extensions = pool.installed_extensions().await.expect("extensions");
    let plpgsql = extensions
        .iter()
        .find(|e| e.name == "plpgsql")
        .unwrap_or_else(|| panic!("plpgsql is always installed: {extensions:?}"));
    assert!(!plpgsql.version.is_empty());
    let names: Vec<&str> = extensions.iter().map(|e| e.name.as_str()).collect();
    let mut sorted = names.clone();
    sorted.sort();
    assert_eq!(names, sorted, "ordered by name");

    let stats = pool.stats();
    assert!(stats.max > 0 && stats.size <= stats.max, "{stats:?}");
}
