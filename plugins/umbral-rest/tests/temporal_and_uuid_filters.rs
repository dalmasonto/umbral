//! Tests for gaps6 #32: REST temporal & UUID filters bind typed
//! `sea_query::Value`s (`ChronoDateTimeUtc`, `ChronoDate`, `ChronoTime`,
//! `ChronoDateTime`, `Uuid`) rather than `Value::String`, so Postgres never
//! fails with `operator does not exist: timestamp with time zone >= text`.

#![allow(dead_code, private_interfaces)]

use axum::body::Body;
use axum::http::{Request, StatusCode};
use chrono::{DateTime, NaiveDate, NaiveDateTime, NaiveTime, Utc};
use http_body_util::BodyExt;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
use tokio::sync::OnceCell;
use tower::ServiceExt;
use uuid::Uuid;

use umbral::orm::Model;
use umbral_rest::{AllowAny, ResourceConfig, RestPlugin};

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, Model)]
#[umbral(table = "g6_event")]
struct G6Event {
    id: i64,
    title: String,
    created_at: DateTime<Utc>,
    due_date: NaiveDate,
    alarm_time: NaiveTime,
    local_ts: NaiveDateTime,
    token_id: Uuid,
}

static BOOT: OnceCell<(axum::Router, Uuid, Uuid)> = OnceCell::const_new();

async fn boot() -> &'static (axum::Router, Uuid, Uuid) {
    BOOT.get_or_init(|| async {
        let tmp = tempfile::tempdir().expect("tempdir");
        let path = tmp.path().join("g6_temporal.sqlite");
        std::mem::forget(tmp);
        let pool = SqlitePoolOptions::new()
            .max_connections(5)
            .connect_with(
                SqliteConnectOptions::new()
                    .busy_timeout(std::time::Duration::from_secs(5))
                    .filename(&path)
                    .create_if_missing(true),
            )
            .await
            .expect("sqlite pool");

        let app = umbral::App::builder()
            .settings(umbral::Settings::from_env().expect("settings"))
            .database("default", pool)
            .model::<G6Event>()
            .plugin(
                RestPlugin::new().resource(
                    ResourceConfig::new("g6_event")
                        .permission(AllowAny)
                        .unscoped_ok("temporal filter test"),
                ),
            )
            .build()
            .expect("App::build");

        umbral::migrate::create_tables_for_tests()
            .await
            .expect("create tables");

        let u1 = Uuid::parse_str("11111111-1111-4111-8111-111111111111").unwrap();
        let u2 = Uuid::parse_str("22222222-2222-4222-8222-222222222222").unwrap();

        G6Event::objects()
            .create(G6Event {
                id: 0,
                title: "early".to_string(),
                created_at: DateTime::parse_from_rfc3339("2026-01-10T08:00:00Z")
                    .unwrap()
                    .with_timezone(&Utc),
                due_date: NaiveDate::from_ymd_opt(2026, 1, 10).unwrap(),
                alarm_time: NaiveTime::from_hms_opt(8, 30, 0).unwrap(),
                local_ts: NaiveDateTime::parse_from_str("2026-01-10T08:00:00", "%Y-%m-%dT%H:%M:%S")
                    .unwrap(),
                token_id: u1,
            })
            .await
            .expect("seed 1");

        G6Event::objects()
            .create(G6Event {
                id: 0,
                title: "late".to_string(),
                created_at: DateTime::parse_from_rfc3339("2026-06-20T18:00:00Z")
                    .unwrap()
                    .with_timezone(&Utc),
                due_date: NaiveDate::from_ymd_opt(2026, 6, 20).unwrap(),
                alarm_time: NaiveTime::from_hms_opt(18, 45, 0).unwrap(),
                local_ts: NaiveDateTime::parse_from_str("2026-06-20T18:00:00", "%Y-%m-%dT%H:%M:%S")
                    .unwrap(),
                token_id: u2,
            })
            .await
            .expect("seed 2");

        (app.into_router(), u1, u2)
    })
    .await
}

async fn get_json(router: &axum::Router, uri: &str) -> (StatusCode, Value) {
    let res = router
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri(uri)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let status = res.status();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

#[tokio::test]
async fn rest_endpoints_filter_accurately_on_timestamptz_date_time_timestamp_and_uuid() {
    let (router, u1, u2) = boot().await;

    // Timestamptz __gte
    let (s, body) = get_json(
        router,
        "/api/g6_event/?created_at__gte=2026-03-01T00:00:00Z",
    )
    .await;
    assert_eq!(s, StatusCode::OK, "body={body}");
    let items = body["results"].as_array().unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["title"], "late");

    // Timestamptz __in
    let (s, body) = get_json(
        router,
        "/api/g6_event/?created_at__in=2026-01-10T08:00:00Z,2026-06-20T18:00:00Z",
    )
    .await;
    assert_eq!(s, StatusCode::OK, "body={body}");
    assert_eq!(body["results"].as_array().unwrap().len(), 2);

    // Date __lt
    let (s, body) = get_json(router, "/api/g6_event/?due_date__lt=2026-03-01").await;
    assert_eq!(s, StatusCode::OK, "body={body}");
    assert_eq!(body["results"].as_array().unwrap().len(), 1);
    assert_eq!(body["results"][0]["title"], "early");

    // Time __gt
    let (s, body) = get_json(router, "/api/g6_event/?alarm_time__gt=12:00:00").await;
    assert_eq!(s, StatusCode::OK, "body={body}");
    assert_eq!(body["results"].as_array().unwrap().len(), 1);
    assert_eq!(body["results"][0]["title"], "late");

    // Naive Timestamp __lte
    let (s, body) = get_json(router, "/api/g6_event/?local_ts__lte=2026-02-01T00:00:00").await;
    assert_eq!(s, StatusCode::OK, "body={body}");
    assert_eq!(body["results"].as_array().unwrap().len(), 1);
    assert_eq!(body["results"][0]["title"], "early");

    // Uuid eq & __in
    let (s, body) = get_json(router, &format!("/api/g6_event/?token_id={u1}")).await;
    assert_eq!(s, StatusCode::OK, "body={body}");
    assert_eq!(body["results"].as_array().unwrap().len(), 1);
    assert_eq!(body["results"][0]["title"], "early");

    let (s, body) = get_json(router, &format!("/api/g6_event/?token_id__in={u1},{u2}")).await;
    assert_eq!(s, StatusCode::OK, "body={body}");
    assert_eq!(body["results"].as_array().unwrap().len(), 2);
}
