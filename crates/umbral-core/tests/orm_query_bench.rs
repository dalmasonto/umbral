//! Reproducible ORM query micro-benchmark (SQLite, release mode).
//!
//! Run with:
//!   cargo test -p umbral-core --release --test orm_query_bench -- --ignored --nocapture

use std::hint::black_box;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use umbral::orm::ForeignKey;

#[derive(Debug, Clone, Default, Serialize, Deserialize, sqlx::FromRow, umbral::orm::Model)]
#[umbral(table = "bench_author")]
struct BenchAuthor {
    #[umbral(primary_key)]
    id: i64,
    name: String,
    email: String,
    bio: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, sqlx::FromRow, umbral::orm::Model)]
#[umbral(table = "bench_post")]
struct BenchPost {
    #[umbral(primary_key)]
    id: i64,
    author_id: ForeignKey<BenchAuthor>,
    title: String,
    slug: String,
    body: String,
    published: bool,
    views: i64,
}

const AUTHORS: i64 = 200;
const POSTS: i64 = 5_000;
const REPS_FAST: u32 = 500;
const REPS_MED: u32 = 150;

fn us_per(elapsed: Duration, reps: u32) -> f64 {
    elapsed.as_secs_f64() * 1e6 / reps as f64
}

async fn seed(pool: &sqlx::SqlitePool) {
    let mut tx = pool.begin().await.unwrap();
    for i in 1..=AUTHORS {
        sqlx::query(
            "INSERT INTO bench_author (id, name, email, bio) VALUES (?, ?, ?, ?)",
        )
        .bind(i)
        .bind(format!("Author {i}"))
        .bind(format!("author{i}@example.com"))
        .bind(format!("Short bio for author number {i} in the benchmark suite."))
        .execute(&mut *tx)
        .await
        .unwrap();
    }
    for i in 1..=POSTS {
        let author_id = ((i - 1) % AUTHORS) + 1;
        sqlx::query(
            "INSERT INTO bench_post (id, author_id, title, slug, body, published, views) VALUES (?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(i)
        .bind(author_id)
        .bind(format!("Benchmark post title number {i}"))
        .bind(format!("benchmark-post-{i}"))
        .bind(format!("Body text for post {i}. Repeated words to mimic real blog content in SQLite."))
        .bind(i % 2 == 0)
        .bind(i * 17)
        .execute(&mut *tx)
        .await
        .unwrap();
    }
    tx.commit().await.unwrap();
    // Create an index on author_id so filtered queries use an index like prod.
    sqlx::query("CREATE INDEX IF NOT EXISTS idx_bench_post_author_id ON bench_post (author_id)")
        .execute(pool)
        .await
        .unwrap();
}

#[tokio::test]
#[ignore = "benchmark"]
async fn orm_query_baseline() {
    let tmp = tempfile::NamedTempFile::new().unwrap();
    let url = format!("sqlite://{}?mode=rwc", tmp.path().display());
    let db = umbral_core::db::connect(&url).await.unwrap();
    let mut settings = umbral_core::settings::Settings::from_env().unwrap();
    settings.database_url = url;
    settings.secret_key = "benchmark-secret-key-at-least-32-bytes-long!".to_string();
    umbral_core::app::App::builder()
        .settings(settings)
        .database("default", db)
        .model::<BenchAuthor>()
        .model::<BenchPost>()
        .build()
        .unwrap();
    umbral_core::migrate::create_tables_for_tests()
        .await
        .unwrap();

    let umbral_core::db::DbPool::Sqlite(pool) = umbral_core::db::pool_dispatched() else {
        panic!("expected sqlite pool");
    };
    seed(pool).await;
    let post_meta = umbral_core::migrate::ModelMeta::for_::<BenchPost>();

    // Warmup
    let _ = BenchPost::objects().limit(25).fetch().await.unwrap();
    let _ = sqlx::query_as::<_, BenchPost>(
        "SELECT id, author_id, title, slug, body, published, views FROM bench_post ORDER BY id DESC LIMIT 25",
    )
    .fetch_all(pool)
    .await
    .unwrap();

    println!("\n=== ORM QUERY BENCHMARK (SQLite file, {AUTHORS} authors, {POSTS} posts) ===");

    // 1. Single row by PK
    let t = Instant::now();
    for i in 0..REPS_FAST {
        let id = (i as i64 % POSTS) + 1;
        let row: BenchPost = sqlx::query_as(
            "SELECT id, author_id, title, slug, body, published, views FROM bench_post WHERE id = ?",
        )
        .bind(id)
        .fetch_one(pool)
        .await
        .unwrap();
        black_box(row);
    }
    let raw_pk = us_per(t.elapsed(), REPS_FAST);

    let t = Instant::now();
    for i in 0..REPS_FAST {
        let id = (i as i64 % POSTS) + 1;
        let row = BenchPost::objects()
            .filter(bench_post::ID.eq(id))
            .first()
            .await
            .unwrap()
            .unwrap();
        black_box(row);
    }
    let orm_pk = us_per(t.elapsed(), REPS_FAST);
    println!(
        "1. Single PK lookup   : raw={raw_pk:7.2} us | orm={orm_pk:7.2} us | ratio={:.2}x",
        orm_pk / raw_pk
    );

    // 2. 25-row page ordered by id DESC
    let t = Instant::now();
    for _ in 0..REPS_FAST {
        let rows: Vec<BenchPost> = sqlx::query_as(
            "SELECT id, author_id, title, slug, body, published, views FROM bench_post ORDER BY id DESC LIMIT 25",
        )
        .fetch_all(pool)
        .await
        .unwrap();
        assert_eq!(rows.len(), 25);
        black_box(rows);
    }
    let raw_25 = us_per(t.elapsed(), REPS_FAST);

    let t = Instant::now();
    for _ in 0..REPS_FAST {
        let rows = BenchPost::objects()
            .order_by(bench_post::ID.desc())
            .limit(25)
            .fetch()
            .await
            .unwrap();
        assert_eq!(rows.len(), 25);
        black_box(rows);
    }
    let orm_25 = us_per(t.elapsed(), REPS_FAST);
    println!(
        "2. Page 25 (id DESC)  : raw={raw_25:7.2} us | orm={orm_25:7.2} us | ratio={:.2}x",
        orm_25 / raw_25
    );

    // 3. Dynamic JSON (Value) vs zero-DOM JSON bytes (25 rows)
    let t = Instant::now();
    for _ in 0..REPS_FAST {
        let rows = umbral_core::orm::DynQuerySet::for_meta(&post_meta)
            .order_by_col("id", true)
            .limit(25)
            .fetch_as_json()
            .await
            .unwrap();
        assert_eq!(rows.len(), 25);
        black_box(rows);
    }
    let dyn_json_25 = us_per(t.elapsed(), REPS_FAST);

    let t = Instant::now();
    for _ in 0..REPS_FAST {
        let bytes = umbral_core::orm::DynQuerySet::for_meta(&post_meta)
            .order_by_col("id", true)
            .limit(25)
            .fetch_as_json_bytes(None, None, false)
            .await
            .unwrap();
        black_box(bytes);
    }
    let dyn_bytes_25 = us_per(t.elapsed(), REPS_FAST);
    println!(
        "3. Dynamic 25 rows    : json={dyn_json_25:7.2} us | bytes={dyn_bytes_25:7.2} us | raw={raw_25:7.2} us | bytes/raw={:.2}x",
        dyn_bytes_25 / raw_25
    );

    // 4. 500-row scan
    let t = Instant::now();
    for _ in 0..REPS_MED {
        let rows: Vec<BenchPost> = sqlx::query_as(
            "SELECT id, author_id, title, slug, body, published, views FROM bench_post ORDER BY id DESC LIMIT 500",
        )
        .fetch_all(pool)
        .await
        .unwrap();
        assert_eq!(rows.len(), 500);
        black_box(rows);
    }
    let raw_500 = us_per(t.elapsed(), REPS_MED);

    let t = Instant::now();
    for _ in 0..REPS_MED {
        let rows = BenchPost::objects()
            .order_by(bench_post::ID.desc())
            .limit(500)
            .fetch()
            .await
            .unwrap();
        assert_eq!(rows.len(), 500);
        black_box(rows);
    }
    let orm_500 = us_per(t.elapsed(), REPS_MED);

    let t = Instant::now();
    for _ in 0..REPS_MED {
        let rows = umbral_core::orm::DynQuerySet::for_meta(&post_meta)
            .order_by_col("id", true)
            .limit(500)
            .fetch_as_json()
            .await
            .unwrap();
        assert_eq!(rows.len(), 500);
        black_box(rows);
    }
    let dyn_json_500 = us_per(t.elapsed(), REPS_MED);

    let t = Instant::now();
    for _ in 0..REPS_MED {
        let bytes = umbral_core::orm::DynQuerySet::for_meta(&post_meta)
            .order_by_col("id", true)
            .limit(500)
            .fetch_as_json_bytes(None, None, false)
            .await
            .unwrap();
        black_box(bytes);
    }
    let dyn_bytes_500 = us_per(t.elapsed(), REPS_MED);
    println!(
        "4. Scan 500 rows      : raw={raw_500:7.2} us | orm={orm_500:7.2} us | dyn_json={dyn_json_500:7.2} us | dyn_bytes={dyn_bytes_500:7.2} us",
    );

    // 5. Filtered query + COUNT(*)
    let t = Instant::now();
    for i in 0..REPS_FAST {
        let aid = (i as i64 % AUTHORS) + 1;
        let cnt: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM bench_post WHERE author_id = ?")
            .bind(aid)
            .fetch_one(pool)
            .await
            .unwrap();
        black_box(cnt);
    }
    let raw_count = us_per(t.elapsed(), REPS_FAST);

    let t = Instant::now();
    for i in 0..REPS_FAST {
        let aid = (i as i64 % AUTHORS) + 1;
        let cnt = BenchPost::objects()
            .filter(bench_post::AUTHOR_ID.eq(aid))
            .count()
            .await
            .unwrap();
        black_box(cnt);
    }
    let orm_count = us_per(t.elapsed(), REPS_FAST);
    println!(
        "5. Filtered COUNT(*)  : raw={raw_count:7.2} us | orm={orm_count:7.2} us | ratio={:.2}x",
        orm_count / raw_count
    );

    // 6. select_related (25 posts -> authors)
    let t = Instant::now();
    for _ in 0..REPS_FAST {
        let rows = BenchPost::objects()
            .order_by(bench_post::ID.desc())
            .limit(25)
            .select_related("author_id")
            .fetch()
            .await
            .unwrap();
        assert_eq!(rows.len(), 25);
        black_box(rows);
    }
    let orm_sr_25 = us_per(t.elapsed(), REPS_FAST);
    println!("6. select_related 25  : orm={orm_sr_25:7.2} us");

    // 7. Pure SQL build cost (to_sql)
    let t = Instant::now();
    for i in 0..REPS_FAST * 10 {
        let id = (i as i64 % POSTS) + 1;
        let sql = BenchPost::objects()
            .filter(bench_post::ID.eq(id))
            .order_by(bench_post::ID.desc())
            .limit(25)
            .to_sql();
        black_box(sql);
    }
    let build_sql = us_per(t.elapsed(), REPS_FAST * 10);
    println!("7. ORM to_sql() only  : {build_sql:7.2} us");
}

#[tokio::test]
#[ignore = "benchmark"]
async fn orm_query_profile() {
    let tmp = tempfile::NamedTempFile::new().unwrap();
    let url = format!("sqlite://{}?mode=rwc", tmp.path().display());
    let db = umbral_core::db::connect(&url).await.unwrap();
    let mut settings = umbral_core::settings::Settings::from_env().unwrap();
    settings.database_url = url;
    settings.secret_key = "benchmark-secret-key-at-least-32-bytes-long!".to_string();
    umbral_core::app::App::builder()
        .settings(settings)
        .database("default", db)
        .model::<BenchAuthor>()
        .model::<BenchPost>()
        .build()
        .unwrap();
    umbral_core::migrate::create_tables_for_tests()
        .await
        .unwrap();

    let umbral_core::db::DbPool::Sqlite(pool) = umbral_core::db::pool_dispatched() else {
        panic!("expected sqlite pool");
    };
    seed(pool).await;

    // A. Raw query_as with fetch_one vs fetch_optional vs fetch_all
    let sql_pk = "SELECT id, author_id, title, slug, body, published, views FROM bench_post WHERE id = ?";
    let t = Instant::now();
    for i in 0..REPS_FAST {
        let id = (i as i64 % POSTS) + 1;
        let row: BenchPost = sqlx::query_as(sql_pk).bind(id).fetch_one(pool).await.unwrap();
        black_box(row);
    }
    println!("\n=== PROFILE: Single PK Lookup ===");
    println!("A1. raw fetch_one          : {:7.2} us", us_per(t.elapsed(), REPS_FAST));

    let t = Instant::now();
    for i in 0..REPS_FAST {
        let id = (i as i64 % POSTS) + 1;
        let row: Option<BenchPost> = sqlx::query_as(sql_pk).bind(id).fetch_optional(pool).await.unwrap();
        black_box(row);
    }
    println!("A2. raw fetch_optional     : {:7.2} us", us_per(t.elapsed(), REPS_FAST));

    let t = Instant::now();
    for i in 0..REPS_FAST {
        let id = (i as i64 % POSTS) + 1;
        let rows: Vec<BenchPost> = sqlx::query_as(sql_pk).bind(id).fetch_all(pool).await.unwrap();
        black_box(rows);
    }
    println!("A3. raw fetch_all (1 row)  : {:7.2} us", us_per(t.elapsed(), REPS_FAST));

    // B. Raw query with index-based decode vs FromRow name-based decode (500 rows)
    let sql_500 = "SELECT id, author_id, title, slug, body, published, views FROM bench_post ORDER BY id DESC LIMIT 500";
    let t = Instant::now();
    for _ in 0..REPS_MED {
        let rows = sqlx::query(sql_500).fetch_all(pool).await.unwrap();
        let mut out = Vec::with_capacity(rows.len());
        for r in &rows {
            use sqlx::Row;
            out.push(BenchPost {
                id: r.try_get(0).unwrap(),
                author_id: ForeignKey::new(r.try_get::<i64, _>(1).unwrap()),
                title: r.try_get(2).unwrap(),
                slug: r.try_get(3).unwrap(),
                body: r.try_get(4).unwrap(),
                published: r.try_get(5).unwrap(),
                views: r.try_get(6).unwrap(),
            });
        }
        black_box(out);
    }
    println!("\n=== PROFILE: 500-row scan ===");
    println!("B1. raw + index decode     : {:7.2} us", us_per(t.elapsed(), REPS_MED));

    let t = Instant::now();
    for _ in 0..REPS_MED {
        let rows: Vec<BenchPost> = sqlx::query_as(sql_500).fetch_all(pool).await.unwrap();
        black_box(rows);
    }
    println!("B2. raw + FromRow (name)   : {:7.2} us", us_per(t.elapsed(), REPS_MED));

    let t = Instant::now();
    for _ in 0..REPS_MED {
        let rows = sqlx::query(sql_500).fetch_all(pool).await.unwrap();
        black_box(rows);
    }
    println!("B3. raw rows (no decode)   : {:7.2} us", us_per(t.elapsed(), REPS_MED));

    // C. BenchPost::objects().filter(id.eq(x)).get(x) vs first() vs raw uncached SQL string
    let t = Instant::now();
    for i in 0..REPS_FAST {
        let id = (i as i64 % POSTS) + 1;
        let sql_owned = sql_pk.to_string();
        let row: Vec<BenchPost> = sqlx::query_as(sqlx::AssertSqlSafe(sql_owned.as_str()))
            .bind(id)
            .fetch_all(pool)
            .await
            .unwrap();
        black_box(row);
    }
    println!("\n=== PROFILE: ORM overhead ===");
    println!("C1. raw owned SQL fetch_all: {:7.2} us", us_per(t.elapsed(), REPS_FAST));

    let t = Instant::now();
    for i in 0..REPS_FAST {
        let id = (i as i64 % POSTS) + 1;
        let row = BenchPost::objects().get(bench_post::ID.eq(id)).await.unwrap();
        black_box(row);
    }
    println!("C2. BenchPost::objects().get: {:7.2} us", us_per(t.elapsed(), REPS_FAST));

    let t = Instant::now();
    for i in 0..REPS_FAST {
        let id = (i as i64 % POSTS) + 1;
        let row = BenchPost::objects()
            .filter(bench_post::ID.eq(id))
            .first()
            .await
            .unwrap();
        black_box(row);
    }
    println!("C3. filter(ID.eq).first()  : {:7.2} us", us_per(t.elapsed(), REPS_FAST));

    // D. Raw JOIN query vs select_related (25 rows)
    let sql_join = "SELECT p.id, p.author_id, p.title, p.slug, p.body, p.published, p.views, \
        a.id, a.name, a.email, a.bio \
        FROM bench_post p LEFT JOIN bench_author a ON a.id = p.author_id \
        ORDER BY p.id DESC LIMIT 25";
    let t = Instant::now();
    for _ in 0..REPS_FAST {
        let rows = sqlx::query(sql_join).fetch_all(pool).await.unwrap();
        black_box(rows);
    }
    println!("\n=== PROFILE: 25-row relation ===");
    println!("D1. raw LEFT JOIN (no dec) : {:7.2} us", us_per(t.elapsed(), REPS_FAST));

    let t = Instant::now();
    for _ in 0..REPS_FAST {
        let rows = BenchPost::objects()
            .order_by(bench_post::ID.desc())
            .limit(25)
            .join_related("author_id")
            .fetch()
            .await
            .unwrap();
        black_box(rows);
    }
    println!("D2. orm join_related 25    : {:7.2} us", us_per(t.elapsed(), REPS_FAST));

    let t = Instant::now();
    for _ in 0..REPS_FAST {
        let rows = BenchPost::objects()
            .order_by(bench_post::ID.desc())
            .limit(25)
            .select_related("author_id")
            .fetch()
            .await
            .unwrap();
        black_box(rows);
    }
    println!("D3. orm select_related 25  : {:7.2} us", us_per(t.elapsed(), REPS_FAST));

    // E. SQLite cache / mmap impact check (same DB, no code change)
    sqlx::query("PRAGMA cache_size = -65536; PRAGMA mmap_size = 268435456; PRAGMA temp_store = MEMORY;")
        .execute(pool)
        .await
        .unwrap();
    let t = Instant::now();
    for _ in 0..REPS_MED {
        let rows = sqlx::query(sql_500).fetch_all(pool).await.unwrap();
        black_box(rows);
    }
    println!("\n=== PROFILE: With SQLite 64MB cache + mmap ===");
    println!("E1. raw 500 (no decode)    : {:7.2} us", us_per(t.elapsed(), REPS_MED));
    let t = Instant::now();
    for i in 0..REPS_FAST {
        let id = (i as i64 % POSTS) + 1;
        let row: BenchPost = sqlx::query_as(sql_pk).bind(id).fetch_one(pool).await.unwrap();
        black_box(row);
    }
    println!("E2. raw PK lookup          : {:7.2} us", us_per(t.elapsed(), REPS_FAST));
}
