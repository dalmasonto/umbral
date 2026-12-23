//! Diagnostic: why was the typed prefetch slower? (ignored in normal runs)
//!
//! Times, on the same real `auth_user` rows and the same SELECT:
//!   - raw rows (no model decode) — the query floor
//!   - typed fetch (`query_as::<AuthUser>`) — FromRow decode
//!   - JSON fetch (`fetch_related_as_json_by_pk`) — metadata decode
//!   - the sharing step: Clone vs borrowed serde deserialize per parent
//!
//! Run from `harness/backend`:
//!   BENCH_DB=/tmp/umbral-same-JSON.db cargo test --release \
//!     --test typed_prefetch_bench -- --ignored --nocapture

use std::hint::black_box;
use std::time::{Duration, Instant};

use umbral_auth::AuthUser;

const N: usize = 25;
const REPS: u32 = 200;

fn per_batch(elapsed: Duration) -> f64 {
    elapsed.as_secs_f64() * 1e6 / REPS as f64
}

#[tokio::test]
#[ignore = "diagnostic"]
async fn typed_vs_json_decode_breakdown() {
    let db_path =
        std::env::var("BENCH_DB").unwrap_or_else(|_| "/tmp/umbral-same-JSON.db".into());
    let url = format!("sqlite://{db_path}?mode=rw");
    let db = umbral::db::connect(&url)
        .await
        .expect("connect to the bench DB");
    let mut settings = umbral::Settings::from_env().expect("settings");
    settings.database_url = url;
    umbral::App::builder()
        .settings(settings)
        .database("default", db)
        .model::<AuthUser>()
        .build()
        .expect("App::build");

    let umbral::db::DbPool::Sqlite(pool) = umbral::db::pool_dispatched() else {
        panic!("this diagnostic runs on SQLite");
    };
    let ids: Vec<i64> = umbral::sqlx::query_scalar("SELECT id FROM auth_user LIMIT ?")
        .bind(N as i64)
        .fetch_all(pool)
        .await
        .expect("sample ids");
    let ids: Vec<serde_json::Value> = ids.into_iter().map(serde_json::Value::from).collect();
    assert_eq!(ids.len(), N, "the bench DB must have at least {N} users");

    // Query floor: the same SELECT, raw rows, no model decode. Rebuilt each
    // iteration because the helpers rebuild their query too.
    let placeholders = vec!["?"; N].join(", ");
    let sql = format!("SELECT * FROM auth_user WHERE id IN ({placeholders})");
    let t = Instant::now();
    for _ in 0..REPS {
        let mut q = umbral::sqlx::query(umbral::sqlx::AssertSqlSafe(sql.as_str()));
        for id in &ids {
            q = q.bind(id.as_i64().expect("i64 id"));
        }
        let rows = q.fetch_all(pool).await.expect("raw rows");
        assert_eq!(rows.len(), N);
        black_box(rows);
    }
    let raw = per_batch(t.elapsed());

    let t = Instant::now();
    for _ in 0..REPS {
        let rows = umbral::orm::__fetch_typed_by_pk::<AuthUser>(&ids, umbral::db::pool_dispatched())
            .await
            .expect("typed fetch");
        assert_eq!(rows.len(), N);
        black_box(rows);
    }
    let typed = per_batch(t.elapsed());

    let t = Instant::now();
    for _ in 0..REPS {
        let rows =
            umbral::orm::__bench_fetch_related_as_json::<AuthUser>(&ids, umbral::db::pool_dispatched())
                .await
                .expect("json fetch");
        assert_eq!(rows.len(), N);
        black_box(rows);
    }
    let json = per_batch(t.elapsed());

    // Sharing step: one decoded row cloned to N parents (typed path) vs one
    // JSON row borrowed-deserialized to N parents (JSON path, as the macro
    // does it).
    let users = umbral::orm::__fetch_typed_by_pk::<AuthUser>(&ids, umbral::db::pool_dispatched())
        .await
        .expect("typed seed");
    let t = Instant::now();
    for _ in 0..REPS {
        let mut out = Vec::with_capacity(N);
        for _ in 0..N {
            out.push(users[0].clone());
        }
        black_box(out);
    }
    let clone_cost = per_batch(t.elapsed());

    let json_rows =
        umbral::orm::__bench_fetch_related_as_json::<AuthUser>(&ids, umbral::db::pool_dispatched())
            .await
            .expect("json seed");
    let t = Instant::now();
    for _ in 0..REPS {
        let mut out: Vec<AuthUser> = Vec::with_capacity(N);
        for row in &json_rows {
            let u: AuthUser = serde::Deserialize::deserialize(row).expect("deser");
            out.push(u);
        }
        black_box(out);
    }
    let serde_cost = per_batch(t.elapsed());

    println!("query only (raw rows)   : {raw:9.2} us / {N} rows");
    println!("typed  (FromRow)        : {typed:9.2} us / {N} rows");
    println!("json   (metadata)       : {json:9.2} us / {N} rows");
    println!("typed decode = typed-raw: {:9.2} us / {N} rows", typed - raw);
    println!("json  decode = json-raw : {:9.2} us / {N} rows", json - raw);
    println!("share: clone x{N}        : {clone_cost:9.2} us");
    println!("share: serde x{N}        : {serde_cost:9.2} us");
    println!("whole-batch delta (typed - json): {:+.2} us", typed - json);
}

/// Which field decode makes `AuthUser::from_row` slow? Decodes the SAME raw
/// rows in memory, one field type at a time, plus the full FromRow.
#[tokio::test]
#[ignore = "diagnostic"]
async fn row_field_decode_breakdown() {
    let db_path =
        std::env::var("BENCH_DB").unwrap_or_else(|_| "/tmp/umbral-same-JSON.db".into());
    let url = format!("sqlite://{db_path}?mode=rw");
    let db = umbral::db::connect(&url)
        .await
        .expect("connect to the bench DB");
    let mut settings = umbral::Settings::from_env().expect("settings");
    settings.database_url = url;
    umbral::App::builder()
        .settings(settings)
        .database("default", db)
        .model::<AuthUser>()
        .build()
        .expect("App::build");
    let umbral::db::DbPool::Sqlite(pool) = umbral::db::pool_dispatched() else {
        panic!("this diagnostic runs on SQLite");
    };

    let placeholders = vec!["?"; N].join(", ");
    let sql = format!("SELECT * FROM auth_user WHERE id IN ({placeholders})");
    let ids: Vec<i64> = umbral::sqlx::query_scalar("SELECT id FROM auth_user LIMIT ?")
        .bind(N as i64)
        .fetch_all(pool)
        .await
        .expect("sample ids");
    let mut q = umbral::sqlx::query(umbral::sqlx::AssertSqlSafe(sql.as_str()));
    for id in &ids {
        q = q.bind(*id);
    }
    let rows = q.fetch_all(pool).await.expect("raw rows");

    macro_rules! time_field {
        ($label:literal, $ty:ty, $col:literal) => {{
            let t = Instant::now();
            for _ in 0..REPS {
                for row in &rows {
                    let v: $ty = umbral::sqlx::Row::try_get(row, $col).expect($col);
                    black_box(v);
                }
            }
            println!("{:24} {:8.2} us / {N} rows", $label, per_batch(t.elapsed()));
        }};
    }

    time_field!("id i64", i64, "id");
    time_field!("username String", String, "username");
    time_field!("email String", String, "email");
    time_field!("password_hash String", String, "password_hash");
    time_field!("is_active bool", bool, "is_active");
    time_field!("date_joined DateTime", chrono::DateTime<chrono::Utc>, "date_joined");
    time_field!(
        "last_login Opt<DateTime>",
        Option<chrono::DateTime<chrono::Utc>>,
        "last_login"
    );
    time_field!(
        "email_verified Opt<DateTime>",
        Option<chrono::DateTime<chrono::Utc>>,
        "email_verified_at"
    );

    let t = Instant::now();
    for _ in 0..REPS {
        for row in &rows {
            let u = <AuthUser as umbral::sqlx::FromRow<'_, umbral::sqlx::sqlite::SqliteRow>>::from_row(row)
                .expect("from_row");
            black_box(u);
        }
    }
    println!("{:24} {:8.2} us / {N} rows", "AuthUser::from_row", per_batch(t.elapsed()));
}

/// Where does the ~69 µs whole-batch gap live? Compare query-only, query +
/// manual `from_row`, query + metadata decode, and the two helpers,
/// alternating the helpers block by block.
#[tokio::test]
#[ignore = "diagnostic"]
async fn fetch_breakdown() {
    let db_path =
        std::env::var("BENCH_DB").unwrap_or_else(|_| "/tmp/umbral-same-JSON.db".into());
    let url = format!("sqlite://{db_path}?mode=rw");
    let db = umbral::db::connect(&url)
        .await
        .expect("connect to the bench DB");
    let mut settings = umbral::Settings::from_env().expect("settings");
    settings.database_url = url;
    umbral::App::builder()
        .settings(settings)
        .database("default", db)
        .model::<AuthUser>()
        .build()
        .expect("App::build");
    let umbral::db::DbPool::Sqlite(pool) = umbral::db::pool_dispatched() else {
        panic!("this diagnostic runs on SQLite");
    };
    let ids: Vec<i64> = umbral::sqlx::query_scalar("SELECT id FROM auth_user LIMIT ?")
        .bind(N as i64)
        .fetch_all(pool)
        .await
        .expect("sample ids");
    let ids: Vec<serde_json::Value> = ids.into_iter().map(serde_json::Value::from).collect();
    let meta = umbral::migrate::ModelMeta::for_::<AuthUser>();

    let t = Instant::now();
    for _ in 0..REPS {
        let rows = umbral::orm::__bench_fetch_raw::<AuthUser>(&ids, umbral::db::pool_dispatched())
            .await
            .expect("raw");
        assert_eq!(rows.len(), N);
        black_box(rows);
    }
    let raw = per_batch(t.elapsed());

    let t = Instant::now();
    for _ in 0..REPS {
        let rows = umbral::orm::__bench_fetch_raw::<AuthUser>(&ids, umbral::db::pool_dispatched())
            .await
            .expect("raw");
        let mut out = Vec::with_capacity(N);
        for row in &rows {
            let u = <AuthUser as umbral::sqlx::FromRow<'_, umbral::sqlx::sqlite::SqliteRow>>::from_row(row)
                .expect("from_row");
            out.push(u);
        }
        black_box(out);
    }
    let raw_from = per_batch(t.elapsed());

    let t = Instant::now();
    for _ in 0..REPS {
        let rows = umbral::orm::__bench_fetch_raw::<AuthUser>(&ids, umbral::db::pool_dispatched())
            .await
            .expect("raw");
        let mut out = Vec::with_capacity(N);
        for row in &rows {
            out.push(umbral::orm::__bench_decode_row_json::<AuthUser>(row, &meta).expect("json"));
        }
        black_box(out);
    }
    let raw_json = per_batch(t.elapsed());

    let raw_rows = umbral::orm::__bench_fetch_raw::<AuthUser>(&ids, umbral::db::pool_dispatched())
        .await
        .expect("raw seed");
    let t = Instant::now();
    for _ in 0..REPS {
        for row in &raw_rows {
            black_box(
                <AuthUser as umbral::sqlx::FromRow<'_, umbral::sqlx::sqlite::SqliteRow>>::from_row(
                    row,
                )
                .expect("from_row mem"),
            );
        }
    }
    let from_mem = per_batch(t.elapsed());
    let t = Instant::now();
    for _ in 0..REPS {
        for row in &raw_rows {
            black_box(
                umbral::orm::__bench_decode_row_json::<AuthUser>(row, &meta).expect("json mem"),
            );
        }
    }
    let json_mem = per_batch(t.elapsed());

    println!("query only            : {raw:9.2} us / {N} rows");
    println!("query + manual from_row: {raw_from:9.2} us / {N} rows");
    println!("query + metadata json : {raw_json:9.2} us / {N} rows");
    println!("in-memory from_row    : {from_mem:9.2} us / {N} rows");
    println!("in-memory metadata    : {json_mem:9.2} us / {N} rows");

    for block in 0..4 {
        let t = Instant::now();
        for _ in 0..50 {
            let rows =
                umbral::orm::__fetch_typed_by_pk::<AuthUser>(&ids, umbral::db::pool_dispatched())
                    .await
                    .expect("typed");
            assert_eq!(rows.len(), N);
        }
        let typed = t.elapsed().as_secs_f64() * 1e6 / 50.0;
        let t = Instant::now();
        for _ in 0..50 {
            let rows = umbral::orm::__bench_fetch_related_as_json::<AuthUser>(
                &ids,
                umbral::db::pool_dispatched(),
            )
            .await
            .expect("json");
            assert_eq!(rows.len(), N);
        }
        let json = t.elapsed().as_secs_f64() * 1e6 / 50.0;
        println!("block {block}: typed {typed:9.2} us  json {json:9.2} us");
    }
}
