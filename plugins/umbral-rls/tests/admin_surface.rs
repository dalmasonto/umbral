#![cfg(feature = "admin")]

//! End-to-end integration test for `umbral_rls::admin_view()` and
//! `umbral_rls::admin_widget()` (gaps7 #178).
//!
//! Deliberately boots WITHOUT `PermissionsPlugin` to prove that the
//! `.superuser_only()` security boundary holds unconditionally — non-superuser
//! staff must get 403 Forbidden on both the full RLS page and every widget
//! data/CSV endpoint, and must not see RLS widgets in the dashboard catalog.
//!
//! The page is read through the JSON the single-page admin draws it from,
//! `GET <admin base>/api/views/{path}`, not through the template admin's HTML
//! route, which goes away with the template admin. That route's own checks (a
//! 303 to the login page for an anonymous visitor, the HTML) are gone with it;
//! what they protected is asserted here on the JSON route: 401 for no session,
//! 403 for staff who are not superusers, and, for a superuser, the three
//! sections and seven widgets in the order the view declares them.

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use http_body_util::BodyExt;
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
use tokio::sync::OnceCell;
use tower::ServiceExt;

use umbral_admin::AdminPlugin;
use umbral_auth::{AuthPlugin, AuthUser, create_user_with_flags};
use umbral_rls::{Action, RlsPlugin};
use umbral_sessions::SessionsPlugin;

static BOOT: OnceCell<(axum::Router, String, String)> = OnceCell::const_new();

async fn boot() -> &'static (axum::Router, String, String) {
    BOOT.get_or_init(|| async {
        let settings = umbral::Settings::from_env().expect("settings");
        let tmp = tempfile::tempdir().expect("tempdir");
        let path = tmp.path().join("rls_admin_surface.sqlite");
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
            .settings(settings)
            .database("default", pool)
            .plugin(AuthPlugin::<AuthUser>::default())
            .plugin(SessionsPlugin::default().without_auto_layer())
            .plugin(
                RlsPlugin::new()
                    .enable_on("audit_entry")
                    .policy(
                        "post",
                        "read_own",
                        Action::Select,
                        "user_id = NULLIF(current_setting('app.user_id'), '')::int",
                    )
                    .policy_with_check(
                        "post",
                        "insert_own",
                        Action::Insert,
                        "user_id = NULLIF(current_setting('app.user_id'), '')::int",
                        "user_id = NULLIF(current_setting('app.user_id'), '')::int AND published = false",
                    ),
            )
            .plugin(
                AdminPlugin::default()
                    .view(umbral_rls::admin_view())
                    .register_widget(umbral_rls::admin_widget()),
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

        let superuser = create_user_with_flags(
            "rls_super",
            "rls_super@example.com",
            "SuperPass123!",
            true,
            true,
        )
        .await
        .expect("create superuser");
        let staff = create_user_with_flags(
            "rls_staff",
            "rls_staff@example.com",
            "StaffPass123!",
            true,
            false,
        )
        .await
        .expect("create staff");

        let super_tok = umbral_sessions::create_session(Some(superuser.id.to_string()), None)
            .await
            .expect("super session");
        let staff_tok = umbral_sessions::create_session(Some(staff.id.to_string()), None)
            .await
            .expect("staff session");

        (
            app.into_router(),
            format!("umbral_session={super_tok}"),
            format!("umbral_session={staff_tok}"),
        )
    })
    .await
}

async fn get(router: &axum::Router, uri: &str, cookie: Option<&str>) -> (StatusCode, String) {
    let mut builder = Request::builder().uri(uri);
    if let Some(c) = cookie {
        builder = builder.header(header::COOKIE, c);
    }
    let resp = router
        .clone()
        .oneshot(builder.body(Body::empty()).unwrap())
        .await
        .expect("oneshot");
    let status = resp.status();
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    (status, String::from_utf8_lossy(&bytes).into_owned())
}

/// The RLS inspection page as JSON, at the path the view itself declares.
fn view_url() -> String {
    format!("/admin/api/views/{}", umbral_rls::ADMIN_VIEW_PATH)
}

/// A widget's data route (the dashboard's, which a view's widgets share).
fn widget_data(key: &str) -> String {
    format!("/admin/api/dashboard/widgets/{key}/data")
}

fn json(body: &str) -> serde_json::Value {
    serde_json::from_str(body).unwrap_or_else(|e| panic!("not JSON ({e}): {body}"))
}

fn keys(spec: &[&str]) -> Vec<String> {
    spec.iter().map(|k| k.to_string()).collect()
}

#[tokio::test]
async fn rls_admin_page_and_widgets_are_superuser_only_and_show_sqlite_status() {
    let (router, super_cookie, staff_cookie) = boot().await;
    let view_url = view_url();

    // 1. No session → 401 in the API's error envelope (it was a 303 to the login
    //    page on the template route).
    let (anon_status, anon_body) = get(router, &view_url, None).await;
    assert_eq!(anon_status, StatusCode::UNAUTHORIZED, "{anon_body}");
    assert_eq!(
        json(&anon_body)["error"]["code"],
        "unauthenticated",
        "{anon_body}"
    );

    // 2. Non-superuser staff (WITHOUT PermissionsPlugin installed) → 403 everywhere,
    //    and absent from dashboard catalog.
    for path in [
        view_url.clone(),
        widget_data("umbral_rls_status"),
        widget_data("umbral_rls_policies"),
        widget_data("umbral_rls_health"),
        "/admin/api/dashboard/widgets/umbral_rls_policies/export.csv".to_string(),
    ] {
        let (st, body) = get(router, &path, Some(staff_cookie)).await;
        assert_eq!(
            st,
            StatusCode::FORBIDDEN,
            "non-superuser staff must be denied {path}; got {st}: {body}"
        );
    }
    // The refusal of the page says nothing about what is on it.
    let (_, denied) = get(router, &view_url, Some(staff_cookie)).await;
    assert_eq!(json(&denied)["error"]["code"], "forbidden", "{denied}");
    assert!(
        !denied.contains("umbral_rls"),
        "the refusal must not name the page's widgets: {denied}"
    );
    let (cat_st, staff_cat) = get(router, "/admin/api/dashboard/catalog", Some(staff_cookie)).await;
    assert_eq!(cat_st, StatusCode::OK);
    assert!(
        !staff_cat.contains("umbral_rls_status"),
        "non-superuser staff must not see RLS widget in catalog: {staff_cat}"
    );

    // 3. Superuser → 200 OK on the full page, the catalog, and all widgets.
    let (page_st, page_body) = get(router, &view_url, Some(super_cookie)).await;
    assert_eq!(page_st, StatusCode::OK, "{page_body}");
    let page = json(&page_body);
    assert_eq!(page["path"], umbral_rls::ADMIN_VIEW_PATH);
    assert_eq!(page["title"], "Row-Level Security");
    assert_eq!(page["group"], "Security");
    // Three sections, in the order the view declares them, and the widgets of each.
    let sections: Vec<(i64, String, Vec<String>)> = page["sections"]
        .as_array()
        .expect("sections")
        .iter()
        .map(|s| {
            (
                s["index"].as_i64().expect("index"),
                s["title"].as_str().expect("title").to_string(),
                s["widgets"]
                    .as_array()
                    .expect("widgets")
                    .iter()
                    .map(|w| w["key"].as_str().expect("key").to_string())
                    .collect(),
            )
        })
        .collect();
    assert_eq!(
        sections,
        vec![
            (
                0,
                "Overview".to_string(),
                keys(&[
                    "umbral_rls_kpi_backend",
                    "umbral_rls_kpi_tables",
                    "umbral_rls_kpi_policies",
                    "umbral_rls_kpi_drift",
                ])
            ),
            (
                1,
                "Tables & Policy Matrix".to_string(),
                keys(&["umbral_rls_tables", "umbral_rls_policies"])
            ),
            (
                2,
                "Health & Drift Checks".to_string(),
                keys(&["umbral_rls_health"])
            ),
        ],
        "{page_body}"
    );
    // Every widget the page lists can be fetched by its key: the page is drawn
    // from the list, and each tile's data comes from the data route.
    for (_, _, widgets) in &sections {
        for key in widgets {
            let (st, body) = get(router, &widget_data(key), Some(super_cookie)).await;
            assert_eq!(st, StatusCode::OK, "{key}: {body}");
        }
    }

    let (sup_cat_st, sup_cat) =
        get(router, "/admin/api/dashboard/catalog", Some(super_cookie)).await;
    assert_eq!(sup_cat_st, StatusCode::OK);
    assert!(sup_cat.contains("umbral_rls_status"));

    // Dashboard widget JSON: shows SQLite skipped state, extracted GUC, and link to full page.
    let (w_st, w_body) = get(
        router,
        &widget_data("umbral_rls_status"),
        Some(super_cookie),
    )
    .await;
    assert_eq!(w_st, StatusCode::OK);
    assert!(w_body.contains("SQLite (skipped)"), "{w_body}");
    assert!(w_body.contains("app.user_id"), "{w_body}");
    // The "View all" link is whatever the plugin says the page's address is, so
    // this holds whichever shape the admin gives that address.
    assert!(w_body.contains(&umbral_rls::admin_rls_url()), "{w_body}");

    // Policy matrix JSON: lists both declared policies with Skipped (SQLite) status.
    let (p_st, p_body) = get(
        router,
        &widget_data("umbral_rls_policies"),
        Some(super_cookie),
    )
    .await;
    assert_eq!(p_st, StatusCode::OK);
    assert!(p_body.contains("read_own"), "{p_body}");
    assert!(p_body.contains("insert_own"), "{p_body}");
    assert!(p_body.contains("Skipped (SQLite)"), "{p_body}");

    // Health checks JSON: flags SQLite skipped AND audit_entry enabled with zero policies.
    let (h_st, h_body) = get(
        router,
        &widget_data("umbral_rls_health"),
        Some(super_cookie),
    )
    .await;
    assert_eq!(h_st, StatusCode::OK);
    assert!(h_body.contains("sqlite_skipped"), "{h_body}");
    assert!(h_body.contains("table_zero_policies"), "{h_body}");
    assert!(h_body.contains("audit_entry"), "{h_body}");
}
