//! Multi-value list filters: `filter_<field>[]=`, repeated `filter_<field>=`,
//! and the comma list that older callers send.
//!
//! A value list used to be one comma-joined string, so a key that itself
//! contains a comma (a `String` primary key like `east,01`) could not be named
//! in a filter, and a filter on such a key silently matched the wrong rows. The
//! canonical spelling is now `filter_<field>[]=<value>`, repeated for several
//! values: every value is taken verbatim and never split. A plain parameter that
//! appears twice or more is verbatim as well. Only a single plain
//! `filter_<field>=a,b` keeps meaning "a or b", for existing callers.
//!
//! The same holds where a filter reaches the query another way: an action run
//! against `all_matching` sends its filters as JSON arrays, which must arrive as
//! lists and never be joined with commas on the way.
//!
//! The foreign-key column is the interesting one (it is what the relation
//! filter in the single-page admin sends), on both an integer-keyed and a
//! `String`-keyed target.

#![allow(dead_code)]

mod api_support;

use std::sync::Mutex;

use api_support::{Browser, Reply, get, session_cookie, signed_in, sqlite_pool};
use axum::http::Method;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::OnceCell;

use umbral::orm::ForeignKey;
use umbral_admin::{Action, ActionResult, AdminModel, AdminPlugin};
use umbral_auth::{AuthPlugin, AuthUser};
use umbral_sessions::SessionsPlugin;

/// Integer-keyed target.
#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "fltclub")]
struct FltClub {
    id: i64,
    name: String,
}

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "fltfan")]
struct FltFan {
    id: i64,
    name: String,
    club: ForeignKey<FltClub>,
    #[umbral(secret)]
    note: String,
}

/// Nothing in it is text, so nothing in it can be searched.
#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "flttally")]
struct FltTally {
    id: i64,
    count: i64,
}

/// Rows that exist only to be deleted by the one test that dares to.
#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "fltscratch")]
struct FltScratch {
    id: i64,
    label: String,
}

/// `String`-keyed target whose keys may contain a comma.
#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "fltteam")]
struct FltTeam {
    #[umbral(primary_key, string, max_length = 40)]
    slug: String,
    label: String,
}

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "fltplayer")]
struct FltPlayer {
    id: i64,
    name: String,
    team: ForeignKey<FltTeam>,
}

/// The ids the `touch` action was last run on.
static TOUCHED: Mutex<Vec<String>> = Mutex::new(Vec::new());
/// The two runner tests share `TOUCHED`, so they take turns.
static RUNNER: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

struct Fixture {
    router: axum::Router,
    staff: Browser,
    cookie: String,
}

static BOOT: OnceCell<Fixture> = OnceCell::const_new();

async fn boot() -> &'static Fixture {
    BOOT.get_or_init(|| async {
        let settings = umbral::Settings::from_env().expect("settings");
        let pool = sqlite_pool("api_list_filters").await;
        let players = AdminModel::new("fltplayer").actions(vec![Action::new(
            "touch",
            "Touch",
            "zap",
            |inv| async move {
                *TOUCHED.lock().expect("touched") = inv.ids.clone();
                Ok(ActionResult::RefreshTable)
            },
        )]);
        let app = umbral::App::builder()
            .settings(settings)
            .database("default", pool)
            .plugin(AuthPlugin::<AuthUser>::default())
            .plugin(SessionsPlugin::default().without_auto_layer())
            .plugin(AdminPlugin::default().register(players))
            .model::<FltClub>()
            .model::<FltFan>()
            .model::<FltTeam>()
            .model::<FltPlayer>()
            .model::<FltScratch>()
            .model::<FltTally>()
            .build()
            .expect("App::build");
        umbral::migrate::create_tables_for_tests()
            .await
            .expect("create the test schema");
        let router = app.into_router();

        let pool = umbral::db::pool();
        // Clubs 1..=3; fans f1 (1), f2 (2), f3 (3), f4 (1).
        for name in ["Reds", "Blues", "Greens"] {
            sqlx::query("INSERT INTO fltclub (name) VALUES (?)")
                .bind(name)
                .execute(&pool)
                .await
                .expect("seed club");
        }
        for (name, club) in [("f1", 1), ("f2", 2), ("f3", 3), ("f4", 1)] {
            sqlx::query("INSERT INTO fltfan (name, club, note) VALUES (?, ?, 'private')")
                .bind(name)
                .bind(club)
                .execute(&pool)
                .await
                .expect("seed fan");
        }
        // Teams "east,01" (a comma in the key), "west", "north"; players p1 (east),
        // p2 (west), p3 (north), p4 (east).
        for slug in ["east,01", "west", "north"] {
            sqlx::query("INSERT INTO fltteam (slug, label) VALUES (?, ?)")
                .bind(slug)
                .bind(slug)
                .execute(&pool)
                .await
                .expect("seed team");
        }
        for (name, team) in [
            ("p1", "east,01"),
            ("p2", "west"),
            ("p3", "north"),
            ("p4", "east,01"),
        ] {
            sqlx::query("INSERT INTO fltplayer (name, team) VALUES (?, ?)")
                .bind(name)
                .bind(team)
                .execute(&pool)
                .await
                .expect("seed player");
        }

        let staff = signed_in(&router, "flt_staff", true, false).await;
        let cookie = session_cookie("flt_cookie", true, false).await;
        Fixture {
            router,
            staff,
            cookie,
        }
    })
    .await
}

/// The names of the rows a list returns, in the order returned (the list is
/// ordered by primary key by default).
async fn names(table: &str, query: &str) -> Vec<String> {
    let f = boot().await;
    let r: Reply = get(
        &f.router,
        &format!("/admin/api/models/{table}?page_size=50&sort=name&order=asc&{query}"),
        Some(&f.cookie),
    )
    .await;
    assert_eq!(r.status.as_u16(), 200, "`{query}`; body: {}", r.raw);
    let rows = r.body["rows"]
        .as_array()
        .unwrap_or_else(|| panic!("no rows in {}", r.raw));
    // The pager's total is counted by the same query as the rows, so a filter
    // that reached the rows but not the count would show here.
    assert_eq!(
        r.body["page"]["total"],
        rows.len(),
        "`{query}`: the total must match the rows: {}",
        r.raw
    );
    rows.iter()
        .map(|row| row["name"].as_str().expect("row name").to_string())
        .collect()
}

// ---------------------------------------------------------------------------
// An integer-keyed foreign key
// ---------------------------------------------------------------------------

#[tokio::test]
async fn an_integer_foreign_key_takes_one_id_or_a_comma_list() {
    assert_eq!(names("fltfan", "filter_club=3").await, ["f3"]);
    assert_eq!(names("fltfan", "filter_club=1,2").await, ["f1", "f2", "f4"]);
}

#[tokio::test]
async fn an_integer_foreign_key_takes_repeated_brackets() {
    assert_eq!(
        names("fltfan", "filter_club%5B%5D=1&filter_club%5B%5D=3").await,
        ["f1", "f3", "f4"]
    );
}

// ---------------------------------------------------------------------------
// A String-keyed foreign key whose key contains a comma
// ---------------------------------------------------------------------------

#[tokio::test]
async fn one_key_that_contains_a_comma_is_named_exactly_with_the_bracket_form() {
    assert_eq!(
        names("fltplayer", "filter_team%5B%5D=east%2C01").await,
        ["p1", "p4"],
        "a comma inside a bracketed value is part of the key"
    );
}

#[tokio::test]
async fn two_keys_one_with_a_comma_via_brackets_or_repeated_plain_parameters() {
    assert_eq!(
        names(
            "fltplayer",
            "filter_team%5B%5D=east%2C01&filter_team%5B%5D=west"
        )
        .await,
        ["p1", "p2", "p4"]
    );
    assert_eq!(
        names("fltplayer", "filter_team=east%2C01&filter_team=west").await,
        ["p1", "p2", "p4"],
        "a plain parameter that appears twice is verbatim as well"
    );
}

#[tokio::test]
async fn a_single_plain_value_with_a_comma_is_still_a_comma_list() {
    // The spelling existing callers send: "west or north".
    assert_eq!(
        names("fltplayer", "filter_team=west,north").await,
        ["p2", "p3"]
    );
}

#[tokio::test]
async fn a_bracketed_value_is_never_split() {
    // "west,north" is not a team, so nothing matches: it was not read as two.
    assert!(
        names("fltplayer", "filter_team%5B%5D=west%2Cnorth")
            .await
            .is_empty()
    );
}

// ---------------------------------------------------------------------------
// `all_matching` in the action runner
// ---------------------------------------------------------------------------

async fn touch(filters: Value) -> Reply {
    let f = boot().await;
    f.staff
        .send(
            &f.router,
            Method::POST,
            "/admin/api/models/fltplayer/actions/touch",
            Some(json!({ "all_matching": { "filters": filters } })),
        )
        .await
}

fn touched() -> Vec<String> {
    let mut ids = TOUCHED.lock().expect("touched").clone();
    ids.sort();
    ids
}

#[tokio::test]
async fn all_matching_receives_a_filter_array_as_a_list_not_a_comma_join() {
    let _turn = RUNNER.lock().await;
    // Players are numbered 1..=4 in the order seeded: p1, p4 are on "east,01".
    let one = touch(json!({ "team": ["east,01"] })).await;
    assert_eq!(one.status.as_u16(), 200, "body: {}", one.raw);
    assert_eq!(one.body["matched"], 2, "{}", one.raw);
    assert_eq!(touched(), ["1", "4"]);

    let two = touch(json!({ "team": ["east,01", "west"] })).await;
    assert_eq!(two.body["matched"], 3, "{}", two.raw);
    assert_eq!(touched(), ["1", "2", "4"]);
}

#[tokio::test]
async fn all_matching_still_reads_a_single_string_as_a_comma_list() {
    let _turn = RUNNER.lock().await;
    let r = touch(json!({ "team": "west,north" })).await;

    assert_eq!(r.status.as_u16(), 200, "body: {}", r.raw);
    assert_eq!(r.body["matched"], 2, "{}", r.raw);
    assert_eq!(touched(), ["2", "3"]);
}

// ---------------------------------------------------------------------------
// A filter the server does not accept is refused, never dropped
// ---------------------------------------------------------------------------
//
// A dropped filter widens the selection. An `all_matching` action resolved
// through the list's filters would then act on EVERY row (a bulk delete empties
// the table) while the screen still showed a chip for the filter that was
// ignored. So an unknown field, and a column the admin may not expose, are a 422
// naming the parameter, with one and the same message so a secret column cannot
// be told apart from a missing one.

async fn list_raw(query: &str) -> Reply {
    let f = boot().await;
    get(
        &f.router,
        &format!("/admin/api/models/fltfan?{query}"),
        Some(&f.cookie),
    )
    .await
}

#[tokio::test]
async fn the_list_refuses_an_unknown_filter_field() {
    let r = list_raw("filter_nosuch%5B%5D=1").await;

    assert_eq!(r.status.as_u16(), 422, "body: {}", r.raw);
    assert_eq!(r.body["error"]["code"], "validation_failed", "{}", r.raw);
    assert_eq!(
        r.body["error"]["fields"]["filter_nosuch"],
        json!(["Unknown field."]),
        "{}",
        r.raw
    );
    assert!(r.body.get("rows").is_none(), "no rows: {}", r.raw);
}

#[tokio::test]
async fn a_secret_column_is_refused_in_the_same_words_as_an_unknown_one() {
    let secret = list_raw("filter_note%5B%5D=private").await;
    let unknown = list_raw("filter_nosuch%5B%5D=private").await;

    assert_eq!(secret.status.as_u16(), 422, "body: {}", secret.raw);
    assert_eq!(
        secret.body["error"]["fields"]["filter_note"],
        unknown.body["error"]["fields"]["filter_nosuch"],
        "a secret column must not be distinguishable from a missing one"
    );
}

#[tokio::test]
async fn one_unknown_filter_refuses_the_request_even_beside_a_valid_one() {
    let r = list_raw("filter_club%5B%5D=1&filter_nosuch%5B%5D=1").await;

    assert_eq!(r.status.as_u16(), 422, "body: {}", r.raw);
}

#[tokio::test]
async fn an_unknown_filter_in_all_matching_runs_nothing() {
    let _turn = RUNNER.lock().await;
    *TOUCHED.lock().expect("touched") = vec!["untouched".to_string()];

    let r = touch(json!({ "nosuch": ["x"] })).await;

    assert_eq!(r.status.as_u16(), 422, "body: {}", r.raw);
    assert_eq!(
        r.body["error"]["fields"]["all_matching.filters.nosuch"],
        json!(["Unknown field."]),
        "{}",
        r.raw
    );
    assert_eq!(touched(), ["untouched"], "the handler must not have run");
}

#[tokio::test]
async fn a_bulk_delete_with_an_unknown_filter_deletes_nothing() {
    let f = boot().await;
    for label in ["a", "b", "c"] {
        sqlx::query("INSERT INTO fltscratch (label) VALUES (?)")
            .bind(label)
            .execute(&umbral::db::pool())
            .await
            .expect("seed scratch");
    }

    let r = f
        .staff
        .send(
            &f.router,
            Method::POST,
            "/admin/api/models/fltscratch/actions/delete",
            Some(json!({ "all_matching": { "filters": { "nosuch": ["x"] } } })),
        )
        .await;

    assert_eq!(r.status.as_u16(), 422, "body: {}", r.raw);
    let left: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM fltscratch")
        .fetch_one(&umbral::db::pool())
        .await
        .expect("count");
    assert_eq!(left, 3, "a dropped filter would have deleted every row");
}

// ---------------------------------------------------------------------------
// A search that cannot find anything is refused, and the model says so up front
// ---------------------------------------------------------------------------

#[tokio::test]
async fn a_model_with_nothing_searchable_says_so_and_refuses_a_search() {
    let f = boot().await;

    let plain = get(&f.router, "/admin/api/models/flttally", Some(&f.cookie)).await;
    assert_eq!(plain.status.as_u16(), 200, "body: {}", plain.raw);
    assert_eq!(plain.body["searchable"], false, "{}", plain.raw);

    let schema = get(
        &f.router,
        "/admin/api/models/flttally/schema",
        Some(&f.cookie),
    )
    .await;
    assert_eq!(schema.body["searchable"], false, "{}", schema.raw);

    let searched = get(
        &f.router,
        "/admin/api/models/flttally?search=x",
        Some(&f.cookie),
    )
    .await;
    assert_eq!(searched.status.as_u16(), 422, "body: {}", searched.raw);
    assert_eq!(
        searched.body["error"]["fields"]["search"],
        json!(["This list cannot be searched."]),
        "{}",
        searched.raw
    );
}

#[tokio::test]
async fn a_searchable_model_says_so() {
    let f = boot().await;

    let r = get(&f.router, "/admin/api/models/fltfan", Some(&f.cookie)).await;

    assert_eq!(r.body["searchable"], true, "{}", r.raw);
}

#[tokio::test]
async fn all_matching_refuses_a_search_on_a_model_with_nothing_searchable() {
    let f = boot().await;
    sqlx::query("INSERT INTO flttally (count) VALUES (1), (2)")
        .execute(&umbral::db::pool())
        .await
        .expect("seed tally");

    let r = f
        .staff
        .send(
            &f.router,
            Method::POST,
            "/admin/api/models/flttally/actions/delete",
            Some(json!({ "all_matching": { "search": "x" } })),
        )
        .await;

    assert_eq!(r.status.as_u16(), 422, "body: {}", r.raw);
    assert_eq!(
        r.body["error"]["fields"]["all_matching.search"],
        json!(["This list cannot be searched."]),
        "{}",
        r.raw
    );
    let left: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM flttally")
        .fetch_one(&umbral::db::pool())
        .await
        .expect("count");
    assert!(left >= 2, "nothing was deleted");
}
