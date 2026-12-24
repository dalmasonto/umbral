//! `GET <admin_base>/api/audit` and `GET <admin_base>/api/audit/{id}`.
//!
//! The history is real: events are produced by actual writes to `#[umbral(audited)]`
//! models through the typed ORM and the dynamic path the admin runs on, so the
//! rows the endpoint reads are the rows the framework writes. Two more events
//! are inserted by hand into `umbral_audit` in shapes older versions produced
//! (plaintext secrets) or a privacy erasure produces, because history written
//! before a fix is the case that must never reach the wire.
//!
//! The viewer matters as much as the data: a restricted staff user sees only
//! the history of models they may view, and an event about a model they may not
//! view is indistinguishable from one that does not exist.

mod api_perms;
mod api_support;

use api_perms::{grant, seed_permission};
use api_support::{Reply, get, session_for, sqlite_pool};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::OnceCell;

use umbral::orm::DynQuerySet;
use umbral_admin::AdminPlugin;
use umbral_auth::{AuthPlugin, AuthUser};
use umbral_permissions::PermissionsPlugin;
use umbral_sessions::SessionsPlugin;

/// Audited, with a secret column.
#[derive(Debug, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "auditnote", audited)]
pub struct AuditNote {
    pub id: i64,
    pub title: String,
    #[umbral(secret)]
    pub api_key: String,
}

/// Audited, and a model the restricted viewer may not view.
#[derive(Debug, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "auditbox", audited)]
pub struct AuditBox {
    pub id: i64,
    pub label: String,
}

/// Audited, and a model nothing in this suite writes to: its history is the two
/// events inserted by hand in `boot`, one whose after-image the writer could not
/// read back and one ordinary one.
#[derive(Debug, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "auditshelf", audited)]
pub struct AuditShelf {
    pub id: i64,
    pub label: String,
    #[umbral(secret)]
    pub code: String,
}

struct Fixture {
    router: axum::Router,
    superuser: String,
    superuser_id: i64,
    /// staff with `view` on the audit trail and on `auditnote` only
    auditor: String,
    /// staff with no permission on the audit trail
    blind: String,
    /// the first note's primary key
    note: i64,
}

static BOOT: OnceCell<Fixture> = OnceCell::const_new();

fn utc(text: &str) -> chrono::DateTime<chrono::Utc> {
    chrono::DateTime::parse_from_rfc3339(text)
        .expect("test instant")
        .with_timezone(&chrono::Utc)
}

/// Insert one audit row exactly as stored, bypassing the framework's own
/// writer: the way to produce history in a shape the current code never writes,
/// or at an instant of the test's choosing.
async fn insert_audit_row(
    table: &str,
    row_pk: i64,
    at: chrono::DateTime<chrono::Utc>,
    action: &str,
    actor: Option<String>,
    changes: Value,
) -> i64 {
    let meta = umbral::orm::audit::audit_meta();
    let body = json!({
        "table_name": table,
        "row_pk": row_pk.to_string(),
        "action": action,
        "actor": actor,
        "scope": null,
        "source": null,
        "at": at,
        "changes": changes.to_string(),
    });
    let inserted = DynQuerySet::for_meta(&meta)
        .insert_json(body.as_object().expect("object"))
        .await
        .expect("insert audit row");
    inserted["id"].as_i64().expect("audit row id")
}

async fn boot() -> &'static Fixture {
    BOOT.get_or_init(|| async {
        let settings = umbral::Settings::from_env().expect("settings");
        let pool = sqlite_pool("api_audit").await;
        let app = umbral::App::builder()
            .settings(settings)
            .database("default", pool)
            .plugin(AuthPlugin::<AuthUser>::default())
            .plugin(SessionsPlugin::default().without_auto_layer())
            .plugin(PermissionsPlugin)
            .plugin(AdminPlugin::default())
            .model::<AuditNote>()
            .model::<AuditBox>()
            .model::<AuditShelf>()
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

        let pool = umbral::db::pool();
        for table in ["umbral_audit", "auditnote", "auditbox"] {
            seed_permission(&pool, table).await;
        }
        let (superuser_id, superuser) = session_for("audit_super", true, true).await;
        let (auditor_id, auditor) = session_for("audit_auditor", true, false).await;
        grant(&pool, auditor_id, "app.view_umbral_audit").await;
        grant(&pool, auditor_id, "app.view_auditnote").await;
        let (_, blind) = session_for("audit_blind", true, false).await;

        // Real writes. The typed create records the secret column in whatever
        // form this build records it; the endpoint must hide it either way.
        let first = AuditNote::objects()
            .create(AuditNote {
                id: 0,
                title: "First".to_string(),
                api_key: "sk-live-AAA".to_string(),
            })
            .await
            .expect("create first note");
        let meta = umbral::migrate::ModelMeta::for_::<AuditNote>();
        DynQuerySet::for_meta(&meta)
            .filter_in_i64("id", &[first.id])
            .update_json(json!({ "title": "Renamed" }).as_object().expect("object"))
            .await
            .expect("rename first note");
        let second = AuditNote::objects()
            .create(AuditNote {
                id: 0,
                title: "Second".to_string(),
                api_key: "sk-live-BBB".to_string(),
            })
            .await
            .expect("create second note");
        DynQuerySet::for_meta(&meta)
            .filter_in_i64("id", &[second.id])
            .delete()
            .await
            .expect("delete second note");
        AuditBox::objects()
            .create(AuditBox {
                id: 0,
                label: "Hidden".to_string(),
            })
            .await
            .expect("create box");

        // History in shapes the current writer never produces.
        insert_audit_row(
            "auditnote",
            first.id,
            chrono::Utc::now(),
            "update",
            Some(superuser_id.to_string()),
            json!({
                "api_key": { "from": "legacy-old-secret", "to": "legacy-new-secret" },
                "title": { "from": "Old", "to": "New" },
            }),
        )
        .await;
        insert_audit_row(
            "auditnote",
            first.id,
            chrono::Utc::now(),
            "update",
            None,
            json!({ "_erased": true }),
        )
        .await;

        // A fixed timeline for the date-range tests, on a table nothing else
        // uses so no other count moves: seven instants around a 12:00Z to
        // 13:00Z window, the last written in a +03:00 offset (12:30Z).
        for (instant, action) in [
            ("2026-01-10T11:59:59.999Z", "update"),
            ("2026-01-10T12:00:00Z", "update"),
            ("2026-01-10T12:30:00.5Z", "delete"),
            ("2026-01-10T12:59:59.999999Z", "update"),
            ("2026-01-10T13:00:00Z", "update"),
            ("2026-01-10T13:00:00.001Z", "update"),
            ("2026-01-10T15:30:00+03:00", "update"),
        ] {
            insert_audit_row("auditclock", 1, utc(instant), action, None, json!({})).await;
        }

        // Two events about one `auditshelf` record, in the shapes the writer
        // produces: after the fact it could not read the row back (the marker,
        // `"unavailable"` for an ordinary column, `"changed"` for a secret one), and
        // an ordinary update.
        insert_audit_row(
            "auditshelf",
            1,
            utc("2026-01-11T09:00:00Z"),
            "update",
            None,
            json!({
                "_after_unavailable": true,
                "label": { "from": "Old", "to": "unavailable" },
                "code": "changed",
            }),
        )
        .await;
        insert_audit_row(
            "auditshelf",
            1,
            utc("2026-01-11T10:00:00Z"),
            "update",
            None,
            json!({ "label": { "from": "Old", "to": "New" } }),
        )
        .await;

        Fixture {
            router: app.into_router(),
            superuser,
            superuser_id,
            auditor,
            blind,
            note: first.id,
        }
    })
    .await
}

fn rows(r: &Reply) -> &Vec<Value> {
    assert_eq!(r.status.as_u16(), 200, "status; body: {}", r.raw);
    assert!(r.is_json(), "must be JSON; body: {}", r.raw);
    r.body["rows"]
        .as_array()
        .unwrap_or_else(|| panic!("no `rows` array: {}", r.raw))
}

fn actions(r: &Reply) -> Vec<&str> {
    rows(r)
        .iter()
        .map(|row| row["action"].as_str().expect("action"))
        .collect()
}

/// The audit id of the one event `query` (a query string) matches; fails if it
/// matches none or several.
async fn event_id(f: &Fixture, query: &str) -> i64 {
    let r = get(
        &f.router,
        &format!("/admin/api/audit?{query}"),
        Some(&f.superuser),
    )
    .await;
    let found = rows(&r);
    assert_eq!(
        found.len(),
        1,
        "`{query}` must match exactly one event: {}",
        r.raw
    );
    found[0]["id"].as_i64().expect("id")
}

async fn detail(f: &Fixture, id: i64, cookie: &str) -> Reply {
    get(&f.router, &format!("/admin/api/audit/{id}"), Some(cookie)).await
}

#[tokio::test]
async fn both_endpoints_require_a_session() {
    let f = boot().await;
    for url in ["/admin/api/audit", "/admin/api/audit/1"] {
        let r = get(&f.router, url, None).await;
        assert_eq!(r.status.as_u16(), 401, "{url}; body: {}", r.raw);
        assert!(r.is_json(), "{url}: {}", r.raw);
        assert_eq!(r.body["error"]["code"], "unauthenticated", "{url}");
    }
}

#[tokio::test]
async fn a_viewer_without_the_audit_permission_is_forbidden() {
    let f = boot().await;
    for url in ["/admin/api/audit", "/admin/api/audit/1"] {
        let r = get(&f.router, url, Some(&f.blind)).await;
        assert_eq!(r.status.as_u16(), 403, "{url}; body: {}", r.raw);
        assert!(r.is_json(), "{url}: {}", r.raw);
        assert_eq!(r.body["error"]["code"], "forbidden", "{url}");
    }
}

#[tokio::test]
async fn events_come_newest_first_with_links_to_what_they_describe() {
    let f = boot().await;
    let r = get(
        &f.router,
        "/admin/api/audit?model=auditnote",
        Some(&f.superuser),
    )
    .await;

    // Newest first: the erasure and the legacy row were inserted last.
    assert_eq!(
        actions(&r),
        vec!["update", "update", "delete", "create", "update", "create"],
        "{}",
        r.raw
    );
    assert_eq!(r.body["enabled"], true);
    assert_eq!(r.body["page"]["total"], 6);

    // The legacy row (second from the top) names its actor and its record.
    let legacy = &rows(&r)[1];
    assert_eq!(
        legacy["actor"],
        json!({
            "id": f.superuser_id.to_string(),
            "table": "auth_user",
            "target": "model",
            "label": "audit_super",
        }),
    );
    assert_eq!(legacy["model"]["table"], "auditnote");
    assert_eq!(legacy["model"]["target"], "model");
    assert!(
        legacy["model"]["label"]
            .as_str()
            .is_some_and(|l| !l.is_empty()),
        "{legacy}"
    );
    // The record still exists, and is named by its CURRENT label.
    assert_eq!(
        legacy["record"],
        json!({
            "table": "auditnote",
            "target": "model",
            "id": f.note.to_string(),
            "label": "Renamed",
            "exists": true,
        }),
    );
    // An event nobody was signed in for has no actor, not an invented one.
    assert_eq!(rows(&r)[0]["actor"], Value::Null);
}

#[tokio::test]
async fn a_deleted_record_is_marked_as_gone() {
    let f = boot().await;
    let r = get(
        &f.router,
        "/admin/api/audit?model=auditnote&action=delete",
        Some(&f.superuser),
    )
    .await;
    let deleted = &rows(&r)[0]["record"];
    assert_eq!(deleted["exists"], false, "{deleted}");
    assert_eq!(deleted["label"], Value::Null, "{deleted}");
    assert_eq!(deleted["table"], "auditnote");
}

#[tokio::test]
async fn filters_narrow_the_history() {
    let f = boot().await;
    let by = |query: String| async move {
        let r = get(
            &f.router,
            &format!("/admin/api/audit?{query}"),
            Some(&f.superuser),
        )
        .await;
        rows(&r).len()
    };
    assert_eq!(by("model=auditbox".to_string()).await, 1);
    assert_eq!(by("model=auditnote&action=create".to_string()).await, 2);
    assert_eq!(by(format!("model=auditnote&row={}", f.note)).await, 4);
    assert_eq!(by(format!("actor={}", f.superuser_id)).await, 1);
    // A model that never existed has no history, and is not an error.
    assert_eq!(by("model=no_such_table".to_string()).await, 0);
}

#[tokio::test]
async fn paging_reports_the_pager_and_clamps_it() {
    let f = boot().await;
    let page = |query: &str| {
        let url = format!("/admin/api/audit?model=auditnote&{query}");
        async move { get(&f.router, &url, Some(&f.superuser)).await }
    };

    let first = page("page_size=4").await;
    assert_eq!(rows(&first).len(), 4);
    assert_eq!(
        first.body["page"],
        json!({ "page": 1, "page_size": 4, "total": 6, "total_pages": 2 }),
    );
    let second = page("page_size=4&page=2").await;
    assert_eq!(rows(&second).len(), 2);
    // Past the end is the last page, not an error.
    let past = page("page_size=4&page=99").await;
    assert_eq!(past.body["page"]["page"], 2);
    // Pages never overlap.
    let ids = |r: &Reply| -> Vec<i64> {
        rows(r)
            .iter()
            .map(|e| e["id"].as_i64().expect("id"))
            .collect()
    };
    let mut all = ids(&first);
    all.extend(ids(&second));
    all.sort();
    all.dedup();
    assert_eq!(all.len(), 6);
}

#[tokio::test]
async fn the_list_names_changed_fields_but_carries_no_values() {
    let f = boot().await;
    let r = get(
        &f.router,
        "/admin/api/audit?model=auditnote",
        Some(&f.superuser),
    )
    .await;
    assert!(!r.raw.contains("\"before\""), "{}", r.raw);
    assert!(!r.raw.contains("\"after\""), "{}", r.raw);
    assert!(!r.raw.contains("\"changes\""), "{}", r.raw);
    let legacy = &rows(&r)[1];
    let mut fields: Vec<&str> = legacy["fields"]
        .as_array()
        .expect("fields")
        .iter()
        .map(|v| v.as_str().expect("field"))
        .collect();
    fields.sort();
    assert_eq!(fields, vec!["api_key", "title"]);
}

#[tokio::test]
async fn the_detail_shows_before_and_after_for_an_ordinary_field() {
    let f = boot().await;
    // The first note has three updates; newest first they are the erasure, the
    // hand-written legacy row and, oldest, the real rename.
    let updates = get(
        &f.router,
        &format!(
            "/admin/api/audit?model=auditnote&row={}&action=update",
            f.note
        ),
        Some(&f.superuser),
    )
    .await;
    assert_eq!(rows(&updates).len(), 3, "{}", updates.raw);
    let rename_id = rows(&updates)[2]["id"].as_i64().expect("id");

    let r = detail(f, rename_id, &f.superuser).await;
    assert_eq!(r.status.as_u16(), 200, "{}", r.raw);
    // Only the field that changed is recorded, with what it was and what it became.
    assert_eq!(
        r.body["changes"],
        json!([{ "field": "title", "label": "Title", "before": "First", "after": "Renamed" }]),
    );
    assert_eq!(r.body["fields"], json!(["title"]));
    assert_eq!(r.body["field_labels"], json!(["Title"]));
    assert_eq!(r.body["action"], "update");
    assert_eq!(r.body["erased"], false);
    assert_eq!(r.body["id"], rename_id);
}

#[tokio::test]
async fn a_secret_is_reported_as_changed_and_never_shown() {
    let f = boot().await;
    // The typed create of the first note wrote its secret in whatever form
    // this build records.
    let created = get(
        &f.router,
        &format!(
            "/admin/api/audit?model=auditnote&row={}&action=create",
            f.note
        ),
        Some(&f.superuser),
    )
    .await;
    let id = rows(&created)[0]["id"].as_i64().expect("id");

    let r = detail(f, id, &f.superuser).await;
    assert_eq!(r.status.as_u16(), 200, "{}", r.raw);
    assert!(
        !r.raw.contains("sk-live-AAA"),
        "the secret leaked: {}",
        r.raw
    );
    let changes = r.body["changes"].as_array().expect("changes");
    // The event DID record the secret column (that is what makes this test
    // mean something); the endpoint reports it changed and shows nothing.
    let key = changes
        .iter()
        .find(|c| c["field"] == "api_key")
        .expect("the create event records the api_key column");
    assert_eq!(
        key,
        &json!({ "field": "api_key", "label": "API key", "redacted": true })
    );
    let title = changes
        .iter()
        .find(|c| c["field"] == "title")
        .expect("title");
    assert_eq!(
        title,
        &json!({ "field": "title", "label": "Title", "before": null, "after": "First" })
    );
}

#[tokio::test]
async fn history_written_before_secrets_were_redacted_is_still_withheld() {
    let f = boot().await;
    let list = get(
        &f.router,
        "/admin/api/audit?model=auditnote",
        Some(&f.superuser),
    )
    .await;
    let legacy_id = rows(&list)[1]["id"].as_i64().expect("id");

    let r = detail(f, legacy_id, &f.superuser).await;
    assert_eq!(r.status.as_u16(), 200, "{}", r.raw);
    // The stored row holds plaintext; none of it may be on the wire.
    assert!(!r.raw.contains("legacy-old-secret"), "{}", r.raw);
    assert!(!r.raw.contains("legacy-new-secret"), "{}", r.raw);
    let mut changes = r.body["changes"].as_array().expect("changes").clone();
    changes.sort_by_key(|c| c["field"].as_str().expect("field").to_string());
    assert_eq!(
        changes,
        vec![
            json!({ "field": "api_key", "label": "API key", "redacted": true }),
            json!({ "field": "title", "label": "Title", "before": "Old", "after": "New" }),
        ],
    );
}

#[tokio::test]
async fn an_erased_event_says_so_and_has_no_fields() {
    let f = boot().await;
    let list = get(
        &f.router,
        "/admin/api/audit?model=auditnote",
        Some(&f.superuser),
    )
    .await;
    let erased_id = rows(&list)[0]["id"].as_i64().expect("id");

    let r = detail(f, erased_id, &f.superuser).await;
    assert_eq!(r.status.as_u16(), 200, "{}", r.raw);
    assert_eq!(r.body["erased"], true);
    assert_eq!(r.body["changes"], json!([]));
    assert_eq!(r.body["fields"], json!([]));
}

#[tokio::test]
async fn a_restricted_viewer_sees_only_the_history_of_models_they_may_view() {
    let f = boot().await;

    let all = get(&f.router, "/admin/api/audit", Some(&f.auditor)).await;
    let models: Vec<&str> = rows(&all)
        .iter()
        .map(|e| e["model"]["table"].as_str().expect("table"))
        .collect();
    assert!(!models.is_empty());
    assert!(
        models.iter().all(|m| *m == "auditnote"),
        "only auditnote history is visible: {models:?}"
    );
    assert_eq!(all.body["page"]["total"], 6);

    // Asking for a model they may not view is a 403 with a reason.
    let denied = get(
        &f.router,
        "/admin/api/audit?model=auditbox",
        Some(&f.auditor),
    )
    .await;
    assert_eq!(denied.status.as_u16(), 403, "{}", denied.raw);
    assert_eq!(denied.body["error"]["code"], "forbidden");
}

#[tokio::test]
async fn an_event_about_a_model_the_viewer_may_not_view_does_not_exist_to_them() {
    let f = boot().await;
    let box_event = event_id(f, "model=auditbox").await;

    // The superuser reads it; the restricted viewer gets the same 404 as for an
    // id that was never issued.
    assert_eq!(
        detail(f, box_event, &f.superuser).await.status.as_u16(),
        200
    );
    let hidden = detail(f, box_event, &f.auditor).await;
    let missing = detail(f, 999_999, &f.auditor).await;
    assert_eq!(hidden.status.as_u16(), 404, "{}", hidden.raw);
    assert_eq!(missing.status.as_u16(), 404, "{}", missing.raw);
    assert_eq!(hidden.body["error"]["code"], "not_found");
    // Same words except for the id they echo, so the id is not an oracle.
    assert_eq!(
        hidden.body["error"]["message"]
            .as_str()
            .expect("message")
            .replace(&box_event.to_string(), "N"),
        missing.body["error"]["message"]
            .as_str()
            .expect("message")
            .replace("999999", "N"),
    );
}

#[tokio::test]
async fn an_id_that_is_not_a_number_is_a_json_404() {
    let f = boot().await;
    let r = get(
        &f.router,
        "/admin/api/audit/not-a-number",
        Some(&f.superuser),
    )
    .await;
    assert_eq!(r.status.as_u16(), 404, "{}", r.raw);
    assert!(r.is_json());
    assert_eq!(r.body["error"]["code"], "not_found");
}

/// The events a query over the fixed timeline matches, newest first, as instants.
async fn clock(f: &Fixture, query: &str) -> (Reply, Vec<chrono::DateTime<chrono::Utc>>) {
    let r = get(
        &f.router,
        &format!("/admin/api/audit?model=auditclock&{query}"),
        Some(&f.superuser),
    )
    .await;
    let found = rows(&r)
        .iter()
        .map(|e| utc(e["at"].as_str().expect("at")))
        .collect();
    (r, found)
}

#[tokio::test]
async fn a_window_takes_the_start_and_leaves_the_end() {
    let f = boot().await;
    let (r, found) = clock(f, "start=2026-01-10T12:00:00Z&end=2026-01-10T13:00:00Z").await;
    // Newest first: not the millisecond before the start, not exactly the end,
    // not the millisecond after it.
    assert_eq!(
        found,
        vec![
            utc("2026-01-10T12:59:59.999999Z"),
            utc("2026-01-10T12:30:00.5Z"),
            utc("2026-01-10T12:30:00Z"),
            utc("2026-01-10T12:00:00Z"),
        ],
        "{}",
        r.raw
    );
    assert_eq!(r.body["page"]["total"], 4);
}

#[tokio::test]
async fn one_bound_alone_is_open_ended() {
    let f = boot().await;
    let (_, from) = clock(f, "start=2026-01-10T12:00:00Z").await;
    assert_eq!(from.len(), 6, "everything from the start on: {from:?}");
    assert!(from.iter().all(|at| *at >= utc("2026-01-10T12:00:00Z")));

    let (_, until) = clock(f, "end=2026-01-10T13:00:00Z").await;
    assert_eq!(until.len(), 5, "everything before the end: {until:?}");
    assert!(until.iter().all(|at| *at < utc("2026-01-10T13:00:00Z")));
}

#[tokio::test]
async fn a_bound_in_another_offset_is_the_same_instant() {
    let f = boot().await;
    // 15:00+03:00 is 12:00Z and 16:00+03:00 is 13:00Z (the plus is %2B in a URL).
    let (_, found) = clock(
        f,
        "start=2026-01-10T15:00:00%2B03:00&end=2026-01-10T16:00:00%2B03:00",
    )
    .await;
    assert_eq!(found.len(), 4, "{found:?}");
    assert_eq!(found.last(), Some(&utc("2026-01-10T12:00:00Z")));
}

#[tokio::test]
async fn a_window_combines_with_the_other_filters_and_with_paging() {
    let f = boot().await;
    let (r, found) = clock(
        f,
        "start=2026-01-10T12:00:00Z&end=2026-01-10T13:00:00Z&action=delete",
    )
    .await;
    assert_eq!(found, vec![utc("2026-01-10T12:30:00.5Z")], "{}", r.raw);

    // The count and the page agree on the window: 4 events, two per page.
    let (second, found) = clock(
        f,
        "start=2026-01-10T12:00:00Z&end=2026-01-10T13:00:00Z&page_size=2&page=2",
    )
    .await;
    assert_eq!(
        second.body["page"],
        json!({ "page": 2, "page_size": 2, "total": 4, "total_pages": 2 })
    );
    assert_eq!(
        found,
        vec![utc("2026-01-10T12:30:00Z"), utc("2026-01-10T12:00:00Z")]
    );
}

#[tokio::test]
async fn a_bad_window_is_a_422_naming_the_parameter() {
    let f = boot().await;
    let refused = |query: &'static str| async move {
        let r = get(
            &f.router,
            &format!("/admin/api/audit?{query}"),
            Some(&f.superuser),
        )
        .await;
        assert_eq!(r.status.as_u16(), 422, "{query}; body: {}", r.raw);
        assert!(r.is_json(), "{query}: {}", r.raw);
        assert_eq!(r.body["error"]["code"], "validation_failed", "{query}");
        r.body["error"]["fields"].clone()
    };

    // Not an instant, and an instant with no offset (it names no moment).
    assert!(refused("start=not-a-date").await["start"].is_array());
    assert!(refused("end=2026-01-10T12:00:00").await["end"].is_array());
    // An end that is not after the start is a problem with `end`.
    let equal = refused("start=2026-01-10T12:00:00Z&end=2026-01-10T12:00:00Z").await;
    assert!(
        equal["end"].is_array() && equal.get("start").is_none(),
        "{equal}"
    );
    let reversed = refused("start=2026-01-10T13:00:00Z&end=2026-01-10T12:00:00Z").await;
    assert!(reversed["end"].is_array(), "{reversed}");
    // Both bad: both named in the one answer.
    let both = refused("start=nope&end=also-nope").await;
    assert!(both["start"].is_array() && both["end"].is_array(), "{both}");
}

#[tokio::test]
async fn permission_is_decided_before_the_window_is_validated() {
    let f = boot().await;
    // A viewer who may not read the audit trail learns nothing from how a bad
    // window is answered: 401 and 403 come first.
    let anonymous = get(&f.router, "/admin/api/audit?start=garbage", None).await;
    assert_eq!(anonymous.status.as_u16(), 401, "{}", anonymous.raw);
    let blind = get(&f.router, "/admin/api/audit?start=garbage", Some(&f.blind)).await;
    assert_eq!(blind.status.as_u16(), 403, "{}", blind.raw);
}

// ---------------------------------------------------------------------------
// `target`: what a reference to a table opens (gaps8 #68).
//
// The core audit table is not an ordinary model: it is read through the audit
// log screen. Every endpoint that names a table therefore says, per reference,
// whether it opens the model screens (`"model"`) or the audit log (`"audit"`),
// so a client links without guessing and without a dead end.
// ---------------------------------------------------------------------------

/// What a link to `table` must open, written out literally here rather than
/// derived from the code under test: the core audit table opens the audit log,
/// the admin's own trail and its own preferences are listed but have no screen,
/// everything else is a model.
fn expected_target(table: &str) -> &'static str {
    match table {
        "umbral_audit" => "audit",
        "admin_audit_log" | "admin_user_pref" => "none",
        _ => "model",
    }
}

/// Every `{ table, target }` model entry `system/plugins` lists, across plugins.
async fn plugin_model_targets(f: &Fixture) -> Vec<(String, String)> {
    let r = get(&f.router, "/admin/api/system/plugins", Some(&f.superuser)).await;
    assert_eq!(r.status.as_u16(), 200, "{}", r.raw);
    r.body["plugins"]
        .as_array()
        .expect("plugins array")
        .iter()
        .flat_map(|p| p["models"].as_array().expect("models array").iter())
        .map(|m| {
            (
                m["table"].as_str().expect("table").to_string(),
                m["target"].as_str().expect("target").to_string(),
            )
        })
        .collect()
}

#[tokio::test]
async fn the_plugin_list_sends_each_audit_trail_where_it_can_be_read() {
    let f = boot().await;
    let models = plugin_model_targets(f).await;

    for trail in ["umbral_audit", "admin_audit_log"] {
        let listed: Vec<_> = models.iter().filter(|(table, _)| table == trail).collect();
        assert_eq!(
            listed,
            vec![&(trail.to_string(), expected_target(trail).to_string())],
            "{trail} is listed once, with its own target: {models:?}"
        );
    }
    // Every other model opens the model screens: the audit and none targets are
    // the exceptions, not defaults that other tables slide into.
    for (table, target) in &models {
        assert_eq!(target, expected_target(table), "{table}");
    }
    assert!(
        models.iter().any(|(table, _)| table == "auditnote"),
        "an ordinary audited model is still listed: {models:?}"
    );
}

#[tokio::test]
async fn the_graph_sends_each_audit_trail_where_it_can_be_read() {
    let f = boot().await;
    let r = get(&f.router, "/admin/api/schema/graph", Some(&f.superuser)).await;
    assert_eq!(r.status.as_u16(), 200, "{}", r.raw);

    let nodes = r.body["nodes"].as_array().expect("nodes");
    for node in nodes {
        let table = node["table"].as_str().expect("table");
        assert_eq!(node["target"], expected_target(table), "{node}");
        // A note exactly when there is no screen: a target with no explanation is a puzzle.
        assert_eq!(
            node.get("target_note").is_some(),
            node["target"] == "none",
            "{node}"
        );
    }
    for trail in ["umbral_audit", "admin_audit_log"] {
        assert!(
            nodes.iter().any(|n| n["table"] == trail),
            "{trail} is a real table and stays on the schema screen: {}",
            r.raw
        );
    }

    // An edge says the same for each end, from the same decision.
    for edge in r.body["edges"].as_array().expect("edges") {
        for (end, target) in [("from", "from_target"), ("to", "to_target")] {
            let table = edge[end].as_str().expect("table");
            assert_eq!(edge[target], expected_target(table), "{edge}");
            assert_eq!(
                edge.get(format!("{target}_note")).is_some(),
                edge[target] == "none",
                "{edge}"
            );
        }
    }
}

/// Three endpoints, one decision: the plugin list, the schema graph and the
/// database counts describe the same set of models, and the plugin list and the
/// graph give each table the same target.
#[tokio::test]
async fn the_system_and_schema_screens_describe_the_same_models() {
    let f = boot().await;
    let mut from_plugins = plugin_model_targets(f).await;
    from_plugins.sort();

    let graph = get(&f.router, "/admin/api/schema/graph", Some(&f.superuser)).await;
    let mut from_graph: Vec<(String, String)> = graph.body["nodes"]
        .as_array()
        .expect("nodes")
        .iter()
        .map(|n| {
            (
                n["table"].as_str().expect("table").to_string(),
                n["target"].as_str().expect("target").to_string(),
            )
        })
        .collect();
    from_graph.sort();
    assert_eq!(
        from_plugins, from_graph,
        "the plugin list and the graph disagree about a table or its target"
    );

    let databases = get(&f.router, "/admin/api/system/databases", Some(&f.superuser)).await;
    let counted: u64 = databases.body["databases"]
        .as_array()
        .expect("databases")
        .iter()
        .map(|d| d["models"].as_u64().expect("model count"))
        .sum();
    assert_eq!(
        counted as usize,
        from_graph.len(),
        "the database counts must cover exactly the models the graph lists: {}",
        databases.raw
    );
}

/// The audit endpoint's own references: the audited model, the record and the
/// actor are all ordinary models, even though the events live in the audit
/// table.
#[tokio::test]
async fn an_event_points_at_models_not_at_the_audit_screen() {
    let f = boot().await;
    let r = get(&f.router, "/admin/api/audit", Some(&f.superuser)).await;
    let found = rows(&r);
    assert!(!found.is_empty(), "{}", r.raw);
    for event in found {
        assert_eq!(event["model"]["target"], "model", "{event}");
        assert_eq!(event["record"]["target"], "model", "{event}");
        if !event["actor"].is_null() {
            assert_eq!(event["actor"]["target"], "model", "{event}");
        }
    }

    let id = event_id(f, "model=auditnote&action=delete").await;
    let one = detail(f, id, &f.superuser).await;
    assert_eq!(one.status.as_u16(), 200, "{}", one.raw);
    assert_eq!(one.body["model"]["target"], "model");
    assert_eq!(one.body["record"]["target"], "model");
}

// ---------------------------------------------------------------------------
// `no_actor=true`: the events nobody was signed in for (a job, the CLI, a
// script), filtered in SQL as `actor IS NULL`.
// ---------------------------------------------------------------------------

/// The `page.total` of `GET audit?{query}` for `cookie`, asserting a 200.
async fn total(f: &Fixture, query: &str, cookie: &str) -> u64 {
    let r = get(
        &f.router,
        &format!("/admin/api/audit?{query}"),
        Some(cookie),
    )
    .await;
    assert_eq!(r.status.as_u16(), 200, "{query}; body: {}", r.raw);
    r.body["page"]["total"]
        .as_u64()
        .unwrap_or_else(|| panic!("{query}: no total in {}", r.raw))
}

#[tokio::test]
async fn no_actor_keeps_exactly_the_events_with_no_user() {
    let f = boot().await;
    let r = get(
        &f.router,
        "/admin/api/audit?no_actor=true&page_size=200",
        Some(&f.superuser),
    )
    .await;
    let found = rows(&r);
    assert!(!found.is_empty(), "{}", r.raw);
    for event in found {
        assert_eq!(event["actor"], Value::Null, "{event}");
    }

    // The two sides partition the history: every event either names a user or
    // does not, so nothing is lost and nothing is counted twice.
    let all = total(f, "", &f.superuser).await;
    let nobody = total(f, "no_actor=true", &f.superuser).await;
    let somebody = total(f, &format!("actor={}", f.superuser_id), &f.superuser).await;
    assert_eq!(somebody, 1, "the one hand-inserted event has an actor");
    assert!(nobody > 1, "most events were written with nobody signed in");
    assert_eq!(nobody + somebody, all);
}

#[tokio::test]
async fn no_actor_combines_with_the_other_filters_and_the_window() {
    let f = boot().await;
    // `auditnote` has six events, one of them with an actor.
    assert_eq!(total(f, "model=auditnote", &f.superuser).await, 6);
    assert_eq!(
        total(f, "model=auditnote&no_actor=true", &f.superuser).await,
        5
    );
    // Every `auditclock` event has no actor; a window keeps its own share.
    assert_eq!(total(f, "model=auditclock", &f.superuser).await, 7);
    assert_eq!(
        total(
            f,
            "model=auditclock&no_actor=true&start=2026-01-10T12:00:00Z&end=2026-01-10T13:00:00Z",
            &f.superuser
        )
        .await,
        4,
    );
}

#[tokio::test]
async fn no_actor_false_or_empty_is_no_restriction() {
    let f = boot().await;
    let all = total(f, "", &f.superuser).await;
    assert_eq!(total(f, "no_actor=false", &f.superuser).await, all);
    assert_eq!(total(f, "no_actor=", &f.superuser).await, all);
    // `false` does not contradict `actor`.
    assert_eq!(
        total(
            f,
            &format!("no_actor=false&actor={}", f.superuser_id),
            &f.superuser
        )
        .await,
        1
    );
}

#[tokio::test]
async fn no_actor_with_actor_is_a_422_naming_both_parameters() {
    let f = boot().await;
    let r = get(
        &f.router,
        &format!("/admin/api/audit?no_actor=true&actor={}", f.superuser_id),
        Some(&f.superuser),
    )
    .await;
    assert_eq!(r.status.as_u16(), 422, "{}", r.raw);
    assert!(r.is_json(), "{}", r.raw);
    assert_eq!(r.body["error"]["code"], "validation_failed");
    let fields = &r.body["error"]["fields"];
    assert!(
        fields["no_actor"].is_array() && fields["actor"].is_array(),
        "both parameters are named: {fields}"
    );
}

#[tokio::test]
async fn a_no_actor_value_that_is_not_a_boolean_is_a_422() {
    let f = boot().await;
    for bad in ["1", "yes", "maybe"] {
        let r = get(
            &f.router,
            &format!("/admin/api/audit?no_actor={bad}"),
            Some(&f.superuser),
        )
        .await;
        assert_eq!(r.status.as_u16(), 422, "{bad}; body: {}", r.raw);
        assert!(r.body["error"]["fields"]["no_actor"].is_array(), "{bad}");
    }
}

/// The filter narrows what a viewer may already read; it never widens it.
#[tokio::test]
async fn no_actor_never_shows_a_restricted_viewer_another_models_history() {
    let f = boot().await;
    let r = get(
        &f.router,
        "/admin/api/audit?no_actor=true&page_size=200",
        Some(&f.auditor),
    )
    .await;
    let found = rows(&r);
    assert!(!found.is_empty(), "{}", r.raw);
    for event in found {
        assert_eq!(event["model"]["table"], "auditnote", "{event}");
        assert_eq!(event["actor"], Value::Null, "{event}");
    }
    // Five of auditnote's six events have no user; the auditbox and auditclock
    // events with no user are not theirs to see.
    assert_eq!(r.body["page"]["total"], 5, "{}", r.raw);
}

#[tokio::test]
async fn no_actor_is_decided_after_permission() {
    let f = boot().await;
    let anonymous = get(&f.router, "/admin/api/audit?no_actor=maybe", None).await;
    assert_eq!(anonymous.status.as_u16(), 401, "{}", anonymous.raw);
    let blind = get(&f.router, "/admin/api/audit?no_actor=maybe", Some(&f.blind)).await;
    assert_eq!(blind.status.as_u16(), 403, "{}", blind.raw);
}

// ---------------------------------------------------------------------------
// Cross-checks for gaps8 #68: the audit trails are not models the generic admin
// serves, and the audit endpoint is how they are read.
//
// `api_trail_tables.rs` pins the refusal on every generic verb; these pin what
// must still be true around it, on the one fixture that has history to read:
// the audit endpoint keeps working for the very table the generic routes now
// refuse, and the plaintext that older releases left in `umbral_audit.changes`
// cannot reach a response by ANY path.
// ---------------------------------------------------------------------------

/// The schema says whether a model is audited, so a client offers "Open in audit log" only
/// for a model whose entries the audit log holds. `auditnote` is `#[umbral(audited)]`.
#[tokio::test]
async fn the_schema_says_whether_the_model_is_audited() {
    let f = boot().await;
    let r = get(
        &f.router,
        "/admin/api/models/auditnote/schema",
        Some(&f.superuser),
    )
    .await;
    assert_eq!(r.status.as_u16(), 200, "body: {}", r.raw);
    assert_eq!(r.body["audited"], true, "{}", r.raw);
}

#[tokio::test]
async fn the_audit_endpoint_serves_the_table_the_generic_routes_refuse() {
    let f = boot().await;
    let event = event_id(f, "model=auditnote&action=delete").await;

    for (who, cookie) in [("superuser", &f.superuser), ("auditor", &f.auditor)] {
        for table in ["umbral_audit", "admin_audit_log"] {
            for url in [
                format!("/admin/api/models/{table}"),
                format!("/admin/api/models/{table}/{event}"),
                format!("/admin/api/models/{table}/schema"),
                format!("/admin/api/models/{table}/typescript"),
                format!("/admin/api/models/{table}/{event}/history"),
            ] {
                let r = get(&f.router, &url, Some(cookie)).await;
                assert_eq!(r.status.as_u16(), 404, "{who} {url}; body: {}", r.raw);
                assert!(r.is_json(), "{who} {url}: {}", r.raw);
                assert_eq!(r.body["error"]["code"], "not_found", "{who} {url}");
            }
        }

        // The same table, through the endpoint that is meant to read it.
        let list = get(&f.router, "/admin/api/audit", Some(cookie)).await;
        assert!(!rows(&list).is_empty(), "{who}: {}", list.raw);
        let one = detail(f, event, cookie).await;
        assert_eq!(one.status.as_u16(), 200, "{who}: {}", one.raw);
        assert_eq!(one.body["action"], "delete", "{who}");
    }
}

/// The two plaintext values the hand-inserted pre-fix row carries
/// (`insert_audit_row` in `boot`). They exist in exactly one place, the
/// `changes` column of that row, so seeing either in a response means a path
/// served raw `umbral_audit` data.
const PRE_FIX_PLAINTEXT: [&str; 2] = ["legacy-old-secret", "legacy-new-secret"];

#[tokio::test]
async fn the_pre_fix_plaintext_reaches_no_response_by_any_path() {
    let f = boot().await;
    let legacy = event_id(f, &format!("actor={}", f.superuser_id)).await;

    // Every read the admin offers that could plausibly touch the audit data:
    // the JSON API (generic, schema, system and audit), and the shell page.
    let mut urls: Vec<String> = [
        "/admin/api/bootstrap",
        "/admin/api/nav",
        "/admin/api/schema/graph",
        "/admin/api/schema/views",
        "/admin/api/system/plugins",
        "/admin/api/system/migrations",
        "/admin/api/system/databases",
        "/admin/api/audit?page_size=200",
        "/admin/api/models/umbral_audit",
        "/admin/api/models/umbral_audit/schema",
        "/admin/api/models/umbral_audit/typescript",
        "/admin/api/models/admin_audit_log",
        "/admin/",
    ]
    .into_iter()
    .map(str::to_string)
    .collect();
    for table in ["umbral_audit", "admin_audit_log"] {
        urls.push(format!("/admin/api/models/{table}/{legacy}"));
        urls.push(format!("/admin/api/models/{table}/{legacy}/history"));
    }
    urls.push(format!("/admin/api/models/auditnote/{}", f.note));
    urls.push(format!("/admin/api/models/auditnote/{}/history", f.note));
    // The detail of EVERY audit event, not just the legacy one.
    let all = get(
        &f.router,
        "/admin/api/audit?page_size=200",
        Some(&f.superuser),
    )
    .await;
    for event in rows(&all) {
        urls.push(format!("/admin/api/audit/{}", event["id"]));
    }

    let mut served = 0;
    for url in &urls {
        let r = get(&f.router, url, Some(&f.superuser)).await;
        for secret in PRE_FIX_PLAINTEXT {
            assert!(
                !r.raw.contains(secret),
                "{url} ({}) returned the pre-fix plaintext `{secret}`: {}",
                r.status,
                r.raw
            );
        }
        if r.status.is_success() {
            served += 1;
        }
    }
    // The scan is not vacuous: the audit endpoint and the ordinary record pages
    // answered, so the plaintext was withheld from real responses.
    assert!(
        served > rows(&all).len(),
        "only {served} of {} requests succeeded",
        urls.len()
    );

    // The one place the legacy event is served, with the values withheld.
    let one = detail(f, legacy, &f.superuser).await;
    assert_eq!(one.status.as_u16(), 200, "{}", one.raw);
    let api_key = one.body["changes"]
        .as_array()
        .expect("changes")
        .iter()
        .find(|c| c["field"] == "api_key")
        .unwrap_or_else(|| panic!("the legacy event changed api_key: {}", one.raw));
    assert_eq!(api_key["redacted"], true, "{api_key}");
}

// ---------------------------------------------------------------------------
// An event whose after-image the writer could not read back.
// ---------------------------------------------------------------------------

fn field_names(event: &Value) -> Vec<String> {
    let mut names: Vec<String> = event["fields"]
        .as_array()
        .expect("fields")
        .iter()
        .map(|f| f.as_str().expect("field name").to_string())
        .collect();
    names.sort();
    names
}

fn change_of<'a>(detail: &'a Value, field: &str) -> &'a Value {
    detail["changes"]
        .as_array()
        .expect("changes")
        .iter()
        .find(|c| c["field"] == field)
        .unwrap_or_else(|| panic!("no change for `{field}` in {detail}"))
}

/// An event nobody tagged with a source has none to put in words: `source_label`
/// is `null` beside a `null` source, never an empty string or a guess.
#[tokio::test]
async fn an_event_with_no_source_has_no_source_label_either() {
    let f = boot().await;
    let r = get(
        &f.router,
        "/admin/api/audit?model=auditshelf&row=1",
        Some(&f.superuser),
    )
    .await;
    let events = rows(&r);
    assert!(!events.is_empty(), "{}", r.raw);
    for event in events {
        assert!(event["source"].is_null(), "{event}");
        assert!(event["source_label"].is_null(), "{event}");
        assert!(
            event
                .as_object()
                .expect("object")
                .contains_key("source_label"),
            "the key is always there: {event}"
        );
    }
    let one = detail(f, events[0]["id"].as_i64().expect("id"), &f.superuser).await;
    assert!(one.body["source"].is_null(), "{}", one.raw);
    assert!(one.body["source_label"].is_null(), "{}", one.raw);
}

#[tokio::test]
async fn an_event_with_no_after_image_says_so_and_never_claims_a_new_value() {
    let f = boot().await;
    let r = get(
        &f.router,
        "/admin/api/audit?model=auditshelf&row=1",
        Some(&f.superuser),
    )
    .await;
    let events = rows(&r);
    assert_eq!(events.len(), 2, "{}", r.raw);
    let unavailable = events
        .iter()
        .find(|e| e["after_unavailable"] == true)
        .unwrap_or_else(|| panic!("an after_unavailable event: {}", r.raw));
    let ordinary = events
        .iter()
        .find(|e| e["after_unavailable"] == false)
        .unwrap_or_else(|| panic!("an ordinary event: {}", r.raw));

    // The marker is about the event, not a column: it is no field.
    assert_eq!(field_names(unavailable), vec!["code", "label"]);
    assert_eq!(field_names(ordinary), vec!["label"]);

    // The detail: the old value, and NO new value (absent, not null), the secret
    // as ever only "changed".
    let detail = detail(f, unavailable["id"].as_i64().expect("id"), &f.superuser).await;
    assert_eq!(detail.status.as_u16(), 200, "{}", detail.raw);
    let detail = detail.body;
    assert_eq!(detail["after_unavailable"], true);
    let label = change_of(&detail, "label");
    assert_eq!(
        label,
        &json!({ "field": "label", "label": "Label", "before": "Old" }),
        "{detail}"
    );
    assert!(label.get("after").is_none(), "{label}");
    assert_eq!(
        change_of(&detail, "code"),
        &json!({ "field": "code", "label": "Code", "redacted": true })
    );
    assert!(
        !detail["changes"].to_string().contains("unavailable"),
        "the writer's placeholder is not a value: {}",
        detail["changes"]
    );

    // An ordinary event is unchanged: both values, and not flagged.
    let detail = detail_of(f, ordinary).await;
    assert_eq!(detail["after_unavailable"], false);
    assert_eq!(
        change_of(&detail, "label"),
        &json!({ "field": "label", "label": "Label", "before": "Old", "after": "New" })
    );
}

/// Every event carries the flag, so a client never has to guess from absence.
#[tokio::test]
async fn every_event_says_whether_its_after_image_is_unavailable() {
    let f = boot().await;
    let r = get(
        &f.router,
        "/admin/api/audit?page_size=200",
        Some(&f.superuser),
    )
    .await;
    for event in rows(&r) {
        assert!(event["after_unavailable"].is_boolean(), "{event}");
    }
}

async fn detail_of(f: &Fixture, event: &Value) -> Value {
    let r = detail(f, event["id"].as_i64().expect("id"), &f.superuser).await;
    assert_eq!(r.status.as_u16(), 200, "{}", r.raw);
    r.body
}

// ---- The search box (`q`): one term over models, actors and records. ----

async fn searched(f: &Fixture, q: &str, cookie: &str) -> Reply {
    let q = q.replace(' ', "%20");
    get(&f.router, &format!("/admin/api/audit?q={q}"), Some(cookie)).await
}

#[tokio::test]
async fn the_search_finds_a_model_by_its_name() {
    let f = boot().await;
    let r = searched(f, "box", &f.superuser).await;
    let models: Vec<&str> = rows(&r)
        .iter()
        .map(|e| e["model"]["table"].as_str().expect("table"))
        .collect();
    assert_eq!(models, ["auditbox"], "{}", r.raw);
}

#[tokio::test]
async fn the_search_finds_a_record_by_what_its_own_list_searches() {
    let f = boot().await;
    // The first note is titled "Renamed" now: every event about it, and only those.
    let r = searched(f, "renamed", &f.superuser).await;
    let found = rows(&r);
    assert_eq!(found.len(), 4, "{}", r.raw);
    assert!(
        found.iter().all(|e| e["model"]["table"] == "auditnote"
            && e["record"]["id"] == json!(f.note.to_string())),
        "{}",
        r.raw
    );
}

#[tokio::test]
async fn the_search_finds_an_actor_by_username() {
    let f = boot().await;
    let r = searched(f, "audit_super", &f.superuser).await;
    let found = rows(&r);
    assert_eq!(found.len(), 1, "{}", r.raw);
    assert_eq!(
        found[0]["actor"]["id"],
        json!(f.superuser_id.to_string()),
        "{}",
        r.raw
    );
}

#[tokio::test]
async fn a_search_that_matches_nothing_shows_nothing() {
    let f = boot().await;
    let r = searched(f, "zzz-nothing-has-this", &f.superuser).await;
    assert!(rows(&r).is_empty(), "{}", r.raw);
    assert_eq!(r.body["page"]["total"], 0);
}

#[tokio::test]
async fn a_secret_value_is_never_searchable() {
    let f = boot().await;
    // `api_key` holds "sk-live-AAA": a match would tell the viewer what the secret is.
    let r = searched(f, "sk-live", &f.superuser).await;
    assert!(
        rows(&r).is_empty(),
        "a secret column must not answer a search: {}",
        r.raw
    );
}

#[tokio::test]
async fn the_search_stays_inside_what_the_viewer_may_see() {
    let f = boot().await;
    // The auditor may not view `auditbox`, so its name finds nothing for them,
    let r = searched(f, "box", &f.auditor).await;
    assert!(rows(&r).is_empty(), "{}", r.raw);
    // and may not view users, so a username is not a way to learn who changed what.
    let r = searched(f, "audit_super", &f.auditor).await;
    assert!(rows(&r).is_empty(), "{}", r.raw);
    // What they may see still answers.
    let r = searched(f, "renamed", &f.auditor).await;
    assert_eq!(rows(&r).len(), 4, "{}", r.raw);
}

#[tokio::test]
async fn a_search_combines_with_the_filters() {
    let f = boot().await;
    let r = get(
        &f.router,
        "/admin/api/audit?q=renamed&action=create",
        Some(&f.superuser),
    )
    .await;
    assert_eq!(actions(&r), ["create"], "{}", r.raw);
}

#[tokio::test]
async fn an_overlong_search_is_refused_by_name() {
    let f = boot().await;
    let r = searched(f, &"x".repeat(201), &f.superuser).await;
    assert_eq!(r.status.as_u16(), 422, "{}", r.raw);
    assert!(r.body["error"]["fields"]["q"].is_array(), "{}", r.raw);
}
