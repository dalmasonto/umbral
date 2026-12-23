//! The dashboard layout through the JSON API: what `PUT /api/dashboard/layout`
//! accepts, and how `GET /api/dashboard/catalog` applies the saved arrangement.
//!
//! A viewer's layout is a preference, never a permission, and the two admins read
//! it through ONE function (`view::apply_saved_layout`), so the single-page
//! admin shows the arrangement the template admin saved. What these tests pin:
//!
//! - the catalog lists saved widgets first, in saved order and at their saved
//!   size, then every other widget in registration order; `span` is the size in
//!   force and `default_span` stays the registered size;
//! - a stored entry for a widget that is gone, or that the viewer may not see, is
//!   ignored when reading, and a stored span the `PUT` would refuse is not drawn:
//!   that widget keeps its default size and the next save replaces the entry;
//! - writing is stricter than reading: each bad entry is a `422` keyed
//!   `layout[i]`, an unknown and a forbidden widget are refused in the SAME words,
//!   a widget appears at most once, nothing is saved when anything is refused,
//!   and `[]` resets to the default arrangement.

#![allow(dead_code)]

mod api_support;

use api_support::{Browser, Reply, signed_in, sqlite_pool};
use axum::http::Method;
use serde_json::{Value, json};
use tokio::sync::OnceCell;

use umbral_admin::{
    AdminPlugin, BarPayload, ChartPoint, Series, Widget, WidgetDataFn, WidgetKind, WidgetPayload,
};
use umbral_auth::{AuthPlugin, AuthUser};
use umbral_sessions::SessionsPlugin;

static BOOT: OnceCell<axum::Router> = OnceCell::const_new();

fn widget(key: &'static str, cols: u8, rows: u8) -> Widget {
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
    .with_span(cols, rows)
}

async fn boot() -> &'static axum::Router {
    BOOT.get_or_init(|| async {
        let settings = umbral::Settings::from_env().expect("settings");
        let pool = sqlite_pool("api_dashboard_layout").await;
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
                    // Registered in this order, each at its own default size.
                    .register_widget(widget("alpha", 3, 1))
                    .register_widget(widget("beta", 4, 2))
                    .register_widget(widget("gamma", 5, 3))
                    // Only a superuser may see this one.
                    .register_widget(widget("hidden", 6, 1).superuser_only()),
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
async fn browser(name: &str) -> Browser {
    signed_in(boot().await, name, true, false).await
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

fn entry<'a>(catalog: &'a [Value], key: &str) -> &'a Value {
    catalog
        .iter()
        .find(|e| e["key"] == key)
        .unwrap_or_else(|| panic!("no `{key}` in {catalog:?}"))
}

fn at(key: &str, cols: u64, rows: u64) -> Value {
    json!({ "key": key, "span": { "cols": cols, "rows": rows } })
}

/// Assert a `422` in the standard envelope and return its `fields`.
fn refused(r: &Reply, context: &str) -> Value {
    assert_eq!(r.status.as_u16(), 422, "{context}: {}", r.raw);
    assert_eq!(r.body["error"]["code"], "validation_failed", "{context}");
    r.body["error"]["fields"].clone()
}

/// Write `layout` straight into the viewer's preferences, the way a layout saved
/// before a plugin was uninstalled is still there.
async fn store_directly(username: &str, layout: &str) {
    boot().await;
    let user_id: i64 = sqlx::query_scalar("SELECT id FROM auth_user WHERE username = ?")
        .bind(username)
        .fetch_one(&umbral::db::pool())
        .await
        .expect("user id");
    let mut prefs = umbral_admin::models::fetch_or_default(user_id)
        .await
        .expect("read prefs");
    prefs.dashboard_layout = layout.to_string();
    umbral_admin::models::upsert(prefs)
        .await
        .expect("write the layout");
}

#[tokio::test]
async fn without_a_saved_layout_the_catalog_is_in_registration_order_at_the_default_size() {
    let who = browser("lay_none").await;

    let c = catalog(&who).await;

    // The superuser-only widget is not offered to this viewer at all.
    assert_eq!(keys(&c), vec!["alpha", "beta", "gamma"]);
    for e in &c {
        assert_eq!(e["span"], e["default_span"], "{e}");
    }
    assert_eq!(entry(&c, "gamma")["span"], json!({ "cols": 5, "rows": 3 }));
}

#[tokio::test]
async fn a_saved_layout_orders_and_sizes_the_catalog_and_the_default_stays() {
    let who = browser("lay_saved").await;
    let saved = put(&who, json!([at("gamma", 6, 2), at("alpha", 12, 1)])).await;
    assert_eq!(saved.status.as_u16(), 200, "body: {}", saved.raw);

    let c = catalog(&who).await;

    // Saved widgets first, in saved order; the rest after, in registration order.
    assert_eq!(keys(&c), vec!["gamma", "alpha", "beta"]);
    assert_eq!(entry(&c, "gamma")["span"], json!({ "cols": 6, "rows": 2 }));
    assert_eq!(entry(&c, "alpha")["span"], json!({ "cols": 12, "rows": 1 }));
    // A widget the layout does not mention keeps the size it was registered with.
    assert_eq!(entry(&c, "beta")["span"], json!({ "cols": 4, "rows": 2 }));
    // `default_span` never carries a saved size: "Reset" goes back to it.
    assert_eq!(
        entry(&c, "gamma")["default_span"],
        json!({ "cols": 5, "rows": 3 })
    );
    assert_eq!(
        entry(&c, "alpha")["default_span"],
        json!({ "cols": 3, "rows": 1 })
    );
}

#[tokio::test]
async fn a_stored_entry_for_a_gone_or_forbidden_widget_is_ignored_when_reading() {
    let who = browser("lay_stale").await;
    store_directly(
        "lay_stale",
        r#"[
            {"key":"no_such_widget","span":{"cols":12,"rows":4}},
            {"key":"hidden","span":{"cols":12,"rows":4}},
            {"key":"beta","span":{"cols":2,"rows":1}}
        ]"#,
    )
    .await;

    let c = catalog(&who).await;

    // A layout is a preference, not a permission: it cannot conjure a widget the
    // viewer may not see, nor one that no longer exists.
    assert_eq!(keys(&c), vec!["beta", "alpha", "gamma"]);
    assert_eq!(entry(&c, "beta")["span"], json!({ "cols": 2, "rows": 1 }));
}

#[tokio::test]
async fn an_off_grid_stored_span_falls_back_to_the_default_and_the_next_save_replaces_it() {
    let who = browser("lay_offgrid").await;
    store_directly(
        "lay_offgrid",
        r#"[
            {"key":"alpha","span":{"cols":0,"rows":1}},
            {"key":"beta","span":{"cols":40,"rows":2}},
            {"key":"gamma","span":{"cols":6,"rows":0}}
        ]"#,
    )
    .await;

    let c = catalog(&who).await;

    // The read side only hands out spans the write side accepts. A refused one is
    // not clamped into a sliver nobody declared and does not fail the dashboard:
    // the widget keeps its saved position and its own default size.
    assert_eq!(keys(&c), vec!["alpha", "beta", "gamma"]);
    assert_eq!(entry(&c, "alpha")["span"], json!({ "cols": 3, "rows": 1 }));
    assert_eq!(entry(&c, "beta")["span"], json!({ "cols": 4, "rows": 2 }));
    assert_eq!(entry(&c, "gamma")["span"], json!({ "cols": 5, "rows": 3 }));
    for e in &c {
        assert_eq!(e["span"], e["default_span"], "{e}");
    }

    // A reorder, as the client sends it (every widget with the span it was just
    // told), is accepted and replaces the stored layout.
    let reordered: Vec<Value> = c
        .iter()
        .rev()
        .map(|e| json!({ "key": e["key"], "span": e["span"] }))
        .collect();
    let saved = put(&who, Value::Array(reordered.clone())).await;
    assert_eq!(saved.status.as_u16(), 200, "body: {}", saved.raw);
    let read = who.get(boot().await, LAYOUT).await;
    assert_eq!(read.body, Value::Array(reordered), "{}", read.raw);
    assert_eq!(keys(&catalog(&who).await), vec!["gamma", "beta", "alpha"]);
}

#[tokio::test]
async fn a_stored_span_on_the_edge_of_the_grid_is_drawn_as_saved() {
    let who = browser("lay_edge").await;
    store_directly(
        "lay_edge",
        r#"[{"key":"alpha","span":{"cols":12,"rows":255}},{"key":"beta","span":{"cols":1,"rows":1}}]"#,
    )
    .await;

    let c = catalog(&who).await;

    // Exactly what the `PUT` accepts is exactly what is drawn.
    assert_eq!(
        entry(&c, "alpha")["span"],
        json!({ "cols": 12, "rows": 255 })
    );
    assert_eq!(entry(&c, "beta")["span"], json!({ "cols": 1, "rows": 1 }));
}

#[tokio::test]
async fn a_bad_entry_is_a_422_keyed_by_its_position_and_the_good_ones_are_not() {
    let who = browser("lay_shape").await;

    let r = put(
        &who,
        json!([
            at("alpha", 6, 1),
            { "key": "beta" },
            { "span": { "cols": 3, "rows": 1 } },
            "gamma",
        ]),
    )
    .await;

    let fields = refused(&r, "shape");
    assert!(fields.get("layout[0]").is_none(), "{fields}");
    for index in [1, 2, 3] {
        let key = format!("layout[{index}]");
        assert!(
            fields[&key].as_array().is_some_and(|m| !m.is_empty()),
            "expected a problem with {key}: {fields}"
        );
    }
}

#[tokio::test]
async fn columns_and_rows_are_bounded() {
    let who = browser("lay_bounds").await;

    for (span, word) in [
        (json!({ "cols": 0, "rows": 1 }), "span.cols"),
        (json!({ "cols": 13, "rows": 1 }), "span.cols"),
        (json!({ "cols": "6", "rows": 1 }), "span.cols"),
        (json!({ "cols": 1.5, "rows": 1 }), "span.cols"),
        (json!({ "cols": 6, "rows": 0 }), "span.rows"),
        (json!({ "cols": 6, "rows": 256 }), "span.rows"),
        (json!({ "cols": 6 }), "span.rows"),
    ] {
        let r = put(&who, json!([{ "key": "alpha", "span": span.clone() }])).await;

        let fields = refused(&r, &span.to_string());
        let message = fields["layout[0]"][0].as_str().unwrap_or_default();
        assert!(message.contains(word), "{span}: {message}");
    }

    // The edges themselves are fine.
    let r = put(&who, json!([at("alpha", 1, 1), at("beta", 12, 255)])).await;
    assert_eq!(r.status.as_u16(), 200, "body: {}", r.raw);
}

#[tokio::test]
async fn an_unknown_and_a_forbidden_widget_are_refused_in_the_same_words() {
    let who = browser("lay_forbidden").await;
    let root = signed_in(boot().await, "lay_root", true, true).await;

    let unknown = put(&who, json!([at("no_such_widget", 3, 1)])).await;
    let forbidden = put(&who, json!([at("hidden", 3, 1)])).await;

    // The answer must not tell the two apart: it would reveal which hidden
    // widgets exist.
    assert_eq!(
        refused(&unknown, "unknown")["layout[0]"],
        refused(&forbidden, "forbidden")["layout[0]"]
    );
    // Someone who may see it can place it.
    let allowed = put(&root, json!([at("hidden", 3, 1)])).await;
    assert_eq!(allowed.status.as_u16(), 200, "body: {}", allowed.raw);
}

#[tokio::test]
async fn a_widget_may_appear_once() {
    let who = browser("lay_dupe").await;

    let r = put(
        &who,
        json!([at("alpha", 3, 1), at("beta", 3, 1), at("alpha", 6, 1)]),
    )
    .await;

    let fields = refused(&r, "duplicate");
    assert!(fields.get("layout[0]").is_none(), "{fields}");
    assert!(fields.get("layout[1]").is_none(), "{fields}");
    assert!(fields["layout[2]"].is_array(), "{fields}");
}

#[tokio::test]
async fn a_layout_that_is_not_an_array_is_a_422() {
    let who = browser("lay_not_array").await;

    for body in [
        json!({ "key": "alpha" }),
        json!("alpha"),
        json!(7),
        json!(null),
    ] {
        let r = put(&who, body.clone()).await;

        let fields = refused(&r, &body.to_string());
        assert!(fields["layout"].is_array(), "{body}: {fields}");
    }
}

#[tokio::test]
async fn nothing_is_saved_when_anything_is_refused() {
    let who = browser("lay_atomic").await;
    put(&who, json!([at("beta", 6, 2)])).await;

    let r = put(&who, json!([at("gamma", 6, 2), at("no_such_widget", 3, 1)])).await;
    refused(&r, "one bad entry");

    // The earlier, valid layout is still the one in force.
    let c = catalog(&who).await;
    assert_eq!(keys(&c), vec!["beta", "alpha", "gamma"]);
    assert_eq!(entry(&c, "beta")["span"], json!({ "cols": 6, "rows": 2 }));
}

#[tokio::test]
async fn an_empty_layout_resets_to_the_default_arrangement() {
    let who = browser("lay_reset").await;
    put(&who, json!([at("gamma", 12, 1), at("beta", 6, 2)])).await;
    assert_eq!(keys(&catalog(&who).await), vec!["gamma", "beta", "alpha"]);

    let r = put(&who, json!([])).await;

    assert_eq!(r.status.as_u16(), 200, "body: {}", r.raw);
    let c = catalog(&who).await;
    assert_eq!(keys(&c), vec!["alpha", "beta", "gamma"]);
    assert_eq!(
        entry(&c, "gamma")["span"],
        entry(&c, "gamma")["default_span"]
    );
    let read = who.get(boot().await, LAYOUT).await;
    assert_eq!(read.body, json!([]), "{}", read.raw);
}

#[tokio::test]
async fn what_is_stored_is_the_validated_layout_not_the_bytes_sent() {
    let who = browser("lay_normalised").await;

    let r = put(
        &who,
        json!([{ "key": "alpha", "span": { "cols": 6, "rows": 2, "x": 1 }, "junk": true }]),
    )
    .await;
    assert_eq!(r.status.as_u16(), 200, "body: {}", r.raw);

    let read = who.get(boot().await, LAYOUT).await;
    assert_eq!(read.body, json!([at("alpha", 6, 2)]), "{}", read.raw);
}
