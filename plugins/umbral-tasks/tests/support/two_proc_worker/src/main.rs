//! Helper binary for the two-process claim test (`tests/two_process.rs`).
//!
//! Builds the app (TasksPlugin + env-pointed SQLite pool) and hands
//! off to `umbral_cli::dispatch`, so the test spawns REAL
//! `tasks-worker` processes against one shared database file. The
//! handler appends its payload to `UMBRAL_TWO_PROCESS_LOG` so the
//! parent can assert exactly-once delivery across both processes.
//!
//! Env contract:
//! - `UMBRAL_TWO_PROCESS_DB`  — sqlite file shared by all processes
//! - `UMBRAL_TWO_PROCESS_LOG` — append-per-run log file

#[tokio::main(flavor = "multi_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let db_path = std::env::var("UMBRAL_TWO_PROCESS_DB").expect("UMBRAL_TWO_PROCESS_DB");
    let log_path = std::env::var("UMBRAL_TWO_PROCESS_LOG").expect("UMBRAL_TWO_PROCESS_LOG");

    let settings = umbral::Settings::from_env()?;
    let pool = sqlx::SqlitePool::connect_with(
        sqlx::sqlite::SqliteConnectOptions::new()
            .filename(&db_path)
            .create_if_missing(true)
            .busy_timeout(std::time::Duration::from_secs(10)),
    )
    .await?;

    umbral_tasks::register_handler("two_proc_probe", move |payload: &str| {
        let log_path = log_path.clone();
        let payload = payload.to_string();
        async move {
            use std::io::Write;
            let mut f = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&log_path)
                .map_err(|e| e.to_string())?;
            writeln!(f, "{payload}").map_err(|e| e.to_string())?;
            Ok::<(), String>(())
        }
    });

    let app = umbral::App::builder()
        .settings(settings)
        .database("default", pool)
        .plugin(umbral_tasks::TasksPlugin::default())
        .build_deferred()?;
    umbral_cli::dispatch(app).await?;
    Ok(())
}
