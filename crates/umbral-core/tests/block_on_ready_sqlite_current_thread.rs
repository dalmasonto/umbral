//! gaps8 #42 control: on a CURRENT-thread runtime with SQLite, the bridge works as before. SQLite's sqlx
//! driver does its I/O on its own worker threads, so nothing is starved and nothing is rewritten.
//! Own file = own process (the ambient pool registry is set once).

use umbral::plugin::{block_on_ready, block_on_ready_checked};

#[tokio::test] // current-thread, the default flavour
async fn current_thread_plus_sqlite_still_runs_the_future() {
    let mut settings = umbral::Settings::from_env().expect("settings");
    settings.database_url = "sqlite::memory:".to_string();
    let pool = sqlx::SqlitePool::connect("sqlite::memory:").await.unwrap();
    umbral::App::builder()
        .settings(settings)
        .database("default", pool)
        .build()
        .expect("App::build with no plugins");

    assert_eq!(block_on_ready(async { 42 }), 42);
    assert_eq!(
        block_on_ready_checked(async { Ok::<_, std::io::Error>(7) }).expect("supported"),
        7
    );
}
