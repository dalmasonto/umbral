//! Two-process claim coverage for umbral-tasks (#TASK1490 follow-up):
//! spawn TWO real `tasks-worker` processes (the `two_proc_worker`
//! fixture binary in `tests/support/two_proc_worker/`, built on first
//! use) against ONE shared SQLite file and assert every enqueued task
//! is delivered **exactly once** across both processes — the real
//! multi-machine deployment shape, which the in-process race test in
//! `concurrency_panic.rs` only approximates.
//!
//! The fixture is a standalone cargo project (its own `[workspace]`)
//! so it doesn't pollute the plugin's test graph; this test builds it
//! once (cached in `target/`) and locates the binary next to the
//! current test exe's `deps/` output via cargo metadata-less probing:
//! `CARGO_TARGET_DIR` → workspace `target/` → fixture-local `target/`.
//!
//! Env knobs: `UMBRAL_TWO_PROCESS_SKIP=1` skips (slow first build).

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::{Command as StdCommand, Stdio};
use std::time::Duration;

use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
use tokio::process::Command;
use tokio::sync::OnceCell;

use umbral_tasks::{STATUS_SUCCEEDED, TaskRow, TasksPlugin, enqueue};

static BOOT: OnceCell<()> = OnceCell::const_new();

static DB_PATH: OnceCell<String> = OnceCell::const_new();

async fn boot() {
    BOOT.get_or_init(|| async {
        let settings = umbral::Settings::from_env().expect("figment defaults load");
        let tmp = tempfile::tempdir().expect("tempdir");
        let path = tmp.path().join("tasks_two_process.sqlite");
        std::mem::forget(tmp);
        let _ = DB_PATH.set(path.to_string_lossy().into_owned());
        let pool = SqlitePoolOptions::new()
            .max_connections(5)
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

/// Build (once) and locate the `two_proc_worker` fixture binary.
async fn worker_binary() -> PathBuf {
    let fixture_manifest = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/support/two_proc_worker/Cargo.toml");
    let out = StdCommand::new(env!("CARGO"))
        .args(["build", "--manifest-path"])
        .arg(&fixture_manifest)
        .output()
        .expect("cargo build fixture");
    assert!(
        out.status.success(),
        "fixture build failed:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    build_artifact(&fixture_manifest, "two_proc_worker")
}

/// Find a built artifact: try the fixture's own `target/`, then
/// `$CARGO_TARGET_DIR`, then the workspace `target/`.
fn build_artifact(manifest: &Path, name: &str) -> PathBuf {
    let fixture_dir = manifest.parent().expect("fixture dir");
    let mut candidates = vec![fixture_dir.join("target/debug").join(name)];
    if let Ok(dir) = std::env::var("CARGO_TARGET_DIR") {
        candidates.push(PathBuf::from(dir).join("debug").join(name));
    }
    // Workspace target: walk up from the manifest looking for `target/`.
    let mut dir = Some(fixture_dir.as_os_str().to_str().unwrap_or(""));
    while let Some(d) = dir {
        let p = Path::new(d);
        candidates.push(p.join("target/debug").join(name));
        dir = p.parent().and_then(|p| p.to_str()).map(|s| {
            // leak-free enough for a test helper
            Box::leak(s.to_string().into_boxed_str()) as &str
        });
        if Path::new(d).join("Cargo.toml").exists()
            && std::fs::read_to_string(Path::new(d).join("Cargo.toml"))
                .map(|c| c.contains("[workspace]"))
                .unwrap_or(false)
        {
            break;
        }
    }
    candidates
        .into_iter()
        .find(|p| p.exists())
        .expect("two_proc_worker binary not found after build")
}

/// Two real worker processes race over one shared queue: every task
/// must be delivered exactly once, and every row ends `succeeded`.
#[tokio::test(flavor = "multi_thread")]
async fn two_worker_processes_deliver_exactly_once() {
    if std::env::var("UMBRAL_TWO_PROCESS_SKIP").is_ok() {
        eprintln!("UMBRAL_TWO_PROCESS_SKIP set — skipping two-process test");
        return;
    }
    boot().await;
    drain_queue().await;

    let bin = worker_binary().await;

    let tmp = tempfile::tempdir().expect("tempdir");
    let log = tmp.path().join("deliveries.log");
    // The fixture processes open the SAME sqlite file the parent uses
    // (captured in boot()).
    let db_file = DB_PATH.get().expect("db path captured at boot").clone();

    const N: usize = 12;
    let mut expected = HashSet::new();
    for i in 0..N {
        let label = format!("task-{i}");
        expected.insert(label.clone());
        enqueue(
            "two_proc_probe",
            serde_json::json!({ "label": label }),
            umbral_tasks::EnqueueOptions::default(),
        )
        .await
        .expect("enqueue");
    }

    let spawn_worker = |bin: &Path, db_file: &str, log: &Path| {
        Command::new(bin)
            .arg("tasks-worker")
            .arg("--once")
            .env("UMBRAL_TWO_PROCESS_DB", db_file)
            .env("UMBRAL_TWO_PROCESS_LOG", log)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn tasks-worker")
    };

    // Alternate `--once` invocations from both "processes" (spawned
    // concurrently each round so claims interleave) until the queue
    // is drained.
    let mut rounds = 0;
    loop {
        rounds += 1;
        assert!(rounds < 64, "queue never drained");
        let mut a = spawn_worker(&bin, &db_file, &log);
        let mut b = spawn_worker(&bin, &db_file, &log);
        let (ra, rb) = tokio::join!(a.wait(), b.wait());
        assert!(ra.expect("wait a").success(), "worker A --once failed");
        assert!(rb.expect("wait b").success(), "worker B --once failed");
        let pending: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM task_row WHERE status = 'pending'")
                .fetch_one(&umbral::db::pool())
                .await
                .expect("count pending");
        if pending == 0 {
            break;
        }
    }

    // Exactly-once: the delivery log has N lines, all distinct labels.
    let deliveries = std::fs::read_to_string(&log).expect("delivery log");
    let labels: Vec<String> = deliveries
        .lines()
        .filter_map(|l| {
            serde_json::from_str::<serde_json::Value>(l)
                .ok()
                .and_then(|v| v.get("label")?.as_str().map(str::to_string))
        })
        .collect();
    assert_eq!(labels.len(), N, "exactly N deliveries: {labels:?}");
    let seen: HashSet<&str> = labels.iter().map(String::as_str).collect();
    assert_eq!(seen.len(), N, "no duplicate deliveries: {labels:?}");
    for want in &expected {
        assert!(seen.contains(want.as_str()), "missing delivery {want}");
    }

    // Every row terminal-succeeded, one attempt each.
    let rows: Vec<TaskRow> = sqlx::query_as("SELECT * FROM task_row ORDER BY id")
        .fetch_all(&umbral::db::pool())
        .await
        .expect("fetch rows");
    assert_eq!(rows.len(), N);
    for r in &rows {
        assert_eq!(r.status, STATUS_SUCCEEDED, "row {} succeeded", r.id);
        assert_eq!(r.attempts, 1, "row {} claimed exactly once", r.id);
    }
}
