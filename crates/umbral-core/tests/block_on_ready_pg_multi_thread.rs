//! gaps8 #42 control: with a Postgres pool configured, a MULTI-thread runtime still bridges normally
//! (`block_in_place` hands the thread back to the executor). The refusal must not catch the supported case.
//! Lazy pool: no server needed. Own file = own process (the ambient pool registry is set once).

use umbral::plugin::{block_on_ready, try_block_on_ready};

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn multi_thread_plus_postgres_still_runs_the_future() {
    let url = "postgres://nobody@127.0.0.1:1/none";
    let pool = sqlx::PgPool::connect_lazy(url).expect("a lazy pool never connects");
    let mut settings = umbral::Settings::from_env().expect("settings");
    settings.database_url = url.to_string();
    umbral::App::builder()
        .settings(settings)
        .database("default", pool)
        .build()
        .expect("App::build with no plugins");

    assert_eq!(try_block_on_ready(async { 42 }).expect("supported"), 42);
    assert_eq!(block_on_ready(async { 7 }), 7);
}
