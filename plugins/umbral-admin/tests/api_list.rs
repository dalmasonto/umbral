//! `GET <admin base>/api/models/{table}` — the changelist as JSON.
//!
//! One call returns everything the data table renders, so the client makes no
//! follow-up requests: the columns (with types and sortability), the page of
//! rows as TYPED JSON (numbers stay numbers, booleans stay booleans), the
//! filter facets, the pager, and which row actions each row offers.
//!
//! It is a stateless read. Unlike the template changelist it never redirects
//! to a saved view and never writes the viewer's preferences; the query string
//! is the whole request. Parameters match the template admin's parser:
//! `search` (or `q`), `filter_<field>=a,b`, `sort`, `order=asc|desc`, `page`,
//! `page_size` (clamped to 1..=200).

mod api_support;

use api_support::{Reply, get, session_cookie, sqlite_pool};
use serde::{Deserialize, Serialize};
use tokio::sync::OnceCell;

use umbral::orm::ForeignKey;
use umbral_admin::{Action, ActionResult, AdminModel, AdminPlugin};
use umbral_auth::{AuthPlugin, AuthUser};
use umbral_sessions::SessionsPlugin;

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "lstauthor")]
struct LstAuthor {
    id: i64,
    name: String,
}

#[derive(Debug, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "lstpost")]
struct LstPost {
    id: i64,
    title: String,
    kind: String,
    views: i64,
    published: bool,
    author: Option<ForeignKey<LstAuthor>>,
    #[umbral(secret)]
    api_token: String,
}

struct Fixture {
    router: axum::Router,
    staff: String,
    plain: String,
    bob_id: i64,
}

static BOOT: OnceCell<Fixture> = OnceCell::const_new();

/// Five posts, newest-views first = e, d, c, b, a:
///
/// | title | kind | views | published | author |
/// |---|---|---|---|---|
/// | alpha | news | 10 | true  | Ada |
/// | beta  | blog | 20 | false | Ada |
/// | gamma | news | 30 | true  | Bob |
/// | delta | blog | 40 | false | (none) |
/// | eps   | news | 50 | true  | (none) |
async fn boot() -> &'static Fixture {
    BOOT.get_or_init(|| async {
        let settings = umbral::Settings::from_env().expect("settings");
        let pool = sqlite_pool("api_list").await;
        let post_admin = AdminModel::new("lstpost")
            .list_display(&["title", "kind", "views", "published", "author"])
            .list_filter(&["kind", "published"])
            // `api_token` is listed on purpose: a secret column must be
            // silently excluded from search, never become an oracle.
            .search_fields(&["title", "api_token"])
            .ordering(&["-views"])
            .list_per_page(2)
            .actions(vec![
                Action::delete_selected(),
                Action::new("archive", "Archive", "archive", |_inv| async {
                    Ok(ActionResult::RefreshTable)
                }),
            ]);
        let app = umbral::App::builder()
            .settings(settings)
            .database("default", pool)
            .plugin(AuthPlugin::<AuthUser>::default())
            .plugin(SessionsPlugin::default().without_auto_layer())
            .plugin(AdminPlugin::default().register_for("app", post_admin))
            .model::<LstAuthor>()
            .model::<LstPost>()
            .build()
            .expect("App::build");
        umbral::migrate::create_tables_for_tests()
            .await
            .expect("create the test schema");

        let pool = umbral::db::pool();
        let mut author_ids = Vec::new();
        for name in ["Ada", "Bob"] {
            let res = sqlx::query("INSERT INTO lstauthor (name) VALUES (?)")
                .bind(name)
                .execute(&pool)
                .await
                .expect("insert author");
            author_ids.push(res.last_insert_rowid());
        }
        let (ada, bob) = (author_ids[0], author_ids[1]);
        let posts: [(&str, &str, i64, bool, Option<i64>); 5] = [
            ("alpha", "news", 10, true, Some(ada)),
            ("beta", "blog", 20, false, Some(ada)),
            ("gamma", "news", 30, true, Some(bob)),
            ("delta", "blog", 40, false, None),
            ("eps", "news", 50, true, None),
        ];
        for (title, kind, views, published, author) in posts {
            sqlx::query(
                "INSERT INTO lstpost (title, kind, views, published, author, api_token) \
                 VALUES (?, ?, ?, ?, ?, 'TOPSECRET')",
            )
            .bind(title)
            .bind(kind)
            .bind(views)
            .bind(published)
            .bind(author)
            .execute(&pool)
            .await
            .expect("insert post");
        }

        let staff = session_cookie("lst_staff", true, false).await;
        let plain = session_cookie("lst_plain", false, false).await;
        Fixture {
            router: app.into_router(),
            staff,
            plain,
            bob_id: bob,
        }
    })
    .await
}

/// GET `/admin/api/models/lstpost{query}` as staff; asserts 200 + JSON first so
/// a wrong status fails with the status and raw body, not an indexing panic.
async fn list(query: &str) -> Reply {
    let f = boot().await;
    let r = get(
        &f.router,
        &format!("/admin/api/models/lstpost{query}"),
        Some(&f.staff),
    )
    .await;
    assert_eq!(
        r.status.as_u16(),
        200,
        "list status for `{query}`; body: {}",
        r.raw
    );
    assert!(r.is_json(), "list must be JSON; body: {}", r.raw);
    r
}

fn rows(r: &Reply) -> &Vec<serde_json::Value> {
    r.body["rows"]
        .as_array()
        .unwrap_or_else(|| panic!("no `rows` array: {}", r.raw))
}

fn titles(r: &Reply) -> Vec<&str> {
    rows(r)
        .iter()
        .map(|row| row["title"].as_str().expect("row title"))
        .collect()
}

#[tokio::test]
async fn list_without_a_session_is_a_json_401() {
    let f = boot().await;

    let r = get(&f.router, "/admin/api/models/lstpost", None).await;

    assert_eq!(r.status.as_u16(), 401, "body: {}", r.raw);
    assert!(r.is_json());
    assert_eq!(r.body["error"]["code"], "unauthenticated");
}

#[tokio::test]
async fn list_for_a_non_staff_user_is_a_json_403() {
    let f = boot().await;

    let r = get(&f.router, "/admin/api/models/lstpost", Some(&f.plain)).await;

    assert_eq!(r.status.as_u16(), 403, "body: {}", r.raw);
    assert!(r.is_json());
    assert_eq!(r.body["error"]["code"], "forbidden");
}

#[tokio::test]
async fn list_for_an_unknown_model_is_a_json_404() {
    let f = boot().await;

    let r = get(&f.router, "/admin/api/models/no_such_model", Some(&f.staff)).await;

    assert_eq!(r.status.as_u16(), 404, "body: {}", r.raw);
    assert!(r.is_json());
    assert_eq!(r.body["error"]["code"], "not_found");
}

#[tokio::test]
async fn list_returns_columns_typed_rows_and_the_pager_for_the_default_view() {
    let r = list("").await;

    // Columns follow the AdminModel's list_display, in order.
    let cols = r.body["columns"].as_array().expect("columns array");
    let keys: Vec<&str> = cols
        .iter()
        .map(|c| c["key"].as_str().expect("key"))
        .collect();
    assert_eq!(keys, vec!["title", "kind", "views", "published", "author"]);
    assert_eq!(cols[0]["label"], "Title");
    assert_eq!(cols[0]["type"], "text");
    assert_eq!(cols[0]["sortable"], true);
    assert_eq!(cols[2]["type"], "bigint");
    assert_eq!(cols[3]["type"], "boolean");
    assert_eq!(cols[4]["type"], "fk");

    // The configured ordering (-views) and per-page (2) apply.
    assert_eq!(titles(&r), vec!["eps", "delta"]);
    assert_eq!(
        r.body["page"],
        serde_json::json!({ "page": 1, "page_size": 2, "total": 5, "total_pages": 3 })
    );

    // Rows are TYPED JSON, always carry the primary key, and never a secret.
    let first = &rows(&r)[0];
    assert!(first["id"].as_i64().is_some(), "numeric pk: {first}");
    assert_eq!(first["views"], 50, "a number stays a number");
    assert_eq!(first["published"], true, "a boolean stays a boolean");
    assert!(
        first.get("api_token").is_none(),
        "a secret column is never returned: {first}"
    );
}

#[tokio::test]
async fn list_paginates_and_clamps_the_page() {
    let last = list("?page=3").await;
    assert_eq!(titles(&last), vec!["alpha"]);
    assert_eq!(last.body["page"]["page"], 3);

    let beyond = list("?page=99").await;
    assert_eq!(
        beyond.body["page"]["page"], 3,
        "a page past the end clamps to the last"
    );
    assert_eq!(titles(&beyond), vec!["alpha"]);

    let wide = list("?page_size=100").await;
    assert_eq!(rows(&wide).len(), 5);
    assert_eq!(wide.body["page"]["total_pages"], 1);

    let clamped = list("?page_size=100000").await;
    assert_eq!(
        clamped.body["page"]["page_size"], 200,
        "page_size is clamped to 200 like the template admin"
    );
}

#[tokio::test]
async fn list_search_filters_rows_and_the_total() {
    let r = list("?search=et&page_size=50").await;

    // "et" is in "beta" only (case-insensitive substring over the search fields).
    assert_eq!(titles(&r), vec!["beta"]);
    assert_eq!(r.body["page"]["total"], 1);
}

#[tokio::test]
async fn list_filters_by_field_with_one_or_many_values() {
    let one = list("?filter_kind=news&page_size=50").await;
    assert_eq!(titles(&one), vec!["eps", "gamma", "alpha"]);
    assert_eq!(one.body["page"]["total"], 3);

    let many = list("?filter_kind=news,blog&page_size=50").await;
    assert_eq!(rows(&many).len(), 5, "comma-separated values mean IN (...)");

    let none = list("?filter_kind=nothing").await;
    assert!(rows(&none).is_empty());
    assert_eq!(none.body["page"]["total"], 0);
    assert_eq!(none.body["page"]["total_pages"], 1);
}

#[tokio::test]
async fn list_sorts_by_a_column() {
    let asc = list("?sort=title&order=asc&page_size=50").await;
    assert_eq!(titles(&asc), vec!["alpha", "beta", "delta", "eps", "gamma"]);

    let desc = list("?sort=title&order=desc&page_size=50").await;
    assert_eq!(
        titles(&desc),
        vec!["gamma", "eps", "delta", "beta", "alpha"]
    );
}

#[tokio::test]
async fn list_refuses_a_sort_it_cannot_honour_in_one_message_for_unknown_and_hidden_columns() {
    let f = boot().await;
    // A secret column must not become a sort oracle, and a sort that is silently
    // ignored shows rows in an order nobody asked for: both are refused, in the
    // same words, so a hidden column cannot be told from a missing one.
    let mut messages = Vec::new();
    for column in ["api_token", "nosuch"] {
        let r = get(
            &f.router,
            &format!("/admin/api/models/lstpost?sort={column}"),
            Some(&f.staff),
        )
        .await;
        assert_eq!(r.status.as_u16(), 422, "{column}: {}", r.raw);
        assert_eq!(r.body["error"]["code"], "validation_failed", "{}", r.raw);
        assert!(r.body.get("rows").is_none(), "no rows: {}", r.raw);
        messages.push(r.body["error"]["fields"]["sort"].clone());
    }
    assert_eq!(messages[0], messages[1]);
    assert_eq!(messages[0], serde_json::json!(["Unknown field."]));
}

#[tokio::test]
async fn list_says_whether_it_can_be_searched() {
    let r = list("").await;

    assert_eq!(r.body["searchable"], true, "{}", r.raw);
}

#[tokio::test]
async fn list_search_never_matches_a_secret_column() {
    // Every row has api_token = 'TOPSECRET' and the AdminModel lists
    // `api_token` in search_fields. Searching it must find nothing, or
    // `?search=` is a blind extraction oracle for the secret.
    let r = list("?search=TOPSECRET").await;

    assert!(
        rows(&r).is_empty(),
        "search matched a secret column: {}",
        r.raw
    );
    assert_eq!(r.body["page"]["total"], 0);
}

#[tokio::test]
async fn list_foreign_key_cells_carry_label_model_and_id() {
    let f = boot().await;
    let r = list("?filter_kind=news&search=gamma").await;

    let gamma = &rows(&r)[0];
    assert_eq!(
        gamma["author"],
        serde_json::json!({ "id": f.bob_id, "table": "lstauthor", "label": "Bob" }),
        "an FK cell resolves to the related row's label, in one batched lookup"
    );

    let eps = list("?search=eps").await;
    assert!(
        rows(&eps)[0]["author"].is_null(),
        "a NULL foreign key stays null: {}",
        eps.raw
    );
}

#[tokio::test]
async fn list_facets_offer_the_distinct_values_of_each_filter_field() {
    let r = list("").await;

    let facets = r.body["facets"].as_array().expect("facets array");
    let kind = facets
        .iter()
        .find(|f| f["field"] == "kind")
        .unwrap_or_else(|| panic!("no `kind` facet: {}", r.raw));
    let mut values: Vec<&str> = kind["values"]
        .as_array()
        .expect("facet values")
        .iter()
        .map(|v| v.as_str().expect("facet value"))
        .collect();
    values.sort();
    assert_eq!(values, vec!["blog", "news"]);
    assert!(
        facets.iter().any(|f| f["field"] == "published"),
        "every list_filter field gets a facet: {}",
        r.raw
    );
}

#[tokio::test]
async fn list_row_actions_name_the_actions_each_row_offers() {
    let r = list("").await;

    let row_actions = r.body["row_actions"]
        .as_object()
        .expect("row_actions object");
    for row in rows(&r) {
        let id = row["id"].as_i64().expect("pk").to_string();
        let keys: Vec<&str> = row_actions[&id]
            .as_array()
            .unwrap_or_else(|| panic!("no row_actions for row {id}: {}", r.raw))
            .iter()
            .map(|k| k.as_str().expect("action key"))
            .collect();
        assert_eq!(
            keys,
            vec!["view", "edit", "delete", "archive"],
            "built-ins first (this viewer may do all of them), then the row-capable custom action; \
             `delete_selected` is bulk-only so it is not a row action"
        );
    }
}
