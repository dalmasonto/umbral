//! End-to-end tests for `umbral-logs` operational dashboard widgets (gaps8 #28).

#![cfg(feature = "admin")]

use chrono::{Duration, Utc};
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
use tokio::sync::OnceCell;
use umbral_admin::{WidgetKind, WidgetParams, WidgetPayload};
use umbral_auth::AuthUser;
use umbral_logs::{
    LogsPlugin, VIEW_REQUESTLOG_PERMISSION, admin_widgets, logs_2xx_rate, logs_4xx_summary,
    logs_5xx_spikes, logs_status_distribution,
};

static BOOT: OnceCell<()> = OnceCell::const_new();

async fn boot() {
    BOOT.get_or_init(|| async {
        let settings = umbral::Settings::from_env().expect("settings");
        let tmp = tempfile::tempdir().expect("tempdir");
        let path = tmp.path().join("logs_widgets.sqlite");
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

        umbral::App::builder()
            .settings(settings)
            .database("default", pool)
            .plugin(LogsPlugin::default())
            .build()
            .expect("App::build");

        umbral::migrate::create_tables_for_tests()
            .await
            .expect("create tables");

        let now = Utc::now();
        let rows: Vec<(&str, &str, i32, i64, chrono::DateTime<Utc>)> = vec![
            // Current 24h window: 10 requests total
            // 6 × 2xx (2 of them slow > 200ms)
            ("GET", "/api/items", 200, 12, now - Duration::minutes(10)),
            ("GET", "/api/items", 200, 18, now - Duration::minutes(20)),
            ("POST", "/api/orders", 201, 25, now - Duration::hours(1)),
            ("GET", "/api/items", 200, 30, now - Duration::hours(2)),
            ("GET", "/api/report", 200, 350, now - Duration::hours(3)),
            ("GET", "/api/export", 200, 420, now - Duration::hours(4)),
            // 2 × 4xx (both on /api/missing)
            ("GET", "/api/missing", 404, 5, now - Duration::minutes(15)),
            ("GET", "/api/missing", 404, 7, now - Duration::hours(1)),
            // 2 × 5xx (both on /api/checkout)
            ("POST", "/api/checkout", 500, 90, now - Duration::minutes(5)),
            ("POST", "/api/checkout", 502, 250, now - Duration::hours(2)),
            // Prior 24h window (24h..48h ago): 4 requests (3 × 2xx, 1 × 5xx)
            ("GET", "/api/items", 200, 10, now - Duration::hours(30)),
            ("GET", "/api/items", 200, 15, now - Duration::hours(31)),
            ("GET", "/api/items", 200, 20, now - Duration::hours(32)),
            ("POST", "/api/checkout", 500, 100, now - Duration::hours(33)),
        ];

        let db_pool = umbral::db::pool();
        for (method, path, status, dur, ts) in rows {
            sqlx::query(
                "INSERT INTO logs_requestlog (method, path, status, duration_ms, created_at) \
                 VALUES (?, ?, ?, ?, ?)",
            )
            .bind(method)
            .bind(path)
            .bind(status)
            .bind(dur)
            .bind(ts)
            .execute(&db_pool)
            .await
            .expect("seed requestlog");
        }
    })
    .await;
}

fn dummy_staff() -> AuthUser {
    AuthUser {
        id: 1,
        username: "ops".to_string(),
        email: "ops@example.com".to_string(),
        password_hash: String::new(),
        is_active: true,
        is_staff: true,
        is_superuser: true,
        email_verified_at: Some(Utc::now()),
        date_joined: Utc::now(),
        last_login: None,
    }
}

#[tokio::test]
async fn all_four_logs_widgets_compute_accurate_operational_metrics() {
    boot().await;
    let user = dummy_staff();

    let bundle = admin_widgets();
    assert_eq!(bundle.len(), 4);
    for w in &bundle {
        assert_eq!(
            w.permission,
            Some(VIEW_REQUESTLOG_PERMISSION),
            "widget {} must inherit logs.view_requestlog RBAC",
            w.key
        );
    }

    // 1. 2xx success rate: 6/10 = 60.0% vs prior 3/4 = 75.0% (-20.0% delta)
    let w2xx = logs_2xx_rate();
    assert_eq!(w2xx.kind, WidgetKind::Card);
    let p2xx = w2xx.data.call(user.clone(), WidgetParams::default()).await;
    match p2xx {
        WidgetPayload::Card(card) => {
            assert_eq!(card.value, "60.0%");
            assert_eq!(card.icon.as_deref(), Some("check-circle"));
            assert!(
                card.subtitle.as_deref().unwrap_or("").contains("10 reqs"),
                "unexpected subtitle: {:?}",
                card.subtitle
            );
            assert!(
                card.subtitle.as_deref().unwrap_or("").contains("p50"),
                "expected p50 latency in subtitle: {:?}",
                card.subtitle
            );
            assert!(card.delta_percent.is_some());
            assert_eq!(card.sparkline.as_ref().map(Vec::len), Some(24));
        }
        other => panic!("expected Card payload, got {other:?}"),
    }

    // 2. 4xx summary: 2/10 = 20.0%, top failing path = /api/missing (2)
    let w4xx = logs_4xx_summary();
    let p4xx = w4xx.data.call(user.clone(), WidgetParams::default()).await;
    match p4xx {
        WidgetPayload::Card(card) => {
            assert_eq!(card.value, "20.0%");
            assert_eq!(card.icon.as_deref(), Some("alert-triangle"));
            assert!(
                card.subtitle
                    .as_deref()
                    .unwrap_or("")
                    .contains("/api/missing (2)"),
                "unexpected 4xx subtitle: {:?}",
                card.subtitle
            );
        }
        other => panic!("expected Card payload, got {other:?}"),
    }

    // 3. 5xx spikes: 2 errors in 24h vs 1 prior (+100% spike), top = /api/checkout (2)
    let w5xx = logs_5xx_spikes();
    let p5xx = w5xx.data.call(user.clone(), WidgetParams::default()).await;
    match p5xx {
        WidgetPayload::Card(card) => {
            assert_eq!(card.value, "2");
            assert_eq!(card.icon.as_deref(), Some("flame"));
            assert!(
                card.subtitle
                    .as_deref()
                    .unwrap_or("")
                    .contains("/api/checkout (2)"),
                "unexpected 5xx subtitle: {:?}",
                card.subtitle
            );
            let delta = card.delta_percent.expect("5xx delta vs prior 24h");
            assert!(
                (delta - 100.0).abs() < 0.01,
                "expected +100% spike, got {delta}"
            );
        }
        other => panic!("expected Card payload, got {other:?}"),
    }

    // 4. Status distribution 24h bar chart: 2xx=6, 4xx=2, 5xx=2, slow(>200ms)=3
    let wbar = logs_status_distribution();
    assert_eq!(wbar.kind, WidgetKind::Bar);
    let pbar = wbar.data.call(user, WidgetParams::default()).await;
    match pbar {
        WidgetPayload::Bar(bar) => {
            assert_eq!(bar.series.len(), 4);
            let sum = |name: &str| -> f64 {
                bar.series
                    .iter()
                    .find(|s| s.name == name)
                    .unwrap_or_else(|| panic!("missing series {name}"))
                    .points
                    .iter()
                    .map(|p| p.y)
                    .sum()
            };
            assert_eq!(sum("2xx"), 6.0);
            assert_eq!(sum("4xx"), 2.0);
            assert_eq!(sum("5xx"), 2.0);
            assert_eq!(sum("Slow (>200ms)"), 3.0);
            for s in &bar.series {
                assert_eq!(s.points.len(), 24);
            }
        }
        other => panic!("expected Bar payload, got {other:?}"),
    }
}
