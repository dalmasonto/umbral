//! The dashboard endpoints of the Admin Data API:
//! `<admin base>/api/dashboard/{catalog, layout, widgets/{key}/data, widgets/{key}/export.csv}`.
//!
//! They predate the API, and the template admin's HTMX dashboard still calls
//! them, so what is pinned here is what a single-page client needs ON TOP of
//! that: the catalog advertises each widget's filters (so a client can draw the
//! controls without fetching a payload first), the data answer reports the
//! filters as resolved for this request, and every failure is the API's one
//! JSON error envelope instead of a redirect or a bare string. An HTMX request
//! must keep getting its HTML fragment.

#![allow(dead_code)]

mod api_support;

use api_support::{Browser, Reply, call, session_cookie, signed_in, sqlite_pool};
use axum::http::Method;
use serde_json::{Value, json};
use tokio::sync::OnceCell;

use umbral_admin::{
    AdminPlugin, BarPayload, ChartPoint, KpiPayload, Series, Span, Widget, WidgetDataFn,
    WidgetFilter, WidgetKind, WidgetPayload,
};
use umbral_auth::{AuthPlugin, AuthUser};
use umbral_sessions::SessionsPlugin;

static BOOT: OnceCell<axum::Router> = OnceCell::const_new();

/// A bar chart whose single series is NAMED after what its closure received, so
/// a test reads back what reached the data function, not just what the page
/// advertised.
fn echo_widget() -> Widget {
    Widget::new(
        "echo",
        "Echo",
        WidgetKind::Bar,
        WidgetDataFn::with_params(|_user, params| async move {
            let status = params.choice("status").unwrap_or("none").to_string();
            let period = params.period.clone().unwrap_or_else(|| "none".into());
            let range = params
                .date_range()
                .map(|(s, e)| format!("{s}..{e}"))
                .unwrap_or_else(|| "none".into());
            WidgetPayload::Bar(BarPayload {
                series: vec![Series {
                    name: format!("status={status};period={period};range={range}"),
                    points: vec![ChartPoint {
                        x: "x".to_string(),
                        y: 1.0,
                    }],
                }],
                x_type: "t".to_string(),
                ..Default::default()
            })
        }),
    )
    .filter(WidgetFilter::period_default())
    .filter(WidgetFilter::date_range())
    .filter(WidgetFilter::choice(
        "status",
        "Status",
        [("open", "Open"), ("paid", "Paid")],
    ))
}

fn plain_kpi() -> Widget {
    Widget {
        key: "plain_kpi",
        title: "Plain KPI".to_string(),
        kind: WidgetKind::Kpi,
        default_span: Span { cols: 3, rows: 1 },
        permission: None,
        default_period: None,
        filters: Vec::new(),
        data: WidgetDataFn::new(|_user| async move {
            WidgetPayload::Kpi(KpiPayload {
                value: "7".to_string(),
                unit: None,
                delta: None,
                sparkline: None,
            })
        }),
    }
}

/// A line chart that declares no filters of its own: it keeps the historic
/// period strip.
fn plain_line() -> Widget {
    Widget::new(
        "plain_line",
        "Plain line",
        WidgetKind::Line,
        WidgetDataFn::new(|_user| async move {
            WidgetPayload::Bar(BarPayload {
                series: Vec::new(),
                x_type: "t".to_string(),
                ..Default::default()
            })
        }),
    )
}

async fn boot() -> &'static axum::Router {
    BOOT.get_or_init(|| async {
        let settings = umbral::Settings::from_env().expect("settings");
        let pool = sqlite_pool("api_dashboard").await;
        let app = umbral::App::builder()
            .settings(settings)
            .database("default", pool)
            .plugin(AuthPlugin::<AuthUser>::default())
            .plugin(SessionsPlugin::default().without_auto_layer())
            .plugin(
                AdminPlugin::default()
                    // These tests pin the exact widgets they register, so the default "At a glance"
                    // section stays out of them (it has its own tests in `default_widgets*.rs`).
                    .no_default_widgets()
                    .register_widget(echo_widget())
                    .register_widget(plain_kpi())
                    .register_widget(plain_line()),
            )
            .build()
            .expect("App::build");
        umbral::migrate::create_tables_for_tests()
            .await
            .expect("create the test schema");
        app.into_router()
    })
    .await
}

/// A signed-in browser of its own: a widget's filter choices are remembered per
/// user, so tests must not share one.
async fn browser(name: &str) -> Browser {
    let router = boot().await;
    signed_in(router, name, true, false).await
}

async fn get(who: &Browser, uri: &str) -> Reply {
    who.get(boot().await, uri).await
}

fn catalog_entry<'a>(catalog: &'a Value, key: &str) -> &'a Value {
    catalog
        .as_array()
        .and_then(|all| all.iter().find(|w| w["key"] == key))
        .unwrap_or_else(|| panic!("no `{key}` in the catalog: {catalog}"))
}

fn assert_error(r: &Reply, status: u16, code: &str) {
    assert_eq!(r.status.as_u16(), status, "status; body: {}", r.raw);
    assert!(r.is_json(), "must be JSON; body: {}", r.raw);
    assert_eq!(r.body["error"]["code"], code, "code; body: {}", r.raw);
}

/// The name of the first series: what the data closure says it received.
fn echoed(r: &Reply) -> &str {
    r.body["payload"]["series"][0]["name"]
        .as_str()
        .unwrap_or_else(|| panic!("no series name in {}", r.raw))
}

// ---------------------------------------------------------------------------
// The catalog carries each widget's filters
// ---------------------------------------------------------------------------

#[tokio::test]
async fn the_catalog_advertises_each_widgets_filters() {
    let who = browser("dash_catalog").await;

    let r = get(&who, "/admin/api/dashboard/catalog").await;

    assert_eq!(r.status.as_u16(), 200, "body: {}", r.raw);
    let echo = catalog_entry(&r.body, "echo");
    assert_eq!(echo["title"], "Echo");
    assert_eq!(echo["kind"], "bar");
    assert!(echo["default_span"]["cols"].is_number(), "{echo}");

    let filters = echo["filters"].as_array().expect("filters");
    let kinds: Vec<&str> = filters.iter().filter_map(|f| f["kind"].as_str()).collect();
    assert_eq!(kinds, ["period", "date_range", "choice"], "{echo}");

    let period = &filters[0];
    assert_eq!(period["key"], "period");
    assert_eq!(period["default"], "30d");
    assert_eq!(
        period["presets"],
        json!([
            { "value": "7d", "label": "7d" },
            { "value": "30d", "label": "30d" },
            { "value": "90d", "label": "90d" },
        ])
    );

    let status = &filters[2];
    assert_eq!(status["key"], "status");
    assert_eq!(status["label"], "Status");
    assert_eq!(
        status["options"],
        json!([
            { "value": "open", "label": "Open" },
            { "value": "paid", "label": "Paid" },
        ])
    );

    // Declarations only: nothing that exists to drive the HTML templates.
    for filter in filters {
        for internal in [
            "carry",
            "carry_lead",
            "active",
            "active_start",
            "active_end",
        ] {
            assert!(
                filter.get(internal).is_none(),
                "the catalog must not carry `{internal}`: {filter}"
            );
        }
    }
}

#[tokio::test]
async fn a_widget_with_no_filters_says_so_and_a_line_chart_keeps_its_period_strip() {
    let who = browser("dash_catalog_empty").await;

    let r = get(&who, "/admin/api/dashboard/catalog").await;

    assert_eq!(
        catalog_entry(&r.body, "plain_kpi")["filters"],
        json!([]),
        "{}",
        r.raw
    );
    // A line chart that declares nothing still gets the historic strip, so the
    // client draws the same control the HTML dashboard does.
    let line_filters = catalog_entry(&r.body, "plain_line")["filters"]
        .as_array()
        .expect("filters")
        .clone();
    assert_eq!(line_filters.len(), 1, "{}", r.raw);
    assert_eq!(line_filters[0]["kind"], "period");
}

// ---------------------------------------------------------------------------
// The data answer reports the filters as resolved
// ---------------------------------------------------------------------------

#[tokio::test]
async fn the_data_answer_reports_what_each_filter_resolved_to() {
    let who = browser("dash_data").await;

    let r = get(
        &who,
        "/admin/api/dashboard/widgets/echo/data?status=paid&period=7d",
    )
    .await;

    assert_eq!(r.status.as_u16(), 200, "body: {}", r.raw);
    assert_eq!(r.body["key"], "echo");
    assert_eq!(r.body["kind"], "bar");
    // What reached the closure...
    assert_eq!(echoed(&r), "status=paid;period=7d;range=none", "{}", r.raw);
    // ...and what the client is told is in force.
    let filters = r.body["filters"].as_array().expect("filters");
    let by_key = |key: &str| {
        filters
            .iter()
            .find(|f| f["key"] == key)
            .unwrap_or_else(|| panic!("no `{key}` filter in {}", r.raw))
    };
    assert_eq!(by_key("status")["active"], "paid");
    assert_eq!(by_key("period")["active"], "7d");
    assert_eq!(r.body["exportable"], true, "a bar chart has rows to export");
    for filter in filters {
        assert!(filter.get("carry").is_none(), "{filter}");
    }
}

#[tokio::test]
async fn a_date_range_is_reported_with_both_ends() {
    let who = browser("dash_range").await;

    let r = get(
        &who,
        "/admin/api/dashboard/widgets/echo/data?start=2026-01-01&end=2026-01-31",
    )
    .await;

    assert_eq!(r.status.as_u16(), 200, "body: {}", r.raw);
    assert_eq!(
        echoed(&r),
        "status=none;period=none;range=2026-01-01..2026-01-31"
    );
    let range = r.body["filters"]
        .as_array()
        .and_then(|all| all.iter().find(|f| f["kind"] == "date_range"))
        .expect("the date range filter");
    assert_eq!(range["active_start"], "2026-01-01");
    assert_eq!(range["active_end"], "2026-01-31");
}

#[tokio::test]
async fn a_chosen_filter_is_remembered_for_the_user() {
    let who = browser("dash_sticky").await;
    get(&who, "/admin/api/dashboard/widgets/echo/data?status=open").await;

    // A bare request lands on what this user last picked.
    let again = get(&who, "/admin/api/dashboard/widgets/echo/data").await;

    assert!(
        echoed(&again).starts_with("status=open;"),
        "the pick is sticky: {}",
        again.raw
    );
}

#[tokio::test]
async fn an_htmx_request_still_gets_its_html_fragment() {
    boot().await;
    let cookie = session_cookie("dash_htmx", true, false).await;

    let r = call(
        boot().await,
        Method::GET,
        "/admin/api/dashboard/widgets/echo/data",
        Some(&cookie),
        &[("HX-Request", "true")],
        None,
    )
    .await;

    assert_eq!(r.status.as_u16(), 200, "body: {}", r.raw);
    assert!(
        r.headers
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .is_some_and(|ct| ct.starts_with("text/html")),
        "the template dashboard swaps HTML: {:?}",
        r.headers.get("content-type")
    );
}

// ---------------------------------------------------------------------------
// Export
// ---------------------------------------------------------------------------

#[tokio::test]
async fn an_export_is_the_file_itself() {
    let who = browser("dash_export").await;

    let r = get(&who, "/admin/api/dashboard/widgets/echo/export.csv").await;

    assert_eq!(r.status.as_u16(), 200, "body: {}", r.raw);
    assert!(
        r.headers
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .is_some_and(|ct| ct.starts_with("text/csv")),
        "{:?}",
        r.headers.get("content-type")
    );
    assert!(
        r.raw.contains("status="),
        "the rows are the chart's: {}",
        r.raw
    );
}

// ---------------------------------------------------------------------------
// Layout
// ---------------------------------------------------------------------------

#[tokio::test]
async fn a_layout_round_trips_for_the_user() {
    let f = boot().await;
    let who = browser("dash_layout").await;
    let layout = json!([{ "key": "echo", "span": { "cols": 6, "rows": 2 } }]);

    let put = who
        .send(
            f,
            Method::PUT,
            "/admin/api/dashboard/layout",
            Some(layout.clone()),
        )
        .await;
    assert_eq!(put.status.as_u16(), 200, "body: {}", put.raw);

    let read = get(&who, "/admin/api/dashboard/layout").await;
    assert_eq!(read.status.as_u16(), 200, "body: {}", read.raw);
    assert_eq!(read.body, layout);
}

// ---------------------------------------------------------------------------
// Every failure is the one envelope
// ---------------------------------------------------------------------------

#[tokio::test]
async fn an_anonymous_request_is_a_json_401_not_a_redirect() {
    let f = boot().await;
    for uri in [
        "/admin/api/dashboard/catalog",
        "/admin/api/dashboard/layout",
        "/admin/api/dashboard/widgets/echo/data",
        "/admin/api/dashboard/widgets/echo/export.csv",
    ] {
        let r = api_support::get(f, uri, None).await;
        assert_error(&r, 401, "unauthenticated");
        assert!(r.body["error"]["login_url"].is_string(), "{uri}: {}", r.raw);
    }
}

#[tokio::test]
async fn an_unknown_widget_and_an_unexportable_one_are_not_found() {
    let who = browser("dash_missing").await;

    assert_error(
        &get(&who, "/admin/api/dashboard/widgets/nope/data").await,
        404,
        "not_found",
    );
    assert_error(
        &get(&who, "/admin/api/dashboard/widgets/nope/export.csv").await,
        404,
        "not_found",
    );
    // A KPI has no rows to export.
    assert_error(
        &get(&who, "/admin/api/dashboard/widgets/plain_kpi/export.csv").await,
        404,
        "not_found",
    );
}

#[tokio::test]
async fn saving_a_layout_needs_a_csrf_token() {
    let f = boot().await;
    let who = browser("dash_layout_errors").await;

    let no_csrf = who
        .send_without_csrf(
            f,
            Method::PUT,
            "/admin/api/dashboard/layout",
            Some(json!([])),
        )
        .await;

    assert_error(&no_csrf, 403, "csrf_failed");
}
