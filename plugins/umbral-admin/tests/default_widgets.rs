//! The default dashboard widgets ("At a glance"), against a full app and real rows.
//!
//! One app: auth, sessions, permissions, storage and the admin with its default widgets,
//! plus an `#[umbral(audited)]` model. The rows are real: users made through
//! the auth plugin, sessions made by signing in (and one expired), audit events written by
//! real saves and by hand, uploaded-file rows. Every number a widget shows is then checked
//! against what was put there, through the real router and the real session cookie.
//!
//! What is NOT here: the same app with a source missing (no audit trail, no storage) is
//! `default_widgets_bare.rs`, and a session store that cannot count is
//! `default_widgets_cookie_sessions.rs`. The model registry is process-global, so each
//! shape of app is its own test binary.
//!
//! Nothing in this file may sign a user in after `boot`: the sessions card counts them.

#![allow(dead_code)]

mod api_support;

use api_support::{Browser, Reply, grant_perm, make_user, signed_in, sqlite_pool};
use chrono::{Duration, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::OnceCell;

use umbral::orm::DynQuerySet;
use umbral::plugin::Plugin;
use umbral_admin::{AdminPlugin, Widget, WidgetDataFn, WidgetKind, WidgetPayload, defaults};
use umbral_auth::{AuthPlugin, AuthUser, auth_user};
use umbral_permissions::PermissionsPlugin;
use umbral_sessions::{Session, SessionsPlugin, create_session};
use umbral_storage::{MediaFile, StoragePlugin};

/// Audited, so the app has an audit trail.
#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "dwnote", audited)]
pub struct DwNote {
    pub id: i64,
    pub title: String,
}

struct Fixture {
    router: axum::Router,
    /// a superuser
    root: Browser,
    /// staff with no permission at all
    staff: Browser,
    /// staff who may `view` users
    viewer: Browser,
    /// staff who may read the audit trail and `dwnote`, and nothing else
    auditor: Browser,
    root_id: i64,
}

static BOOT: OnceCell<Fixture> = OnceCell::const_new();

async fn user_id(username: &str) -> i64 {
    AuthUser::objects()
        .filter(auth_user::USERNAME.eq(username.to_string()))
        .first()
        .await
        .expect("query the user")
        .unwrap_or_else(|| panic!("no user `{username}`"))
        .id
}

/// An audit row exactly as stored, at an instant of the test's choosing.
async fn audit_row(
    table: &str,
    row_pk: &str,
    action: &str,
    actor: Option<i64>,
    at: chrono::DateTime<Utc>,
) {
    let body = json!({
        "table_name": table,
        "row_pk": row_pk,
        "action": action,
        "actor": actor.map(|a| a.to_string()),
        "scope": null,
        "source": null,
        "at": at,
        "changes": "{}",
    });
    DynQuerySet::for_meta(&umbral::orm::audit::audit_meta())
        .insert_json(body.as_object().expect("object"))
        .await
        .expect("insert an audit row");
}

async fn boot() -> &'static Fixture {
    BOOT.get_or_init(|| async {
        let settings = umbral::Settings::from_env().expect("settings");
        let pool = sqlite_pool("default_widgets").await;
        let media_dir = tempfile::tempdir().expect("media dir");
        let media_path = media_dir.path().to_path_buf();
        std::mem::forget(media_dir);

        let app = umbral::App::builder()
            .settings(settings)
            .database("default", pool)
            .plugin(AuthPlugin::<AuthUser>::default())
            .plugin(SessionsPlugin::default().without_auto_layer())
            .plugin(PermissionsPlugin)
            .plugin(StoragePlugin::new().media("/media", &media_path))
            .plugin(AdminPlugin::default())
            .model::<DwNote>()
            .build()
            .expect("App::build");
        umbral::migrate::create_tables_for_tests()
            .await
            .expect("create the test schema");
        let router = app.into_router();

        // Six users, all joined today. The first four are signed in, which is what makes
        // four live sessions.
        let root = signed_in(&router, "dw_root", true, true).await;
        let staff = signed_in(&router, "dw_staff", true, false).await;
        let viewer = signed_in(&router, "dw_viewer", true, false).await;
        let auditor = signed_in(&router, "dw_auditor", true, false).await;
        make_user("dw_member_1", false, false).await;
        make_user("dw_member_2", false, false).await;
        let root_id = user_id("dw_root").await;

        // One more live session (nobody signed in to it) and one that expired a minute ago and
        // has not been swept: five live in all.
        create_session(None, Some(Duration::hours(1)))
            .await
            .expect("an anonymous session");
        Session::objects()
            .create(Session {
                id: "dw-expired".to_string(),
                user_id: None,
                data: "{}".to_string(),
                created_at: Utc::now() - Duration::hours(2),
                expires_at: Utc::now() - Duration::minutes(1),
            })
            .await
            .expect("an expired session");

        // What the viewer and the auditor may read.
        let db = umbral::db::pool();
        grant_perm(&db, user_id("dw_viewer").await, "auth", "view", "auth_user").await;
        let auditor_id = user_id("dw_auditor").await;
        grant_perm(&db, auditor_id, "app", "view", "umbral_audit").await;
        grant_perm(&db, auditor_id, "app", "view", "dwnote").await;

        // Audit events: two real creates (nobody was signed in, so no actor), then three by
        // hand, each a little older than `now` (taken first, so older than the creates too) and
        // so in a known order.
        let now = Utc::now();
        for title in ["first", "second"] {
            DwNote::objects()
                .create(DwNote {
                    id: 0,
                    title: title.to_string(),
                })
                .await
                .expect("an audited create");
        }
        audit_row("dwnote", "9", "delete", None, now - Duration::seconds(2)).await;
        audit_row(
            "auth_user",
            &root_id.to_string(),
            "update",
            Some(root_id),
            now - Duration::seconds(3),
        )
        .await;
        audit_row(
            "dwnote",
            "1",
            "update",
            Some(root_id),
            now - Duration::seconds(4),
        )
        .await;

        // Two uploaded files, one ten days old.
        for (key, days) in [("old.pdf", 10), ("new.pdf", 0)] {
            MediaFile::objects()
                .create(MediaFile {
                    id: 0,
                    key: key.to_string(),
                    filename: key.to_string(),
                    content_type: "application/pdf".to_string(),
                    size: 1,
                    uploaded_at: Utc::now() - Duration::days(days),
                    status: "ready".to_string(),
                    owner: None,
                })
                .await
                .expect("a media_file row");
        }

        Fixture {
            router,
            root,
            staff,
            viewer,
            auditor,
            root_id,
        }
    })
    .await
}

const DEFAULT_KEYS: [&str; 12] = [
    "default_models",
    "default_users",
    "default_sessions",
    "default_audit_today",
    "default_signups",
    "default_models_by_plugin",
    "default_migrations",
    "default_recent_signups",
    "default_recent_changes",
    "default_active_staff",
    "default_database",
    "default_storage_files",
];

async fn catalog(router: &axum::Router, who: &Browser) -> Value {
    let r = who.get(router, "/admin/api/dashboard/catalog").await;
    assert_eq!(r.status.as_u16(), 200, "catalog: {}", r.raw);
    r.body
}

/// The keys of the default widgets in a catalog, in order.
fn default_keys(catalog: &Value) -> Vec<String> {
    catalog
        .as_array()
        .expect("a catalog is an array")
        .iter()
        .filter_map(|e| e["key"].as_str())
        .filter(|k| k.starts_with("default_"))
        .map(str::to_string)
        .collect()
}

async fn data(fx: &Fixture, who: &Browser, key: &str) -> Reply {
    who.get(
        &fx.router,
        &format!("/admin/api/dashboard/widgets/{key}/data"),
    )
    .await
}

async fn ok(fx: &Fixture, who: &Browser, key: &str) -> Value {
    let r = data(fx, who, key).await;
    assert_eq!(r.status.as_u16(), 200, "{key}: {}", r.raw);
    r.body["payload"].clone()
}

fn ends_with(value: &Value, tail: &str) -> bool {
    value.as_str().is_some_and(|s| s.ends_with(tail))
}

// ---------------------------------------------------------------------------
// The section
// ---------------------------------------------------------------------------

#[tokio::test]
async fn the_dashboard_has_every_default_in_one_section_in_the_drawn_order() {
    let fx = boot().await;
    let all = catalog(&fx.router, &fx.root).await;

    assert_eq!(default_keys(&all), DEFAULT_KEYS);
    let entries: Vec<&Value> = all
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["key"].as_str().is_some_and(|k| k.starts_with("default_")))
        .collect();
    let kinds: Vec<&str> = entries
        .iter()
        .map(|e| e["kind"].as_str().unwrap())
        .collect();
    assert_eq!(
        kinds,
        [
            "card", "card", "card", "card", "line", "bar", "radial", "table", "feed", "card",
            "card", "card"
        ]
    );
    // Four figures (3 wide), three charts (6, 3, 3), two lists (6, 6), three facts (4, 4, 4).
    let cols: Vec<u64> = entries
        .iter()
        .map(|e| e["default_span"]["cols"].as_u64().unwrap())
        .collect();
    assert_eq!(cols, [3, 3, 3, 3, 6, 3, 3, 6, 6, 4, 4, 4]);
    for e in &entries {
        assert_eq!(e["section"]["title"], "At a glance", "{e}");
        assert_eq!(e["section"]["index"], 0, "{e}");
    }
}

#[tokio::test]
async fn a_developers_own_section_comes_after_the_defaults() {
    let fx = boot().await;
    // A second router over the same database and sessions: the admin plugin with one section
    // of its own.
    let mine = Widget::new(
        "mine",
        "Mine",
        WidgetKind::Card,
        WidgetDataFn::new(|_user| async move {
            WidgetPayload::Card(umbral_admin::CardPayload::new("1"))
        }),
    );
    let router = AdminPlugin::default()
        .dashboard_section(umbral_admin::WidgetSection::new("Mine").widget(mine))
        .routes();
    let all = catalog(&router, &fx.root).await;
    let keys: Vec<&str> = all
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["key"].as_str().unwrap())
        .collect();
    assert_eq!(keys.len(), DEFAULT_KEYS.len() + 1);
    assert_eq!(keys.first(), Some(&"default_models"));
    assert_eq!(
        keys.last(),
        Some(&"mine"),
        "the developer's section follows"
    );
}

#[tokio::test]
async fn listing_the_widgets_you_want_shows_exactly_those() {
    let fx = boot().await;
    // `// defaults::sessions(),` commented out: the list is the whole story.
    let router = AdminPlugin::default()
        .default_widgets([defaults::models(), defaults::signups()])
        .routes();
    let all = catalog(&router, &fx.root).await;
    assert_eq!(default_keys(&all), ["default_models", "default_signups"]);
    // Each is alone on its row, so each takes the whole of it.
    let cols: Vec<u64> = all
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["default_span"]["cols"].as_u64().unwrap())
        .collect();
    assert_eq!(cols, [12, 12]);
}

#[tokio::test]
async fn no_default_widgets_leaves_only_what_the_developer_registered() {
    let fx = boot().await;
    let mine = Widget::new(
        "mine",
        "Mine",
        WidgetKind::Card,
        WidgetDataFn::new(|_user| async move {
            WidgetPayload::Card(umbral_admin::CardPayload::new("1"))
        }),
    );
    let none = AdminPlugin::default()
        .no_default_widgets()
        .register_widget(mine.clone())
        .routes();
    let all = catalog(&none, &fx.root).await;
    assert!(default_keys(&all).is_empty(), "{all}");
    assert_eq!(all.as_array().unwrap().len(), 1);

    // An empty list is the same thing, and with nothing registered the catalog is empty rather
    // than carrying a heading with nothing under it.
    let empty = AdminPlugin::default().default_widgets([]).routes();
    assert_eq!(catalog(&empty, &fx.root).await, json!([]));
}

// ---------------------------------------------------------------------------
// Each widget, against what was put in the database
// ---------------------------------------------------------------------------

#[tokio::test]
async fn users_counts_the_accounts_and_its_trail_ends_on_today() {
    let fx = boot().await;
    let p = ok(fx, &fx.root, "default_users").await;
    assert_eq!(p["kind"], "card");
    assert_eq!(p["value"], "6");
    assert_eq!(p["subtitle"], "6 joined in the last 30 days");
    assert!(ends_with(&p["href"], "/models/auth_user"), "{p}");
    let trail = p["sparkline"].as_array().expect("a sparkline");
    assert_eq!(trail.len(), 14);
    assert_eq!(
        trail.last().unwrap().as_f64(),
        Some(6.0),
        "all six joined today"
    );
    assert_eq!(trail.first().unwrap().as_f64(), Some(0.0));
    // Nobody joined in the 30 days before, so there is no baseline to grow from.
    assert!(p.get("delta_percent").is_none_or(Value::is_null), "{p}");
}

#[tokio::test]
async fn signups_draws_one_point_per_day_in_the_period_as_an_area() {
    let fx = boot().await;
    let p = ok(fx, &fx.root, "default_signups").await;
    assert_eq!(p["kind"], "line");
    assert_eq!(p["area"], true);
    let points = p["series"][0]["points"].as_array().expect("points");
    assert_eq!(points.len(), 30, "the default period is 30 days");
    let total: f64 = points.iter().map(|pt| pt["y"].as_f64().unwrap()).sum();
    assert_eq!(total, 6.0);
    assert_eq!(points.last().unwrap()["y"].as_f64(), Some(6.0));
    assert_eq!(
        points.last().unwrap()["x"],
        Utc::now().format("%Y-%m-%d").to_string(),
        "the last day is today"
    );

    let week = fx
        .root
        .get(
            &fx.router,
            "/admin/api/dashboard/widgets/default_signups/data?period=7d",
        )
        .await;
    assert_eq!(week.status.as_u16(), 200, "{}", week.raw);
    assert_eq!(
        week.body["payload"]["series"][0]["points"]
            .as_array()
            .unwrap()
            .len(),
        7
    );
}

#[tokio::test]
async fn recent_signups_lists_the_newest_first_and_links_to_all_of_them() {
    let fx = boot().await;
    let p = ok(fx, &fx.root, "default_recent_signups").await;
    assert_eq!(p["kind"], "table");
    let columns: Vec<&str> = p["columns"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["key"].as_str().unwrap())
        .collect();
    assert_eq!(columns, ["username", "email", "joined"]);
    // Each column says what it holds, so the client never guesses from the value: names and
    // addresses are text, the join time is a date. Read from the served JSON, not the struct.
    let kinds: Vec<&str> = p["columns"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["kind"].as_str().expect("every column names its kind"))
        .collect();
    assert_eq!(kinds, ["text", "text", "date"]);
    let rows = p["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 6);
    assert_eq!(
        rows[0]["username"], "dw_member_2",
        "the newest account first"
    );
    assert_eq!(rows[5]["username"], "dw_root", "the oldest last");
    assert_eq!(rows[0]["email"], "dw_member_2@example.com");
    // A `date` column carries RFC 3339 on the wire, as the feed's times do: the client formats it
    // in the viewer's zone (relative, with the full date as its title). The server sends no
    // ready-made string such as "2026-12-23 13:03 UTC".
    let joined = rows[0]["joined"].as_str().unwrap();
    let parsed = chrono::DateTime::parse_from_rfc3339(joined)
        .unwrap_or_else(|e| panic!("`joined` must be RFC 3339, got {joined:?}: {e}"));
    assert!(
        (Utc::now() - parsed.with_timezone(&Utc))
            .num_minutes()
            .abs()
            < 60,
        "the newest account joined moments ago: {joined}"
    );
    assert_eq!(p["view_all_label"], "View all users");
    assert!(ends_with(&p["view_all_url"], "/models/auth_user"), "{p}");
}

#[tokio::test]
async fn staff_counts_the_active_staff_and_its_link_lists_exactly_them() {
    let fx = boot().await;
    let p = ok(fx, &fx.root, "default_active_staff").await;
    assert_eq!(p["value"], "4");
    assert_eq!(p["subtitle"], "No one signed in this week");
    let href = p["href"].as_str().expect("a link").to_string();
    assert!(
        href.ends_with("/models/auth_user?filter_is_staff%5B%5D=true"),
        "{href}"
    );

    // The link goes somewhere real: the user list the SPA opens, asked the way it asks, holds
    // the four staff and nobody else.
    let list = fx
        .root
        .get(
            &fx.router,
            "/admin/api/models/auth_user?filter_is_staff[]=true",
        )
        .await;
    assert_eq!(list.status.as_u16(), 200, "{}", list.raw);
    assert_eq!(list.body["page"]["total"], 4, "{}", list.raw);
}

#[tokio::test]
async fn sessions_counts_the_live_ones_and_not_the_expired_one() {
    let fx = boot().await;
    let p = ok(fx, &fx.root, "default_sessions").await;
    assert_eq!(
        p["value"], "5",
        "four signed in, one anonymous, one expired: {p}"
    );
    assert_eq!(p["subtitle"], "Active sessions");
    assert!(p.get("state").is_none_or(Value::is_null), "{p}");
    assert!(ends_with(&p["href"], "/models/session"), "{p}");
}

#[tokio::test]
async fn audit_today_counts_the_events_and_says_how_it_compares_with_yesterday() {
    let fx = boot().await;
    let p = ok(fx, &fx.root, "default_audit_today").await;
    // Two real creates and three by hand.
    assert_eq!(p["value"], "5");
    assert_eq!(p["subtitle"], "5 more than yesterday");
    let week = p["sparkline"].as_array().unwrap();
    assert_eq!(week.len(), 7);
    assert_eq!(week.last().unwrap().as_f64(), Some(5.0));
    assert_eq!(week.first().unwrap().as_f64(), Some(0.0));
    assert!(ends_with(&p["href"], "/system/audit"), "{p}");
}

#[tokio::test]
async fn the_audit_widgets_only_count_what_the_viewer_may_see_into() {
    let fx = boot().await;
    // The auditor may read the audit trail and `dwnote`, not users: the one event about a user is
    // not theirs to count or to list.
    let card = ok(fx, &fx.auditor, "default_audit_today").await;
    assert_eq!(card["value"], "4");
    let feed = ok(fx, &fx.auditor, "default_recent_changes").await;
    let objects: Vec<&str> = feed["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["object"].as_str().unwrap())
        .collect();
    assert_eq!(objects.len(), 4, "{objects:?}");
    assert!(
        objects.iter().all(|o| o.starts_with("dwnote ")),
        "every event the auditor sees is about a note, never the user: {objects:?}"
    );
}

#[tokio::test]
async fn recent_changes_names_who_acted_and_links_only_what_still_exists() {
    let fx = boot().await;
    let p = ok(fx, &fx.root, "default_recent_changes").await;
    assert_eq!(p["kind"], "feed");
    let items = p["items"].as_array().unwrap();
    assert_eq!(items.len(), 5);

    // Newest first: the two real creates (no one was signed in, so the actor is empty), then
    // the delete, the update of a user and the update of a note.
    // A record is named the way the audit log names it (its own label: here the note's title), not
    // by its number.
    assert_eq!(items[0]["verb"], "created");
    assert_eq!(items[0]["object"], "dwnote second");
    assert_eq!(items[0]["actor"], "");
    assert!(
        ends_with(&items[0]["object_link"], "/models/dwnote/2"),
        "{}",
        items[0]
    );
    assert_eq!(items[1]["object"], "dwnote first");

    // A deleted record has no row left to read a label from, so it keeps its number.
    assert_eq!(items[2]["verb"], "deleted");
    assert_eq!(items[2]["object"], "dwnote #9");
    assert!(
        items[2]["object_link"].is_null(),
        "a deleted record has nowhere to link: {}",
        items[2]
    );

    assert_eq!(items[3]["verb"], "updated");
    assert_eq!(
        items[3]["actor"], "dw_root",
        "an id becomes the person's name"
    );
    let user_object = items[3]["object"].as_str().unwrap();
    assert!(
        user_object.starts_with("auth_user ") && !user_object.contains('#'),
        "a user is named by its label, not `auth_user #{}`: {user_object:?}",
        fx.root_id
    );
    assert!(ends_with(&items[4]["object_link"], "/models/dwnote/1"));

    assert_eq!(p["view_all_label"], "Open audit log");
    assert!(ends_with(&p["view_all_url"], "/system/audit"), "{p}");
}

#[tokio::test]
async fn migrations_reads_as_a_gauge_with_a_status_line_and_a_link_for_a_superuser() {
    let fx = boot().await;
    let p = ok(fx, &fx.root, "default_migrations").await;
    assert_eq!(p["kind"], "radial");
    // The ring says what it measures; the count is the sentence under it.
    assert_eq!(p["tracks"][0]["label"], "Applied", "{p}");
    // This app has no migrations, so there is no count to give; the unit test of the gauge pins the
    // `N of M applied` wording for every state that has one.
    assert_eq!(p["tracks"][0]["value"], 0.0, "{p}");
    assert_eq!(p["status"]["tone"], "ok", "{p}");
    assert_eq!(p["status"]["text"], "Nothing to apply", "{p}");
    assert_eq!(p["view_all_label"], "Open databases");
    assert!(ends_with(&p["view_all_url"], "/system/databases"), "{p}");
}

#[tokio::test]
async fn database_names_the_backend_and_its_version() {
    let fx = boot().await;
    let p = ok(fx, &fx.root, "default_database").await;
    assert!(p["value"].as_str().unwrap().starts_with("SQLite 3."), "{p}");
    assert_eq!(p["subtitle"], "The default database");
    assert!(ends_with(&p["href"], "/system/databases"), "{p}");
}

#[tokio::test]
async fn stored_files_counts_the_rows_and_the_ones_added_this_week() {
    let fx = boot().await;
    let p = ok(fx, &fx.root, "default_storage_files").await;
    assert_eq!(p["value"], "2");
    assert_eq!(p["subtitle"], "1 added this week");
    assert!(ends_with(&p["href"], "/models/media_file"), "{p}");
}

#[tokio::test]
async fn models_counts_what_the_viewer_can_open_and_the_plugin_bars_end_on_the_app() {
    let fx = boot().await;
    let card = ok(fx, &fx.root, "default_models").await;
    let count: u32 = card["value"]
        .as_str()
        .unwrap()
        .replace(',', "")
        .parse()
        .unwrap();
    assert!(
        count >= 6,
        "auth, sessions, permissions, storage and the app have models: {card}"
    );
    assert!(
        card["subtitle"].as_str().unwrap().starts_with("Across "),
        "{card}"
    );
    assert!(ends_with(&card["href"], "/system/schema"), "{card}");

    let bars = ok(fx, &fx.root, "default_models_by_plugin").await;
    assert_eq!(bars["kind"], "bar");
    assert_eq!(bars["horizontal"], true);
    let points = bars["series"][0]["points"].as_array().unwrap();
    let last = points.last().unwrap();
    assert_eq!(
        last["x"], "App",
        "the app's own models come last, under the plugin's title"
    );
    // Each bar is named by what its plugin says it is called ("Auth", "Sessions"), not by the
    // key it is registered under ("auth", "sessions").
    for point in points {
        let name = point["x"].as_str().unwrap();
        assert!(
            name.chars().next().is_some_and(char::is_uppercase),
            "a bar is labelled by its plugin's title, not its key: {name:?} in {bars}"
        );
    }
    assert_eq!(
        last["y"].as_f64(),
        Some(1.0),
        "DwNote is the app's only model"
    );
    assert_eq!(bars["view_all_label"], "Open plugins");
    assert!(
        ends_with(&bars["view_all_url"], "/system/plugins"),
        "{bars}"
    );

    // Staff with no permission can open no model, so they count none.
    let none = ok(fx, &fx.staff, "default_models").await;
    assert_eq!(none["value"], "0");
    assert_eq!(none["subtitle"], "Nothing registered yet");
}

// ---------------------------------------------------------------------------
// Who may see what
// ---------------------------------------------------------------------------

#[tokio::test]
async fn staff_with_no_permission_see_only_what_reads_no_model_of_theirs() {
    let fx = boot().await;
    let all = catalog(&fx.router, &fx.staff).await;
    assert_eq!(
        default_keys(&all),
        ["default_models", "default_models_by_plugin"],
        "no view on users, sessions, audit or files, and the database and migrations are a \
         superuser's"
    );
    for key in [
        "default_users",
        "default_database",
        "default_migrations",
        "default_sessions",
    ] {
        let r = data(fx, &fx.staff, key).await;
        assert_eq!(r.status.as_u16(), 403, "{key}: {}", r.raw);
    }
}

#[tokio::test]
async fn a_link_to_a_superuser_screen_is_absent_for_staff_not_empty() {
    let fx = boot().await;
    let bars = ok(fx, &fx.staff, "default_models_by_plugin").await;
    assert!(bars.get("view_all_url").is_none(), "{bars}");
    assert!(bars.get("view_all_label").is_none(), "{bars}");
}

#[tokio::test]
async fn viewing_users_unlocks_the_user_widgets_and_nothing_else() {
    let fx = boot().await;
    let all = catalog(&fx.router, &fx.viewer).await;
    assert_eq!(
        default_keys(&all),
        [
            "default_models",
            "default_users",
            "default_signups",
            "default_models_by_plugin",
            "default_recent_signups",
            "default_active_staff"
        ]
    );
}

#[tokio::test]
async fn the_audit_trail_permission_unlocks_the_audit_widgets() {
    let fx = boot().await;
    let all = catalog(&fx.router, &fx.auditor).await;
    assert_eq!(
        default_keys(&all),
        [
            "default_models",
            "default_audit_today",
            "default_models_by_plugin",
            "default_recent_changes"
        ]
    );
}

#[tokio::test]
async fn a_superuser_sees_all_twelve() {
    let fx = boot().await;
    let all = catalog(&fx.router, &fx.root).await;
    assert_eq!(default_keys(&all), DEFAULT_KEYS);
}
