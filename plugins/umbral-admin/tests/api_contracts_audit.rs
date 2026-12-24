//! Contract fixtures for the audit, system, schema, search and custom-view endpoints: the real
//! answers the single-page admin's Audit log, System and Schema screens depend
//! on, written to `ui/src/__contracts__/` next to the Data API's own and compared
//! on every run. See `api_contracts.rs` for what a fixture is and why it exists;
//! this file adds the endpoints that need a different app (one with audited
//! models and a migrations tree).
//!
//! One fixed app on a fresh database, driven in ONE fixed order, so every id in
//! an answer is the same every run. The audit history is built the way a real one
//! is: two writes through the admin's real path (a create and an update, so the
//! actor is a signed-in person and the source is `admin`), one typed write with
//! nobody signed in (no actor), and three events written by hand in shapes the
//! writer documents but this test cannot force: an event whose after-image could
//! not be read back, an event holding plaintext a secret column used to record,
//! and a privacy erasure.
//!
//! `UPDATE_CONTRACTS=1 cargo test -p umbral-admin --test api_contracts_audit`
//! rewrites the fixtures after a deliberate change to the wire.
//!
//! Two parts of `system/databases` are not stable across machines and are set to
//! fixed placeholders before the answer is recorded: the server's version (it is
//! the bundled SQLite's) and the pool's size and idle counts (they depend on how
//! many connections the test happened to open). Their SHAPE is the contract.

#![allow(dead_code)]

mod api_support;

use api_support::{Browser, Contracts, Reply, signed_in, sqlite_pool};
use axum::http::Method;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use umbral::orm::{DynQuerySet, ForeignKey, M2M, OneToOne};
use umbral_admin::{
    AdminModel, AdminPlugin, AdminView, CardPayload, Widget, WidgetDataFn, WidgetKind,
    WidgetPayload, WidgetSection,
};
use umbral_auth::{AuthPlugin, AuthUser};
use umbral_permissions::PermissionsPlugin;
use umbral_sessions::SessionsPlugin;

/// Audited, with a secret column.
#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "ctnote", audited)]
struct CtNote {
    id: i64,
    #[umbral(max_length = 40)]
    title: String,
    #[umbral(secret)]
    token: Option<String>,
}

/// Audited; its history is written by hand (see the module documentation).
#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "ctshelf", audited)]
struct CtShelf {
    id: i64,
    label: String,
    #[umbral(secret)]
    code: Option<String>,
}

/// A String-keyed target.
#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "ctauthor")]
struct CtAuthor {
    #[umbral(primary_key)]
    slug: String,
    name: String,
}

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "cttag")]
struct CtTag {
    id: i64,
    name: String,
}

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "ctvault")]
struct CtVault {
    id: i64,
    note: String,
}

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "ctpost")]
struct CtPost {
    id: i64,
    title: String,
    #[umbral(secret)]
    api_key: String,
    author: ForeignKey<CtAuthor>,
    vault: Option<ForeignKey<CtVault>>,
    #[sqlx(skip)]
    #[umbral(m2m = "cttag")]
    tags: M2M<CtTag>,
}

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "ctprofile")]
struct CtProfile {
    id: i64,
    author: OneToOne<CtAuthor>,
}

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "ctauthorstats", view = "SELECT slug, name FROM ctauthor")]
struct CtAuthorStats {
    #[umbral(primary_key)]
    slug: String,
    name: String,
}

/// A card widget for the custom view's fixtures; what it shows does not matter.
fn sales_widget(key: &'static str, title: &str) -> Widget {
    Widget::new(
        key,
        title,
        WidgetKind::Card,
        WidgetDataFn::new(|_user| async move { WidgetPayload::Card(CardPayload::new("1")) }),
    )
}

/// Insert one audit row exactly as stored, bypassing the framework's writer.
async fn insert_audit_row(table: &str, row_pk: i64, at: &str, action: &str, changes: Value) -> i64 {
    let meta = umbral::orm::audit::audit_meta();
    let body = json!({
        "table_name": table,
        "row_pk": row_pk.to_string(),
        "action": action,
        "actor": null,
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

/// `system/databases` with what varies between machines set to placeholders.
fn steady_databases(reply: &Reply) -> Reply {
    let mut body = reply.body.clone();
    for db in body["databases"].as_array_mut().expect("databases") {
        db["version"] = json!("<server version>");
        db["pool"] = json!({ "size": 1, "idle": 1, "max": 5 });
    }
    Reply {
        status: reply.status,
        headers: reply.headers.clone(),
        raw: reply.raw.clone(),
        body,
    }
}

/// The id of the first event in a list answer that `matches`. Found by what the
/// event IS, not by its position, so the order the list happens to come in (real
/// writes are stamped now, the hand-written ones in January) cannot misname one.
fn find_event(list: &Reply, what: &str, matches: impl Fn(&Value) -> bool) -> i64 {
    list.body["rows"]
        .as_array()
        .expect("rows")
        .iter()
        .find(|e| matches(e))
        .and_then(|e| e["id"].as_i64())
        .unwrap_or_else(|| panic!("no {what} in {}", list.raw))
}

fn names_field(event: &Value, field: &str) -> bool {
    event["fields"]
        .as_array()
        .is_some_and(|fields| fields.iter().any(|f| f == field))
}

#[tokio::test]
async fn the_audit_system_and_schema_fixtures_match_the_api() {
    let settings = umbral::Settings::from_env().expect("settings");
    let pool = sqlite_pool("api_contracts_audit").await;
    let app = umbral::App::builder()
        .settings(settings)
        .database("default", pool)
        .plugin(AuthPlugin::<AuthUser>::default())
        .plugin(SessionsPlugin::default().without_auto_layer())
        .plugin(PermissionsPlugin)
        .plugin(
            AdminPlugin::default()
                .register_for("app", AdminModel::new("ctnote").label("Notes"))
                .view(
                    AdminView::new("reports/sales", "Sales report")
                        .with_subtitle("Revenue and orders")
                        .with_icon("bar-chart")
                        .with_group("Reports")
                        .section(
                            WidgetSection::new("This month")
                                .subtitle("Revenue")
                                .widget(sales_widget("ct_revenue", "Revenue"))
                                .widget(sales_widget("ct_orders", "Orders")),
                        )
                        .section(
                            WidgetSection::new("Elsewhere")
                                .widget(sales_widget("ct_refunds", "Refunds")),
                        ),
                )
                // Hidden, so it is not one of the sidebar's views (the System
                // fixtures list those); gated, so a viewer without the permission
                // gets the 403 fixture.
                .view(
                    AdminView::new("ops/locked", "Locked page")
                        .with_permission("app.view_ctlocked")
                        .hide()
                        .section(
                            WidgetSection::new("Ops").widget(sales_widget("ct_locked", "Locked")),
                        ),
                ),
        )
        .model::<CtNote>()
        .model::<CtShelf>()
        .model::<CtAuthor>()
        .model::<CtTag>()
        .model::<CtVault>()
        .model::<CtPost>()
        .model::<CtProfile>()
        .model::<CtAuthorStats>()
        .build()
        .expect("App::build");

    // A real migrations tree, applied by the engine, in a directory that becomes
    // the working directory (where the migration report looks), with one
    // migration left pending and one tracking row of a plugin no longer installed.
    let root = tempfile::tempdir().expect("tempdir");
    let root_path = root.path().to_path_buf();
    std::mem::forget(root);
    let migrations = root_path.join(umbral::migrate::MIGRATIONS_DIR);
    umbral::migrate::make_in(&migrations)
        .await
        .expect("make migrations");
    umbral::migrate::run_in(&migrations)
        .await
        .expect("run migrations");
    umbral::migrate::make_empty_in(&migrations, "app")
        .await
        .expect("make empty migration");
    umbral::migrate::record_applied("retired_plugin", "0001_initial", "deadbeef")
        .await
        .expect("record orphan");
    std::env::set_current_dir(&root_path).expect("enter the migrations root");
    umbral_permissions::seed_standard_permissions_for_tests()
        .await
        .expect("seed standard permissions");
    let router = app.into_router();

    // Users are created in a fixed order, so their ids are the same every run.
    let root: Browser = signed_in(&router, "contract_root", true, true).await;
    let staff: Browser = signed_in(&router, "contract_staff", true, false).await;

    let mut c = Contracts::new();

    // ---- A history built the way a real one is ----------------------------
    let created = root
        .send(
            &router,
            Method::POST,
            "/admin/api/models/ctnote",
            Some(json!({ "title": "Launch" })),
        )
        .await;
    assert_eq!(created.status.as_u16(), 201, "{}", created.raw);
    let note = created.body["record"]["id"].as_i64().expect("note id");
    let updated = root
        .send(
            &router,
            Method::PATCH,
            &format!("/admin/api/models/ctnote/{note}"),
            Some(json!({ "title": "Launch day" })),
        )
        .await;
    assert_eq!(updated.status.as_u16(), 200, "{}", updated.raw);
    // A write with nobody signed in: no actor.
    CtNote::objects()
        .create(CtNote {
            id: 0,
            title: "Background".to_string(),
            token: Some("t-background".to_string()),
        })
        .await
        .expect("typed audited write");
    // The shapes this test cannot force the writer into.
    insert_audit_row(
        "ctshelf",
        1,
        "2026-01-11T09:00:00Z",
        "update",
        json!({
            "_after_unavailable": true,
            "label": { "from": "Old", "to": "unavailable" },
            "code": "changed",
        }),
    )
    .await;
    insert_audit_row(
        "ctnote",
        note,
        "2026-01-11T10:00:00Z",
        "update",
        json!({
            "token": { "from": "legacy-old-secret", "to": "legacy-new-secret" },
            "title": { "from": "Old", "to": "New" },
        }),
    )
    .await;
    insert_audit_row(
        "ctnote",
        99,
        "2026-01-11T11:00:00Z",
        "update",
        json!({ "_erased": true }),
    )
    .await;

    // ---- An audited model says so --------------------------------------------
    // The schema carries `audited`, so a client offers "Open in audit log" for this model
    // and for no other (the other schema fixtures record `audited: false`).
    let uri = "/admin/api/models/ctnote/schema";
    let schema = root.get(&router, uri).await;
    c.record("schema.audited_model", &format!("GET {uri}"), 200, &schema);

    // ---- The Audit log -----------------------------------------------------
    let uri = "/admin/api/audit?page_size=50";
    let list = root.get(&router, uri).await;
    c.record("audit.list", &format!("GET {uri}"), 200, &list);

    let uri = "/admin/api/audit?model=ctnote&no_actor=true";
    c.record(
        "audit.no_actor",
        &format!("GET {uri}"),
        200,
        &root.get(&router, uri).await,
    );

    // Each event is picked by what it is.
    let events: [(&str, &str, i64); 6] = [
        (
            "audit.detail",
            "the admin's update of a note",
            find_event(&list, "the admin's update", |e| {
                e["model"]["table"] == "ctnote" && e["action"] == "update" && !e["actor"].is_null()
            }),
        ),
        (
            "audit.detail_created",
            "the admin's create of a note",
            find_event(&list, "the admin's create", |e| {
                e["model"]["table"] == "ctnote" && e["action"] == "create" && !e["actor"].is_null()
            }),
        ),
        (
            "audit.detail_unattributed",
            "a write with nobody signed in",
            find_event(&list, "the typed create", |e| {
                e["model"]["table"] == "ctnote" && e["action"] == "create" && e["actor"].is_null()
            }),
        ),
        (
            "audit.detail_after_unavailable",
            "an event whose after-image was not read back",
            find_event(&list, "the after_unavailable event", |e| {
                e["after_unavailable"] == true
            }),
        ),
        (
            "audit.detail_withheld",
            "an event holding plaintext a secret column used to record",
            find_event(&list, "the legacy event", |e| {
                e["model"]["table"] == "ctnote"
                    && e["action"] == "update"
                    && e["erased"] == false
                    && names_field(e, "token")
            }),
        ),
        (
            "audit.detail_erased",
            "a privacy erasure",
            find_event(&list, "the erased event", |e| e["erased"] == true),
        ),
    ];
    for (name, _what, id) in events {
        let uri = format!("/admin/api/audit/{id}");
        c.record(
            name,
            &format!("GET {uri}"),
            200,
            &root.get(&router, &uri).await,
        );
    }

    let uri = "/admin/api/audit/999999";
    c.record(
        "audit.not_found",
        &format!("GET {uri}"),
        404,
        &root.get(&router, uri).await,
    );
    // Every problem at once: a time with no offset, and `actor` beside `no_actor`.
    let uri = "/admin/api/audit?start=2026-01-10T12:00:00&actor=1&no_actor=true";
    c.record(
        "audit.refused",
        &format!("GET {uri}"),
        422,
        &root.get(&router, uri).await,
    );
    let uri = "/admin/api/audit";
    c.record(
        "audit.forbidden",
        &format!("GET {uri}"),
        403,
        &staff.get(&router, uri).await,
    );

    // ---- System (superuser only) -------------------------------------------
    for (name, path) in [
        ("system.plugins", "/admin/api/system/plugins"),
        ("system.migrations", "/admin/api/system/migrations"),
    ] {
        c.record(
            name,
            &format!("GET {path}"),
            200,
            &root.get(&router, path).await,
        );
    }
    let path = "/admin/api/system/databases";
    c.record(
        "system.databases",
        &format!("GET {path}"),
        200,
        &steady_databases(&root.get(&router, path).await),
    );
    let path = "/admin/api/system/plugins";
    c.record(
        "system.forbidden",
        &format!("GET {path}"),
        403,
        &staff.get(&router, path).await,
    );

    // ---- Schema ------------------------------------------------------------
    for (name, path) in [
        ("schema.graph", "/admin/api/schema/graph"),
        ("schema.views", "/admin/api/schema/views"),
        ("typescript.ctpost", "/admin/api/models/ctpost/typescript"),
        ("schema.model_ctpost", "/admin/api/schema/models/ctpost"),
    ] {
        c.record(
            name,
            &format!("GET {path}"),
            200,
            &root.get(&router, path).await,
        );
    }

    // ---- Search (the palette and the Search page) ---------------------------
    for (name, uri) in [
        ("search.results", "/admin/api/search?q=launch"),
        ("search.too_short", "/admin/api/search?q=a"),
    ] {
        c.record(
            name,
            &format!("GET {uri}"),
            200,
            &root.get(&router, uri).await,
        );
    }

    // ---- Custom views (the single-page admin draws these with the dashboard grid) --
    let uri = "/admin/api/views/reports/sales";
    c.record(
        "views.sales",
        &format!("GET {uri}"),
        200,
        &root.get(&router, uri).await,
    );
    let uri = "/admin/api/views/ops/locked";
    c.record(
        "views.forbidden",
        &format!("GET {uri}"),
        403,
        &staff.get(&router, uri).await,
    );
    let uri = "/admin/api/views/no/such/view";
    c.record(
        "views.not_found",
        &format!("GET {uri}"),
        404,
        &root.get(&router, uri).await,
    );

    c.finish();
}
