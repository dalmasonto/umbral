//! The audit trails are not models the generic admin serves.
//!
//! There are two: core's `umbral_audit` (every write to an `audited` model, with
//! the changed values) and the admin's own `admin_audit_log` (who did what in
//! the admin). Both are tables the admin RECORDS INTO. If the generic
//! `models/{table}` surface also served them, staff could edit or delete the
//! evidence, and the generic list would hand out whatever older releases wrote
//! to `umbral_audit.changes` in plaintext. So both are treated as not a model:
//! indistinguishable from a table that does not exist, for every verb, in the
//! JSON API and in the template admin, even for a superuser, and even when a
//! developer registers one explicitly. The only way to read them is their own
//! read-only endpoints.
//!
//! "Indistinguishable from a table that does not exist" is what the template
//! assertions check literally: each route's answer for a trail table must equal
//! its answer for `no_such_table`, and rows in both tables must be byte for byte
//! what they were.
//!
//! This file also pins `bootstrap.capabilities`, which tells the client whether
//! to draw the Audit log entry (`audit_log`) and the System screens (`system`).

#![allow(dead_code)]

mod api_support;

use api_support::{Browser, Reply, get, grant_perm, session_cookie, signed_in, sqlite_pool};
use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use http_body_util::BodyExt;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::OnceCell;
use tower::ServiceExt;

use umbral_admin::{AdminModel, AdminPlugin};
use umbral_auth::{AuthPlugin, AuthUser};
use umbral_permissions::PermissionsPlugin;
use umbral_sessions::SessionsPlugin;

/// The core audit table (`#[umbral(audited)]` makes the framework register it).
const CORE_TRAIL: &str = "umbral_audit";
/// The admin's own audit table.
const ADMIN_TRAIL: &str = "admin_audit_log";
const TRAIL_TABLES: [&str; 2] = [CORE_TRAIL, ADMIN_TRAIL];

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "trailnote", audited)]
struct TrailNote {
    id: i64,
    #[umbral(max_length = 40)]
    title: String,
}

struct Fixture {
    router: axum::Router,
    root: Browser,
    /// Signed in for the template admin (HTML) as a superuser.
    root_cookie: String,
    /// staff, no grants
    plain: Browser,
    /// staff, `app.view_umbral_audit`
    auditor: Browser,
    /// the id of one `trailnote` row, whose creation wrote a row to each trail
    note: i64,
}

static BOOT: OnceCell<Fixture> = OnceCell::const_new();

async fn boot() -> &'static Fixture {
    BOOT.get_or_init(|| async {
        let settings = umbral::Settings::from_env().expect("settings");
        let pool = sqlite_pool("api_trail_tables").await;
        let app = umbral::App::builder()
            .settings(settings)
            .database("default", pool)
            .plugin(AuthPlugin::<AuthUser>::default())
            .plugin(SessionsPlugin::default().without_auto_layer())
            .plugin(PermissionsPlugin)
            // A developer who registers a trail table explicitly gets no more
            // than one who does not: the registration is dropped.
            .plugin(
                AdminPlugin::default()
                    .register(AdminModel::new(CORE_TRAIL))
                    .register(AdminModel::new(ADMIN_TRAIL)),
            )
            .model::<TrailNote>()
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

        let root = signed_in(&router, "trail_root", true, true).await;
        let root_cookie = session_cookie("trail_root_html", true, true).await;
        let plain = signed_in(&router, "trail_plain", true, false).await;
        let auditor = signed_in(&router, "trail_auditor", true, false).await;
        let pool = umbral::db::pool();
        let auditor_id: i64 = sqlx::query_scalar("SELECT id FROM auth_user WHERE username = ?")
            .bind("trail_auditor")
            .fetch_one(&pool)
            .await
            .expect("auditor id");
        grant_perm(&pool, auditor_id, "app", "view", CORE_TRAIL).await;

        // One write through the API: it records into BOTH trails (the admin's
        // own entry, and core's, because the model is audited).
        let created = root
            .send(
                &router,
                Method::POST,
                "/admin/api/models/trailnote",
                Some(json!({ "title": "seed" })),
            )
            .await;
        assert_eq!(created.status.as_u16(), 201, "seed note: {}", created.raw);
        let note = created.body["record"]["id"]
            .as_i64()
            .unwrap_or_else(|| panic!("no id in {}", created.raw));

        // The admin's form write path does not record to `umbral_audit` (it records
        // to its own trail only), so put a row there the way an audited write
        // through the typed ORM does.
        TrailNote::objects()
            .create(TrailNote {
                id: 0,
                title: "typed".to_string(),
            })
            .await
            .expect("typed audited write");

        Fixture {
            router,
            root,
            root_cookie,
            plain,
            auditor,
            note,
        }
    })
    .await
}

// ---------------------------------------------------------------------------
// What is in the trails
// ---------------------------------------------------------------------------

/// Every row of both trails, so "nothing moved" is a comparison, not a hope.
async fn trail_rows() -> (Vec<String>, Vec<String>) {
    boot().await;
    let pool = umbral::db::pool();
    let core: Vec<(i64, String, String, String, Option<String>)> = sqlx::query_as(
        "SELECT id, table_name, row_pk, action, CAST(changes AS TEXT) \
         FROM umbral_audit ORDER BY id",
    )
    .fetch_all(&pool)
    .await
    .expect("read umbral_audit");
    let admin: Vec<(i64, i64, String, String, Option<String>, String)> = sqlx::query_as(
        "SELECT id, actor_user_id, action, model, object_id, diff_summary \
         FROM admin_audit_log ORDER BY id",
    )
    .fetch_all(&pool)
    .await
    .expect("read admin_audit_log");
    (
        core.into_iter().map(|r| format!("{r:?}")).collect(),
        admin.into_iter().map(|r| format!("{r:?}")).collect(),
    )
}

/// The id of the first row of a trail table.
async fn first_row_id(table: &str) -> i64 {
    boot().await;
    sqlx::query_scalar(sqlx::AssertSqlSafe(format!("SELECT MIN(id) FROM {table}")))
        .fetch_one(&umbral::db::pool())
        .await
        .unwrap_or_else(|e| panic!("first row of {table}: {e}"))
}

// ---------------------------------------------------------------------------
// The JSON API
// ---------------------------------------------------------------------------

fn assert_not_a_model(r: &Reply, what: &str) {
    assert_eq!(r.status.as_u16(), 404, "{what}: status; body: {}", r.raw);
    assert!(r.is_json(), "{what}: must be the JSON envelope: {}", r.raw);
    assert_eq!(
        r.body["error"]["code"], "not_found",
        "{what}: code; body: {}",
        r.raw
    );
}

#[tokio::test]
async fn the_seed_wrote_to_both_trails() {
    // Guards the other tests against passing because there was nothing to touch.
    let (core, admin) = trail_rows().await;
    assert!(!core.is_empty(), "umbral_audit has no rows to protect");
    assert!(!admin.is_empty(), "admin_audit_log has no rows to protect");
}

#[tokio::test]
async fn no_generic_verb_reaches_a_trail_table_through_the_api() {
    let f = boot().await;
    let before = trail_rows().await;

    for table in TRAIL_TABLES {
        let id = first_row_id(table).await;
        let base = format!("/admin/api/models/{table}");
        let (create, patch) = if table == CORE_TRAIL {
            (
                json!({ "table_name": "forged", "row_pk": "1", "action": "insert" }),
                json!({ "action": "tampered" }),
            )
        } else {
            (
                json!({ "actor_user_id": 1, "action": "create", "model": "forged", "diff_summary": "forged" }),
                json!({ "diff_summary": "tampered" }),
            )
        };

        let probes: Vec<(&str, Reply)> = vec![
            ("list", f.root.get(&f.router, &base).await),
            (
                "schema",
                f.root.get(&f.router, &format!("{base}/schema")).await,
            ),
            (
                "detail",
                f.root.get(&f.router, &format!("{base}/{id}")).await,
            ),
            (
                "create",
                f.root
                    .send(&f.router, Method::POST, &base, Some(create))
                    .await,
            ),
            (
                "update",
                f.root
                    .send(
                        &f.router,
                        Method::PATCH,
                        &format!("{base}/{id}"),
                        Some(patch),
                    )
                    .await,
            ),
            (
                "delete",
                f.root
                    .send(&f.router, Method::DELETE, &format!("{base}/{id}"), None)
                    .await,
            ),
            (
                "bulk delete",
                f.root
                    .send(
                        &f.router,
                        Method::POST,
                        &format!("{base}/actions/delete"),
                        Some(json!({ "ids": [id] })),
                    )
                    .await,
            ),
        ];
        for (verb, reply) in &probes {
            assert_not_a_model(reply, &format!("{table} {verb}"));
        }
    }

    assert_eq!(trail_rows().await, before, "a trail row moved");
}

#[tokio::test]
async fn a_viewer_with_the_audit_permission_does_not_get_the_generic_list_either() {
    let f = boot().await;

    let r = f
        .auditor
        .get(&f.router, &format!("/admin/api/models/{CORE_TRAIL}"))
        .await;

    // 404, not a 403 and not rows: the audit permission opens the dedicated
    // read-only endpoint, never the generic one.
    assert_not_a_model(&r, "auditor list");
}

#[tokio::test]
async fn an_anonymous_caller_is_still_told_to_sign_in_not_that_the_table_is_missing() {
    let f = boot().await;
    for table in TRAIL_TABLES {
        let r = get(&f.router, &format!("/admin/api/models/{table}"), None).await;
        assert_eq!(r.status.as_u16(), 401, "{table}: {}", r.raw);
    }
}

#[tokio::test]
async fn an_ordinary_model_is_untouched_by_the_rule() {
    let f = boot().await;

    let detail = f
        .root
        .get(
            &f.router,
            &format!("/admin/api/models/trailnote/{}", f.note),
        )
        .await;

    assert_eq!(detail.status.as_u16(), 200, "body: {}", detail.raw);
    assert_eq!(detail.body["record"]["title"], "seed", "{}", detail.raw);
}

#[tokio::test]
async fn the_nav_lists_neither_trail_table_even_when_one_is_registered_explicitly() {
    let f = boot().await;

    let r = f.root.get(&f.router, "/admin/api/nav").await;

    assert_eq!(r.status.as_u16(), 200, "body: {}", r.raw);
    let tables: Vec<&str> = r.body["apps"]
        .as_array()
        .expect("apps")
        .iter()
        .flat_map(|app| app["models"].as_array().into_iter().flatten())
        .filter_map(|m| m["table"].as_str())
        .collect();
    assert!(tables.contains(&"trailnote"), "the nav is empty: {}", r.raw);
    for table in TRAIL_TABLES {
        assert!(!tables.contains(&table), "{table} is in the nav: {}", r.raw);
    }
}

// ---------------------------------------------------------------------------
// The template admin
// ---------------------------------------------------------------------------

/// One request as the template admin's browser sends it: the session cookie and,
/// for a write, a form body.
async fn html(method: Method, uri: &str, cookie: &str, form: Option<&str>) -> (StatusCode, String) {
    let f = boot().await;
    let mut builder = Request::builder()
        .method(method)
        .uri(uri)
        .header(header::COOKIE, cookie);
    let body = match form {
        Some(f) => {
            builder = builder.header(header::CONTENT_TYPE, "application/x-www-form-urlencoded");
            Body::from(f.to_string())
        }
        None => Body::empty(),
    };
    let resp = f
        .router
        .clone()
        .oneshot(builder.body(body).expect("request"))
        .await
        .expect("oneshot");
    let status = resp.status();
    let bytes = resp.into_body().collect().await.expect("body").to_bytes();
    (status, String::from_utf8_lossy(&bytes).into_owned())
}

/// Every template route that takes a table, with a body where it takes one.
/// `{t}` is the table, `{id}` a row id.
const TEMPLATE_ROUTES: &[(&str, &str, Option<&str>)] = &[
    ("GET", "/admin/{t}/", None),
    ("GET", "/admin/{t}/new", None),
    ("GET", "/admin/{t}/new-sheet", None),
    ("GET", "/admin/{t}/rows", None),
    ("GET", "/admin/{t}/filter-dialog", None),
    ("GET", "/admin/{t}/{id}", None),
    ("GET", "/admin/{t}/{id}/edit", None),
    ("GET", "/admin/{t}/{id}/sheet", None),
    ("GET", "/admin/{t}/{id}/edit-sheet", None),
    ("GET", "/admin/{t}/{id}/history", None),
    ("GET", "/admin/{t}/{id}/_confirm-delete", None),
    (
        "POST",
        "/admin/{t}/new",
        Some("action=forged&diff_summary=forged"),
    ),
    (
        "POST",
        "/admin/{t}/create",
        Some("action=forged&diff_summary=forged"),
    ),
    (
        "POST",
        "/admin/{t}/{id}/edit",
        Some("action=tampered&diff_summary=tampered"),
    ),
    ("POST", "/admin/{t}/{id}/delete", Some("")),
    (
        "POST",
        "/admin/{t}/{id}/cell/action",
        Some("value=tampered"),
    ),
    ("POST", "/admin/{t}/actions/delete", Some("ids=1")),
    (
        "POST",
        "/admin/{t}/action",
        Some("action=delete_selected&ids=1"),
    ),
    ("DELETE", "/admin/{t}/{id}", None),
];

#[tokio::test]
async fn no_template_route_serves_or_changes_a_trail_table() {
    let f = boot().await;
    let before = trail_rows().await;

    for table in TRAIL_TABLES {
        let id = first_row_id(table).await.to_string();
        for (method, route, form) in TEMPLATE_ROUTES {
            let uri_for = |t: &str| route.replace("{t}", t).replace("{id}", &id);
            let method: Method = method.parse().expect("method");

            // What the admin says about a table that does not exist at all.
            let (control, _) = html(
                method.clone(),
                &uri_for("no_such_table"),
                &f.root_cookie,
                *form,
            )
            .await;
            assert!(
                !control.is_success(),
                "{method} {route}: the control must not succeed ({control})"
            );

            let (status, body) = html(method.clone(), &uri_for(table), &f.root_cookie, *form).await;
            assert_eq!(
                status,
                control,
                "{method} {} must answer as for a missing table; body: {body}",
                uri_for(table)
            );
        }
    }

    assert_eq!(trail_rows().await, before, "a trail row moved");
}

#[tokio::test]
async fn the_template_sidebar_and_palette_do_not_offer_a_trail_table() {
    let f = boot().await;

    let (status, page) = html(Method::GET, "/admin/?dashboard=1", &f.root_cookie, None).await;
    assert_eq!(status, StatusCode::OK, "dashboard: {page}");
    assert!(page.contains("/admin/trailnote"), "the sidebar is empty");
    for table in TRAIL_TABLES {
        assert!(
            !page.contains(&format!("/admin/{table}")),
            "the sidebar links to {table}"
        );
    }

    // The palette searches rows across models; the seed row's table name is in
    // both trails, so a palette that included them would find it there.
    let (status, found) = html(
        Method::GET,
        "/admin/api/palette/search?q=trailnote",
        &f.root_cookie,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "palette: {found}");
    for table in TRAIL_TABLES {
        assert!(
            !found.contains(&format!("/admin/{table}")),
            "the palette links to {table}: {found}"
        );
    }
}

#[tokio::test]
async fn an_ordinary_records_history_page_still_works() {
    let f = boot().await;

    let (status, page) = html(
        Method::GET,
        &format!("/admin/trailnote/{}/history", f.note),
        &f.root_cookie,
        None,
    )
    .await;

    assert_eq!(status, StatusCode::OK, "{page}");
}

// ---------------------------------------------------------------------------
// bootstrap.capabilities
// ---------------------------------------------------------------------------

async fn capabilities(who: &Browser) -> Value {
    let f = boot().await;
    let r = who.get(&f.router, "/admin/api/bootstrap").await;
    assert_eq!(r.status.as_u16(), 200, "bootstrap: {}", r.raw);
    r.body["capabilities"].clone()
}

#[tokio::test]
async fn a_superuser_may_read_the_audit_log_and_see_the_system_screens() {
    let f = boot().await;
    assert_eq!(
        capabilities(&f.root).await,
        json!({ "audit_log": true, "system": true })
    );
}

#[tokio::test]
async fn staff_without_the_audit_permission_get_neither() {
    let f = boot().await;
    assert_eq!(
        capabilities(&f.plain).await,
        json!({ "audit_log": false, "system": false })
    );
}

#[tokio::test]
async fn staff_holding_the_audit_permission_read_the_log_but_are_not_system() {
    let f = boot().await;
    assert_eq!(
        capabilities(&f.auditor).await,
        json!({ "audit_log": true, "system": false })
    );
}
