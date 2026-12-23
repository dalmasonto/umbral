//! `typed_timestamp_window` on live Postgres.
//!
//! The same rows and bounds as `timestamp_window.rs`. On Postgres the point is
//! that the comparison is `timestamptz` against `timestamptz`: comparing a
//! timestamp column with text is an error there (or an implicit cast that
//! depends on settings), the failure SQLite hides.
//!
//! `#[ignore]` + `UMBRAL_TEST_POSTGRES_URL` like every other live-PG test. Until
//! this has been run against a server, the Postgres side of the helper is read
//! from the code, not exercised.

#![allow(dead_code)]

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::PgPool;
use umbral::migrate::ModelMeta;
use umbral::orm::{DynQuerySet, typed_timestamp_window};

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "tw_event_pg")]
pub struct TwEventPg {
    pub id: i64,
    pub label: String,
    pub at: DateTime<Utc>,
}

fn utc(text: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(text)
        .expect("test instant")
        .with_timezone(&Utc)
}

#[tokio::test]
#[ignore = "needs UMBRAL_TEST_POSTGRES_URL"]
async fn a_window_filters_timestamptz_rows_on_postgres() {
    let Ok(url) = std::env::var("UMBRAL_TEST_POSTGRES_URL") else {
        eprintln!("skipping: UMBRAL_TEST_POSTGRES_URL not set");
        return;
    };
    let pool = PgPool::connect(&url).await.expect("connect");

    let mut settings = umbral::Settings::from_env().expect("settings");
    settings.database_url = url.clone();
    umbral::App::builder()
        .settings(settings)
        .database("default", pool.clone())
        .model::<TwEventPg>()
        .build()
        .expect("App::build");

    sqlx::query("DROP TABLE IF EXISTS tw_event_pg")
        .execute(&pool)
        .await
        .expect("setup");
    umbral_core::migrate::create_tables_for_tests()
        .await
        .expect("create the test schema");

    for (label, at) in [
        ("just before start", "2026-01-10T11:59:59.999Z"),
        ("exactly start", "2026-01-10T12:00:00Z"),
        ("mid, half a second", "2026-01-10T12:30:00.5Z"),
        ("just before end", "2026-01-10T12:59:59.999999Z"),
        ("exactly end", "2026-01-10T13:00:00Z"),
        ("just after end", "2026-01-10T13:00:00.001Z"),
    ] {
        TwEventPg::objects()
            .create(TwEventPg {
                id: 0,
                label: label.to_string(),
                at: utc(at),
            })
            .await
            .expect("create");
    }
    let meta = ModelMeta::for_::<TwEventPg>();
    DynQuerySet::for_meta(&meta)
        .insert_json(
            json!({ "label": "offset", "at": "2026-01-10T15:30:00+03:00" })
                .as_object()
                .expect("object"),
        )
        .await
        .expect("insert_json");

    let ids = |start: Option<&str>, end: Option<&str>| {
        let meta = &meta;
        let window =
            typed_timestamp_window(meta, "at", start.map(utc), end.map(utc)).expect("a window");
        async move {
            DynQuerySet::for_meta(meta)
                .filter_condition(window)
                .order_by_col("id", false)
                .fetch_as_json()
                .await
                .expect("fetch")
                .iter()
                .map(|row| row["id"].as_i64().expect("id"))
                .collect::<Vec<i64>>()
        }
    };

    assert_eq!(
        ids(Some("2026-01-10T12:00:00Z"), Some("2026-01-10T13:00:00Z")).await,
        vec![2, 3, 4, 7]
    );
    assert_eq!(
        ids(Some("2026-01-10T12:00:00Z"), None).await,
        vec![2, 3, 4, 5, 6, 7]
    );
    assert_eq!(
        ids(None, Some("2026-01-10T13:00:00Z")).await,
        vec![1, 2, 3, 4, 7]
    );
    assert_eq!(
        ids(
            Some("2026-01-10T12:30:00.4Z"),
            Some("2026-01-10T12:30:00.6Z")
        )
        .await,
        vec![3]
    );

    sqlx::query("DROP TABLE tw_event_pg")
        .execute(&pool)
        .await
        .expect("cleanup");
}
