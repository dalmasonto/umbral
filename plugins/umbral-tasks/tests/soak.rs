//! Soak coverage for umbral-tasks (#TASK1490 follow-up): enqueue a
//! batch of tasks, drain through the long-running loop, and assert
//! exactly-once delivery in FIFO order within the priority band —
//! the volume shape that flushes out claim-index / contention
//! regressions the small tests can't see.
//!
//! Scales via `UMBRAL_TASKS_SOAK_N` (default 200). Deliberately kept
//! fast (in-memory-fast handler, short poll) so it can run in the
//! default suite; raise N locally for a heavier soak.

use std::sync::{Mutex as StdMutex, OnceLock};
use std::time::Duration;

use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
use tokio::sync::{Mutex, OnceCell};

use umbral_tasks::{
    _clear_handlers_for_tests, EnqueueOptions, STATUS_SUCCEEDED, TaskRow, TasksPlugin,
    WorkerOptions, enqueue, register_handler, run_worker,
};

static BOOT: OnceCell<()> = OnceCell::const_new();

async fn boot() {
    BOOT.get_or_init(|| async {
        let settings = umbral::Settings::from_env().expect("figment defaults load");
        let tmp = tempfile::tempdir().expect("tempdir");
        let path = tmp.path().join("tasks_soak.sqlite");
        std::mem::forget(tmp);
        let pool = SqlitePoolOptions::new()
            .max_connections(8)
            .connect_with(
                SqliteConnectOptions::new()
                    .busy_timeout(Duration::from_secs(10))
                    .filename(&path)
                    .create_if_missing(true),
            )
            .await
            .expect("sqlite tempfile pool");

        umbral::App::builder()
            .settings(settings)
            .database("default", pool)
            .plugin(TasksPlugin::default())
            .build()
            .expect("App::build with TasksPlugin");

        umbral::migrate::create_tables_for_tests()
            .await
            .expect("create the test schema");
    })
    .await;
}

async fn drain_queue() {
    let pool = umbral::db::pool();
    sqlx::query("DELETE FROM task_row")
        .execute(&pool)
        .await
        .expect("drain task_row");
}

static TEST_LOCK: OnceLock<Mutex<()>> = OnceLock::new();
async fn test_lock() -> tokio::sync::MutexGuard<'static, ()> {
    TEST_LOCK.get_or_init(|| Mutex::new(())).lock().await
}

fn soak_n() -> usize {
    std::env::var("UMBRAL_TASKS_SOAK_N")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(200)
}

static ORDER: OnceLock<StdMutex<Vec<i64>>> = OnceLock::new();
fn reset_order() {
    ORDER
        .get_or_init(|| StdMutex::new(Vec::new()))
        .lock()
        .unwrap()
        .clear();
}
fn observed() -> Vec<i64> {
    ORDER
        .get()
        .map(|m| m.lock().unwrap().clone())
        .unwrap_or_default()
}

/// Enqueue N tasks through the loop and assert: all succeed, each
/// claimed exactly once, and (concurrency 1) strict FIFO delivery.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn soak_drains_n_tasks_exactly_once_in_fifo_order() {
    let _guard = test_lock().await;
    boot().await;
    drain_queue().await;
    _clear_handlers_for_tests();
    reset_order();

    register_handler("soak_probe", |payload: &str| {
        let v: serde_json::Value = serde_json::from_str(payload).unwrap_or(serde_json::Value::Null);
        let n = v.get("n").and_then(|x| x.as_i64()).unwrap_or(-1);
        async move {
            ORDER
                .get_or_init(|| StdMutex::new(Vec::new()))
                .lock()
                .unwrap()
                .push(n);
            Ok::<(), String>(())
        }
    });

    let n = soak_n();
    let mut ids = Vec::with_capacity(n);
    for i in 0..n {
        ids.push(
            enqueue(
                "soak_probe",
                serde_json::json!({ "n": i as i64 }),
                EnqueueOptions::default(),
            )
            .await
            .expect("enqueue soak"),
        );
    }

    let (tx, rx) = tokio::sync::watch::channel(false);
    let worker = tokio::spawn(async move {
        run_worker(WorkerOptions {
            poll_interval: Duration::from_millis(5),
            shutdown: rx,
            ..Default::default()
        })
        .await;
    });

    // Wait until every row is succeeded (bounded; scale-aware).
    let bound = Duration::from_secs(10 + (n as u64 / 50));
    let deadline = tokio::time::Instant::now() + bound;
    loop {
        let done: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM task_row WHERE status = 'succeeded'")
                .fetch_one(&umbral::db::pool())
                .await
                .expect("count succeeded");
        if done as usize >= n {
            break;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "soak drain timed out after {done}/{n} in {bound:?}"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }

    let _ = tx.send(true);
    tokio::time::timeout(Duration::from_secs(5), worker)
        .await
        .expect("worker stops")
        .expect("worker joined");

    // Exactly-once + FIFO (concurrency 1 ⇒ claim order == delivery order).
    let seen = observed();
    assert_eq!(seen.len(), n, "every task delivered exactly once");
    let expected_order: Vec<i64> = (0..n as i64).collect();
    assert_eq!(
        seen, expected_order,
        "FIFO within the default priority band"
    );

    let rows: Vec<TaskRow> = sqlx::query_as("SELECT * FROM task_row ORDER BY id")
        .fetch_all(&umbral::db::pool())
        .await
        .expect("fetch rows");
    assert_eq!(rows.len(), n);
    for r in &rows {
        assert_eq!(r.status, STATUS_SUCCEEDED, "row {} succeeded", r.id);
        assert_eq!(r.attempts, 1, "row {} claimed exactly once", r.id);
    }
}
