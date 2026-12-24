//! Pre-designed operational dashboard widgets for `umbral-logs` (gaps8 #28).
//!
//! Shipped behind the `admin` feature (enabled by default). Register all four
//! widgets at once via [`admin_widgets`] or cherry-pick individual ones:
//!
//! ```ignore
//! AdminPlugin::default()
//!     .register(umbral_logs::admin_model())
//!     .register_widgets(umbral_logs::admin_widgets())
//! ```
//!
//! Every widget enforces `logs.view_requestlog` when `umbral-permissions` is
//! installed (falling back to any staff user otherwise).

use std::collections::HashMap;

use chrono::{DateTime, Duration, Timelike, Utc};
use umbral_admin::{
    BarPayload, CardPayload, ChartPoint, Series, Widget, WidgetDataFn, WidgetKind, WidgetPayload,
    humanize_number,
};

use crate::RequestLog;

/// Permission codename required to view request-log widgets.
pub const VIEW_REQUESTLOG_PERMISSION: &str = "logs.view_requestlog";

/// Latency threshold (ms) for classifying a request as slow in
/// [`logs_status_distribution`].
pub const SLOW_REQUEST_THRESHOLD_MS: i64 = 200;

/// Maximum rows scanned per widget refresh (bounds memory on busy sites while
/// covering a full 48h current + prior comparison window for typical apps).
const WIDGET_SCAN_LIMIT: u64 = 50_000;

/// Summarized operational metrics over a 24h window and its preceding 24h
/// baseline, computed from [`RequestLog`] rows.
#[derive(Debug, Clone)]
pub(crate) struct LogsWindowStats {
    pub total_24h: usize,
    pub count_4xx_24h: usize,
    pub count_5xx_24h: usize,
    pub p50_ms_24h: Option<i64>,
    pub rate_2xx_24h: Option<f64>,
    pub rate_2xx_prev: Option<f64>,
    pub rate_4xx_24h: Option<f64>,
    pub count_4xx_prev: usize,
    pub count_5xx_prev: usize,
    pub top_4xx_path: Option<(String, usize)>,
    pub top_5xx_path: Option<(String, usize)>,
    /// 24 chronological hourly buckets (oldest → newest).
    pub hourly_labels: Vec<String>,
    pub hourly_2xx: Vec<f64>,
    pub hourly_4xx: Vec<f64>,
    pub hourly_5xx: Vec<f64>,
    pub hourly_slow: Vec<f64>,
    pub hourly_2xx_rate: Vec<f64>,
}

/// Pure aggregation from a slice of [`RequestLog`] rows anchored at `now`.
pub(crate) fn compute_window_stats(rows: &[RequestLog], now: DateTime<Utc>) -> LogsWindowStats {
    let start_24h = now - Duration::hours(24);
    let start_48h = now - Duration::hours(48);

    // Anchor 24 hourly buckets ending at `now`'s current hour.
    let current_hour_end = now
        .with_minute(0)
        .and_then(|t| t.with_second(0))
        .and_then(|t| t.with_nanosecond(0))
        .unwrap_or(now)
        + Duration::hours(1);
    let bucket_origin = current_hour_end - Duration::hours(24);

    let hourly_labels: Vec<String> = (0..24)
        .map(|h| {
            let t = bucket_origin + Duration::hours(h as i64);
            format!("{:02}:00", t.hour())
        })
        .collect();
    let mut hourly_total = [0usize; 24];
    let mut hourly_2xx_cnt = [0usize; 24];
    let mut hourly_4xx_cnt = [0usize; 24];
    let mut hourly_5xx_cnt = [0usize; 24];
    let mut hourly_slow_cnt = [0usize; 24];

    let mut total_24h = 0usize;
    let mut count_2xx_24h = 0usize;
    let mut count_4xx_24h = 0usize;
    let mut count_5xx_24h = 0usize;
    let mut durations_24h: Vec<i64> = Vec::new();
    let mut paths_4xx: HashMap<String, usize> = HashMap::new();
    let mut paths_5xx: HashMap<String, usize> = HashMap::new();

    let mut total_prev = 0usize;
    let mut count_2xx_prev = 0usize;
    let mut count_4xx_prev = 0usize;
    let mut count_5xx_prev = 0usize;

    for r in rows {
        if r.created_at >= start_24h && r.created_at <= now + Duration::seconds(60) {
            total_24h += 1;
            durations_24h.push(r.duration_ms);
            let bucket_idx = ((r.created_at - bucket_origin).num_hours()).clamp(0, 23) as usize;
            hourly_total[bucket_idx] += 1;
            if r.duration_ms > SLOW_REQUEST_THRESHOLD_MS {
                hourly_slow_cnt[bucket_idx] += 1;
            }
            match r.status {
                200..=299 => {
                    count_2xx_24h += 1;
                    hourly_2xx_cnt[bucket_idx] += 1;
                }
                400..=499 => {
                    count_4xx_24h += 1;
                    hourly_4xx_cnt[bucket_idx] += 1;
                    *paths_4xx.entry(r.path.clone()).or_insert(0) += 1;
                }
                500..=599 => {
                    count_5xx_24h += 1;
                    hourly_5xx_cnt[bucket_idx] += 1;
                    *paths_5xx.entry(r.path.clone()).or_insert(0) += 1;
                }
                _ => {}
            }
        } else if r.created_at >= start_48h && r.created_at < start_24h {
            total_prev += 1;
            match r.status {
                200..=299 => count_2xx_prev += 1,
                400..=499 => count_4xx_prev += 1,
                500..=599 => count_5xx_prev += 1,
                _ => {}
            }
        }
    }

    durations_24h.sort_unstable();
    let p50_ms_24h = if durations_24h.is_empty() {
        None
    } else {
        Some(durations_24h[durations_24h.len() / 2])
    };

    let rate_2xx_24h = (total_24h > 0).then(|| (count_2xx_24h as f64 / total_24h as f64) * 100.0);
    let rate_2xx_prev =
        (total_prev > 0).then(|| (count_2xx_prev as f64 / total_prev as f64) * 100.0);
    let rate_4xx_24h = (total_24h > 0).then(|| (count_4xx_24h as f64 / total_24h as f64) * 100.0);

    let top_4xx_path = top_entry(paths_4xx);
    let top_5xx_path = top_entry(paths_5xx);

    let hourly_2xx_rate: Vec<f64> = (0..24)
        .map(|i| {
            if hourly_total[i] == 0 {
                100.0
            } else {
                (hourly_2xx_cnt[i] as f64 / hourly_total[i] as f64) * 100.0
            }
        })
        .collect();

    LogsWindowStats {
        total_24h,
        count_4xx_24h,
        count_5xx_24h,
        p50_ms_24h,
        rate_2xx_24h,
        rate_2xx_prev,
        rate_4xx_24h,
        count_4xx_prev,
        count_5xx_prev,
        top_4xx_path,
        top_5xx_path,
        hourly_labels,
        hourly_2xx: hourly_2xx_cnt.into_iter().map(|n| n as f64).collect(),
        hourly_4xx: hourly_4xx_cnt.into_iter().map(|n| n as f64).collect(),
        hourly_5xx: hourly_5xx_cnt.into_iter().map(|n| n as f64).collect(),
        hourly_slow: hourly_slow_cnt.into_iter().map(|n| n as f64).collect(),
        hourly_2xx_rate,
    }
}

fn top_entry(counts: HashMap<String, usize>) -> Option<(String, usize)> {
    counts
        .into_iter()
        .max_by(|(p1, c1), (p2, c2)| c1.cmp(c2).then_with(|| p2.cmp(p1)))
}

async fn fetch_recent_stats() -> LogsWindowStats {
    let now = Utc::now();
    let cutoff = now - Duration::hours(48);
    let rows = RequestLog::objects()
        .filter(RequestLog::CREATED_AT.gte(cutoff))
        .order_by(RequestLog::CREATED_AT.desc())
        .limit(WIDGET_SCAN_LIMIT)
        .fetch()
        .await
        .unwrap_or_default();
    compute_window_stats(&rows, now)
}

/// 2xx success-rate KPI card: success percentage over the last 24h, total
/// request count, p50 latency, delta vs the prior 24h, and hourly sparkline.
pub fn logs_2xx_rate() -> Widget {
    Widget::new(
        "umbral_logs_2xx_rate",
        "2xx Success Rate",
        WidgetKind::Card,
        WidgetDataFn::new(|_user| async move {
            let stats = fetch_recent_stats().await;
            let value = stats
                .rate_2xx_24h
                .map(|r| format!("{r:.1}%"))
                .unwrap_or_else(|| "—".to_string());
            let subtitle = match (stats.total_24h, stats.p50_ms_24h) {
                (0, _) => "No requests in last 24h".to_string(),
                (n, Some(p50)) => format!("{} reqs · p50 {p50}ms", humanize_number(n as f64)),
                (n, None) => format!("{} reqs (24h)", humanize_number(n as f64)),
            };
            let mut card = CardPayload::new(value)
                .unit("2xx")
                .icon("check-circle")
                .subtitle(subtitle)
                .sparkline(stats.hourly_2xx_rate);
            if let (Some(curr), Some(prev)) = (stats.rate_2xx_24h, stats.rate_2xx_prev) {
                card = card.growth(curr, prev).delta_label("vs prior 24h");
            }
            WidgetPayload::Card(card)
        }),
    )
    .with_span(4, 1)
    .with_permission(VIEW_REQUESTLOG_PERMISSION)
}

/// 4xx client-error summary card: 4xx error rate, count, highest-volume
/// failing path, delta vs the prior 24h, and hourly error sparkline.
pub fn logs_4xx_summary() -> Widget {
    Widget::new(
        "umbral_logs_4xx_summary",
        "4xx Client Errors",
        WidgetKind::Card,
        WidgetDataFn::new(|_user| async move {
            let stats = fetch_recent_stats().await;
            let value = stats
                .rate_4xx_24h
                .map(|r| format!("{r:.1}%"))
                .unwrap_or_else(|| "0.0%".to_string());
            let subtitle = match &stats.top_4xx_path {
                Some((path, count)) => format!("Top: {path} ({count})"),
                None => "No 4xx errors in last 24h".to_string(),
            };
            let mut card = CardPayload::new(value)
                .unit(format!(
                    "{} 4xx",
                    humanize_number(stats.count_4xx_24h as f64)
                ))
                .icon("alert-triangle")
                .subtitle(subtitle)
                .sparkline(stats.hourly_4xx);
            if stats.count_4xx_prev > 0 {
                card = card
                    .growth(stats.count_4xx_24h as f64, stats.count_4xx_prev as f64)
                    .delta_label("vs prior 24h");
            }
            WidgetPayload::Card(card)
        }),
    )
    .with_span(4, 1)
    .with_permission(VIEW_REQUESTLOG_PERMISSION)
}

/// 5xx server-error spikes card: 5xx count over the last 24h, spike delta vs
/// the prior 24h, top crashing endpoint, and hourly spike sparkline.
pub fn logs_5xx_spikes() -> Widget {
    Widget::new(
        "umbral_logs_5xx_spikes",
        "5xx Server Spikes",
        WidgetKind::Card,
        WidgetDataFn::new(|_user| async move {
            let stats = fetch_recent_stats().await;
            let value = humanize_number(stats.count_5xx_24h as f64);
            let subtitle = match &stats.top_5xx_path {
                Some((path, count)) => format!("Top: {path} ({count})"),
                None => "No 5xx errors in last 24h".to_string(),
            };
            let mut card = CardPayload::new(value)
                .unit("5xx (24h)")
                .icon("flame")
                .subtitle(subtitle)
                .sparkline(stats.hourly_5xx);
            if stats.count_5xx_prev > 0 {
                card = card
                    .growth(stats.count_5xx_24h as f64, stats.count_5xx_prev as f64)
                    .delta_label("vs prior 24h");
            }
            WidgetPayload::Card(card)
        }),
    )
    .with_span(4, 1)
    .with_permission(VIEW_REQUESTLOG_PERMISSION)
}

/// 24-hour bucketed bar chart of 2xx / 4xx / 5xx request volume plus slow
/// requests (`> 200ms`).
pub fn logs_status_distribution() -> Widget {
    Widget::new(
        "umbral_logs_status_distribution",
        "Request Status Distribution (24h)",
        WidgetKind::Bar,
        WidgetDataFn::new(|_user| async move {
            let stats = fetch_recent_stats().await;
            let to_points = |vals: &[f64]| -> Vec<ChartPoint> {
                stats
                    .hourly_labels
                    .iter()
                    .zip(vals.iter())
                    .map(|(x, &y)| ChartPoint { x: x.clone(), y })
                    .collect()
            };
            WidgetPayload::Bar(BarPayload {
                series: vec![
                    Series {
                        name: "2xx".to_string(),
                        points: to_points(&stats.hourly_2xx),
                    },
                    Series {
                        name: "4xx".to_string(),
                        points: to_points(&stats.hourly_4xx),
                    },
                    Series {
                        name: "5xx".to_string(),
                        points: to_points(&stats.hourly_5xx),
                    },
                    Series {
                        name: format!("Slow (>{SLOW_REQUEST_THRESHOLD_MS}ms)"),
                        points: to_points(&stats.hourly_slow),
                    },
                ],
                x_type: "category".to_string(),
                ..Default::default()
            })
        }),
    )
    .with_span(12, 2)
    .with_permission(VIEW_REQUESTLOG_PERMISSION)
}

/// Return all four built-in request-log dashboard widgets as a single bundle
/// suitable for `AdminPlugin::register_widgets(umbral_logs::admin_widgets())`.
pub fn admin_widgets() -> Vec<Widget> {
    vec![
        logs_2xx_rate(),
        logs_4xx_summary(),
        logs_5xx_spikes(),
        logs_status_distribution(),
    ]
}
