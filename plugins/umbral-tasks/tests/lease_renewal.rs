//! gaps7 #81: verify that a live long-running task renews its `started_at`
//! lease while running so `reclaim_orphaned_tasks` never reclaims it and runs
//! it concurrently on a second worker.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
use tokio::sync::watch;

use umbral_tasks::{
    STATUS_SUCCEEDED, TaskRow, TasksPlugin, WorkerOptions, enqueue, reclaim_orphaned_tasks,
    register_handler, run_worker,
};

#[tokio::test]
async fn running_task_renews_lease_and_is_not_reclaimed_while_active() {
    let settings = umbral::Settings::from_env().expect("figment defaults");
    let tmp = tempfile::tempdir().expect("tempdir");
    let path = tmp.path().join("tasks_lease.sqlite");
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
        .expect("App::build");
    umbral::migrate::create_tables_for_tests()
        .await
        .expect("create tables");

    let runs = Arc::new(AtomicUsize::new(0));
    let runs_for_handler = runs.clone();
    register_handler("slow_lease_job", move |_payload: &str| {
        let runs = runs_for_handler.clone();
        async move {
            runs.fetch_add(1, Ordering::SeqCst);
            // Sleep well past the 180ms visibility_timeout while the worker
            // heartbeat renews `started_at` every 60ms.
            tokio::time::sleep(Duration::from_millis(450)).await;
            Ok(Some("done".to_string()))
        }
    });

    let task_id = enqueue(
        "slow_lease_job",
        &serde_json::json!({}),
        umbral_tasks::EnqueueOptions::default(),
    )
    .await
    .expect("enqueue");

    let (tx, rx) = watch::channel(false);
    let worker_handle = tokio::spawn(run_worker(WorkerOptions {
        poll_interval: Duration::from_millis(20),
        visibility_timeout: Duration::from_millis(180),
        task_timeout: Some(Duration::from_secs(5)),
        concurrency: 2,
        shutdown: rx,
        ..WorkerOptions::default()
    }));

    // Wait for the task to enter RUNNING, then repeatedly trigger orphan
    // reclaim while the handler is still sleeping past visibility_timeout.
    tokio::time::sleep(Duration::from_millis(260)).await;
    let reclaimed = reclaim_orphaned_tasks(Duration::from_millis(180))
        .await
        .expect("reclaim call");
    assert_eq!(
        reclaimed, 0,
        "a live running task with heartbeat renewal must NOT be reclaimed"
    );

    // Wait for completion.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        let row = TaskRow::objects()
            .filter(umbral_tasks::task_row::ID.eq(task_id))
            .first()
            .await
            .expect("query")
            .expect("row exists");
        if row.status == STATUS_SUCCEEDED {
            break;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "timed out waiting for task to succeed; status={}",
            row.status
        );
        tokio::time::sleep(Duration::from_millis(30)).await;
    }

    let _ = tx.send(true);
    let _ = tokio::time::timeout(Duration::from_secs(3), worker_handle).await;

    assert_eq!(
        runs.load(Ordering::SeqCst),
        1,
        "handler must have executed exactly once (no duplicate reclaim)"
    );
}
