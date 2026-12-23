//! Every admin write runs as the signed-in user, through the admin.
//!
//! `umbral_audit` records WHO made a change (`actor`, read from the request's
//! routing context) and WHERE it came from (`source`, read from the audit-source
//! scope). Neither is on the write itself: both are ambient. Nothing in the admin
//! used to set either, so once an admin write reaches the audit trail it would
//! say "nobody, from nowhere". The admin now scopes every request that can change
//! data (any method but GET, HEAD and OPTIONS) to the signed-in user with source
//! `admin`, in one place, so a route added later is covered by construction.
//!
//! The tests observe the ambient state from inside action handlers, which run on
//! the real write path of both the JSON API runner and the template admin, and
//! read the audit row an audited write made there. (A write through the admin's
//! own form paths records to the audit trail only once core wires them in; the
//! typed ORM inside an action does today, which is what this file relies on.)

#![allow(dead_code)]

mod api_support;

use std::sync::Mutex;

use api_support::{Browser, session_cookie, signed_in, sqlite_pool};
use axum::http::Method;
use serde::{Deserialize, Serialize};
use serde_json::json;
use tokio::sync::OnceCell;

use umbral_admin::{Action, ActionResult, AdminModel, AdminPlugin};
use umbral_auth::{AuthPlugin, AuthUser};
use umbral_sessions::SessionsPlugin;

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "scopenote", audited)]
struct ScopeNote {
    id: i64,
    #[umbral(max_length = 40)]
    title: String,
}

/// What an action saw of its ambient context: `(actor, source)`.
static SEEN: Mutex<Option<(Option<String>, Option<String>)>> = Mutex::new(None);
/// The actions share `SEEN`, so the tests take turns.
static TURN: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

struct Fixture {
    router: axum::Router,
    ada: Browser,
    ada_id: i64,
    bob: Browser,
    bob_id: i64,
    /// A session cookie for the template admin (HTML), as `ada`.
    ada_html: String,
    ada_html_id: i64,
    /// A note for an action to be run against.
    note: i64,
}

static BOOT: OnceCell<Fixture> = OnceCell::const_new();

async fn boot() -> &'static Fixture {
    BOOT.get_or_init(|| async {
        let settings = umbral::Settings::from_env().expect("settings");
        let pool = sqlite_pool("api_write_scope").await;
        let notes = AdminModel::new("scopenote").actions(vec![
            // Reports the ambient actor and source it runs under.
            Action::new("who", "Who", "user", |_| async move {
                *SEEN.lock().expect("seen") = Some((
                    umbral::db::route_context().user().map(str::to_string),
                    umbral::orm::audit::current_audit_source(),
                ));
                Ok(ActionResult::RefreshTable)
            }),
            // An audited write through the typed ORM, inside the action.
            Action::new("write", "Write", "pencil", |_| async move {
                ScopeNote::objects()
                    .create(ScopeNote {
                        id: 0,
                        title: "written by an action".to_string(),
                    })
                    .await
                    .map_err(|e| e.to_string())?;
                Ok(ActionResult::RefreshTable)
            }),
        ]);
        let app = umbral::App::builder()
            .settings(settings)
            .database("default", pool)
            .plugin(AuthPlugin::<AuthUser>::default())
            .plugin(SessionsPlugin::default().without_auto_layer())
            .plugin(AdminPlugin::default().register(notes))
            .model::<ScopeNote>()
            .build()
            .expect("App::build");
        umbral::migrate::create_tables_for_tests()
            .await
            .expect("create the test schema");
        let router = app.into_router();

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
        let ada = signed_in(&router, "scope_ada", true, false).await;
        let bob = signed_in(&router, "scope_bob", true, false).await;
        let ada_html = session_cookie("scope_ada_html", true, false).await;
        let note = sqlx::query("INSERT INTO scopenote (title) VALUES ('seed')")
            .execute(&pool)
            .await
            .expect("seed note")
            .last_insert_rowid();
        Fixture {
            ada_id: id_of("scope_ada").await,
            bob_id: id_of("scope_bob").await,
            ada_html_id: id_of("scope_ada_html").await,
            router,
            ada,
            bob,
            ada_html,
            note,
        }
    })
    .await
}

/// Run an action through the JSON API runner as `who`.
async fn run_api(who: &Browser, key: &str) {
    let f = boot().await;
    let r = who
        .send(
            &f.router,
            Method::POST,
            &format!("/admin/api/models/scopenote/actions/{key}"),
            Some(json!({ "ids": [f.note] })),
        )
        .await;
    assert_eq!(r.status.as_u16(), 200, "runner: {}", r.raw);
}

fn seen() -> (Option<String>, Option<String>) {
    SEEN.lock()
        .expect("seen")
        .clone()
        .expect("the action did not run")
}

/// The newest `create` audit row of the notes table: `(actor, source)`.
async fn newest_audit_row() -> (Option<String>, Option<String>) {
    boot().await;
    sqlx::query_as(
        "SELECT actor, source FROM umbral_audit \
         WHERE table_name = 'scopenote' AND action = 'create' ORDER BY id DESC LIMIT 1",
    )
    .fetch_one(&umbral::db::pool())
    .await
    .expect("an audit row for the note an action wrote")
}

#[tokio::test]
async fn an_api_write_runs_as_the_signed_in_user_through_the_admin() {
    let _turn = TURN.lock().await;
    let f = boot().await;

    run_api(&f.ada, "who").await;

    assert_eq!(
        seen(),
        (Some(f.ada_id.to_string()), Some("admin".to_string()))
    );
}

#[tokio::test]
async fn each_request_is_its_own_user_not_the_previous_ones() {
    let _turn = TURN.lock().await;
    let f = boot().await;

    run_api(&f.ada, "who").await;
    assert_eq!(seen().0, Some(f.ada_id.to_string()));
    run_api(&f.bob, "who").await;
    assert_eq!(seen().0, Some(f.bob_id.to_string()));
    run_api(&f.ada, "who").await;
    assert_eq!(seen().0, Some(f.ada_id.to_string()));
}

#[tokio::test]
async fn a_template_admin_write_runs_as_the_signed_in_user_through_the_admin() {
    let _turn = TURN.lock().await;
    let f = boot().await;

    let r = api_support::call(
        &f.router,
        Method::POST,
        "/admin/scopenote/actions/who",
        Some(&f.ada_html),
        &[],
        Some(json!({ "ids": [f.note] })),
    )
    .await;

    assert_eq!(r.status.as_u16(), 200, "template dispatch: {}", r.raw);
    assert_eq!(
        seen(),
        (Some(f.ada_html_id.to_string()), Some("admin".to_string()))
    );
}

#[tokio::test]
async fn an_audited_write_made_by_an_admin_action_names_who_and_where() {
    let _turn = TURN.lock().await;
    let f = boot().await;

    run_api(&f.bob, "write").await;

    assert_eq!(
        newest_audit_row().await,
        (Some(f.bob_id.to_string()), Some("admin".to_string()))
    );
}
