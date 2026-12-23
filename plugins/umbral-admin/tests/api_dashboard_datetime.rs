//! The date-and-time range widget filter.
//!
//! A date range (`start` / `end`) is whole days. Some widgets need a window
//! with a time of day ("the last deploy window, 08:00 to 17:30"), so a widget can
//! declare `WidgetFilter::datetime_range()`. It writes `from` and `to`, and the
//! data closure reads them back TYPED through
//! `WidgetParams::datetime_range() -> Option<(DateTime<Utc>, DateTime<Utc>)>`,
//! never as strings it has to parse.
//!
//! Rules this file pins:
//! - an RFC 3339 instant keeps its offset's meaning (`+03:00` is converted);
//! - a naive local-looking value (`2026-03-01T08:00`) is read as UTC, because
//!   the server has no time zone for the browser; a client that cares sends an
//!   offset;
//! - a half range, an unparseable end, or an end before the start is "no
//!   range", not an error and not a guess.

#![allow(dead_code)]

mod api_support;

use api_support::{Browser, Reply, signed_in, sqlite_pool};
use tokio::sync::OnceCell;

use umbral_admin::{
    AdminPlugin, BarPayload, ChartPoint, Series, Widget, WidgetDataFn, WidgetFilter, WidgetKind,
    WidgetPayload,
};
use umbral_auth::{AuthPlugin, AuthUser};
use umbral_sessions::SessionsPlugin;

static BOOT: OnceCell<axum::Router> = OnceCell::const_new();

fn windowed() -> Widget {
    Widget::new(
        "windowed",
        "Windowed",
        WidgetKind::Bar,
        WidgetDataFn::with_params(|_user, params| async move {
            let window = params
                .datetime_range()
                .map(|(from, to)| format!("{}..{}", from.to_rfc3339(), to.to_rfc3339()))
                .unwrap_or_else(|| "none".to_string());
            WidgetPayload::Bar(BarPayload {
                series: vec![Series {
                    name: format!("window={window}"),
                    points: vec![ChartPoint {
                        x: "x".to_string(),
                        y: 1.0,
                    }],
                }],
                x_type: "t".to_string(),
            })
        }),
    )
    .filter(WidgetFilter::datetime_range())
}

async fn boot() -> &'static axum::Router {
    BOOT.get_or_init(|| async {
        let settings = umbral::Settings::from_env().expect("settings");
        let pool = sqlite_pool("api_dashboard_datetime").await;
        let app = umbral::App::builder()
            .settings(settings)
            .database("default", pool)
            .plugin(AuthPlugin::<AuthUser>::default())
            .plugin(SessionsPlugin::default().without_auto_layer())
            .plugin(AdminPlugin::default().register_widget(windowed()))
            .build()
            .expect("App::build");
        umbral::migrate::create_tables_for_tests()
            .await
            .expect("create the test schema");
        app.into_router()
    })
    .await
}

/// Choices are remembered per user, so each test signs in as its own.
async fn browser(name: &str) -> Browser {
    signed_in(boot().await, name, true, false).await
}

async fn data(who: &Browser, query: &str) -> Reply {
    let uri = if query.is_empty() {
        "/admin/api/dashboard/widgets/windowed/data".to_string()
    } else {
        format!("/admin/api/dashboard/widgets/windowed/data?{query}")
    };
    who.get(boot().await, &uri).await
}

fn window(r: &Reply) -> &str {
    r.body["payload"]["series"][0]["name"]
        .as_str()
        .unwrap_or_else(|| panic!("no series name in {}", r.raw))
}

#[tokio::test]
async fn the_catalog_advertises_a_datetime_range() {
    let who = browser("dt_catalog").await;

    let r = who.get(boot().await, "/admin/api/dashboard/catalog").await;

    assert_eq!(r.status.as_u16(), 200, "body: {}", r.raw);
    let entry = r
        .body
        .as_array()
        .and_then(|all| all.iter().find(|w| w["key"] == "windowed"))
        .unwrap_or_else(|| panic!("no `windowed` widget: {}", r.raw));
    let filters = entry["filters"].as_array().expect("filters");
    assert_eq!(filters.len(), 1, "{entry}");
    assert_eq!(filters[0]["kind"], "datetime_range", "{entry}");
    assert!(filters[0]["label"].is_string(), "{entry}");
}

#[tokio::test]
async fn an_rfc3339_range_reaches_the_closure_as_utc_instants() {
    let who = browser("dt_rfc3339").await;

    // 12:30 at +03:00 is 09:30 UTC.
    let r = data(
        &who,
        "from=2026-03-01T00:00:00Z&to=2026-03-02T12:30:00%2B03:00",
    )
    .await;

    assert_eq!(r.status.as_u16(), 200, "body: {}", r.raw);
    assert_eq!(
        window(&r),
        "window=2026-03-01T00:00:00+00:00..2026-03-02T09:30:00+00:00"
    );
}

#[tokio::test]
async fn a_naive_time_is_read_as_utc() {
    let who = browser("dt_naive").await;

    let r = data(&who, "from=2026-03-01T08:00&to=2026-03-01T17:30:15").await;

    assert_eq!(
        window(&r),
        "window=2026-03-01T08:00:00+00:00..2026-03-01T17:30:15+00:00",
        "{}",
        r.raw
    );
}

#[tokio::test]
async fn a_half_range_a_bad_end_or_a_backwards_range_is_no_range() {
    let who = browser("dt_invalid").await;

    for query in [
        "from=2026-03-01T00:00:00Z",
        "to=2026-03-01T00:00:00Z",
        "from=2026-03-01T00:00:00Z&to=not-a-time",
        "from=2026-03-02T00:00:00Z&to=2026-03-01T00:00:00Z",
    ] {
        let r = data(&who, query).await;
        assert_eq!(r.status.as_u16(), 200, "{query}: {}", r.raw);
        assert_eq!(window(&r), "window=none", "{query}");
    }
}

#[tokio::test]
async fn the_range_is_reported_and_remembered_like_the_other_filters() {
    let who = browser("dt_sticky").await;
    let first = data(&who, "from=2026-04-01T00:00:00Z&to=2026-04-02T00:00:00Z").await;

    // The client is told what is in force...
    let filter = first.body["filters"]
        .as_array()
        .and_then(|all| all.iter().find(|f| f["kind"] == "datetime_range"))
        .unwrap_or_else(|| panic!("no datetime_range filter: {}", first.raw))
        .clone();
    assert_eq!(filter["active_start"], "2026-04-01T00:00:00Z");
    assert_eq!(filter["active_end"], "2026-04-02T00:00:00Z");

    // ...and a bare request lands on the window this user last picked.
    let again = data(&who, "").await;
    assert_eq!(
        window(&again),
        "window=2026-04-01T00:00:00+00:00..2026-04-02T00:00:00+00:00",
        "{}",
        again.raw
    );
}
