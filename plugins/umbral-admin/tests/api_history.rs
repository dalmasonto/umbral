//! `GET <admin base>/api/models/{table}/{id}/history`: one record's trail.
//!
//! The admin records every write it makes (`create`, `update`, `delete`, and
//! `action:<key>`) into its own audit table. This endpoint reads that trail for
//! one record, newest first and paged, so the record sheet can show "what
//! happened to this".
//!
//! The rule it enforces is the template admin's History page's: whoever may
//! `view` the model may read its records' history, nothing more, and an actor is
//! named only to a viewer who may view users (otherwise the entry carries the
//! actor's id and no name). The history of a record that has since been deleted
//! still reads, because that is exactly when someone wants it. The audit tables
//! themselves are never reachable through this route.

#![allow(dead_code)]

mod api_support;

use api_support::{Browser, Reply, get, grant_perm, signed_in, sqlite_pool};
use axum::http::Method;
use chrono::{TimeZone, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::OnceCell;

use umbral_admin::AdminPlugin;
use umbral_admin::models::AdminAuditLog;
use umbral_auth::{AuthPlugin, AuthUser};
use umbral_permissions::PermissionsPlugin;
use umbral_sessions::SessionsPlugin;

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "histnote", display = "Note")]
struct HistNote {
    id: i64,
    #[umbral(max_length = 40)]
    title: String,
    #[umbral(max_length = 20)]
    payment_status: Option<String>,
}

struct Fixture {
    router: axum::Router,
    root: Browser,
    /// `app.view_histnote` only
    viewer: Browser,
    /// `app.view_histnote` and `auth.view_auth_user`
    peer: Browser,
    /// staff, no grants
    blind: Browser,
    root_id: i64,
    /// A note created and edited twice through the API.
    edited: i64,
    /// A note created and then deleted through the API.
    gone: i64,
    /// Five entries written straight into the trail, oldest first, for paging.
    seeded: &'static str,
    /// A note written through the API in the ways a sentence has to tell apart.
    sentenced: i64,
    /// Entries in the shapes older versions wrote, for a record id only the trail knows.
    legacy: &'static str,
}

static BOOT: OnceCell<Fixture> = OnceCell::const_new();

async fn boot() -> &'static Fixture {
    BOOT.get_or_init(|| async {
        let settings = umbral::Settings::from_env().expect("settings");
        let pool = sqlite_pool("api_history").await;
        let app = umbral::App::builder()
            .settings(settings)
            .database("default", pool)
            .plugin(AuthPlugin::<AuthUser>::default())
            .plugin(SessionsPlugin::default().without_auto_layer())
            .plugin(PermissionsPlugin)
            .plugin(AdminPlugin::default())
            .model::<HistNote>()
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

        let root = signed_in(&router, "hist_root", true, true).await;
        let viewer = signed_in(&router, "hist_viewer", true, false).await;
        let peer = signed_in(&router, "hist_peer", true, false).await;
        let blind = signed_in(&router, "hist_blind", true, false).await;

        let pool = umbral::db::pool();
        let id_of = |name: &'static str| {
            let pool = pool.clone();
            async move {
                sqlx::query_scalar::<_, i64>("SELECT id FROM auth_user WHERE username = ?")
                    .bind(name)
                    .fetch_one(&pool)
                    .await
                    .expect("user id")
            }
        };
        let root_id = id_of("hist_root").await;
        grant_perm(&pool, id_of("hist_viewer").await, "app", "view", "histnote").await;
        let peer_id = id_of("hist_peer").await;
        grant_perm(&pool, peer_id, "app", "view", "histnote").await;
        grant_perm(&pool, peer_id, "auth", "view", "auth_user").await;

        // Real writes through the API, so the trail holds what the API writes.
        let send = |method: Method, uri: String, body: Value| {
            let (root, router) = (&root, &router);
            async move { root.send(router, method, &uri, Some(body)).await }
        };
        let created = send(
            Method::POST,
            "/admin/api/models/histnote".into(),
            json!({ "title": "v1" }),
        )
        .await;
        assert_eq!(created.status.as_u16(), 201, "create: {}", created.raw);
        let edited = created.body["record"]["id"].as_i64().expect("id");
        for title in ["v2", "v3"] {
            let r = send(
                Method::PATCH,
                format!("/admin/api/models/histnote/{edited}"),
                json!({ "title": title }),
            )
            .await;
            assert_eq!(r.status.as_u16(), 200, "update: {}", r.raw);
        }
        let doomed = send(
            Method::POST,
            "/admin/api/models/histnote".into(),
            json!({ "title": "doomed" }),
        )
        .await;
        let gone = doomed.body["record"]["id"].as_i64().expect("id");
        let removed = send(
            Method::DELETE,
            format!("/admin/api/models/histnote/{gone}"),
            Value::Null,
        )
        .await;
        assert_eq!(removed.status.as_u16(), 204, "delete: {}", removed.raw);

        // Five entries for a record id that only the trail knows, with fixed
        // timestamps so the order is a fact, not a race.
        for day in 1..=5u32 {
            AdminAuditLog::objects()
                .save(AdminAuditLog {
                    id: 0,
                    actor_user_id: root_id,
                    action: "update".to_string(),
                    model: "histnote".to_string(),
                    object_id: Some("seeded".to_string()),
                    diff_summary: format!("change {day}"),
                    created_at: Utc.with_ymd_and_hms(2026, 1, day, 12, 0, 0).unwrap(),
                })
                .await
                .expect("seed trail entry");
        }

        // One note, written in the ways a History sentence has to tell apart: one field, two
        // fields, and a save that changes nothing.
        let made = send(
            Method::POST,
            "/admin/api/models/histnote".into(),
            json!({ "title": "first" }),
        )
        .await;
        let sentenced = made.body["record"]["id"].as_i64().expect("id");
        for body in [
            json!({ "title": "second" }),
            json!({ "title": "third", "payment_status": "paid" }),
            json!({ "title": "third" }),
        ] {
            let r = send(
                Method::PATCH,
                format!("/admin/api/models/histnote/{sentenced}"),
                body,
            )
            .await;
            assert_eq!(r.status.as_u16(), 200, "update: {}", r.raw);
        }

        // The shapes older versions wrote, one a day, for a record only the trail knows.
        for (day, action, text) in [
            (1u32, "create", "created Note #9 (via api)"),
            (
                2,
                "update",
                "updated Note #9 (via api; inlines ccomment +1 ~0 -0; password changed)",
            ),
            (
                3,
                "action:publish",
                "ran action `publish` on histnote [\"9\"] (via api)",
            ),
            (
                4,
                "action:publish",
                "action `publish` on histnote failed: connection refused to 10.0.0.5:5432",
            ),
            (5, "delete", "deleted Note #9 (via api)"),
        ] {
            AdminAuditLog::objects()
                .save(AdminAuditLog {
                    id: 0,
                    actor_user_id: root_id,
                    action: action.to_string(),
                    model: "histnote".to_string(),
                    object_id: Some("legacy".to_string()),
                    diff_summary: text.to_string(),
                    created_at: Utc.with_ymd_and_hms(2026, 2, day, 12, 0, 0).unwrap(),
                })
                .await
                .expect("seed legacy trail entry");
        }

        Fixture {
            router,
            root,
            viewer,
            peer,
            blind,
            root_id,
            edited,
            gone,
            seeded: "seeded",
            sentenced,
            legacy: "legacy",
        }
    })
    .await
}

async fn history(who: &Browser, id: impl std::fmt::Display, query: &str) -> Reply {
    let f = boot().await;
    who.get(
        &f.router,
        &format!("/admin/api/models/histnote/{id}/history{query}"),
    )
    .await
}

fn actions(r: &Reply) -> Vec<&str> {
    r.body["entries"]
        .as_array()
        .unwrap_or_else(|| panic!("no entries in {}", r.raw))
        .iter()
        .map(|e| e["action"].as_str().expect("action"))
        .collect()
}

fn summaries(r: &Reply) -> Vec<&str> {
    r.body["entries"]
        .as_array()
        .unwrap_or_else(|| panic!("no entries in {}", r.raw))
        .iter()
        .map(|e| e["summary"].as_str().expect("summary"))
        .collect()
}

/// The day (`2026-01-05`) of each entry, in the order they come back.
fn days(r: &Reply) -> Vec<&str> {
    r.body["entries"]
        .as_array()
        .unwrap_or_else(|| panic!("no entries in {}", r.raw))
        .iter()
        .map(|e| &e["at"].as_str().expect("at")[..10])
        .collect()
}

// ---------------------------------------------------------------------------
// What it returns
// ---------------------------------------------------------------------------

#[tokio::test]
async fn a_records_history_is_what_the_api_wrote_newest_first() {
    let f = boot().await;

    let r = history(&f.root, f.edited, "").await;

    assert_eq!(r.status.as_u16(), 200, "body: {}", r.raw);
    assert!(r.is_json(), "{}", r.raw);
    assert_eq!(r.body["table"], "histnote", "{}", r.raw);
    assert_eq!(r.body["id"], f.edited.to_string(), "{}", r.raw);
    assert_eq!(actions(&r), ["update", "update", "create"], "{}", r.raw);
    let newest = &r.body["entries"][0];
    assert!(newest["id"].is_number(), "{newest}");
    assert!(
        newest["summary"].as_str().is_some_and(|s| !s.is_empty()),
        "{newest}"
    );
    assert!(
        newest["at"]
            .as_str()
            .is_some_and(|at| chrono::DateTime::parse_from_rfc3339(at).is_ok()),
        "`at` is an RFC 3339 instant: {newest}"
    );
    assert_eq!(
        r.body["page"],
        json!({ "page": 1, "page_size": 25, "total": 3, "total_pages": 1 }),
        "{}",
        r.raw
    );
}

#[tokio::test]
async fn an_entry_names_its_actor_as_a_record_link() {
    let f = boot().await;

    let r = history(&f.root, f.edited, "").await;

    assert_eq!(
        r.body["entries"][0]["actor"],
        json!({ "id": f.root_id, "table": "auth_user", "label": "hist_root" }),
        "{}",
        r.raw
    );
}

#[tokio::test]
async fn another_records_history_is_not_mixed_in() {
    let f = boot().await;

    let r = history(&f.root, f.gone, "").await;

    // The deleted note's own trail: it was created, then deleted. The edited
    // note's entries are not in it.
    assert_eq!(actions(&r), ["delete", "create"], "{}", r.raw);
}

#[tokio::test]
async fn the_history_of_a_deleted_record_still_reads() {
    let f = boot().await;

    // The row is gone...
    let detail = f
        .root
        .get(&f.router, &format!("/admin/api/models/histnote/{}", f.gone))
        .await;
    assert_eq!(detail.status.as_u16(), 404, "{}", detail.raw);
    // ...and its history is not.
    let r = history(&f.root, f.gone, "").await;
    assert_eq!(r.status.as_u16(), 200, "{}", r.raw);
    assert_eq!(actions(&r)[0], "delete");
}

#[tokio::test]
async fn a_record_nobody_ever_wrote_to_has_an_empty_history_not_an_error() {
    let f = boot().await;

    let r = history(&f.root, 987_654, "").await;

    assert_eq!(r.status.as_u16(), 200, "{}", r.raw);
    assert!(actions(&r).is_empty());
    assert_eq!(r.body["page"]["total"], 0, "{}", r.raw);
    assert_eq!(r.body["page"]["total_pages"], 1, "{}", r.raw);
}

// ---------------------------------------------------------------------------
// What an entry says (HS1)
// ---------------------------------------------------------------------------

/// The record's own sheet says what happened to THIS record, in the words of the list
/// beside it: no table notation, no id, no "(via api)".
#[tokio::test]
async fn an_entry_reads_as_what_happened_to_this_record() {
    let f = boot().await;

    let r = history(&f.root, f.sentenced, "").await;

    assert_eq!(r.status.as_u16(), 200, "{}", r.raw);
    assert_eq!(
        summaries(&r),
        [
            // A save that names a field with the value it already has changes nothing.
            "saved this note with no changes",
            // Each field by its label, in lower case, in the order the model declares them.
            "changed title and payment status",
            "changed title",
            "created this note",
        ],
        "{}",
        r.raw
    );
}

#[tokio::test]
async fn a_delete_reads_as_deleting_this_record() {
    let f = boot().await;

    let r = history(&f.root, f.gone, "").await;

    assert_eq!(
        summaries(&r),
        ["deleted this note", "created this note"],
        "{}",
        r.raw
    );
}

/// A plugin outside the admin that showed `diff_summary` gets the sentence from one call, the same
/// one History uses, for an entry written now and for one an older version wrote.
#[tokio::test]
async fn the_public_composer_gives_the_sentence_history_shows_for_a_new_entry_and_an_old_one() {
    let f = boot().await;

    for (id, expect_new) in [
        (f.sentenced.to_string(), true),
        (f.legacy.to_string(), false),
    ] {
        let shown = history(&f.root, &id, "").await;
        let sentences = summaries(&shown);
        let entries = umbral_admin::models::audit_for_object("histnote", &id, 20)
            .await
            .expect("audit lookup");
        let composed: Vec<String> = entries.iter().map(|e| e.description("Note")).collect();
        assert_eq!(composed, sentences, "{id}: {}", shown.raw);
        // The stored text of a new entry is JSON, which is why a plugin needs the call.
        let stored = &entries[0].diff_summary;
        assert_eq!(stored.starts_with('{'), expect_new, "{id}: {stored}");
    }
    // A new entry, in words.
    let entries = umbral_admin::models::audit_for_object("histnote", &f.sentenced.to_string(), 20)
        .await
        .expect("audit lookup");
    assert_eq!(
        entries
            .iter()
            .map(|e| e.description("Note"))
            .collect::<Vec<_>>(),
        [
            "saved this note with no changes",
            "changed title and payment status",
            "changed title",
            "created this note",
        ]
    );
}

/// Entries already in a database were written by older versions with a sentence that names the
/// table, the id and "(via api)", and a failed action with the cause. They read in the same
/// words, and nothing of the old text reaches the client.
#[tokio::test]
async fn an_entry_an_older_version_wrote_reads_the_same_and_leaks_nothing() {
    let f = boot().await;

    let r = history(&f.root, f.legacy, "").await;

    assert_eq!(
        summaries(&r),
        [
            "deleted this note",
            "tried to run Publish, but it failed",
            "ran Publish",
            "changed this note",
            "created this note",
        ],
        "{}",
        r.raw
    );
    for leaked in [
        "via api",
        "#9",
        "inlines",
        "ccomment",
        "connection refused",
        "10.0.0.5",
        "password",
    ] {
        assert!(
            !r.raw.contains(leaked),
            "`{leaked}` reached the client: {}",
            r.raw
        );
    }
}

// ---------------------------------------------------------------------------
// Paging
// ---------------------------------------------------------------------------

#[tokio::test]
async fn the_history_is_paged_newest_first() {
    let f = boot().await;

    let first = history(&f.root, f.seeded, "?page_size=2").await;
    assert_eq!(days(&first), ["2026-01-05", "2026-01-04"], "{}", first.raw);
    assert_eq!(
        first.body["page"],
        json!({ "page": 1, "page_size": 2, "total": 5, "total_pages": 3 }),
        "{}",
        first.raw
    );

    let last = history(&f.root, f.seeded, "?page_size=2&page=3").await;
    assert_eq!(days(&last), ["2026-01-01"], "{}", last.raw);

    // A page past the end is the last page, as in the list.
    let beyond = history(&f.root, f.seeded, "?page_size=2&page=99").await;
    assert_eq!(days(&beyond), ["2026-01-01"], "{}", beyond.raw);
    assert_eq!(beyond.body["page"]["page"], 3, "{}", beyond.raw);
}

#[tokio::test]
async fn the_page_size_is_clamped() {
    let f = boot().await;

    let r = history(&f.root, f.seeded, "?page_size=100000").await;

    assert_eq!(r.body["page"]["page_size"], 100, "{}", r.raw);
    assert_eq!(actions(&r).len(), 5);
}

// ---------------------------------------------------------------------------
// Who may read it, and what an actor looks like to them
// ---------------------------------------------------------------------------

#[tokio::test]
async fn a_viewer_of_the_model_reads_it_without_the_actors_name() {
    let f = boot().await;

    let r = history(&f.viewer, f.edited, "").await;

    assert_eq!(r.status.as_u16(), 200, "{}", r.raw);
    assert_eq!(actions(&r), ["update", "update", "create"], "{}", r.raw);
    // The viewer may not view users, so the entry says who by id and no more.
    assert_eq!(
        r.body["entries"][0]["actor"],
        json!({ "id": f.root_id, "table": "auth_user", "label": null }),
        "{}",
        r.raw
    );
}

#[tokio::test]
async fn a_viewer_who_may_view_users_sees_the_actors_name() {
    let f = boot().await;

    let r = history(&f.peer, f.edited, "").await;

    assert_eq!(
        r.body["entries"][0]["actor"]["label"], "hist_root",
        "{}",
        r.raw
    );
}

#[tokio::test]
async fn without_view_on_the_model_there_is_no_history() {
    let f = boot().await;

    let r = history(&f.blind, f.edited, "").await;

    assert_eq!(r.status.as_u16(), 403, "{}", r.raw);
    assert_eq!(r.body["error"]["code"], "forbidden", "{}", r.raw);
    assert!(r.body.get("entries").is_none(), "{}", r.raw);
}

#[tokio::test]
async fn anonymous_unknown_and_audit_tables_are_the_usual_errors() {
    let f = boot().await;

    let anonymous = get(
        &f.router,
        &format!("/admin/api/models/histnote/{}/history", f.edited),
        None,
    )
    .await;
    assert_eq!(anonymous.status.as_u16(), 401, "{}", anonymous.raw);

    let unknown = f
        .root
        .get(&f.router, "/admin/api/models/nosuch/1/history")
        .await;
    assert_eq!(unknown.status.as_u16(), 404, "{}", unknown.raw);
    assert_eq!(unknown.body["error"]["code"], "not_found");

    // The audit tables are not models, so they have no history of their own.
    for table in ["umbral_audit", "admin_audit_log"] {
        let r = f
            .root
            .get(&f.router, &format!("/admin/api/models/{table}/1/history"))
            .await;
        assert_eq!(r.status.as_u16(), 404, "{table}: {}", r.raw);
        assert_eq!(r.body["error"]["code"], "not_found", "{table}");
    }
}
