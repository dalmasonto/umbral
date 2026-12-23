//! The date-and-time range widget filter.
//!
//! A date range is whole days. Some widgets need a window with a time of day
//! ("the last deploy window, 08:00 to 17:30"), so a widget can declare
//! `WidgetFilter::datetime_range()`. It writes the SAME `start` and `end` the date
//! range does (one control, one pair of names, like the audit trail's window), and
//! the data closure reads them back TYPED through
//! `WidgetParams::datetime_range() -> Option<(DateTime<Utc>, DateTime<Utc>)>`,
//! never as strings it has to parse.
//!
//! The window is read by the SAME parser `GET audit` uses (`api/window.rs`), so
//! this file pins the strict rules:
//! - the parameters are `start` and `end`; the `from` / `to` pair of an earlier
//!   draft was never released and is not read;
//! - an RFC 3339 instant keeps its offset's meaning (`+03:00` is converted);
//! - a time with no offset, an unparseable end, an end not after the start, or
//!   one end alone is a `422` keyed `start` / `end`, on the data and on the
//!   export: never "no window", which would draw every row as if it were the
//!   answer;
//! - the same holds for a `date_range` widget's whole days, except that both
//!   days are included (one day is a valid pick): a day that is not `YYYY-MM-DD`,
//!   an end before the start, or one end alone is a `422`;
//! - a refused value is not remembered, and both ends empty is a deliberate
//!   clear;
//! - a widget declares one range filter, not two.

#![allow(dead_code)]

mod api_support;

use api_support::{Browser, Reply, session_cookie, signed_in, sqlite_pool};
use axum::http::Method;
use tokio::sync::OnceCell;

use umbral_admin::{
    AdminPlugin, BarPayload, ChartPoint, Series, Widget, WidgetDataFn, WidgetFilter, WidgetKind,
    WidgetPayload,
};
use umbral_auth::{AuthPlugin, AuthUser};
use umbral_sessions::SessionsPlugin;

static BOOT: OnceCell<axum::Router> = OnceCell::const_new();

fn one_bar(name: String) -> WidgetPayload {
    WidgetPayload::Bar(BarPayload {
        series: vec![Series {
            name,
            points: vec![ChartPoint {
                x: "x".to_string(),
                y: 1.0,
            }],
        }],
        x_type: "t".to_string(),
        ..Default::default()
    })
}

/// Reports the window its closure was handed, as the series name.
fn windowed() -> Widget {
    Widget::new(
        "windowed",
        "Windowed",
        WidgetKind::Bar,
        WidgetDataFn::with_params(|_user, params| async move {
            let window = params
                .datetime_range()
                .map(|(start, end)| format!("{}..{}", start.to_rfc3339(), end.to_rfc3339()))
                .unwrap_or_else(|| "none".to_string());
            one_bar(format!("window={window}"))
        }),
    )
    .filter(WidgetFilter::datetime_range())
}

/// A widget with a period strip AND a window, to see one carry the other.
fn carried() -> Widget {
    Widget::new(
        "carried",
        "Carried",
        WidgetKind::Bar,
        WidgetDataFn::with_params(|_user, _params| async move { one_bar("carried".to_string()) }),
    )
    .filter(WidgetFilter::period_default())
    .filter(WidgetFilter::datetime_range())
}

/// A whole-days range, whose `start` / `end` are plain days.
fn dated() -> Widget {
    Widget::new(
        "dated",
        "Dated",
        WidgetKind::Bar,
        WidgetDataFn::with_params(|_user, params| async move {
            let days = params
                .date_range()
                .map(|(start, end)| format!("{start}..{end}"))
                .unwrap_or_else(|| "none".to_string());
            one_bar(format!("days={days}"))
        }),
    )
    .filter(WidgetFilter::date_range())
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
            .plugin(
                AdminPlugin::default()
                    // These tests pin the exact widgets they register, so the default "At a glance"
                    // section stays out of them (it has its own tests in `default_widgets*.rs`).
                    .no_default_widgets()
                    .register_widget(windowed())
                    .register_widget(carried())
                    .register_widget(dated()),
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

/// Choices are remembered per user, so each test signs in as its own.
async fn browser(name: &str) -> Browser {
    signed_in(boot().await, name, true, false).await
}

async fn data(who: &Browser, query: &str) -> Reply {
    data_of(who, "windowed", query).await
}

async fn data_of(who: &Browser, widget: &str, query: &str) -> Reply {
    let uri = if query.is_empty() {
        format!("/admin/api/dashboard/widgets/{widget}/data")
    } else {
        format!("/admin/api/dashboard/widgets/{widget}/data?{query}")
    };
    who.get(boot().await, &uri).await
}

fn window(r: &Reply) -> &str {
    r.body["payload"]["series"][0]["name"]
        .as_str()
        .unwrap_or_else(|| panic!("no series name in {}", r.raw))
}

/// Assert a `422` in the standard envelope and return its `fields`.
fn refused(r: &Reply, context: &str) -> serde_json::Value {
    assert_eq!(r.status.as_u16(), 422, "{context}: {}", r.raw);
    assert_eq!(r.body["error"]["code"], "validation_failed", "{context}");
    r.body["error"]["fields"].clone()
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
        "start=2026-03-01T00:00:00Z&end=2026-03-02T12:30:00%2B03:00",
    )
    .await;

    assert_eq!(r.status.as_u16(), 200, "body: {}", r.raw);
    assert_eq!(
        window(&r),
        "window=2026-03-01T00:00:00+00:00..2026-03-02T09:30:00+00:00"
    );
}

#[tokio::test]
async fn a_time_with_no_offset_is_refused_not_read_as_utc() {
    let who = browser("dt_naive").await;

    for naive in [
        "2026-03-01T08:00",
        "2026-03-01T08:00:00",
        "2026-03-01",
        "08:00",
    ] {
        let r = data(&who, &format!("start={naive}&end=2026-03-02T00:00:00Z")).await;

        let fields = refused(&r, naive);
        let message = fields["start"][0].as_str().unwrap_or_default();
        assert!(message.contains("offset"), "{naive}: {message}");
        assert!(fields.get("end").is_none(), "{naive}: {fields}");
    }
}

#[tokio::test]
async fn a_bad_value_a_backwards_pair_or_one_end_alone_is_refused() {
    let who = browser("dt_invalid").await;

    for (query, field) in [
        // One end alone is half a window.
        ("start=2026-03-01T00:00:00Z", "end"),
        ("end=2026-03-01T00:00:00Z", "start"),
        // An end that cannot be read.
        ("start=2026-03-01T00:00:00Z&end=not-a-time", "end"),
        // An end that is not after the start: earlier, or the same instant.
        ("start=2026-03-02T00:00:00Z&end=2026-03-01T00:00:00Z", "end"),
        ("start=2026-03-01T00:00:00Z&end=2026-03-01T00:00:00Z", "end"),
    ] {
        let r = data(&who, query).await;

        let fields = refused(&r, query);
        assert!(
            fields[field].as_array().is_some_and(|m| !m.is_empty()),
            "{query}: expected a problem with `{field}`, got {fields}"
        );
    }
}

#[tokio::test]
async fn every_problem_is_reported_at_once() {
    let who = browser("dt_all_at_once").await;

    let r = data(&who, "start=nope&end=also-nope").await;

    let fields = refused(&r, "both bad");
    assert!(fields["start"].is_array(), "{fields}");
    assert!(fields["end"].is_array(), "{fields}");
}

#[tokio::test]
async fn a_plus_that_became_a_space_is_explained() {
    let who = browser("dt_plus").await;

    // A literal `+` in a URL is a space once decoded, so the offset is lost.
    let r = data(
        &who,
        "start=2026-03-01T00:00:00Z&end=2026-03-01T12:00:00+03:00",
    )
    .await;

    let fields = refused(&r, "a bare plus");
    let message = fields["end"][0].as_str().unwrap_or_default();
    assert!(message.contains("%2B"), "{message}");
}

#[tokio::test]
async fn the_export_refuses_the_same_window() {
    let who = browser("dt_export").await;

    let r = who
        .get(
            boot().await,
            "/admin/api/dashboard/widgets/windowed/export.csv?start=nope&end=nope",
        )
        .await;

    let fields = refused(&r, "export");
    assert!(fields["start"].is_array(), "{fields}");
    assert!(fields["end"].is_array(), "{fields}");
}

#[tokio::test]
async fn a_refused_window_is_not_remembered() {
    let who = browser("dt_refused_not_saved").await;
    data(&who, "start=2026-05-01T00:00:00Z&end=2026-05-02T00:00:00Z").await;

    let r = data(&who, "start=nope&end=nope").await;
    refused(&r, "refused");

    // The earlier, valid pick is still the one in force.
    let again = data(&who, "").await;
    assert_eq!(
        window(&again),
        "window=2026-05-01T00:00:00+00:00..2026-05-02T00:00:00+00:00",
        "{}",
        again.raw
    );
}

#[tokio::test]
async fn the_from_and_to_of_an_earlier_draft_are_not_read() {
    let who = browser("dt_from_to").await;

    // A well-formed window under the old names is no window at all, and it is
    // not remembered as one either.
    let r = data(&who, "from=2026-03-01T00:00:00Z&to=2026-03-02T00:00:00Z").await;
    assert_eq!(r.status.as_u16(), 200, "body: {}", r.raw);
    assert_eq!(window(&r), "window=none", "{}", r.raw);

    let again = data(&who, "").await;
    assert_eq!(window(&again), "window=none", "{}", again.raw);
}

#[tokio::test]
async fn another_control_carries_the_window_under_start_and_end() {
    // Touching the period chips must not reset the window: each chip's URL
    // carries the window's current ends, under the names the server reads.
    let cookie = session_cookie("dt_carry", true, false).await;

    let r = api_support::call(
        boot().await,
        Method::GET,
        "/admin/api/dashboard/widgets/carried/data?start=2026-06-01T00:00:00Z&end=2026-06-02T00:00:00Z",
        Some(&cookie),
        &[("hx-request", "true")],
        None,
    )
    .await;

    assert_eq!(r.status.as_u16(), 200, "body: {}", r.raw);
    assert!(r.raw.contains("start=2026-06-01T00"), "{}", r.raw);
    assert!(r.raw.contains("end=2026-06-02T00"), "{}", r.raw);
    assert!(
        !r.raw.contains("from=2026"),
        "the old pair must not be written: {}",
        r.raw
    );
}

#[tokio::test]
async fn a_window_can_be_cleared_and_the_clear_is_remembered() {
    let who = browser("dt_clear").await;
    data(&who, "start=2026-05-01T00:00:00Z&end=2026-05-02T00:00:00Z").await;

    // Both ends sent empty is a deliberate clear, not a refusal.
    let cleared = data(&who, "start=&end=").await;
    assert_eq!(cleared.status.as_u16(), 200, "body: {}", cleared.raw);
    assert_eq!(window(&cleared), "window=none", "{}", cleared.raw);

    let again = data(&who, "").await;
    assert_eq!(window(&again), "window=none", "{}", again.raw);
}

#[tokio::test]
async fn a_whole_days_range_keeps_its_plain_dates() {
    let who = browser("dt_dated").await;

    // A `date_range` widget's `start` / `end` are bare days, not instants.
    let r = data_of(&who, "dated", "start=2026-01-01&end=2026-01-31").await;

    assert_eq!(r.status.as_u16(), 200, "body: {}", r.raw);
    assert_eq!(window(&r), "days=2026-01-01..2026-01-31", "{}", r.raw);
}

#[tokio::test]
async fn a_day_that_is_not_a_calendar_day_is_refused() {
    let who = browser("dt_day_bad").await;

    for bad in [
        "2026-13-01",
        "2026-02-30",
        "2026-1-5",
        "23/12/2026",
        "2026-03-01T00:00:00Z",
        "yesterday",
    ] {
        let r = data_of(&who, "dated", &format!("start={bad}&end=2026-12-31")).await;

        let fields = refused(&r, bad);
        let message = fields["start"][0].as_str().unwrap_or_default();
        assert!(message.contains("YYYY-MM-DD"), "{bad}: {message}");
        assert!(fields.get("end").is_none(), "{bad}: {fields}");
    }
}

#[tokio::test]
async fn a_day_range_that_ends_early_or_has_one_end_is_refused() {
    let who = browser("dt_day_order").await;

    for (query, field) in [
        // An end before the start.
        ("start=2026-02-01&end=2026-01-01", "end"),
        // One end alone is half a range.
        ("start=2026-01-01", "end"),
        ("end=2026-01-31", "start"),
    ] {
        let r = data_of(&who, "dated", query).await;

        let fields = refused(&r, query);
        assert!(
            fields[field].as_array().is_some_and(|m| !m.is_empty()),
            "{query}: expected a problem with `{field}`, got {fields}"
        );
    }
}

#[tokio::test]
async fn both_days_of_a_day_range_are_included_so_one_day_is_a_valid_pick() {
    let who = browser("dt_day_inclusive").await;

    // A person who picks Dec 19 to Dec 19 means that one day, and a picker
    // that sends the two picked days as they are must not be refused.
    let one = data_of(&who, "dated", "start=2026-12-19&end=2026-12-19").await;
    assert_eq!(one.status.as_u16(), 200, "body: {}", one.raw);
    assert_eq!(window(&one), "days=2026-12-19..2026-12-19", "{}", one.raw);

    // The widget is told the two days exactly as picked, the end included.
    let range = data_of(&who, "dated", "start=2026-12-01&end=2026-12-19").await;
    assert_eq!(
        window(&range),
        "days=2026-12-01..2026-12-19",
        "{}",
        range.raw
    );
}

#[tokio::test]
async fn a_day_range_can_be_cleared_and_a_refused_one_is_not_remembered() {
    let who = browser("dt_day_clear").await;
    data_of(&who, "dated", "start=2026-05-01&end=2026-05-31").await;

    // A refused pick leaves the earlier one in force.
    let bad = data_of(&who, "dated", "start=nope&end=2026-05-31").await;
    refused(&bad, "refused");
    let kept = data_of(&who, "dated", "").await;
    assert_eq!(window(&kept), "days=2026-05-01..2026-05-31", "{}", kept.raw);

    // Both ends empty is a deliberate clear, and nothing is then reported as in
    // force.
    let cleared = data_of(&who, "dated", "start=&end=").await;
    assert_eq!(cleared.status.as_u16(), 200, "body: {}", cleared.raw);
    assert_eq!(window(&cleared), "days=none", "{}", cleared.raw);
    let range = cleared.body["filters"]
        .as_array()
        .and_then(|all| all.iter().find(|f| f["kind"] == "date_range"))
        .unwrap_or_else(|| panic!("no date_range filter: {}", cleared.raw));
    assert!(range.get("active_start").is_none(), "{range}");
    assert!(range.get("active_end").is_none(), "{range}");
    let again = data_of(&who, "dated", "").await;
    assert_eq!(window(&again), "days=none", "{}", again.raw);
}

#[test]
fn a_widget_cannot_declare_two_range_filters() {
    // A date range and a date-and-time range both write `start` / `end`, so a
    // request could not tell which one it answers. Declaring both fails when the
    // widget is built, at boot, not later as a dashboard showing the wrong window.
    let declared = std::panic::catch_unwind(|| {
        Widget::new(
            "both",
            "Both",
            WidgetKind::Bar,
            WidgetDataFn::with_params(|_user, _params| async move { one_bar("both".to_string()) }),
        )
        .filter(WidgetFilter::date_range())
        .filter(WidgetFilter::datetime_range())
    });
    let message = match declared {
        Ok(_) => panic!("two range filters on one widget were accepted"),
        Err(payload) => payload
            .downcast_ref::<String>()
            .cloned()
            .or_else(|| payload.downcast_ref::<&str>().map(|s| s.to_string()))
            .unwrap_or_default(),
    };
    assert!(message.contains("`both`"), "names the widget: {message}");
    assert!(
        message.contains("more than one range filter"),
        "says what is wrong: {message}"
    );
}

#[tokio::test]
async fn the_range_is_reported_and_remembered_like_the_other_filters() {
    let who = browser("dt_sticky").await;
    let first = data(&who, "start=2026-04-01T00:00:00Z&end=2026-04-02T00:00:00Z").await;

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
