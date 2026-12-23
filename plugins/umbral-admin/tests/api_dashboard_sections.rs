//! Dashboard sections through the JSON API: how `GET /api/dashboard/catalog`
//! groups the widgets a developer declared in sections, and what
//! `PUT /api/dashboard/layout` refuses.
//!
//! A single-page client draws one heading per section, so the catalog says which
//! section each entry is in (`section: { index, title, subtitle }`) and runs
//! section by section. What these tests pin:
//!
//! - the list follows the order the developer declared the sections, each entry
//!   carries its section, and `index` is the section's declared position, so two
//!   sections that share a title stay two groups;
//! - a section whose every widget the viewer may not see is absent, and the
//!   viewer's numbers keep the gap;
//! - a widget a custom view declares is not on the dashboard (it is listed by that
//!   view's own endpoint), but the data endpoint still serves it by key;
//! - the saved layout arranges each section on its own and never moves a widget
//!   out of its section, however the stored order reads;
//! - writing is stricter than reading: a layout that puts a widget after one from
//!   a later section is refused (`422`, keyed `layout[i]`, "A widget stays in its
//!   section."), and nothing is saved.

#![allow(dead_code)]

mod api_support;

use api_support::{Browser, Reply, signed_in, sqlite_pool};
use axum::http::Method;
use serde_json::{Value, json};
use tokio::sync::OnceCell;

use umbral_admin::{
    AdminPlugin, AdminView, BarPayload, ChartPoint, Series, Widget, WidgetDataFn, WidgetKind,
    WidgetPayload, WidgetSection,
};
use umbral_auth::{AuthPlugin, AuthUser};
use umbral_sessions::SessionsPlugin;

static BOOT: OnceCell<axum::Router> = OnceCell::const_new();

fn widget(key: &'static str) -> Widget {
    Widget::new(
        key,
        key,
        WidgetKind::Bar,
        WidgetDataFn::with_params(|_user, _params| async move {
            WidgetPayload::Bar(BarPayload {
                series: vec![Series {
                    name: "x".to_string(),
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
    .with_span(4, 1)
}

/// The dashboard this file draws, in the order it is declared:
///
/// | index | title        | widgets                         |
/// |-------|--------------|---------------------------------|
/// | 0     | Key figures  | `a1`, `a2`, `a3` (subtitle set) |
/// | 1     | Staff only   | `s1` (superuser only)           |
/// | 2     | Trends       | `b1`, `b2`                      |
/// | 3     | Trends       | `c1` (same title as index 2)    |
/// | 4     | Widgets      | `loose` (`register_widget`)     |
///
/// plus `v1`, which belongs to a custom view and so to no dashboard section: it is
/// not listed, but it is still served by key.
async fn boot() -> &'static axum::Router {
    BOOT.get_or_init(|| async {
        let settings = umbral::Settings::from_env().expect("settings");
        let pool = sqlite_pool("api_dashboard_sections").await;
        let app = umbral::App::builder()
            .settings(settings)
            .database("default", pool)
            .plugin(AuthPlugin::<AuthUser>::default())
            .plugin(SessionsPlugin::default().without_auto_layer())
            .plugin(
                AdminPlugin::default()
                    // This test pins the exact sections it declares (index 0 is "Key figures"), so the
                    // default "At a glance" section stays out of it (it has its own tests in
                    // `default_widgets*.rs`).
                    .no_default_widgets()
                    .dashboard_section(
                        WidgetSection::new("Key figures")
                            .subtitle("What happened this month")
                            .widget(widget("a1"))
                            .widget(widget("a2"))
                            .widget(widget("a3")),
                    )
                    .dashboard_section(
                        WidgetSection::new("Staff only").widget(widget("s1").superuser_only()),
                    )
                    .dashboard_section(
                        WidgetSection::new("Trends")
                            .widget(widget("b1"))
                            .widget(widget("b2")),
                    )
                    .dashboard_section(WidgetSection::new("Trends").widget(widget("c1")))
                    .register_widget(widget("loose"))
                    .view(
                        AdminView::new("reports/sales", "Sales report")
                            .section(WidgetSection::new("This month").widget(widget("v1"))),
                    ),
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

/// A layout is per user, so each test signs in as its own.
async fn staff(name: &str) -> Browser {
    signed_in(boot().await, name, true, false).await
}

async fn superuser(name: &str) -> Browser {
    signed_in(boot().await, name, true, true).await
}

const LAYOUT: &str = "/admin/api/dashboard/layout";
const CATALOG: &str = "/admin/api/dashboard/catalog";

async fn put(who: &Browser, layout: Value) -> Reply {
    who.send(boot().await, Method::PUT, LAYOUT, Some(layout))
        .await
}

async fn catalog(who: &Browser) -> Vec<Value> {
    let r = who.get(boot().await, CATALOG).await;
    assert_eq!(r.status.as_u16(), 200, "body: {}", r.raw);
    r.body.as_array().expect("a catalog array").clone()
}

fn keys(catalog: &[Value]) -> Vec<&str> {
    catalog
        .iter()
        .map(|e| e["key"].as_str().expect("key"))
        .collect()
}

/// `key -> section index`, `null` for a widget in no section.
fn sections_of(catalog: &[Value]) -> Vec<(&str, Option<u64>)> {
    catalog
        .iter()
        .map(|e| {
            (
                e["key"].as_str().expect("key"),
                e["section"]["index"].as_u64(),
            )
        })
        .collect()
}

fn at(key: &str) -> Value {
    json!({ "key": key, "span": { "cols": 4, "rows": 1 } })
}

fn refused(r: &Reply, context: &str) -> Value {
    assert_eq!(r.status.as_u16(), 422, "{context}: {}", r.raw);
    assert_eq!(r.body["error"]["code"], "validation_failed", "{context}");
    r.body["error"]["fields"].clone()
}

/// Write `layout` straight into the viewer's preferences, the way a layout saved
/// before the sections were declared is still there.
async fn store_directly(username: &str, layout: &str) {
    boot().await;
    let user_id: i64 = sqlx::query_scalar("SELECT id FROM auth_user WHERE username = ?")
        .bind(username)
        .fetch_one(&umbral::db::pool())
        .await
        .expect("the viewer's row");
    let mut prefs = umbral_admin::models::fetch_or_default(user_id)
        .await
        .expect("prefs");
    prefs.dashboard_layout = layout.to_string();
    umbral_admin::models::upsert(prefs).await.expect("store");
}

#[tokio::test]
async fn the_catalog_runs_section_by_section_and_says_which_section_each_entry_is_in() {
    let who = staff("sec_plain").await;

    let c = catalog(&who).await;

    // The staff-only section is absent for this viewer; the rest follow the
    // order they were declared in, the section-less widget last.
    assert_eq!(
        keys(&c),
        ["a1", "a2", "a3", "b1", "b2", "c1", "loose"],
        "{c:?}"
    );
    let first = &c[0]["section"];
    assert_eq!(first["index"], 0, "{first}");
    assert_eq!(first["title"], "Key figures", "{first}");
    assert_eq!(first["subtitle"], "What happened this month", "{first}");
    // A section declared without a subtitle says so with `null`, never omits it.
    let trends = &c[3]["section"];
    assert_eq!(trends["title"], "Trends", "{trends}");
    assert!(trends["subtitle"].is_null(), "{trends}");
    assert!(trends.get("subtitle").is_some(), "{trends}");
}

#[tokio::test]
async fn two_sections_with_the_same_title_stay_two_groups_by_index() {
    let who = staff("sec_twins").await;

    let c = catalog(&who).await;

    let by_key = sections_of(&c);
    let index = |key: &str| {
        by_key
            .iter()
            .find(|(k, _)| *k == key)
            .and_then(|(_, i)| *i)
            .unwrap_or_else(|| panic!("no section for {key}: {by_key:?}"))
    };
    assert_eq!(index("b1"), index("b2"));
    assert_ne!(
        index("b1"),
        index("c1"),
        "both are titled `Trends`, but they are two declared sections: {by_key:?}"
    );
    assert_eq!(c[3]["section"]["title"], c[5]["section"]["title"]);
}

#[tokio::test]
async fn a_section_the_viewer_may_not_see_is_absent_and_the_numbers_keep_the_gap() {
    let plain = staff("sec_gap_staff").await;
    let root = superuser("sec_gap_root").await;

    let seen_by_staff = catalog(&plain).await;
    let seen_by_root = catalog(&root).await;

    assert!(!keys(&seen_by_staff).contains(&"s1"), "{seen_by_staff:?}");
    assert_eq!(
        sections_of(&seen_by_staff)
            .iter()
            .map(|(_, i)| *i)
            .collect::<Vec<_>>(),
        [
            Some(0),
            Some(0),
            Some(0),
            Some(2),
            Some(2),
            Some(3),
            Some(4)
        ],
        "index 1 is the section this viewer may not see: {seen_by_staff:?}"
    );
    assert!(keys(&seen_by_root).contains(&"s1"), "{seen_by_root:?}");
    let s1 = seen_by_root
        .iter()
        .find(|e| e["key"] == "s1")
        .expect("s1 for the superuser");
    assert_eq!(s1["section"]["index"], 1);
    assert_eq!(s1["section"]["title"], "Staff only");
}

#[tokio::test]
async fn a_custom_views_widget_is_not_on_the_dashboard_but_is_still_served_by_key() {
    let who = staff("sec_view_widget").await;

    let c = catalog(&who).await;
    let data = who
        .get(boot().await, "/admin/api/dashboard/widgets/v1/data")
        .await;

    assert!(!keys(&c).contains(&"v1"), "{c:?}");
    // `register_widget` puts its widget in the implicit "Widgets" section.
    let loose = c.iter().find(|e| e["key"] == "loose").expect("loose");
    assert_eq!(loose["section"]["title"], "Widgets", "{loose}");
    // Every listed entry is in a section.
    assert!(c.iter().all(|e| e["section"].is_object()), "{c:?}");
    assert_eq!(data.status.as_u16(), 200, "body: {}", data.raw);
    assert_eq!(data.body["key"], "v1", "{}", data.raw);
}

#[tokio::test]
async fn a_saved_layout_arranges_each_section_on_its_own() {
    let who = staff("sec_arrange").await;
    // The viewer reorders two sections at once and resizes one widget.
    let saved = put(
        &who,
        json!([
            at("a3"),
            { "key": "a1", "span": { "cols": 12, "rows": 2 } },
            at("b2"),
            at("b1"),
        ]),
    )
    .await;
    assert_eq!(saved.status.as_u16(), 200, "body: {}", saved.raw);

    let c = catalog(&who).await;

    // Saved widgets first inside their own section, in saved order; the one the
    // layout does not mention (`a2`) after them; section order untouched.
    assert_eq!(
        keys(&c),
        ["a3", "a1", "a2", "b2", "b1", "c1", "loose"],
        "{c:?}"
    );
    let a1 = c.iter().find(|e| e["key"] == "a1").expect("a1");
    assert_eq!(a1["span"], json!({ "cols": 12, "rows": 2 }), "{a1}");
    assert_eq!(a1["default_span"], json!({ "cols": 4, "rows": 1 }), "{a1}");
    assert_eq!(a1["section"]["index"], 0, "still in its own section: {a1}");
}

#[tokio::test]
async fn a_stored_layout_that_crosses_sections_is_still_drawn_in_its_sections() {
    // Older data, or a hand-edited row: reading is lenient where writing is not.
    let who = staff("sec_stored").await;
    store_directly(
        "sec_stored",
        &json!([at("c1"), at("b1"), at("a2"), at("loose"), at("a1")]).to_string(),
    )
    .await;

    let c = catalog(&who).await;

    assert_eq!(
        keys(&c),
        ["a2", "a1", "a3", "b1", "b2", "c1", "loose"],
        "each section is arranged by the saved order of ITS widgets, and the \
         sections stay in the order they were declared: {c:?}"
    );
}

#[tokio::test]
async fn a_layout_that_moves_a_widget_out_of_its_section_is_refused_and_not_saved() {
    let who = staff("sec_refused").await;

    // `a2` comes back after a widget from a later section.
    let crossed = put(&who, json!([at("a1"), at("b1"), at("a2")])).await;

    let fields = refused(&crossed, "a2 after b1");
    assert_eq!(fields["layout[2]"][0], "A widget stays in its section.");
    assert_eq!(fields.as_object().map(|o| o.len()), Some(1), "{fields}");
    let stored = who.get(boot().await, LAYOUT).await;
    assert_eq!(stored.body, json!([]), "nothing was saved: {}", stored.raw);

    // A section placed before an earlier one is refused at the entry that breaks
    // the order.
    let backwards = put(&who, json!([at("b1"), at("a1")])).await;
    let fields = refused(&backwards, "a1 after b1");
    assert_eq!(fields["layout[1]"][0], "A widget stays in its section.");
}

#[tokio::test]
async fn a_layout_that_keeps_each_section_together_in_order_is_accepted() {
    let who = staff("sec_accepted").await;

    // Every section it names, in declaration order, in any order inside each,
    // and sections it skips.
    let all = put(
        &who,
        json!([at("a2"), at("a1"), at("b2"), at("c1"), at("loose")]),
    )
    .await;
    assert_eq!(all.status.as_u16(), 200, "body: {}", all.raw);

    // One section alone is a layout too.
    let one = put(&who, json!([at("c1")])).await;
    assert_eq!(one.status.as_u16(), 200, "body: {}", one.raw);
}

#[tokio::test]
async fn an_unknown_widget_is_still_unknown_and_does_not_move_the_order_check() {
    let who = staff("sec_unknown").await;

    // `s1` exists but this viewer may not see it; `ghost` exists nowhere. Both are
    // refused in the same words, and neither makes the entries around them look
    // out of order.
    let r = put(
        &who,
        json!([at("a1"), at("ghost"), at("s1"), at("a2"), at("b1")]),
    )
    .await;

    let fields = refused(&r, "unknown entries");
    assert_eq!(fields["layout[1]"][0], "Unknown widget.");
    assert_eq!(fields["layout[2]"][0], "Unknown widget.");
    assert_eq!(fields.as_object().map(|o| o.len()), Some(2), "{fields}");
}

#[tokio::test]
async fn a_custom_views_widget_cannot_be_placed_on_the_dashboard() {
    let who = staff("sec_view_placed").await;

    let r = put(&who, json!([at("a1"), at("v1")])).await;

    let fields = refused(&r, "a view's widget in a dashboard layout");
    assert_eq!(fields["layout[1]"][0], "Unknown widget.", "{fields}");
    assert_eq!(fields.as_object().map(|o| o.len()), Some(1), "{fields}");
}
