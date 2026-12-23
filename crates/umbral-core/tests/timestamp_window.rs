//! `typed_timestamp_window`: a half-open time window on a timestamptz column,
//! bound as typed instants rather than text.
//!
//! The rows are written the two ways the framework writes them (the typed
//! `Model::objects().create` and the dynamic `insert_json` the admin and REST
//! run on), with sub-second precision that differs from row to row and one
//! instant given in a non-UTC offset. A comparison that treated timestamps as
//! the strings it was handed would misplace rows near a bound as soon as two
//! sides disagreed on how many fractional digits they carry, so the cases below
//! sit exactly on, just inside and just outside each bound.
//!
//! The same assertions run on live Postgres in `timestamp_window_postgres.rs`.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::json;
use tokio::sync::OnceCell;
use umbral::migrate::ModelMeta;
use umbral::orm::{DynQuerySet, typed_timestamp_window};

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "tw_event")]
pub struct TwEvent {
    pub id: i64,
    pub label: String,
    pub at: DateTime<Utc>,
}

fn utc(text: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(text)
        .expect("test instant")
        .with_timezone(&Utc)
}

static BOOT: OnceCell<()> = OnceCell::const_new();

/// Seven rows around a 12:00Z to 13:00Z window; ids are 1..=7 in this order.
async fn boot() {
    BOOT.get_or_init(|| async {
        let settings = umbral::Settings::from_env().expect("settings");
        let pool = umbral::db::connect_sqlite("sqlite::memory:")
            .await
            .expect("in-memory sqlite");
        umbral::App::builder()
            .settings(settings)
            .database("default", pool)
            .model::<TwEvent>()
            .build()
            .expect("App::build");
        umbral_core::migrate::create_tables_for_tests()
            .await
            .expect("create the test schema");

        // Typed path.
        for (label, at) in [
            ("just before start", "2026-01-10T11:59:59.999Z"),
            ("exactly start", "2026-01-10T12:00:00Z"),
            ("mid, half a second", "2026-01-10T12:30:00.5Z"),
            ("just before end", "2026-01-10T12:59:59.999999Z"),
            ("exactly end", "2026-01-10T13:00:00Z"),
            ("just after end", "2026-01-10T13:00:00.001Z"),
        ] {
            TwEvent::objects()
                .create(TwEvent {
                    id: 0,
                    label: label.to_string(),
                    at: utc(at),
                })
                .await
                .expect("create");
        }
        // Dynamic path, and an instant written in a +03:00 offset (12:30Z).
        let meta = ModelMeta::for_::<TwEvent>();
        DynQuerySet::for_meta(&meta)
            .insert_json(
                json!({ "label": "offset", "at": "2026-01-10T15:30:00+03:00" })
                    .as_object()
                    .expect("object"),
            )
            .await
            .expect("insert_json");
    })
    .await;
}

/// The ids matching a window, in id order.
async fn ids(start: Option<&str>, end: Option<&str>) -> Vec<i64> {
    boot().await;
    let meta = ModelMeta::for_::<TwEvent>();
    let window =
        typed_timestamp_window(&meta, "at", start.map(utc), end.map(utc)).expect("a window");
    DynQuerySet::for_meta(&meta)
        .filter_condition(window)
        .order_by_col("id", false)
        .fetch_as_json()
        .await
        .expect("fetch")
        .iter()
        .map(|row| row["id"].as_i64().expect("id"))
        .collect()
}

#[tokio::test]
async fn the_start_is_inclusive_and_the_end_is_exclusive() {
    // 2 (exactly start), 3, 4 (just before end) and 7 (12:30Z, written in +03:00);
    // not 1 (a millisecond early), 5 (exactly end) or 6 (a millisecond late).
    assert_eq!(
        ids(Some("2026-01-10T12:00:00Z"), Some("2026-01-10T13:00:00Z")).await,
        vec![2, 3, 4, 7]
    );
}

#[tokio::test]
async fn either_bound_alone_leaves_the_other_side_open() {
    assert_eq!(
        ids(Some("2026-01-10T12:00:00Z"), None).await,
        vec![2, 3, 4, 5, 6, 7]
    );
    assert_eq!(
        ids(None, Some("2026-01-10T13:00:00Z")).await,
        vec![1, 2, 3, 4, 7]
    );
}

#[tokio::test]
async fn no_bounds_is_no_restriction() {
    assert_eq!(ids(None, None).await, vec![1, 2, 3, 4, 5, 6, 7]);
}

#[tokio::test]
async fn sub_second_precision_is_compared_as_time_not_as_text() {
    // Row 3 is 12:30:00.5, row 7 is 12:30:00 (no fraction at all): a window
    // that straddles the half second takes only the first.
    assert_eq!(
        ids(
            Some("2026-01-10T12:30:00.4Z"),
            Some("2026-01-10T12:30:00.6Z")
        )
        .await,
        vec![3]
    );
    // Row 4 (.999999) is inside a window opening at .9999; row 5 (the whole
    // second) is excluded by the exclusive end.
    assert_eq!(
        ids(
            Some("2026-01-10T12:59:59.9999Z"),
            Some("2026-01-10T13:00:00Z")
        )
        .await,
        vec![4]
    );
}

#[tokio::test]
async fn a_bound_in_another_offset_is_the_same_instant() {
    // 15:00+03:00 is 12:00Z and 16:00+03:00 is 13:00Z.
    assert_eq!(
        ids(
            Some("2026-01-10T15:00:00+03:00"),
            Some("2026-01-10T16:00:00+03:00")
        )
        .await,
        vec![2, 3, 4, 7]
    );
}

/// A column that is not a timestamptz, or does not exist, yields no condition:
/// the caller must refuse or return no rows, never drop the filter.
#[tokio::test]
async fn a_column_that_is_not_a_timestamp_yields_no_condition() {
    boot().await;
    let meta = ModelMeta::for_::<TwEvent>();
    let at = Some(utc("2026-01-10T12:00:00Z"));
    assert!(typed_timestamp_window(&meta, "label", at, None).is_none());
    assert!(typed_timestamp_window(&meta, "id", at, None).is_none());
    assert!(typed_timestamp_window(&meta, "no_such_column", at, None).is_none());
}
