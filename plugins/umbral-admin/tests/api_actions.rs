//! Running an admin action through the JSON API:
//! `POST <admin base>/api/models/{table}/actions/{key}`.
//!
//! One endpoint runs every kind of action: the developer's own, the built-in
//! `delete`, one row or many, an explicit list of ids or "everything the list
//! currently matches". The answer is `{ result, matched }`, where `result` is a
//! tagged union (`toast`, `refresh`, `open_record`, `redirect`) and `matched`
//! is how many rows the action was run against. A download is the one answer
//! that is not JSON: the response IS the file.
//!
//! These tests run real handlers against real rows and read the effect back
//! from the table, so they prove what the action did, not just what the
//! endpoint said.

#![allow(dead_code)]

mod api_support;

use std::sync::atomic::{AtomicUsize, Ordering};

use api_support::{Browser, Reply, signed_in, sqlite_pool};
use axum::http::Method;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::OnceCell;

use umbral::orm::ForeignKey;
use umbral_admin::{Action, ActionResult, ActionScope, AdminModel, AdminPlugin, ToastLevel};
use umbral_auth::{AuthPlugin, AuthUser};
use umbral_sessions::SessionsPlugin;

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "actpost")]
struct ActPost {
    id: i64,
    title: String,
    status: String,
}

/// Points at a post, so a post with notes cannot be deleted.
#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "actnote")]
struct ActNote {
    id: i64,
    post: ForeignKey<ActPost>,
    text: String,
}

/// A model with more rows than `all_matching` may resolve.
#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "actbulk")]
struct ActBulk {
    id: i64,
    title: String,
}

/// How many times the capped model's action actually ran.
static RAN_ON_BULK: AtomicUsize = AtomicUsize::new(0);
/// How many times the action behind the CSRF test actually ran.
static RAN_UNPROTECTED: AtomicUsize = AtomicUsize::new(0);

struct Fixture {
    router: axum::Router,
    staff: Browser,
}

static BOOT: OnceCell<Fixture> = OnceCell::const_new();

async fn set_status(id: &str, status: &str) {
    sqlx::query("UPDATE actpost SET status = ? WHERE id = ?")
        .bind(status)
        .bind(id)
        .execute(&umbral::db::pool())
        .await
        .expect("set status");
}

fn redirect_to(url: &'static str) -> Action {
    Action::new("placeholder", "Placeholder", "link", move |_| async move {
        Ok(ActionResult::Redirect {
            url: url.to_string(),
        })
    })
}

fn actions() -> Vec<Action> {
    let mut redirects = Vec::new();
    for (key, url) in [
        ("bounce", "/admin/actpost/"),
        ("evil_absolute", "https://evil.example/"),
        ("evil_scheme_relative", "//evil.example/"),
        ("evil_script", "javascript:alert(1)"),
        ("evil_tab", "/\t/evil.example/"),
        ("evil_backslash", "/\\evil.example/"),
    ] {
        redirects.push(
            Action::new(key, key, "link", move |_| async move {
                Ok(ActionResult::Redirect {
                    url: url.to_string(),
                })
            })
            .scope(ActionScope::Row),
        );
    }
    let mut all = vec![
        Action::new("publish", "Publish", "send", |inv| async move {
            for id in &inv.ids {
                set_status(id, "published").await;
            }
            Ok(ActionResult::Toast {
                message: format!("Published {}.", inv.ids.len()),
                level: ToastLevel::Success,
            })
        })
        .scope(ActionScope::Both),
        Action::new("export", "Export", "download", |inv| async move {
            Ok(ActionResult::Download {
                filename: "posts.csv".to_string(),
                content_type: "text/csv".to_string(),
                bytes: format!("id\n{}", inv.ids.join("\n")).into_bytes(),
            })
        }),
        Action::new("open", "Open", "external-link", |inv| async move {
            Ok(ActionResult::OpenRecord {
                table: inv.table.clone(),
                id: inv.ids[0].clone(),
            })
        }),
        Action::new(
            "open_legacy",
            "Open (legacy)",
            "external-link",
            |inv| async move {
                // The deprecated variant must keep working: it is what an
                // existing action returns.
                #[allow(deprecated)]
                let legacy = ActionResult::OpenSheet {
                    table: inv.table.clone(),
                    id: inv.ids[0].parse().expect("an integer id"),
                };
                Ok(legacy)
            },
        ),
        Action::new("refresh", "Refresh", "refresh-cw", |_| async move {
            Ok(ActionResult::RefreshTable)
        }),
        Action::new("refuse", "Refuse", "ban", |_| async move {
            Err("Cannot publish an empty post.".to_string())
        }),
        Action::new("unprotected", "Unprotected", "zap", |_| async move {
            RAN_UNPROTECTED.fetch_add(1, Ordering::SeqCst);
            Ok(ActionResult::RefreshTable)
        }),
    ];
    all.extend(redirects);
    all
}

async fn boot() -> &'static Fixture {
    BOOT.get_or_init(|| async {
        let settings = umbral::Settings::from_env().expect("settings");
        let pool = sqlite_pool("api_actions").await;
        let posts = AdminModel::new("actpost")
            .search_fields(&["title"])
            .actions(actions());
        let bulk = AdminModel::new("actbulk").actions(vec![Action::new(
            "touch",
            "Touch",
            "zap",
            |_| async move {
                RAN_ON_BULK.fetch_add(1, Ordering::SeqCst);
                Ok(ActionResult::RefreshTable)
            },
        )]);
        let app = umbral::App::builder()
            .settings(settings)
            .database("default", pool)
            .plugin(AuthPlugin::<AuthUser>::default())
            .plugin(SessionsPlugin::default().without_auto_layer())
            .plugin(AdminPlugin::default().register(posts).register(bulk))
            .model::<ActPost>()
            .model::<ActNote>()
            .model::<ActBulk>()
            .build()
            .expect("App::build");
        umbral::migrate::create_tables_for_tests()
            .await
            .expect("create the test schema");
        let router = app.into_router();
        let staff = signed_in(&router, "act_staff", true, false).await;
        Fixture { router, staff }
    })
    .await
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

async fn seed(title: &str, status: &str) -> i64 {
    boot().await;
    sqlx::query("INSERT INTO actpost (title, status) VALUES (?, ?)")
        .bind(title)
        .bind(status)
        .execute(&umbral::db::pool())
        .await
        .expect("seed post")
        .last_insert_rowid()
}

async fn status_of(id: i64) -> Option<String> {
    boot().await;
    sqlx::query_scalar("SELECT status FROM actpost WHERE id = ?")
        .bind(id)
        .fetch_optional(&umbral::db::pool())
        .await
        .expect("read status")
}

async fn count_with_status(status: &str) -> i64 {
    boot().await;
    sqlx::query_scalar("SELECT COUNT(*) FROM actpost WHERE status = ?")
        .bind(status)
        .fetch_one(&umbral::db::pool())
        .await
        .expect("count")
}

fn run_uri(table: &str, key: &str) -> String {
    format!("/admin/api/models/{table}/actions/{key}")
}

async fn run(key: &str, body: Value) -> Reply {
    let f = boot().await;
    f.staff
        .send(
            &f.router,
            Method::POST,
            &run_uri("actpost", key),
            Some(body),
        )
        .await
}

fn assert_json(r: &Reply, status: u16) {
    assert_eq!(r.status.as_u16(), status, "status; body: {}", r.raw);
    assert!(r.is_json(), "must be JSON; body: {}", r.raw);
}

fn assert_error(r: &Reply, status: u16, code: &str) {
    assert_json(r, status);
    assert_eq!(r.body["error"]["code"], code, "code; body: {}", r.raw);
}

// ---------------------------------------------------------------------------
// Rows
// ---------------------------------------------------------------------------

#[tokio::test]
async fn a_row_action_runs_on_its_row_and_says_what_it_matched() {
    let row = seed("row-action", "row-before").await;
    let other = seed("row-action-other", "row-before").await;

    let r = run("publish", json!({ "ids": [row.to_string()] })).await;

    assert_json(&r, 200);
    assert_eq!(r.body["matched"], 1, "{}", r.raw);
    assert_eq!(r.body["result"]["kind"], "toast");
    assert_eq!(r.body["result"]["level"], "success");
    assert_eq!(r.body["result"]["message"], "Published 1.");
    assert_eq!(status_of(row).await.as_deref(), Some("published"));
    assert_eq!(
        status_of(other).await.as_deref(),
        Some("row-before"),
        "only the named row"
    );
}

#[tokio::test]
async fn ids_may_be_numbers_and_every_named_row_is_run() {
    let a = seed("bulk-a", "bulk-before").await;
    let b = seed("bulk-b", "bulk-before").await;
    let untouched = seed("bulk-c", "bulk-before").await;

    let r = run("publish", json!({ "ids": [a, b] })).await;

    assert_json(&r, 200);
    assert_eq!(r.body["matched"], 2, "{}", r.raw);
    assert_eq!(status_of(a).await.as_deref(), Some("published"));
    assert_eq!(status_of(b).await.as_deref(), Some("published"));
    assert_eq!(status_of(untouched).await.as_deref(), Some("bulk-before"));
}

#[tokio::test]
async fn ids_that_name_no_row_are_dropped_and_an_empty_match_runs_nothing() {
    let real = seed("drop-real", "drop-before").await;

    // One real id, one that names nothing: the handler sees only the real one.
    let mixed = run("publish", json!({ "ids": [real, 987_654] })).await;
    assert_json(&mixed, 200);
    assert_eq!(mixed.body["matched"], 1, "{}", mixed.raw);
    assert_eq!(mixed.body["result"]["message"], "Published 1.");

    // Nothing named exists: the handler is not run at all.
    let none = run("publish", json!({ "ids": [987_655] })).await;
    assert_json(&none, 200);
    assert_eq!(none.body["matched"], 0, "{}", none.raw);
    assert_eq!(none.body["result"]["kind"], "toast");
    assert_eq!(none.body["result"]["level"], "info");
}

#[tokio::test]
async fn a_request_that_selects_nothing_is_refused() {
    let none = run("publish", json!({})).await;
    assert_error(&none, 422, "validation_failed");

    let empty = run("publish", json!({ "ids": [] })).await;
    assert_error(&empty, 422, "validation_failed");

    let both = run(
        "publish",
        json!({ "ids": [1], "all_matching": { "search": "", "filters": {}, "trash": false } }),
    )
    .await;
    assert_error(&both, 422, "validation_failed");
}

// ---------------------------------------------------------------------------
// "Everything the list matches"
// ---------------------------------------------------------------------------

#[tokio::test]
async fn all_matching_resolves_the_lists_filters_on_the_server() {
    let a = seed("am-a", "am-draft").await;
    let b = seed("am-b", "am-draft").await;
    let other = seed("am-c", "am-review").await;

    let r = run(
        "publish",
        json!({ "all_matching": {
            "search": "",
            "filters": { "status": ["am-draft"] },
            "trash": false,
        } }),
    )
    .await;

    assert_json(&r, 200);
    assert_eq!(r.body["matched"], 2, "{}", r.raw);
    assert_eq!(status_of(a).await.as_deref(), Some("published"));
    assert_eq!(status_of(b).await.as_deref(), Some("published"));
    assert_eq!(
        status_of(other).await.as_deref(),
        Some("am-review"),
        "a row the filter does not match is left alone"
    );
}

#[tokio::test]
async fn all_matching_applies_the_lists_search_and_accepts_a_single_filter_value() {
    let hit = seed("needle-in-title", "ams-before").await;
    let miss = seed("something-else", "ams-before").await;

    let r = run(
        "publish",
        json!({ "all_matching": {
            "search": "needle",
            "filters": { "status": "ams-before" },
            "trash": false,
        } }),
    )
    .await;

    assert_json(&r, 200);
    assert_eq!(r.body["matched"], 1, "{}", r.raw);
    assert_eq!(status_of(hit).await.as_deref(), Some("published"));
    assert_eq!(status_of(miss).await.as_deref(), Some("ams-before"));
}

#[tokio::test]
async fn all_matching_is_capped_and_runs_nothing_beyond_it() {
    let f = boot().await;
    sqlx::query(
        "INSERT INTO actbulk (title) WITH RECURSIVE n(i) AS \
         (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 10001) \
         SELECT 'row ' || i FROM n",
    )
    .execute(&umbral::db::pool())
    .await
    .expect("seed 10,001 rows");

    let r = f
        .staff
        .send(
            &f.router,
            Method::POST,
            &run_uri("actbulk", "touch"),
            Some(json!({ "all_matching": { "search": "", "filters": {}, "trash": false } })),
        )
        .await;

    assert_error(&r, 422, "validation_failed");
    assert!(
        r.body["error"]["non_field"][0]
            .as_str()
            .is_some_and(|m| m.contains("10,000")),
        "the cap is named: {}",
        r.raw
    );
    assert_eq!(
        RAN_ON_BULK.load(Ordering::SeqCst),
        0,
        "an action never runs against an unbounded set"
    );
}

// ---------------------------------------------------------------------------
// What a handler can answer with
// ---------------------------------------------------------------------------

#[tokio::test]
async fn a_refresh_result_is_tagged_refresh() {
    let id = seed("refresh", "r").await;
    let r = run("refresh", json!({ "ids": [id] })).await;
    assert_json(&r, 200);
    assert_eq!(r.body["result"], json!({ "kind": "refresh" }), "{}", r.raw);
    assert_eq!(r.body["matched"], 1);
}

#[tokio::test]
async fn a_download_action_answers_with_the_file_itself() {
    let id = seed("download", "d").await;

    let r = run("export", json!({ "ids": [id] })).await;

    assert_eq!(r.status.as_u16(), 200, "body: {}", r.raw);
    assert!(!r.is_json(), "a download is the file, not JSON: {}", r.raw);
    assert_eq!(
        r.headers.get("content-type").and_then(|v| v.to_str().ok()),
        Some("text/csv")
    );
    let disposition = r
        .headers
        .get("content-disposition")
        .and_then(|v| v.to_str().ok())
        .expect("Content-Disposition");
    assert!(disposition.starts_with("attachment;"), "{disposition}");
    assert!(disposition.contains("posts.csv"), "{disposition}");
    assert_eq!(r.raw, format!("id\n{id}"), "the bytes the handler produced");
}

#[tokio::test]
async fn open_record_carries_its_id_as_a_string_for_both_variants() {
    let id = seed("open", "o").await;

    let current = run("open", json!({ "ids": [id] })).await;
    assert_json(&current, 200);
    assert_eq!(
        current.body["result"],
        json!({ "kind": "open_record", "table": "actpost", "id": id.to_string() }),
        "{}",
        current.raw
    );

    // The deprecated variant still works and answers the same way.
    let legacy = run("open_legacy", json!({ "ids": [id] })).await;
    assert_json(&legacy, 200);
    assert_eq!(
        legacy.body["result"], current.body["result"],
        "{}",
        legacy.raw
    );
}

#[tokio::test]
async fn a_redirect_is_followed_only_to_a_same_origin_path() {
    let id = seed("redirect", "x").await;

    let ok = run("bounce", json!({ "ids": [id] })).await;
    assert_json(&ok, 200);
    assert_eq!(
        ok.body["result"],
        json!({ "kind": "redirect", "url": "/admin/actpost/" }),
        "{}",
        ok.raw
    );

    // The action has already run, so a bad target is a warning, not a failure:
    // a 5xx would invite a retry that runs it twice.
    for key in [
        "evil_absolute",
        "evil_scheme_relative",
        "evil_script",
        "evil_tab",
        "evil_backslash",
    ] {
        let r = run(key, json!({ "ids": [id] })).await;
        assert_json(&r, 200);
        assert_eq!(r.body["result"]["kind"], "toast", "{key}: {}", r.raw);
        assert_eq!(r.body["result"]["level"], "warning", "{key}: {}", r.raw);
        assert_eq!(
            r.body["result"]["message"], "Action completed; its redirect target was rejected.",
            "{key}"
        );
        assert_eq!(r.body["matched"], 1, "{key}");
    }
}

#[tokio::test]
async fn a_refusing_handler_is_a_422_that_carries_its_message() {
    let id = seed("refuse", "x").await;

    let r = run("refuse", json!({ "ids": [id] })).await;

    assert_error(&r, 422, "validation_failed");
    assert_eq!(
        r.body["error"]["non_field"],
        json!(["Cannot publish an empty post."]),
        "{}",
        r.raw
    );
}

// ---------------------------------------------------------------------------
// The built-in delete
// ---------------------------------------------------------------------------

#[tokio::test]
async fn the_built_in_delete_removes_the_selected_rows() {
    let a = seed("del-a", "del").await;
    let b = seed("del-b", "del").await;
    let keep = seed("del-keep", "del-keep").await;

    let r = run("delete", json!({ "ids": [a, b] })).await;

    assert_json(&r, 200);
    assert_eq!(r.body["matched"], 2, "{}", r.raw);
    assert_eq!(r.body["result"]["kind"], "toast");
    assert_eq!(status_of(a).await, None);
    assert_eq!(status_of(b).await, None);
    assert_eq!(status_of(keep).await.as_deref(), Some("del-keep"));
}

#[tokio::test]
async fn the_built_in_delete_also_runs_on_everything_a_filter_matches() {
    let a = seed("delall-a", "delall").await;
    let b = seed("delall-b", "delall").await;
    let keep = seed("delall-keep", "delall-keep").await;

    let r = run(
        "delete",
        json!({ "all_matching": { "search": "", "filters": { "status": ["delall"] }, "trash": false } }),
    )
    .await;

    assert_json(&r, 200);
    assert_eq!(r.body["matched"], 2, "{}", r.raw);
    assert_eq!(status_of(a).await, None);
    assert_eq!(status_of(b).await, None);
    assert_eq!(status_of(keep).await.as_deref(), Some("delall-keep"));
}

#[tokio::test]
async fn deleting_rows_that_are_referenced_is_a_conflict_and_removes_none_of_them() {
    let free = seed("conflict-free", "conflict").await;
    let used = seed("conflict-used", "conflict").await;
    sqlx::query("INSERT INTO actnote (post, text) VALUES (?, 'keeps the post alive')")
        .bind(used)
        .execute(&umbral::db::pool())
        .await
        .expect("seed note");

    let r = run("delete", json!({ "ids": [free, used] })).await;

    assert_error(&r, 409, "conflict");
    assert_eq!(
        count_with_status("conflict").await,
        2,
        "the statement is atomic: the free row was not deleted either"
    );
}

// ---------------------------------------------------------------------------
// What may not run, and the guarantees around a run
// ---------------------------------------------------------------------------

#[tokio::test]
async fn an_unknown_action_and_the_navigation_keys_are_not_found() {
    let id = seed("nf", "nf").await;

    let unknown = run("nope", json!({ "ids": [id] })).await;
    assert_error(&unknown, 404, "not_found");

    // `view` and `edit` are in the catalog as navigation; they are not runnable.
    for key in ["view", "edit"] {
        let r = run(key, json!({ "ids": [id] })).await;
        assert_error(&r, 404, "not_found");
    }

    let f = boot().await;
    let no_model = f
        .staff
        .send(
            &f.router,
            Method::POST,
            &run_uri("nomodel", "publish"),
            Some(json!({ "ids": [1] })),
        )
        .await;
    assert_error(&no_model, 404, "not_found");
}

#[tokio::test]
async fn a_run_without_a_csrf_token_is_refused_and_runs_nothing() {
    let f = boot().await;
    let id = seed("csrf", "csrf").await;
    let before = RAN_UNPROTECTED.load(Ordering::SeqCst);

    let r = f
        .staff
        .send_without_csrf(
            &f.router,
            Method::POST,
            &run_uri("actpost", "unprotected"),
            Some(json!({ "ids": [id] })),
        )
        .await;

    assert_error(&r, 403, "csrf_failed");
    assert_eq!(RAN_UNPROTECTED.load(Ordering::SeqCst), before);
}

#[tokio::test]
async fn an_anonymous_run_is_a_401() {
    let f = boot().await;
    let r = api_support::call(
        &f.router,
        Method::POST,
        &run_uri("actpost", "publish"),
        None,
        &[],
        Some(json!({ "ids": [1] })),
    )
    .await;
    // No session and no token: either answer says "not you"; the point is that
    // nothing ran and it is the JSON envelope.
    assert!(
        matches!(r.status.as_u16(), 401 | 403),
        "status {}; body: {}",
        r.status,
        r.raw
    );
    assert!(r.is_json(), "{}", r.raw);
}

/// A record's History says what an action did to it by the action's label, and a run that failed
/// by that it failed: the action's own refusal text is for the person who ran it, never for
/// whoever reads the History later.
#[tokio::test]
async fn a_run_reads_in_the_history_by_the_actions_label_and_a_failed_one_by_that_it_failed() {
    let f = boot().await;
    let id = seed("history-run", "history-run").await;

    run("publish", json!({ "ids": [id] })).await;
    let refused = run("refuse", json!({ "ids": [id] })).await;
    assert!(
        !refused.status.is_success(),
        "the action refuses: {}",
        refused.raw
    );

    let history = f
        .staff
        .get(
            &f.router,
            &format!("/admin/api/models/actpost/{id}/history"),
        )
        .await;
    assert_eq!(history.status.as_u16(), 200, "{}", history.raw);
    let sentences: Vec<&str> = history.body["entries"]
        .as_array()
        .expect("entries")
        .iter()
        .map(|e| e["summary"].as_str().expect("summary"))
        .collect();
    assert_eq!(
        sentences,
        ["tried to run Refuse, but it failed", "ran Publish"],
        "{}",
        history.raw
    );
    assert!(
        !history.raw.contains("Cannot publish an empty post"),
        "the action's refusal is not part of the history: {}",
        history.raw
    );
}

#[tokio::test]
async fn every_run_is_audit_logged_under_the_action_key() {
    let id = seed("audit", "audit").await;

    run("publish", json!({ "ids": [id] })).await;

    let entries = umbral_admin::models::audit_for_object("actpost", &id.to_string(), 20)
        .await
        .expect("audit lookup");
    assert!(
        entries.iter().any(|e| e.action == "action:publish"),
        "the run is in the audit log: {:?}",
        entries.iter().map(|e| e.action.clone()).collect::<Vec<_>>()
    );
}
