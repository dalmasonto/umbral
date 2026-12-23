//! `GET <admin_base>/api/views/{path}` — a custom admin view as JSON.
//!
//! The views are real `AdminView`s registered on a real `AdminPlugin`, with
//! widgets of different permissions, and the viewers differ in what they hold:
//! no permission at all, one widget's permission, the view's own permission, and a
//! superuser. What is asserted is what the template page enforced and the single-
//! page admin now relies on: an unknown path is a 404, a view the viewer may not
//! open is a 403, and inside an open view a widget they may not see (and a section
//! left empty by that) is ABSENT, never an error.

// `builtin_total_models_widget` and `builtin_recent_users_widget` are deprecated since 0.0.14. This
// file keeps using them as ready-made sample widgets, which also keeps them covered until removal.
#![allow(deprecated)]

mod api_support;

use api_support::{Browser, Reply, get, grant_perm, signed_in, sqlite_pool};
use axum::http::Method;
use serde_json::{Value, json};
use tokio::sync::OnceCell;

use umbral_admin::{
    AdminPlugin, AdminView, CardPayload, Widget, WidgetDataFn, WidgetKind, WidgetPayload,
    WidgetSection, builtin_recent_users_widget, builtin_total_models_widget,
};
use umbral_auth::{AuthPlugin, AuthUser};
use umbral_permissions::PermissionsPlugin;
use umbral_sessions::SessionsPlugin;

/// A card widget with a key and a title; what it shows does not matter here.
fn widget(key: &'static str, title: &str) -> Widget {
    Widget::new(
        key,
        title,
        WidgetKind::Card,
        WidgetDataFn::new(|_user| async move { WidgetPayload::Card(CardPayload::new("1")) }),
    )
}

struct Fixture {
    router: axum::Router,
    root: Browser,
    /// staff with no permission at all
    plain: Browser,
    /// staff holding `app.view_vsecret`, the permission of two widgets
    secret: Browser,
    /// staff holding `app.view_vlocked`, the permission of one view
    locked: Browser,
}

static BOOT: OnceCell<Fixture> = OnceCell::const_new();

async fn boot() -> &'static Fixture {
    BOOT.get_or_init(|| async {
        let settings = umbral::Settings::from_env().expect("settings");
        let pool = sqlite_pool("api_views").await;
        let app = umbral::App::builder()
            .settings(settings)
            .database("default", pool)
            .plugin(AuthPlugin::<AuthUser>::default())
            .plugin(SessionsPlugin::default().without_auto_layer())
            .plugin(PermissionsPlugin)
            .plugin(
                AdminPlugin::default()
                    // These tests pin the exact widgets they register, so the default "At a glance"
                    // section stays out of them (it has its own tests in `default_widgets*.rs`).
                    .no_default_widgets()
                    // The dashboard's own widgets. A view's widgets are not listed
                    // by the dashboard catalog, so these are what it lists here.
                    .register_widget(builtin_total_models_widget())
                    .register_widget(builtin_recent_users_widget())
                    .view(
                        AdminView::new("reports/sales", "Sales report")
                            .with_subtitle("Revenue and orders")
                            .with_icon("bar-chart")
                            .with_group("Reports")
                            .section(
                                WidgetSection::new("This month")
                                    .subtitle("Revenue")
                                    .widget(widget("v_open", "Open tile"))
                                    .widget(
                                        widget("v_secret", "Secret tile")
                                            .with_permission("app.view_vsecret"),
                                    ),
                            )
                            .section(
                                WidgetSection::new("Elsewhere").widget(
                                    widget("v_only_secret", "Only for some")
                                        .with_permission("app.view_vsecret"),
                                ),
                            )
                            // The same title as the first section: two sections.
                            .section(
                                WidgetSection::new("This month")
                                    .widget(widget("v_second", "Second tile")),
                            ),
                    )
                    .view(
                        AdminView::new("ops/locked", "Locked page")
                            .with_permission("app.view_vlocked")
                            .section(
                                WidgetSection::new("Ops").widget(widget("v_locked", "Locked tile")),
                            ),
                    )
                    .view(
                        AdminView::new("internal/hidden", "Hidden page")
                            .hide()
                            .section(
                                WidgetSection::new("Hidden")
                                    .widget(widget("v_hidden", "Hidden tile")),
                            ),
                    )
                    .view(
                        AdminView::new("su/only", "Superusers")
                            .superuser_only()
                            .section(WidgetSection::new("Su").widget(widget("v_su", "Su tile"))),
                    ),
            )
            .build()
            .expect("App::build");

        let migration_dir = tempfile::tempdir().expect("migration dir");
        let migration_dir_path = migration_dir.path().to_path_buf();
        std::mem::forget(migration_dir);
        umbral::migrate::make_in(&migration_dir_path)
            .await
            .expect("make migrations");
        umbral::migrate::run_in(&migration_dir_path)
            .await
            .expect("run migrations");
        umbral_permissions::seed_standard_permissions_for_tests()
            .await
            .expect("seed standard permissions");
        let router = app.into_router();

        let root = signed_in(&router, "views_root", true, true).await;
        let plain = signed_in(&router, "views_plain", true, false).await;
        let secret = signed_in(&router, "views_secret", true, false).await;
        let locked = signed_in(&router, "views_locked", true, false).await;

        let pool = umbral::db::pool();
        for (username, table) in [("views_secret", "vsecret"), ("views_locked", "vlocked")] {
            let id: i64 = sqlx::query_scalar("SELECT id FROM auth_user WHERE username = ?")
                .bind(username)
                .fetch_one(&pool)
                .await
                .expect("user id");
            grant_perm(&pool, id, "app", "view", table).await;
        }

        Fixture {
            router,
            root,
            plain,
            secret,
            locked,
        }
    })
    .await
}

async fn view(who: &Browser, path: &str) -> Reply {
    let f = boot().await;
    who.get(&f.router, &format!("/admin/api/views/{path}"))
        .await
}

fn ok(r: &Reply) -> &Value {
    assert_eq!(r.status.as_u16(), 200, "status; body: {}", r.raw);
    assert!(r.is_json(), "must be JSON; body: {}", r.raw);
    &r.body
}

/// `(section index, [widget keys])` for each section of a view answer, in order.
fn layout(body: &Value) -> Vec<(i64, Vec<String>)> {
    body["sections"]
        .as_array()
        .unwrap_or_else(|| panic!("no `sections` array: {body}"))
        .iter()
        .map(|s| {
            (
                s["index"].as_i64().expect("index"),
                s["widgets"]
                    .as_array()
                    .expect("widgets")
                    .iter()
                    .map(|w| w["key"].as_str().expect("key").to_string())
                    .collect(),
            )
        })
        .collect()
}

fn keys(spec: &[&str]) -> Vec<String> {
    spec.iter().map(|k| k.to_string()).collect()
}

#[tokio::test]
async fn a_view_describes_itself_and_its_sections_in_the_order_declared() {
    let f = boot().await;
    let r = view(&f.root, "reports/sales").await;
    let body = ok(&r);
    assert_eq!(body["path"], "reports/sales");
    assert_eq!(body["title"], "Sales report");
    assert_eq!(body["subtitle"], "Revenue and orders");
    assert_eq!(body["icon"], "bar-chart");
    assert_eq!(body["group"], "Reports");

    // Every widget, sections in declared order, the two "This month" sections
    // kept apart by their index.
    assert_eq!(
        layout(body),
        vec![
            (0, keys(&["v_open", "v_secret"])),
            (1, keys(&["v_only_secret"])),
            (2, keys(&["v_second"])),
        ]
    );
    let titles: Vec<&str> = body["sections"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["title"].as_str().expect("title"))
        .collect();
    assert_eq!(titles, vec!["This month", "Elsewhere", "This month"]);
    assert_eq!(body["sections"][0]["subtitle"], "Revenue");
    assert_eq!(body["sections"][2]["subtitle"], Value::Null);
}

#[tokio::test]
async fn a_widget_the_viewer_may_not_see_is_absent_not_an_error() {
    let f = boot().await;
    // No permission at all: the two gated widgets are gone, the section that held
    // only one of them is gone, and the others keep their declared `index`.
    let r = view(&f.plain, "reports/sales").await;
    let body = ok(&r);
    assert_eq!(
        layout(body),
        vec![(0, keys(&["v_open"])), (2, keys(&["v_second"]))]
    );
    // Nothing of what they may not see is named anywhere in the answer.
    for hidden in ["v_secret", "v_only_secret", "Secret tile", "Elsewhere"] {
        assert!(!r.raw.contains(hidden), "{hidden} leaked: {}", r.raw);
    }
}

#[tokio::test]
async fn holding_a_widgets_permission_shows_it() {
    let f = boot().await;
    let r = view(&f.secret, "reports/sales").await;
    assert_eq!(
        layout(ok(&r)),
        vec![
            (0, keys(&["v_open", "v_secret"])),
            (1, keys(&["v_only_secret"])),
            (2, keys(&["v_second"])),
        ]
    );
}

#[tokio::test]
async fn a_view_whose_permission_the_viewer_lacks_is_a_403() {
    let f = boot().await;
    for who in [&f.plain, &f.secret] {
        let r = view(who, "ops/locked").await;
        assert_eq!(r.status.as_u16(), 403, "{}", r.raw);
        assert!(r.is_json(), "{}", r.raw);
        assert_eq!(r.body["error"]["code"], "forbidden");
        // The forbidden answer names nothing of the page.
        assert!(!r.raw.contains("Locked tile"), "{}", r.raw);
    }
    let allowed = view(&f.locked, "ops/locked").await;
    assert_eq!(layout(ok(&allowed)), vec![(0, keys(&["v_locked"]))]);
}

#[tokio::test]
async fn a_superuser_only_view_needs_a_superuser() {
    let f = boot().await;
    let denied = view(&f.locked, "su/only").await;
    assert_eq!(denied.status.as_u16(), 403, "{}", denied.raw);
    let allowed = view(&f.root, "su/only").await;
    assert_eq!(layout(ok(&allowed)), vec![(0, keys(&["v_su"]))]);
}

#[tokio::test]
async fn an_unknown_path_is_a_json_404() {
    let f = boot().await;
    for path in [
        "no/such/view",
        "reports",
        "reports/sales/extra",
        "reports/Sales",
    ] {
        let r = view(&f.root, path).await;
        assert_eq!(r.status.as_u16(), 404, "{path}; body: {}", r.raw);
        assert!(r.is_json(), "{path}: {}", r.raw);
        assert_eq!(r.body["error"]["code"], "not_found", "{path}");
    }
}

#[tokio::test]
async fn slashes_around_the_path_are_ignored() {
    let f = boot().await;
    let plain = view(&f.root, "reports/sales").await;
    let trailing = view(&f.root, "reports/sales/").await;
    assert_eq!(ok(&trailing), ok(&plain));
}

#[tokio::test]
async fn a_view_hidden_from_the_sidebar_is_still_served() {
    let f = boot().await;
    let r = view(&f.plain, "internal/hidden").await;
    assert_eq!(layout(ok(&r)), vec![(0, keys(&["v_hidden"]))]);
}

#[tokio::test]
async fn the_endpoint_requires_a_staff_session() {
    let f = boot().await;
    let anonymous = get(&f.router, "/admin/api/views/reports/sales", None).await;
    assert_eq!(anonymous.status.as_u16(), 401, "{}", anonymous.raw);
    assert!(anonymous.is_json(), "{}", anonymous.raw);
    assert_eq!(anonymous.body["error"]["code"], "unauthenticated");
}

/// One entry shape for the grid: a view's widget has the fields of an entry in the
/// dashboard catalog (both are built by `CatalogEntry::for_widget`), so a single tile
/// component draws both. The view's own sections list its widgets, so the dashboard
/// catalog does not: a widget is on the dashboard only when it was declared in a
/// dashboard section or registered with `register_widget`.
#[tokio::test]
async fn a_views_widget_has_a_dashboard_entrys_shape_and_is_not_on_the_dashboard() {
    let f = boot().await;
    let catalog = f.root.get(&f.router, "/admin/api/dashboard/catalog").await;
    assert_eq!(catalog.status.as_u16(), 200, "{}", catalog.raw);
    let entries = catalog.body.as_array().expect("catalog array");
    let mut shape: Vec<&String> = entries
        .first()
        .expect("the dashboard's own widgets are listed")
        .as_object()
        .expect("an entry is an object")
        .keys()
        .collect();
    shape.sort();

    let r = view(&f.root, "reports/sales").await;
    let mut compared = 0;
    for section in ok(&r)["sections"].as_array().expect("sections") {
        for w in section["widgets"].as_array().expect("widgets") {
            let key = w["key"].as_str().expect("key");
            assert!(
                entries.iter().all(|e| e["key"] != key),
                "{key} belongs to a view and must not be on the dashboard: {}",
                catalog.raw
            );
            let mut fields: Vec<&String> = w
                .as_object()
                .expect("a widget is an object")
                .keys()
                .collect();
            fields.sort();
            assert_eq!(fields, shape, "{key}");
            assert_eq!(w["section"], Value::Null, "{key}");
            compared += 1;
        }
    }
    assert_eq!(compared, 4, "the four widgets of the view were compared");
}

/// A view is a fixed page: the viewer's saved dashboard arrangement is neither
/// applied to it nor changed by reading it. (Its own viewer: a saved layout is
/// per user and would change what the dashboard catalog says for the others.)
#[tokio::test]
async fn a_saved_dashboard_layout_does_not_rearrange_a_view() {
    let f = boot().await;
    // Save a layout that puts `umbral_recent_users` first and makes it wide. (A
    // layout can only name the dashboard's own widgets, not a view's.)
    let saved = f
        .locked
        .send(
            &f.router,
            Method::PUT,
            "/admin/api/dashboard/layout",
            Some(json!([
                { "key": "umbral_recent_users", "span": { "cols": 6, "rows": 2 } },
                { "key": "umbral_total_models", "span": { "cols": 6, "rows": 2 } },
            ])),
        )
        .await;
    assert!(
        saved.status.is_success(),
        "the layout was not saved: {} {}",
        saved.status,
        saved.raw
    );

    let r = view(&f.locked, "reports/sales").await;
    let body = ok(&r);
    // Declared order and declared sections (this viewer holds no widget
    // permission, so the gated ones are absent as for anyone without it).
    assert_eq!(
        layout(body),
        vec![(0, keys(&["v_open"])), (2, keys(&["v_second"]))]
    );
    // Declared size: a saved size is not applied to a view's tile.
    for section in body["sections"].as_array().unwrap() {
        for w in section["widgets"].as_array().unwrap() {
            assert_eq!(w["span"], w["default_span"], "{w}");
        }
    }
    // And the dashboard DOES show the saved arrangement to that viewer, so the
    // layout was real and the view really ignored it.
    let catalog = f
        .locked
        .get(&f.router, "/admin/api/dashboard/catalog")
        .await;
    let first = &catalog.body[0];
    assert_eq!(first["key"], "umbral_recent_users", "{}", catalog.raw);
    assert_eq!(first["span"], json!({ "cols": 6, "rows": 2 }), "{first}");
}
