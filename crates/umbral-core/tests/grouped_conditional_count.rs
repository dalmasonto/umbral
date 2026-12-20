//! gaps6 #28: grouped conditional counts with per-group thresholds via
//! `join_model` + `F::outer` / `F::subquery` + `FExpr::coalesce` +
//! `Aggregate::count_where` + `group_count_by` / `group_count_where_by`.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
use umbral::orm::{Aggregate, F, FColExt, JoinKind};

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "gc_message")]
struct GcMessage {
    id: i64,
    channel_id: i64,
    body: String,
}

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "gc_read_cursor")]
struct GcReadCursor {
    id: i64,
    channel_id: i64,
    user_id: i64,
    last_read_id: i64,
}

async fn setup_db() -> sqlx::SqlitePool {
    let opts = SqliteConnectOptions::new()
        .filename(":memory:")
        .create_if_missing(true);
    let sqlite = SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(opts)
        .await
        .expect("sqlite memory");
    for sql in [
        "CREATE TABLE gc_message (id INTEGER PRIMARY KEY AUTOINCREMENT, channel_id INTEGER NOT NULL, body TEXT NOT NULL)",
        "CREATE TABLE gc_read_cursor (id INTEGER PRIMARY KEY AUTOINCREMENT, channel_id INTEGER NOT NULL, user_id INTEGER NOT NULL, last_read_id INTEGER NOT NULL)",
    ] {
        sqlx::query(sql).execute(&sqlite).await.expect("ddl");
    }
    sqlite
}

async fn seed(pool: &sqlx::SqlitePool) -> HashMap<i64, Vec<i64>> {
    // Channel 10: 4 messages; Alice read up to msg #2 -> 2 unread.
    // Channel 20: 3 messages; Alice read up to msg #3 (latest) -> 0 unread.
    // Channel 30: 2 messages; Alice has NO cursor row -> COALESCE(NULL, 0) -> 2 unread.
    // Bob also has cursors (must NOT interfere with Alice's unread counts).
    let mut ids_by_ch: HashMap<i64, Vec<i64>> = HashMap::new();
    for (ch, count) in [(10_i64, 4), (20, 3), (30, 2)] {
        for i in 0..count {
            let (id,): (i64,) = sqlx::query_as(
                "INSERT INTO gc_message (channel_id, body) VALUES (?, ?) RETURNING id",
            )
            .bind(ch)
            .bind(format!("ch{ch}-msg{i}"))
            .fetch_one(pool)
            .await
            .expect("insert msg");
            ids_by_ch.entry(ch).or_default().push(id);
        }
    }

    // Alice (user 1) cursors: ch 10 -> 2nd message; ch 20 -> last message; ch 30 -> none.
    // Bob (user 2) cursors: different thresholds on ch 10 and ch 30.
    for (ch, user, last_read) in [
        (10_i64, 1_i64, ids_by_ch[&10][1]),
        (20, 1, ids_by_ch[&20][2]),
        (10, 2, ids_by_ch[&10][3]),
        (30, 2, ids_by_ch[&30][0]),
    ] {
        sqlx::query(
            "INSERT INTO gc_read_cursor (channel_id, user_id, last_read_id) VALUES (?, ?, ?)",
        )
        .bind(ch)
        .bind(user)
        .bind(last_read)
        .execute(pool)
        .await
        .expect("insert cursor");
    }

    ids_by_ch
}

#[tokio::test]
async fn grouped_conditional_count_with_joined_per_group_cursor_matches_per_key_counts() {
    let pool = setup_db().await;
    let ids = seed(&pool).await;

    // 1. LEFT JOIN + group_count_where_by: preserves zero-unread rooms (ch 20 = 0)
    //    AND handles missing cursor row via COALESCE(NULL, 0) (ch 30 = 2).
    let alice_all: HashMap<i64, i64> = GcMessage::objects()
        .on(&pool)
        .join_model::<GcReadCursor>(
            JoinKind::Left,
            "channel_id",
            "channel_id",
            Some(gc_read_cursor::USER_ID.eq(1)),
        )
        .group_count_where_by::<i64>(
            "channel_id",
            gc_message::ID.gt_f(F::outer("gc_read_cursor.last_read_id").coalesce(0_i64)),
        )
        .await
        .expect("left join group_count_where_by")
        .into_iter()
        .collect();

    assert_eq!(alice_all.get(&10), Some(&2), "ch 10 has 2 unread for Alice");
    assert_eq!(
        alice_all.get(&20),
        Some(&0),
        "ch 20 has 0 unread for Alice (preserved by conditional count)"
    );
    assert_eq!(
        alice_all.get(&30),
        Some(&2),
        "ch 30 has no cursor -> COALESCE(NULL, 0) -> all 2 unread"
    );

    // Cross-check against per-room manual COUNT queries.
    for (ch, cursor) in [(10_i64, ids[&10][1]), (20, ids[&20][2]), (30, 0)] {
        let single = GcMessage::objects()
            .on(&pool)
            .filter(gc_message::CHANNEL_ID.eq(ch) & gc_message::ID.gt(cursor))
            .count()
            .await
            .expect("single count");
        assert_eq!(alice_all[&ch], single);
    }

    // 2. INNER JOIN + WHERE + group_count_by: rooms with 0 matching rows (ch 20)
    //    and rooms with no cursor (ch 30) are absent.
    let alice_inner: HashMap<i64, i64> = GcMessage::objects()
        .on(&pool)
        .join_model::<GcReadCursor>(
            JoinKind::Inner,
            "channel_id",
            "channel_id",
            Some(gc_read_cursor::USER_ID.eq(1)),
        )
        .filter(gc_message::ID.gt_f(F::outer("gc_read_cursor.last_read_id").coalesce(0_i64)))
        .group_count_by::<i64>("channel_id")
        .await
        .expect("inner join group_count_by")
        .into_iter()
        .collect();

    assert_eq!(alice_inner.len(), 1);
    assert_eq!(alice_inner.get(&10), Some(&2));
    assert!(!alice_inner.contains_key(&20));
    assert!(!alice_inner.contains_key(&30));

    // 3. Bob's cursors give different per-group counts on the exact same messages.
    let bob_all: HashMap<i64, i64> = GcMessage::objects()
        .on(&pool)
        .join_model::<GcReadCursor>(
            JoinKind::Left,
            "channel_id",
            "channel_id",
            Some(gc_read_cursor::USER_ID.eq(2)),
        )
        .group_count_where_by::<i64>(
            "channel_id",
            gc_message::ID.gt_f(F::outer("gc_read_cursor.last_read_id").coalesce(0_i64)),
        )
        .await
        .expect("bob left join")
        .into_iter()
        .collect();

    assert_eq!(bob_all.get(&10), Some(&0));
    assert_eq!(bob_all.get(&20), Some(&3));
    assert_eq!(bob_all.get(&30), Some(&1));
}

#[tokio::test]
async fn grouped_conditional_count_supports_correlated_subquery_thresholds_and_multi_agg() {
    let pool = setup_db().await;
    let _ids = seed(&pool).await;

    // Correlated scalar subquery threshold without any explicit JOIN.
    let cursor_subquery = GcReadCursor::objects()
        .on(&pool)
        .filter(
            gc_read_cursor::CHANNEL_ID.eq_f(F::outer("gc_message.channel_id"))
                & gc_read_cursor::USER_ID.eq(1),
        )
        .limit(1)
        .into_subquery("last_read_id");

    let unread_pred = gc_message::ID.gt_f(F::subquery(cursor_subquery).coalesce(0_i64));

    let rows = GcMessage::objects()
        .on(&pool)
        .annotate(
            &["channel_id"],
            &[
                ("total", Aggregate::count()),
                ("unread", Aggregate::count_where(unread_pred)),
            ],
        )
        .await
        .expect("annotate with subquery count_where");

    let by_ch: HashMap<i64, (i64, i64)> = rows
        .into_iter()
        .map(|r| {
            (
                r["channel_id"].as_i64().unwrap(),
                (r["total"].as_i64().unwrap(), r["unread"].as_i64().unwrap()),
            )
        })
        .collect();

    assert_eq!(by_ch[&10], (4, 2));
    assert_eq!(by_ch[&20], (3, 0));
    assert_eq!(by_ch[&30], (2, 2));
}

#[tokio::test]
async fn join_model_rejects_unknown_columns_loudly() {
    let pool = setup_db().await;

    let err_local = GcMessage::objects()
        .on(&pool)
        .join_model::<GcReadCursor>(JoinKind::Left, "no_such_col", "channel_id", None)
        .group_count_by::<i64>("channel_id")
        .await
        .expect_err("unknown local column must fail");
    assert!(err_local.to_string().contains("no_such_col"));

    let err_foreign = GcMessage::objects()
        .on(&pool)
        .join_model::<GcReadCursor>(JoinKind::Left, "channel_id", "no_such_fk", None)
        .group_count_by::<i64>("channel_id")
        .await
        .expect_err("unknown foreign column must fail");
    assert!(err_foreign.to_string().contains("no_such_fk"));
}
