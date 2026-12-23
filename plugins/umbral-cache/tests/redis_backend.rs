//! Redis backend integration tests.
//!
//! All tests are gated on:
//! 1. The `redis` cargo feature — compiled out otherwise.
//! 2. A `REDIS_URL` environment variable — skipped at runtime if absent.
//!
//! Run with a live Redis:
//!   REDIS_URL=redis://localhost:6379/15 cargo test --features redis -p umbral-cache
//!
//! DB 15 is used by convention to avoid touching production data.

#[cfg(feature = "redis")]
mod tests {
    use std::env;
    use std::time::Duration;

    use serde::{Deserialize, Serialize};
    use umbral_cache::{Cache, RedisBackend};

    /// Return the Redis URL from the env, or skip the test gracefully.
    fn redis_url() -> Option<String> {
        env::var("REDIS_URL").ok()
    }

    /// Unique key prefix per test to avoid collisions when multiple tests
    /// run in parallel against the same Redis instance.
    fn key(suffix: &str) -> String {
        format!("umbral:test:{}", suffix)
    }

    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    struct Page {
        title: String,
        views: u64,
    }

    // ── connect ──────────────────────────────────────────────────────────────

    #[tokio::test]
    async fn redis_connect_succeeds() {
        let Some(url) = redis_url() else {
            eprintln!("REDIS_URL not set — skipping redis_connect_succeeds");
            return;
        };
        let result = Cache::redis(&url).await;
        assert!(
            result.is_ok(),
            "connection should succeed: {:?}",
            result.err()
        );
    }

    /// gaps8 #43: connecting to an unreachable Redis must FAIL, and fail promptly.
    ///
    /// This test used to be `let _ = result;`, which asserted nothing, and the call
    /// it made took five to ten minutes to return: redis-rs 0.27's default
    /// `ConnectionManagerConfig` retries with `factor = 100` and no timeouts. The
    /// whole call is wrapped in a timeout so a regression is a fast, clear failure
    /// ("did not return within 20 s") instead of a stalled test queue.
    ///
    /// It needs no running Redis: the port was free a moment ago and is closed now,
    /// so the connection is refused deterministically.
    #[tokio::test]
    async fn redis_connect_to_an_unreachable_server_fails_promptly() {
        let port = {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            listener.local_addr().unwrap().port()
        };
        // A password in the URL, to prove it never reaches the error text.
        let url = format!("redis://user:s3cret@127.0.0.1:{port}/0");

        let started = std::time::Instant::now();
        let result = tokio::time::timeout(Duration::from_secs(20), Cache::redis(&url))
            .await
            .unwrap_or_else(|_| {
                panic!(
                    "Cache::redis did not return within 20 s against a closed port: the \
                     connect is unbounded again (gaps8 #43)"
                )
            });
        let elapsed = started.elapsed();

        let err = result
            .err()
            .expect("connecting to a closed port must be an error");
        let text = err.to_string();
        assert!(
            text.contains("Redis unreachable"),
            "the error should say Redis is unreachable: {text}"
        );
        assert!(
            text.contains(&format!("127.0.0.1:{port}")),
            "the error should name the server it could not reach: {text}"
        );
        assert!(
            !text.contains("s3cret"),
            "the password in the URL leaked into the error: {text}"
        );
        assert!(
            elapsed < Duration::from_secs(15),
            "an unreachable Redis took {elapsed:?} to fail; it should take a few seconds"
        );
    }

    // ── set / get round-trip ─────────────────────────────────────────────────

    #[tokio::test]
    async fn redis_set_get_string_round_trip() {
        let Some(url) = redis_url() else {
            eprintln!("REDIS_URL not set — skipping");
            return;
        };
        let cache = Cache::redis(&url).await.unwrap();
        let k = key("string_rt");

        cache.set(&k, "hello redis", None).await.unwrap();
        let v: Option<String> = cache.get(&k).await;
        assert_eq!(v.as_deref(), Some("hello redis"));

        // cleanup
        cache.delete(&k).await;
    }

    #[tokio::test]
    async fn redis_set_get_struct_round_trip() {
        let Some(url) = redis_url() else {
            eprintln!("REDIS_URL not set — skipping");
            return;
        };
        let cache = Cache::redis(&url).await.unwrap();
        let k = key("struct_rt");

        let page = Page {
            title: "Umbral Redis".into(),
            views: 42,
        };
        cache.set(&k, &page, None).await.unwrap();
        let back: Option<Page> = cache.get(&k).await;
        assert_eq!(back, Some(page));

        cache.delete(&k).await;
    }

    #[tokio::test]
    async fn redis_get_miss_returns_none() {
        let Some(url) = redis_url() else {
            eprintln!("REDIS_URL not set — skipping");
            return;
        };
        let cache = Cache::redis(&url).await.unwrap();
        let v: Option<String> = cache.get(&key("definitely_absent_xyzzy")).await;
        assert!(v.is_none());
    }

    // ── TTL expiry ───────────────────────────────────────────────────────────

    #[tokio::test]
    async fn redis_ttl_expires_the_entry() {
        let Some(url) = redis_url() else {
            eprintln!("REDIS_URL not set — skipping");
            return;
        };
        let cache = Cache::redis(&url).await.unwrap();
        let k = key("ttl_expire");

        // Set with a 1-second TTL (minimum Redis supports)
        cache
            .set(&k, "ephemeral", Some(Duration::from_secs(1)))
            .await
            .unwrap();

        let early: Option<String> = cache.get(&k).await;
        assert_eq!(
            early.as_deref(),
            Some("ephemeral"),
            "should be present before TTL"
        );

        tokio::time::sleep(Duration::from_millis(1200)).await;

        let late: Option<String> = cache.get(&k).await;
        assert!(late.is_none(), "should be absent after TTL; got {late:?}");
    }

    // ── delete ───────────────────────────────────────────────────────────────

    #[tokio::test]
    async fn redis_delete_evicts_the_key() {
        let Some(url) = redis_url() else {
            eprintln!("REDIS_URL not set — skipping");
            return;
        };
        let cache = Cache::redis(&url).await.unwrap();
        let k = key("delete_evict");

        cache.set(&k, "to-be-deleted", None).await.unwrap();
        assert!(cache.get::<String>(&k).await.is_some());

        cache.delete(&k).await;

        let after: Option<String> = cache.get(&k).await;
        assert!(after.is_none(), "key should be gone after delete");
    }

    // ── clear ────────────────────────────────────────────────────────────────

    #[tokio::test]
    async fn redis_clear_removes_all_keys_in_db() {
        let Some(url) = redis_url() else {
            eprintln!("REDIS_URL not set — skipping");
            return;
        };
        // Only run clear test when the URL explicitly targets DB 15 to
        // prevent accidentally flushing a shared database.
        if !url.ends_with("/15") {
            eprintln!("redis_clear test only runs against DB /15 — skipping");
            return;
        }

        // `clear()` deletes everything under the cache's key prefix. Every other
        // test in this file uses the default prefix, so clearing under it would
        // wipe their live keys mid-run (cargo runs tests in parallel) and fail
        // them at random. Own namespace = the clear is scoped to this test.
        let backend = RedisBackend::connect_with_prefix(&url, "umbral:cache-clear-test:")
            .await
            .unwrap();
        let cache = Cache::with_backend(std::sync::Arc::new(backend));

        cache.set(&key("clear_a"), "1", None).await.unwrap();
        cache.set(&key("clear_b"), "2", None).await.unwrap();

        cache.clear().await;

        assert!(cache.get::<String>(&key("clear_a")).await.is_none());
        assert!(cache.get::<String>(&key("clear_b")).await.is_none());
    }
}
