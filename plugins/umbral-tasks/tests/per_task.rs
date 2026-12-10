//! Per-task override coverage for umbral-tasks (features.md #82):
//! persisted `timeout_ms` / `backoff_base_ms` / `backoff_max_ms` on
//! `TaskRow` and `PeriodicTask.priority`.
//!
//! 1. **per-task timeout wins** — a task enqueued with a 50ms timeout
//!    against a worker-level 5-minute timeout is timed out at ~50ms
//!    (and a task with NO override inherits the worker timeout).
//! 2. **per-task backoff wins** — a retriable failure backs off by the
//!    row's override, not the worker-level base.
//! 3. **periodic priority rides the fire** — a `PeriodicSpec` with
//!    `priority: Some(7)` enqueues its task at priority 7.
//! 4. **NULL inherits** — legacy rows (NULL overrides) behave exactly
//!    as before (worker-level knobs).
//!
//! Same boot shape as `reliability.rs`: one OnceCell-backed tempfile
//! sqlite pool, registered `TasksPlugin`, schema via
//! `create_tables_for_tests`.

use std::sync::OnceLock;
use std::time::Duration;

use chrono::Utc;
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
use tokio::sync::{Mutex, OnceCell};

use umbral_tasks::{
    _clear_handlers_for_tests, EnqueueOptions, PeriodicSpec, RetryPolicy, STATUS_FAILED,
    STATUS_PENDING, STATUS_SUCCEEDED, Schedule, TaskRow, TasksPlugin, enqueue, fire_due_periodic,
    register_handler, run_worker_once_with, sync_periodic_specs,
};

static BOOT: OnceCell<()> = OnceCell::const_new();

async fn boot() {
    BOOT.get_or_init(|| async {
        let settings = umbral::Settings::from_env().expect("figment defaults load");
        let tmp = tempfile::tempdir().expect("tempdir");
        let path = tmp.path().join("tasks_per_task.sqlite");
        std::mem::forget(tmp);
        let pool = SqlitePoolOptions::new()
            .max_connections(5)
            .connect_with(
                SqliteConnectOptions::new()
                    .busy_timeout(Duration::from_secs(5))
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

async fn fetch(id: i64) -> TaskRow {
    let pool = umbral::db::pool();
    sqlx::query_as::<_, TaskRow>("SELECT * FROM task_row WHERE id = ?")
        .bind(id)
        .fetch_one(&pool)
        .await
        .expect("fetch row")
}

async fn drain_queue() {
    let pool = umbral::db::pool();
    sqlx::query("DELETE FROM task_row")
        .execute(&pool)
        .await
        .expect("drain task_row");
    sqlx::query("DELETE FROM periodic_task")
        .execute(&pool)
        .await
        .expect("drain periodic_task");
}

static TEST_LOCK: OnceLock<Mutex<()>> = OnceLock::new();
async fn test_lock() -> tokio::sync::MutexGuard<'static, ()> {
    TEST_LOCK.get_or_init(|| Mutex::new(())).lock().await
}

// =========================================================================
// 1. per-task timeout wins over the worker-level timeout
// =========================================================================

/// A 500ms handler with `EnqueueOptions::timeout = 50ms` against a
/// worker-level policy of **no timeout** must still time out at ~50ms
/// and record the failure — the row override, not the worker knob,
/// governs. (`run_worker_once_with` is single-attempt, so
/// max_attempts=1 makes it terminal.)
#[tokio::test(flavor = "multi_thread")]
async fn per_task_timeout_override_is_enforced() {
    let _guard = test_lock().await;
    boot().await;
    drain_queue().await;
    _clear_handlers_for_tests();

    register_handler("pt_slow", |_payload: &str| async move {
        tokio::time::sleep(Duration::from_millis(500)).await;
        Ok::<(), String>(())
    });

    let id = enqueue(
        "pt_slow",
        serde_json::json!({}),
        EnqueueOptions {
            max_attempts: Some(1),
            timeout: Some(Duration::from_millis(50)),
            ..Default::default()
        },
    )
    .await
    .expect("enqueue");

    // The override is persisted on the row.
    let row = fetch(id).await;
    assert_eq!(row.timeout_ms, Some(50), "timeout persisted as ms");

    // Worker-level policy: NO timeout, zero backoff base so nothing masks it.
    let policy = RetryPolicy {
        backoff_base: Duration::from_secs(0),
        backoff_max: Duration::from_secs(0),
        task_timeout: None,
    };
    let started = tokio::time::Instant::now();
    let processed = tokio::time::timeout(Duration::from_secs(2), run_worker_once_with(policy))
        .await
        .expect("step must not hang past the per-task timeout")
        .expect("worker step");
    assert!(processed);
    assert!(
        started.elapsed() < Duration::from_millis(400),
        "per-task 50ms timeout must fire well before the 500ms handler"
    );

    let row = fetch(id).await;
    assert_eq!(
        row.status, STATUS_FAILED,
        "timed-out task is terminal at max_attempts=1"
    );
    assert_eq!(row.attempts, 1);
    let err = row.error.expect("timeout recorded");
    assert!(
        err.contains("timed out"),
        "error explains the timeout: {err:?}"
    );
}

/// Inverse: a task with NO per-task override inherits the worker-level
/// timeout (here: none) and runs to completion.
#[tokio::test(flavor = "multi_thread")]
async fn task_without_override_inherits_worker_timeout() {
    let _guard = test_lock().await;
    boot().await;
    drain_queue().await;
    _clear_handlers_for_tests();

    register_handler("pt_slow2", |_payload: &str| async move {
        tokio::time::sleep(Duration::from_millis(120)).await;
        Ok::<(), String>(())
    });

    let id = enqueue("pt_slow2", serde_json::json!({}), Default::default())
        .await
        .expect("enqueue");
    assert_eq!(fetch(id).await.timeout_ms, None, "no override persisted");

    let policy = RetryPolicy {
        backoff_base: Duration::from_secs(0),
        backoff_max: Duration::from_secs(0),
        task_timeout: None,
    };
    let processed = run_worker_once_with(policy).await.expect("worker step");
    assert!(processed);
    assert_eq!(
        fetch(id).await.status,
        STATUS_SUCCEEDED,
        "ran to completion, no timeout"
    );
}

// =========================================================================
// 2. per-task backoff base wins over the worker-level base
// =========================================================================

/// A retriable failure with `backoff_base = 30s` on the row (worker
/// base 0s) must push `run_at` ~30s out — proving the ack layer uses
/// the row override, not the worker default.
#[tokio::test(flavor = "multi_thread")]
async fn per_task_backoff_override_governs_retry_delay() {
    let _guard = test_lock().await;
    boot().await;
    drain_queue().await;
    _clear_handlers_for_tests();

    register_handler("pt_fail", |_payload: &str| async move {
        Err::<(), String>("always fails".to_string())
    });

    let id = enqueue(
        "pt_fail",
        serde_json::json!({}),
        EnqueueOptions {
            max_attempts: Some(3),
            backoff_base: Some(Duration::from_secs(30)),
            backoff_max: Some(Duration::from_secs(3600)),
            ..Default::default()
        },
    )
    .await
    .expect("enqueue");

    let row = fetch(id).await;
    assert_eq!(row.backoff_base_ms, Some(30_000));
    assert_eq!(row.backoff_max_ms, Some(3_600_000));

    // Worker policy: ZERO backoff — if the override didn't govern,
    // run_at would stay ~now.
    let policy = RetryPolicy {
        backoff_base: Duration::from_secs(0),
        backoff_max: Duration::from_secs(0),
        task_timeout: None,
    };
    let before = Utc::now();
    let processed = run_worker_once_with(policy).await.expect("worker step");
    assert!(processed);

    let row = fetch(id).await;
    assert_eq!(row.status, STATUS_PENDING, "retriable failure re-queues");
    assert_eq!(row.attempts, 1);
    let delay = (row.run_at.expect("run_at set") - before).num_seconds();
    assert!(
        (25..=40).contains(&delay),
        "retry must back off ~30s per the row override, got {delay}s"
    );
}

// =========================================================================
// 3. periodic priority rides the fire
// =========================================================================

/// A schedule synced with `priority: Some(7)` fires its task at
/// priority 7, and re-syncing with a different priority updates the
/// stored column.
#[tokio::test(flavor = "multi_thread")]
async fn periodic_priority_is_carried_onto_fired_tasks() {
    let _guard = test_lock().await;
    boot().await;
    drain_queue().await;
    _clear_handlers_for_tests();

    register_handler(
        "pt_fire",
        |_payload: &str| async move { Ok::<(), String>(()) },
    );

    let spec = PeriodicSpec {
        name: "pt_prio_schedule".to_string(),
        schedule: Schedule::every(Duration::from_secs(3600)),
        task: "pt_fire".to_string(),
        payload: "{}".to_string(),
        priority: Some(7),
    };
    sync_periodic_specs(std::slice::from_ref(&spec))
        .await
        .expect("sync");

    // Force the schedule due, then fire.
    let pool = umbral::db::pool();
    let past = Utc::now() - chrono::Duration::hours(1);
    sqlx::query("UPDATE periodic_task SET next_run = ? WHERE name = 'pt_prio_schedule'")
        .bind(past.to_rfc3339())
        .execute(&pool)
        .await
        .expect("force due");

    let fired = fire_due_periodic().await.expect("fire due");
    assert_eq!(fired, 1, "exactly one fire");

    let row: TaskRow = sqlx::query_as("SELECT * FROM task_row WHERE name = 'pt_fire'")
        .fetch_one(&pool)
        .await
        .expect("fired row");
    assert_eq!(
        row.priority,
        Some(7),
        "fired task carries the schedule priority"
    );

    // Re-sync with a different priority: upsert updates the column.
    let spec2 = PeriodicSpec {
        priority: Some(-2),
        ..spec.clone()
    };
    sync_periodic_specs(std::slice::from_ref(&spec2))
        .await
        .expect("re-sync");
    let stored: Option<i32> =
        sqlx::query_scalar("SELECT priority FROM periodic_task WHERE name = 'pt_prio_schedule'")
            .fetch_one(&pool)
            .await
            .expect("fetch priority");
    assert_eq!(stored, Some(-2), "re-sync updates stored priority");
}
