//! Long-running loop coverage for umbral-tasks (#TASK1490 follow-up):
//! the Apalis-backed [`run_worker`] / [`run_beat`] loops themselves —
//! graceful shutdown via the caller's `watch` channel, durable retries
//! through the loop (flaky handler eventually succeeds), and
//! `WorkerOptions::concurrency > 1` claiming N distinct rows in
//! parallel. The single-step semantics are pinned by `integration.rs` /
//! `reliability.rs`; this file pins the *loop*.
//!
//! Same boot shape as `concurrency_panic.rs`: one OnceCell-backed
//! tempfile sqlite pool, registered `TasksPlugin`.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
use tokio::sync::{Mutex, Notify, OnceCell};

use umbral_tasks::{
    _clear_handlers_for_tests, BeatOptions, EnqueueOptions, PeriodicSpec, STATUS_SUCCEEDED,
    Schedule, TaskRow, TaskState, TasksPlugin, WorkerOptions, enqueue, register_handler, run_beat,
    run_worker, sync_periodic_specs, task_status,
};

static BOOT: OnceCell<()> = OnceCell::const_new();

async fn boot() {
    BOOT.get_or_init(|| async {
        let settings = umbral::Settings::from_env().expect("figment defaults load");
        let tmp = tempfile::tempdir().expect("tempdir");
        let path = tmp.path().join("tasks_long_running.sqlite");
        std::mem::forget(tmp);
        let pool = SqlitePoolOptions::new()
            .max_connections(8)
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

/// Poll `task_status` until terminal or the bound elapses. Panics on
/// timeout so a stuck loop fails loud instead of hanging the suite.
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
            "task {id} did not reach a terminal state within {bound:?}"
        );
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
}

// =========================================================================
// 1. run_worker: graceful shutdown + durable retries through the loop
// =========================================================================

/// A flaky handler (fails twice, then succeeds) driven by the real
/// long-running loop: the ack layer must persist pending+backoff
/// between attempts and the fetcher must re-claim until success.
/// Flipping the `watch` must then stop the loop promptly.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn run_worker_drains_flaky_task_with_durable_retries_then_stops_on_shutdown() {
    let _guard = test_lock().await;
    boot().await;
    drain_queue().await;
    _clear_handlers_for_tests();

    static CALLS: OnceLock<AtomicUsize> = OnceLock::new();
    CALLS
        .get_or_init(|| AtomicUsize::new(0))
        .store(0, Ordering::SeqCst);
    register_handler("loop_flaky", |_payload: &str| async move {
        let n = CALLS.get().unwrap().fetch_add(1, Ordering::SeqCst) + 1;
        if n < 3 {
            Err(format!("flaky-{n}"))
        } else {
            Ok("loop-ok")
        }
    });

    let id = enqueue(
        "loop_flaky",
        serde_json::json!({}),
        EnqueueOptions {
            max_attempts: Some(5),
            ..Default::default()
        },
    )
    .await
    .expect("enqueue");

    let (tx, rx) = tokio::sync::watch::channel(false);
    let worker = tokio::spawn(async move {
        run_worker(WorkerOptions {
            poll_interval: Duration::from_millis(20),
            retry_backoff_base: Duration::from_millis(10),
            retry_backoff_max: Duration::from_millis(40),
            shutdown: rx,
            ..Default::default()
        })
        .await;
    });

    let st = wait_terminal(id, Duration::from_secs(10)).await;
    assert_eq!(st.state, TaskState::Success, "flaky task succeeds: {st:?}");
    assert_eq!(
        st.result.as_ref().and_then(|v| v.as_str()),
        Some("loop-ok"),
        "result backend carries the handler return"
    );
    assert!(
        st.attempts >= 3,
        "durable retries counted in the row: {}",
        st.attempts
    );
    assert_eq!(
        CALLS.get().unwrap().load(Ordering::SeqCst),
        3,
        "handler ran exactly until first success"
    );

    // Graceful shutdown: flipping the watch stops the loop.
    tx.send(true).expect("flip shutdown");
    tokio::time::timeout(Duration::from_secs(5), worker)
        .await
        .expect("worker stops on shutdown within 5s")
        .expect("worker task joined");
}

/// An already-flipped shutdown must make `run_worker` return
/// immediately without touching the queue.
#[tokio::test(flavor = "multi_thread")]
async fn run_worker_with_shutdown_already_set_returns_without_processing() {
    let _guard = test_lock().await;
    boot().await;
    drain_queue().await;
    _clear_handlers_for_tests();

    static RAN: OnceLock<AtomicBool> = OnceLock::new();
    RAN.get_or_init(|| AtomicBool::new(false))
        .store(false, Ordering::SeqCst);
    register_handler("never_runs", |_payload: &str| async move {
        RAN.get().unwrap().store(true, Ordering::SeqCst);
        Ok::<(), String>(())
    });
    let id = enqueue("never_runs", serde_json::json!({}), Default::default())
        .await
        .expect("enqueue");

    let (tx, rx) = tokio::sync::watch::channel(true);
    let _ = tx;
    tokio::time::timeout(
        Duration::from_secs(5),
        run_worker(WorkerOptions {
            poll_interval: Duration::from_millis(20),
            shutdown: rx,
            ..Default::default()
        }),
    )
    .await
    .expect("pre-shutdown worker returns immediately");

    assert!(
        !RAN.get().unwrap().load(Ordering::SeqCst),
        "handler must not run when shutdown is already set"
    );
    assert_eq!(fetch(id).await.status, "pending", "row untouched");
}

// =========================================================================
// 2. concurrency > 1: N slots claim N distinct rows in parallel
// =========================================================================

/// With `concurrency = 4`, four slow handlers must overlap: all four
/// start before any finishes (proven by a barrier the handlers wait on
/// — with concurrency 1 this test would deadlock/timeout), each row
/// claimed exactly once.
#[tokio::test(flavor = "multi_thread", worker_threads = 6)]
async fn concurrency_four_runs_four_handlers_in_parallel_exactly_once() {
    let _guard = test_lock().await;
    boot().await;
    drain_queue().await;
    _clear_handlers_for_tests();

    static STARTED: OnceLock<Arc<Notify>> = OnceLock::new();
    static RELEASE: OnceLock<Arc<Notify>> = OnceLock::new();
    static IN_FLIGHT: OnceLock<AtomicUsize> = OnceLock::new();
    static MAX_IN_FLIGHT: OnceLock<AtomicUsize> = OnceLock::new();
    let started = STARTED.get_or_init(|| Arc::new(Notify::new())).clone();
    let release = RELEASE.get_or_init(|| Arc::new(Notify::new())).clone();
    IN_FLIGHT
        .get_or_init(|| AtomicUsize::new(0))
        .store(0, Ordering::SeqCst);
    MAX_IN_FLIGHT
        .get_or_init(|| AtomicUsize::new(0))
        .store(0, Ordering::SeqCst);

    register_handler("parallel_probe", |_payload: &str| async move {
        let now = IN_FLIGHT.get().unwrap().fetch_add(1, Ordering::SeqCst) + 1;
        MAX_IN_FLIGHT
            .get()
            .unwrap()
            .fetch_max(now, Ordering::SeqCst);
        STARTED.get().unwrap().notify_one();
        // Park until released: if the worker were serial (concurrency 1)
        // only one handler would ever be in flight and the test's wait
        // for 4 starts would time out.
        RELEASE.get().unwrap().notified().await;
        IN_FLIGHT.get().unwrap().fetch_sub(1, Ordering::SeqCst);
        Ok::<(), String>(())
    });

    let mut ids = Vec::new();
    for _ in 0..4 {
        ids.push(
            enqueue("parallel_probe", serde_json::json!({}), Default::default())
                .await
                .expect("enqueue"),
        );
    }

    let (tx, rx) = tokio::sync::watch::channel(false);
    let worker = tokio::spawn(async move {
        run_worker(WorkerOptions {
            poll_interval: Duration::from_millis(20),
            concurrency: 4,
            shutdown: rx,
            ..Default::default()
        })
        .await;
    });

    // All four handlers must be in flight simultaneously.
    let all_started = async {
        for _ in 0..4 {
            started.notified().await;
        }
    };
    tokio::time::timeout(Duration::from_secs(10), all_started)
        .await
        .expect("all 4 handlers in flight at once (concurrency=4)");

    assert_eq!(
        MAX_IN_FLIGHT.get().unwrap().load(Ordering::SeqCst),
        4,
        "peak in-flight handlers must be 4"
    );

    release.notify_waiters();
    for id in &ids {
        let st = wait_terminal(*id, Duration::from_secs(10)).await;
        assert_eq!(st.state, TaskState::Success, "task {id} succeeded");
        assert_eq!(st.attempts, 1, "task {id} claimed exactly once");
    }
    assert_eq!(fetch(ids[0]).await.status, STATUS_SUCCEEDED);

    tx.send(true).expect("flip shutdown");
    tokio::time::timeout(Duration::from_secs(5), worker)
        .await
        .expect("worker stops on shutdown")
        .expect("worker task joined");
}

// =========================================================================
// 3. run_beat: cron-driven loop fires due schedules, stops on shutdown
// =========================================================================

/// The long-running beat loop (apalis-cron paced) must fire a due
/// periodic schedule exactly once per `next_run` advance, and stop
/// promptly when the shutdown watch flips.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn run_beat_loop_fires_due_schedule_and_stops_on_shutdown() {
    let _guard = test_lock().await;
    boot().await;
    drain_queue().await;
    _clear_handlers_for_tests();

    register_handler("beat_probe", |_payload: &str| async move {
        Ok::<(), String>(())
    });

    // Insert the periodic row directly with a PAST `next_run` (the same
    // deterministic setup `beat.rs` uses): `sync_periodic_specs` would
    // set `next_run = now + interval`, i.e. not due.
    {
        let pool = umbral::db::pool();
        let now = chrono::Utc::now();
        let past = now - chrono::Duration::hours(1);
        sqlx::query(
            "INSERT INTO periodic_task \
             (name, task, payload, schedule, next_run, last_run, enabled, created_at, updated_at) \
             VALUES (?, ?, ?, ?, ?, NULL, ?, ?, ?)",
        )
        .bind("loop_beat_probe")
        .bind("beat_probe")
        .bind("{}")
        .bind(Schedule::every(Duration::from_secs(3600)).to_storage())
        .bind(past.to_rfc3339())
        .bind(true)
        .bind(now.to_rfc3339())
        .bind(now.to_rfc3339())
        .execute(&pool)
        .await
        .expect("insert due periodic row");
    }

    let (tx, rx) = tokio::sync::watch::channel(false);
    let beat = tokio::spawn(async move {
        run_beat(BeatOptions {
            poll_interval: Duration::from_millis(50),
            shutdown: rx,
        })
        .await;
    });

    // Wait for the beat to enqueue the due task.
    let pool = umbral::db::pool();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    loop {
        let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM task_row WHERE name = 'beat_probe'")
            .fetch_one(&pool)
            .await
            .expect("count beat enqueues");
        if n >= 1 {
            break;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "beat loop did not fire the due schedule within 10s"
        );
        tokio::time::sleep(Duration::from_millis(25)).await;
    }

    tx.send(true).expect("flip shutdown");
    tokio::time::timeout(Duration::from_secs(5), beat)
        .await
        .expect("beat stops on shutdown within 5s")
        .expect("beat task joined");
}
