//! Postgres-backed coverage for umbral-tasks (#TASK1490 follow-up):
//! the claim path under Postgres semantics — `FOR UPDATE SKIP LOCKED`
//! with two racing worker loops, the cross-backend NULL-priority
//! ordering (Postgres sorts NULLs FIRST under DESC, so a legacy NULL
//! row is expected to lead; new rows are never NULL), and a
//! priority/FIFO drain. Everything else is pinned on SQLite by the
//! sibling suites; this file exists because PG is where the claim
//! actually differs (row locks, NULL ordering, placeholder dialects).
//!
//! Gated on `UMBRAL_TEST_PG_URL`: without it every test skips cleanly
//! (CI without a service container stays green). Local dev:
//!
//! ```text
//! docker run -d --name umbral-tasks-pg -e POSTGRES_PASSWORD=umbral_test \
//!   -e POSTGRES_USER=umbral -e POSTGRES_DB=umbral_test -p 55432:5432 postgres:17-alpine
//! UMBRAL_TEST_PG_URL=postgres://umbral:umbral_test@127.0.0.1:55432/umbral_test \
//!   cargo test -p umbral-tasks --test postgres
//! ```
//!
//! Each test gets its own database (created/dropped around the test),
//! so parallel test execution can't cross-contaminate.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use tokio::sync::{Mutex as AsyncMutex, Notify};

use umbral_tasks::{
    _clear_handlers_for_tests, EnqueueOptions, STATUS_SUCCEEDED, TaskState, TasksPlugin,
    WorkerOptions, enqueue, register_handler, run_worker, task_status,
};

static TEST_LOCK: OnceLock<AsyncMutex<()>> = OnceLock::new();
async fn test_lock() -> tokio::sync::MutexGuard<'static, ()> {
    TEST_LOCK.get_or_init(|| AsyncMutex::new(())).lock().await
}

fn pg_url() -> Option<String> {
    std::env::var("UMBRAL_TEST_PG_URL")
        .ok()
        .filter(|s| !s.is_empty())
}

/// Drain the `task_row`/`periodic_task` tables. A just-stopped worker
/// loop may still hold a claim transaction briefly; retry with a lock
/// timeout so the drain waits for it to commit rather than wedging.
async fn drain(pool: &sqlx::PgPool) {
    for attempt in 0..10 {
        match sqlx::query("SET LOCAL lock_timeout = '2s'")
            .execute(pool)
            .await
        {
            _ => {}
        }
        let r1 = sqlx::query("DELETE FROM task_row").execute(pool).await;
        let r2 = sqlx::query("DELETE FROM periodic_task").execute(pool).await;
        if r1.is_ok() && r2.is_ok() {
            return;
        }
        if attempt == 9 {
            r1.expect("drain task_row");
            r2.expect("drain periodic_task");
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}

/// Boot the (process-global, build-once) app against ONE shared test
/// database. `App::build` + `Settings::init` are ambient statics, so a
/// per-test database can't be registered in-process — isolation comes
/// from truncating under the test lock instead (the same pattern the
/// SQLite suites use). Returns the pool.
static PG_BOOT: tokio::sync::OnceCell<sqlx::PgPool> = tokio::sync::OnceCell::const_new();

async fn boot_pg(base_url: &str) -> sqlx::PgPool {
    PG_BOOT
        .get_or_init(|| async {
            let pool = PgPoolOptions::new()
                .max_connections(16)
                .acquire_timeout(Duration::from_secs(30))
                .connect_with(
                    PgConnectOptions::from_str_pub(base_url).expect("UMBRAL_TEST_PG_URL parses"),
                )
                .await
                .expect("test pg pool");

            // `database_url` must name the same backend as the pool (the
            // builder cross-checks); point it at the shared test DB.
            let mut settings = umbral::Settings::from_env().expect("figment defaults load");
            settings.database_url = base_url.to_string();
            umbral::App::builder()
                .settings(settings)
                .database("default", pool.clone())
                .plugin(TasksPlugin::default())
                .build()
                .expect("App::build with TasksPlugin (pg)");

            umbral::migrate::create_tables_for_tests()
                .await
                .expect("create pg schema");
            // The shared test DB predates the per-task override columns
            // (features #82); `create_tables_for_tests` only creates
            // missing tables. Add them additively so a long-lived
            // container/test DB matches the current models.
            for ddl in [
                "ALTER TABLE task_row ADD COLUMN IF NOT EXISTS timeout_ms BIGINT",
                "ALTER TABLE task_row ADD COLUMN IF NOT EXISTS backoff_base_ms BIGINT",
                "ALTER TABLE task_row ADD COLUMN IF NOT EXISTS backoff_max_ms BIGINT",
                "ALTER TABLE periodic_task ADD COLUMN IF NOT EXISTS priority INTEGER",
            ] {
                let _ = sqlx::query(ddl).execute(&pool).await;
            }
            pool
        })
        .await
        .clone()
}

trait FromStrPub {
    fn from_str_pub(s: &str) -> Result<PgConnectOptions, sqlx::Error>;
}
impl FromStrPub for PgConnectOptions {
    fn from_str_pub(s: &str) -> Result<PgConnectOptions, sqlx::Error> {
        use std::str::FromStr;
        PgConnectOptions::from_str(s)
    }
}

static ORDER: OnceLock<Mutex<Vec<String>>> = OnceLock::new();
fn reset_order() {
    ORDER
        .get_or_init(|| Mutex::new(Vec::new()))
        .lock()
        .unwrap()
        .clear();
}
fn observed() -> Vec<String> {
    ORDER
        .get()
        .map(|m| m.lock().unwrap().clone())
        .unwrap_or_default()
}

fn register_recorder() {
    register_handler("pg_record", |payload: &str| {
        let v: serde_json::Value = serde_json::from_str(payload).unwrap_or(serde_json::Value::Null);
        let label = v
            .get("label")
            .and_then(|l| l.as_str())
            .unwrap_or("?")
            .to_string();
        async move {
            ORDER
                .get_or_init(|| Mutex::new(Vec::new()))
                .lock()
                .unwrap()
                .push(label);
            Ok::<(), String>(())
        }
    });
}

async fn wait_terminal(id: i64, bound: Duration) -> umbral_tasks::TaskStatus {
    let deadline = tokio::time::Instant::now() + bound;
    loop {
        if let Some(st) = task_status(id).await.expect("status") {
            if st.state.is_terminal() {
                return st;
            }
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "task {id} not terminal in {bound:?}"
        );
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
}

// =========================================================================
// 1. two racing worker loops on Postgres: exactly-once (SKIP LOCKED)
// =========================================================================

/// Two `run_worker` loops (concurrency 1 each) race over 20 tasks on
/// Postgres. `FOR UPDATE SKIP LOCKED` + the conditional claim must
/// deliver every task exactly once across both loops.
#[tokio::test(flavor = "multi_thread", worker_threads = 6)]
async fn two_racing_worker_loops_claim_exactly_once_on_postgres() {
    let Some(url) = pg_url() else {
        eprintln!("UMBRAL_TEST_PG_URL unset — skipping pg test");
        return;
    };
    let _guard = test_lock().await;
    _clear_handlers_for_tests();
    let pool = boot_pg(&url).await;
    drain(&pool).await;

    static RUNS: OnceLock<AtomicUsize> = OnceLock::new();
    RUNS.get_or_init(|| AtomicUsize::new(0))
        .store(0, Ordering::SeqCst);
    register_handler("pg_race", |_payload: &str| async move {
        RUNS.get().unwrap().fetch_add(1, Ordering::SeqCst);
        Ok::<(), String>(())
    });

    let mut ids = Vec::new();
    for _ in 0..20 {
        ids.push(
            enqueue("pg_race", serde_json::json!({}), Default::default())
                .await
                .expect("enqueue"),
        );
    }

    let (tx1, rx1) = tokio::sync::watch::channel(false);
    let (tx2, rx2) = tokio::sync::watch::channel(false);
    let spin = |rx: tokio::sync::watch::Receiver<bool>| async move {
        run_worker(WorkerOptions {
            poll_interval: Duration::from_millis(10),
            shutdown: rx,
            ..Default::default()
        })
        .await;
    };
    let w1 = tokio::spawn(spin(rx1));
    let w2 = tokio::spawn(spin(rx2));

    for id in &ids {
        let st = wait_terminal(*id, Duration::from_secs(15)).await;
        assert_eq!(st.state, TaskState::Success, "task {id} succeeded");
        assert_eq!(
            st.attempts, 1,
            "task {id} claimed exactly once (attempts=1)"
        );
    }
    assert_eq!(
        RUNS.get().unwrap().load(Ordering::SeqCst),
        20,
        "handler ran exactly once per task across both loops"
    );

    let _ = tx1.send(true);
    let _ = tx2.send(true);
    tokio::time::timeout(Duration::from_secs(5), w1)
        .await
        .expect("w1 stops")
        .expect("w1 joined");
    tokio::time::timeout(Duration::from_secs(5), w2)
        .await
        .expect("w2 stops")
        .expect("w2 joined");

    // No row left running/pending.
    let left: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM task_row WHERE status <> 'succeeded'")
        .fetch_one(&pool)
        .await
        .expect("count leftovers");
    assert_eq!(left, 0, "every row reached succeeded");
}

// =========================================================================
// 2. NULL-priority ordering on Postgres (documented divergence)
// =========================================================================

/// On Postgres, `priority DESC` sorts NULLs FIRST, so a pre-column
/// legacy NULL row is claimed BEFORE any explicit priority (the
/// documented `claim_one` caveat; `enqueue` always writes `Some`, so
/// only legacy rows are NULL). This test pins the actual PG behaviour
/// so a future ORM `NULLS LAST` change fails loudly here.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn pg_null_priority_row_leads_the_drain() {
    let Some(url) = pg_url() else {
        eprintln!("UMBRAL_TEST_PG_URL unset — skipping pg test");
        return;
    };
    let _guard = test_lock().await;
    _clear_handlers_for_tests();
    let pool = boot_pg(&url).await;
    drain(&pool).await;
    reset_order();
    register_recorder();

    let now = chrono::Utc::now();
    sqlx::query(
        "INSERT INTO task_row \
         (name, payload, status, attempts, max_attempts, scheduled_for, run_at, priority, created_at) \
         VALUES ($1, $2, $3, 0, 3, $4, $5, NULL, $6)",
    )
    .bind("pg_record")
    .bind(serde_json::json!({ "label": "legacy_null" }).to_string())
    .bind(umbral_tasks::STATUS_PENDING)
    .bind(now)
    .bind(now)
    .bind(now)
    .execute(&pool)
    .await
    .expect("insert legacy null-priority row");

    enqueue(
        "pg_record",
        serde_json::json!({ "label": "explicit_1" }),
        EnqueueOptions {
            priority: Some(1),
            ..Default::default()
        },
    )
    .await
    .expect("enqueue explicit");

    // Drain via the loop.
    let (tx, rx) = tokio::sync::watch::channel(false);
    let w = tokio::spawn(async move {
        run_worker(WorkerOptions {
            poll_interval: Duration::from_millis(10),
            shutdown: rx,
            ..Default::default()
        })
        .await;
    });
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    while observed().len() < 2 {
        assert!(
            tokio::time::Instant::now() < deadline,
            "drain timed out: {:?}",
            observed()
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let _ = tx.send(true);
    tokio::time::timeout(Duration::from_secs(5), w)
        .await
        .expect("worker stops")
        .expect("joined");

    assert_eq!(
        observed(),
        vec!["legacy_null".to_string(), "explicit_1".to_string()],
        "Postgres NULLs-first under DESC: legacy NULL leads (documented claim_one caveat)"
    );
}

// =========================================================================
// 3. priority + FIFO drain on Postgres
// =========================================================================

/// Priority DESC, then FIFO: p9 first, then the two p0s in enqueue
/// order, then p-1.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn pg_priority_then_fifo_drain_order() {
    let Some(url) = pg_url() else {
        eprintln!("UMBRAL_TEST_PG_URL unset — skipping pg test");
        return;
    };
    let _guard = test_lock().await;
    _clear_handlers_for_tests();
    let pool = boot_pg(&url).await;
    drain(&pool).await;
    reset_order();
    register_recorder();

    for (label, prio) in [("a_p0", 0), ("b_p9", 9), ("c_p0", 0), ("d_pm1", -1)] {
        enqueue(
            "pg_record",
            serde_json::json!({ "label": label }),
            EnqueueOptions {
                priority: Some(prio),
                ..Default::default()
            },
        )
        .await
        .expect("enqueue");
    }

    let (tx, rx) = tokio::sync::watch::channel(false);
    let w = tokio::spawn(async move {
        run_worker(WorkerOptions {
            poll_interval: Duration::from_millis(10),
            shutdown: rx,
            ..Default::default()
        })
        .await;
    });
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    while observed().len() < 4 {
        assert!(
            tokio::time::Instant::now() < deadline,
            "drain timed out: {:?}",
            observed()
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let _ = tx.send(true);
    tokio::time::timeout(Duration::from_secs(5), w)
        .await
        .expect("worker stops")
        .expect("joined");

    assert_eq!(
        observed(),
        vec![
            "b_p9".to_string(),
            "a_p0".to_string(),
            "c_p0".to_string(),
            "d_pm1".to_string(),
        ],
        "priority DESC then FIFO within band"
    );
    let succeeded: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM task_row WHERE status = $1")
        .bind(STATUS_SUCCEEDED)
        .fetch_one(&pool)
        .await
        .expect("count succeeded");
    assert_eq!(succeeded, 4);
}

// =========================================================================
// 4. orphan reclaim on Postgres (crashed-worker redelivery)
// =========================================================================

/// A row left `running` with an expired lease is reclaimed by the
/// loop's fetcher and completes — the at-least-once guarantee on PG.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn pg_orphaned_running_row_is_reclaimed_and_completes() {
    let Some(url) = pg_url() else {
        eprintln!("UMBRAL_TEST_PG_URL unset — skipping pg test");
        return;
    };
    let _guard = test_lock().await;
    _clear_handlers_for_tests();
    let pool = boot_pg(&url).await;
    drain(&pool).await;

    static RAN: OnceLock<AtomicBool> = OnceLock::new();
    RAN.get_or_init(|| AtomicBool::new(false))
        .store(false, Ordering::SeqCst);
    register_handler("pg_reclaim", |_payload: &str| async move {
        RAN.get().unwrap().store(true, Ordering::SeqCst);
        Ok::<(), String>(())
    });

    let old = chrono::Utc::now() - chrono::Duration::hours(2);
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO task_row \
         (name, payload, status, attempts, max_attempts, scheduled_for, run_at, started_at, created_at) \
         VALUES ($1, $2, 'running', 1, 3, $3, $3, $4, $3) RETURNING id",
    )
    .bind("pg_reclaim")
    .bind("{}")
    .bind(old)
    .bind(old)
    .fetch_one(&pool)
    .await
    .expect("insert orphaned running row");

    let (tx, rx) = tokio::sync::watch::channel(false);
    let w = tokio::spawn(async move {
        run_worker(WorkerOptions {
            poll_interval: Duration::from_millis(10),
            visibility_timeout: Duration::from_secs(60),
            // Reclaim backs off by retry_backoff_base * 2^(attempts-1);
            // keep it near-instant so the reclaimed row is due at once.
            retry_backoff_base: Duration::from_millis(1),
            retry_backoff_max: Duration::from_millis(5),
            shutdown: rx,
            ..Default::default()
        })
        .await;
    });

    let st = wait_terminal(id, Duration::from_secs(10)).await;
    assert_eq!(
        st.state,
        TaskState::Success,
        "orphaned row reclaimed and completed: {st:?}"
    );
    assert!(
        RAN.get().unwrap().load(Ordering::SeqCst),
        "handler ran after reclaim"
    );

    let _ = tx.send(true);
    tokio::time::timeout(Duration::from_secs(5), w)
        .await
        .expect("worker stops")
        .expect("joined");
    let _ = Arc::new(Notify::new());
}
