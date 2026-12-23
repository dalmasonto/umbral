//! The Data API's contract fixtures: the real answers the single-page admin
//! depends on, written to `ui/src/__contracts__/` and compared on every run.
//!
//! One fixed fixture app on a fresh database, driven in ONE fixed order, so every
//! id in an answer is the same every run (a fixture that changed between runs
//! would be noise, not a contract). Each exchange goes through the real router
//! with a real session, exactly as the client's requests do.
//!
//! `UPDATE_CONTRACTS=1 cargo test -p umbral-admin --test api_contracts` rewrites
//! the fixtures after a deliberate change to the wire. Without it, a fixture that
//! is missing or no longer matches fails this test, and the client's tests (which
//! parse the same files through their real types) fail on the other side.

#![allow(dead_code)]

mod api_support;

use api_support::{Contracts, grant_perm, signed_in, sqlite_pool};
use axum::http::Method;
use serde::{Deserialize, Serialize};
use serde_json::json;

use umbral::orm::{ForeignKey, M2M};
use umbral_admin::{
    Action, ActionResult, AdminModel, AdminPlugin, BarPayload, ChartPoint, InlineModel, Series,
    Widget, WidgetDataFn, WidgetFilter, WidgetKind, WidgetPayload, WidgetSection,
};
use umbral_auth::{AuthPlugin, AuthUser};
use umbral_permissions::PermissionsPlugin;
use umbral_sessions::SessionsPlugin;

#[derive(Debug, Clone, Copy, PartialEq, Eq, umbral::orm::Choices)]
enum CStatus {
    #[umbral(label = "Draft", tone = "muted", icon = "pencil")]
    Draft,
    #[umbral(label = "Live", tone = "success", icon = "check-circle")]
    Live,
}

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "cauthor")]
struct CAuthor {
    id: i64,
    #[umbral(string)]
    name: String,
    email: Option<String>,
}

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "ctag")]
struct CTag {
    id: i64,
    #[umbral(string)]
    label: String,
}

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "cpost", display = "Posts", icon = "file-text")]
struct CPost {
    id: i64,
    #[umbral(string, max_length = 120, help = "Shown in lists")]
    title: String,
    body: String,
    subtitle: Option<String>,
    published: bool,
    views: i64,
    #[umbral(choices)]
    status: CStatus,
    author: Option<ForeignKey<CAuthor>>,
    #[sqlx(skip)]
    #[umbral(m2m = "ctag")]
    tags: M2M<CTag>,
}

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "ccomment")]
struct CComment {
    id: i64,
    post: ForeignKey<CPost>,
    text: String,
}

fn quiet() -> Action {
    Action::new("publish", "Publish", "send", |_| async move {
        Ok(ActionResult::RefreshTable)
    })
}

fn bar(name: &str) -> WidgetPayload {
    WidgetPayload::Bar(BarPayload {
        series: vec![Series {
            name: name.to_string(),
            points: vec![ChartPoint {
                x: "Mon".to_string(),
                y: 3.0,
            }],
        }],
        x_type: "t".to_string(),
        ..Default::default()
    })
}

/// A widget with a period strip and a choice.
fn orders() -> Widget {
    Widget::new(
        "orders",
        "Orders",
        WidgetKind::Bar,
        WidgetDataFn::with_params(|_user, _params| async move { bar("orders") }),
    )
    .filter(WidgetFilter::period_default())
    .filter(WidgetFilter::choice(
        "status",
        "Status",
        [("open", "Open"), ("paid", "Paid")],
    ))
}

/// A widget with a window that has a time of day.
fn deploys() -> Widget {
    Widget::new(
        "deploys",
        "Deploys",
        WidgetKind::Bar,
        WidgetDataFn::with_params(|_user, params| async move {
            let window = params
                .datetime_range()
                .map(|(s, e)| format!("{}..{}", s.to_rfc3339(), e.to_rfc3339()))
                .unwrap_or_else(|| "all".to_string());
            bar(&format!("window={window}"))
        }),
    )
    .filter(WidgetFilter::datetime_range())
}

/// A widget with a whole-days range.
fn daily() -> Widget {
    Widget::new(
        "daily",
        "Daily",
        WidgetKind::Bar,
        WidgetDataFn::with_params(|_user, params| async move {
            let days = params
                .date_range()
                .map(|(s, e)| format!("{s}..{e}"))
                .unwrap_or_else(|| "all".to_string());
            bar(&format!("days={days}"))
        }),
    )
    .filter(WidgetFilter::date_range())
    .with_span(4, 2)
}

#[tokio::test]
async fn the_contract_fixtures_match_the_api() {
    let settings = umbral::Settings::from_env().expect("settings");
    let pool = sqlite_pool("api_contracts").await;
    let posts = AdminModel::new("cpost")
        .label("Posts")
        .list_display(&["title", "status", "published", "views"])
        .list_filter(&["status", "published"])
        .search_fields(&["title"])
        .ordering(&["id"])
        .list_per_page(10)
        .actions(vec![
            Action::delete_selected(),
            quiet(),
            Action::new("archive", "Archive", "archive", |_| async move {
                Ok(ActionResult::RefreshTable)
            })
            .danger(),
            Action::new("purge", "Purge", "trash", |_| async move {
                Ok(ActionResult::RefreshTable)
            })
            .danger()
            .confirm("Purge for good?"),
        ])
        .inlines(vec![InlineModel::new("ccomment", "post", &["text"])]);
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
                .register_for("app", posts)
                // Two sections, so the catalog's `section` has a heading to carry and
                // the saved layout is arranged per section.
                .dashboard_section(
                    WidgetSection::new("Key figures")
                        .subtitle("Orders and deploys")
                        .widget(orders())
                        .widget(deploys()),
                )
                .dashboard_section(WidgetSection::new("Trends").widget(daily())),
        )
        .model::<CAuthor>()
        .model::<CTag>()
        .model::<CPost>()
        .model::<CComment>()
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

    // Users are created in a fixed order, so their ids are the same every run.
    let root = signed_in(&router, "contract_root", true, true).await;
    let viewer = signed_in(&router, "contract_viewer", true, false).await;
    let pool = umbral::db::pool();
    let viewer_id: i64 = sqlx::query_scalar("SELECT id FROM auth_user WHERE username = ?")
        .bind("contract_viewer")
        .fetch_one(&pool)
        .await
        .expect("viewer id");
    grant_perm(&pool, viewer_id, "app", "view", "cpost").await;

    // Seed in a fixed order.
    for (name, email) in [
        ("Ada Lovelace", "ada@example.com"),
        ("Grace Hopper", "grace@example.com"),
        ("Linus Torvalds", "linus@example.com"),
    ] {
        sqlx::query("INSERT INTO cauthor (name, email) VALUES (?, ?)")
            .bind(name)
            .bind(email)
            .execute(&pool)
            .await
            .expect("seed author");
    }
    for label in ["rust", "orm", "admin"] {
        sqlx::query("INSERT INTO ctag (label) VALUES (?)")
            .bind(label)
            .execute(&pool)
            .await
            .expect("seed tag");
    }
    for n in 1..=12i64 {
        sqlx::query(
            "INSERT INTO cpost (title, body, subtitle, published, views, status, author) \
             VALUES (?, ?, NULL, ?, ?, ?, ?)",
        )
        .bind(format!("Post {n:02}"))
        .bind(format!("Body of post {n:02}"))
        .bind(n % 2 == 0)
        .bind(n * 10)
        .bind(if n % 3 == 0 { "live" } else { "draft" })
        .bind((n % 3) + 1)
        .execute(&pool)
        .await
        .expect("seed post");
    }
    sqlx::query("INSERT INTO ccomment (post, text) VALUES (1, 'First!'), (1, 'Second.')")
        .execute(&pool)
        .await
        .expect("seed comments");

    let mut c = Contracts::new();

    // ---- The session ------------------------------------------------------
    let anon = api_support::get(&router, "/admin/api/bootstrap", None).await;
    c.record(
        "bootstrap.anonymous",
        "GET /admin/api/bootstrap",
        401,
        &anon,
    );
    let boot = root.get(&router, "/admin/api/bootstrap").await;
    c.record(
        "bootstrap.signed_in",
        "GET /admin/api/bootstrap",
        200,
        &boot,
    );
    let nav = root.get(&router, "/admin/api/nav").await;
    c.record("nav", "GET /admin/api/nav", 200, &nav);

    // ---- Schema (carries the actions catalog) ------------------------------
    let schema = root.get(&router, "/admin/api/models/cpost/schema").await;
    c.record(
        "schema.cpost",
        "GET /admin/api/models/cpost/schema",
        200,
        &schema,
    );

    // ---- Lists -------------------------------------------------------------
    let uri = "/admin/api/models/cpost";
    c.record(
        "list.page_1",
        &format!("GET {uri}"),
        200,
        &root.get(&router, uri).await,
    );
    let uri = "/admin/api/models/cpost?page=2";
    c.record(
        "list.page_2",
        &format!("GET {uri}"),
        200,
        &root.get(&router, uri).await,
    );
    let uri = "/admin/api/models/cpost?search=Post&filter_status=live&sort=views&order=desc";
    c.record(
        "list.filtered",
        &format!("GET {uri}"),
        200,
        &root.get(&router, uri).await,
    );
    let uri = "/admin/api/models/cpost?filter_nosuch=1";
    c.record(
        "list.unknown_filter",
        &format!("GET {uri}"),
        422,
        &root.get(&router, uri).await,
    );

    // ---- One record --------------------------------------------------------
    let uri = "/admin/api/models/cpost/1";
    c.record(
        "record.detail",
        &format!("GET {uri}"),
        200,
        &root.get(&router, uri).await,
    );
    let uri = "/admin/api/models/cpost/999";
    c.record(
        "record.not_found",
        &format!("GET {uri}"),
        404,
        &root.get(&router, uri).await,
    );

    // ---- Writes ------------------------------------------------------------
    let create = root
        .send(
            &router,
            Method::POST,
            "/admin/api/models/cpost",
            Some(json!({
                "title": "Written through the API", "body": "Hello", "published": true,
                "views": 5, "status": "live", "author": 1, "tags": [1, 2],
                "inlines": { "ccomment": [{ "text": "An inline row" }] }
            })),
        )
        .await;
    c.record(
        "record.create",
        "POST /admin/api/models/cpost",
        201,
        &create,
    );
    let invalid = root
        .send(
            &router,
            Method::POST,
            "/admin/api/models/cpost",
            Some(json!({ "body": "no title", "status": "nonsense" })),
        )
        .await;
    c.record(
        "record.create_invalid",
        "POST /admin/api/models/cpost",
        422,
        &invalid,
    );
    let patched = root
        .send(
            &router,
            Method::PATCH,
            "/admin/api/models/cpost/13",
            Some(json!({ "title": "Renamed", "tags": [3] })),
        )
        .await;
    c.record(
        "record.update",
        "PATCH /admin/api/models/cpost/13",
        200,
        &patched,
    );
    let forbidden = viewer
        .send(
            &router,
            Method::POST,
            "/admin/api/models/cpost",
            Some(json!({ "title": "no", "body": "no" })),
        )
        .await;
    c.record(
        "error.forbidden",
        "POST /admin/api/models/cpost (a viewer)",
        403,
        &forbidden,
    );
    let no_csrf = root
        .send_without_csrf(&router, Method::DELETE, "/admin/api/models/cpost/13", None)
        .await;
    c.record(
        "error.csrf_failed",
        "DELETE /admin/api/models/cpost/13 (no token)",
        403,
        &no_csrf,
    );
    let in_use = root
        .send(&router, Method::DELETE, "/admin/api/models/cauthor/1", None)
        .await;
    c.record(
        "error.conflict",
        "DELETE /admin/api/models/cauthor/1",
        409,
        &in_use,
    );

    // ---- Actions -----------------------------------------------------------
    let ran = root
        .send(
            &router,
            Method::POST,
            "/admin/api/models/cpost/actions/publish",
            Some(json!({ "ids": [1, 2, 3] })),
        )
        .await;
    c.record(
        "action.run",
        "POST /admin/api/models/cpost/actions/publish",
        200,
        &ran,
    );
    let bulk = root
        .send(
            &router,
            Method::POST,
            "/admin/api/models/cpost/actions/publish",
            Some(json!({ "all_matching": {
                "search": "", "filters": { "status": ["live"] }, "trash": false
            } })),
        )
        .await;
    c.record(
        "action.run_all_matching",
        "POST /admin/api/models/cpost/actions/publish (all_matching)",
        200,
        &bulk,
    );
    let unknown_field = root
        .send(
            &router,
            Method::POST,
            "/admin/api/models/cpost/actions/publish",
            Some(json!({ "all_matching": {
                "search": "", "filters": { "nosuch": ["1"] }, "trash": false
            } })),
        )
        .await;
    c.record(
        "action.run_refused",
        "POST /admin/api/models/cpost/actions/publish (unknown filter)",
        422,
        &unknown_field,
    );

    // ---- History -----------------------------------------------------------
    let uri = "/admin/api/models/cpost/13/history";
    c.record(
        "history",
        &format!("GET {uri}"),
        200,
        &root.get(&router, uri).await,
    );

    // ---- Relation options --------------------------------------------------
    let uri = "/admin/api/models/cpost/author/options?page_size=2";
    c.record(
        "options",
        &format!("GET {uri}"),
        200,
        &root.get(&router, uri).await,
    );
    let uri = "/admin/api/models/cpost/tags/options/resolve?ids[]=1&ids[]=3";
    c.record(
        "options.resolve",
        &format!("GET {uri}"),
        200,
        &root.get(&router, uri).await,
    );

    // ---- Dashboard ---------------------------------------------------------
    let uri = "/admin/api/dashboard/catalog";
    c.record(
        "dashboard.catalog",
        &format!("GET {uri}"),
        200,
        &root.get(&router, uri).await,
    );
    let uri = "/admin/api/dashboard/widgets/orders/data?period=7d&status=paid";
    c.record(
        "dashboard.data",
        &format!("GET {uri}"),
        200,
        &root.get(&router, uri).await,
    );
    let uri = "/admin/api/dashboard/widgets/deploys/data?start=2026-03-01T08:00:00%2B03:00&end=2026-03-01T17:30:00%2B03:00";
    c.record(
        "dashboard.window",
        &format!("GET {uri}"),
        200,
        &root.get(&router, uri).await,
    );
    let uri = "/admin/api/dashboard/widgets/deploys/data?start=2026-03-01T08:00&end=nope";
    c.record(
        "dashboard.window_refused",
        &format!("GET {uri}"),
        422,
        &root.get(&router, uri).await,
    );
    let uri = "/admin/api/dashboard/widgets/daily/data?start=2026-01-01&end=2026-01-31";
    c.record(
        "dashboard.days",
        &format!("GET {uri}"),
        200,
        &root.get(&router, uri).await,
    );
    // One day is a valid pick: both days of a range are included.
    let uri = "/admin/api/dashboard/widgets/daily/data?start=2026-01-31&end=2026-01-31";
    c.record(
        "dashboard.days_one_day",
        &format!("GET {uri}"),
        200,
        &root.get(&router, uri).await,
    );
    let uri = "/admin/api/dashboard/widgets/daily/data?start=2026-02-30&end=2026-01-31";
    c.record(
        "dashboard.days_refused",
        &format!("GET {uri}"),
        422,
        &root.get(&router, uri).await,
    );

    // The catalog in a saved arrangement: order and `span` differ from the
    // registered `default_span`, which never carries a saved size.
    let saved = root
        .send(
            &router,
            Method::PUT,
            "/admin/api/dashboard/layout",
            Some(json!([
                { "key": "deploys", "span": { "cols": 12, "rows": 1 } },
                { "key": "orders", "span": { "cols": 6, "rows": 2 } },
                { "key": "daily", "span": { "cols": 8, "rows": 1 } }
            ])),
        )
        .await;
    c.record(
        "dashboard.layout_saved",
        "PUT /admin/api/dashboard/layout",
        200,
        &saved,
    );
    let uri = "/admin/api/dashboard/catalog";
    c.record(
        "dashboard.catalog_arranged",
        &format!("GET {uri} (after a saved layout)"),
        200,
        &root.get(&router, uri).await,
    );
    let refused = root
        .send(
            &router,
            Method::PUT,
            "/admin/api/dashboard/layout",
            Some(json!([
                { "key": "orders", "span": { "cols": 13, "rows": 1 } },
                { "key": "no_such_widget", "span": { "cols": 3, "rows": 1 } }
            ])),
        )
        .await;
    c.record(
        "dashboard.layout_refused",
        "PUT /admin/api/dashboard/layout (bad entries)",
        422,
        &refused,
    );
    // A widget never leaves its section: `orders` (Key figures) after `daily`
    // (Trends) is refused, at the entry that breaks the order.
    let crossed = root
        .send(
            &router,
            Method::PUT,
            "/admin/api/dashboard/layout",
            Some(json!([
                { "key": "daily", "span": { "cols": 8, "rows": 1 } },
                { "key": "orders", "span": { "cols": 6, "rows": 2 } }
            ])),
        )
        .await;
    c.record(
        "dashboard.layout_section_refused",
        "PUT /admin/api/dashboard/layout (a widget out of its section)",
        422,
        &crossed,
    );

    // The viewer's own preferences. These run last, so the answers recorded above
    // (the bootstrap's `prefs` included) are the ones a person who has changed
    // nothing sees.
    let saved = root
        .send(
            &router,
            Method::PATCH,
            "/admin/api/prefs",
            Some(json!({
                "theme": "light",
                "density": "compact",
                "sidebar_collapsed": true,
                "hidden_columns": { "cpost": ["views"] }
            })),
        )
        .await;
    c.record("prefs.updated", "PATCH /admin/api/prefs", 200, &saved);
    // Every problem is named at once and nothing is saved.
    let refused = root
        .send(
            &router,
            Method::PATCH,
            "/admin/api/prefs",
            Some(json!({
                "theme": "purple",
                "hidden_columns": { "cpost": ["no_such_column"], "no_such_table": [] }
            })),
        )
        .await;
    c.record(
        "prefs.refused",
        "PATCH /admin/api/prefs (bad entries)",
        422,
        &refused,
    );

    c.finish();
}
