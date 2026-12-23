//! Relation options: `GET <admin base>/api/models/{table}/{field}/options` and
//! `…/options/resolve`.
//!
//! A foreign-key or many-to-many selector must not load the related table into
//! the form, so it asks for choices on demand: a page of `{ value, label }`
//! matching a search, and (for a value already chosen) the label of a few ids.
//! These tests pin what the selector depends on: the value is typed like the
//! target's key (a number for an integer key, a string otherwise) so it can be
//! sent straight back; matching runs in SQL over searchable columns only; a
//! secret column is neither a label nor searchable; a viewer who may not view
//! the related model gets no options at all; and an id that contains a comma can
//! be named exactly.

#![allow(dead_code)]

mod api_support;

use api_support::{Browser, Reply, get, grant_perm, signed_in, sqlite_pool};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::OnceCell;

use umbral::orm::{ForeignKey, M2M};
use umbral_admin::AdminPlugin;
use umbral_auth::{AuthPlugin, AuthUser};
use umbral_permissions::PermissionsPlugin;
use umbral_sessions::SessionsPlugin;

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "optauthor")]
struct OptAuthor {
    id: i64,
    #[umbral(string)]
    name: String,
    #[umbral(secret)]
    token: String,
}

/// A `String` key, one of which contains a comma.
#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "opttag")]
struct OptTag {
    #[umbral(primary_key, string, max_length = 40)]
    slug: String,
    label: String,
}

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "optpost")]
struct OptPost {
    id: i64,
    #[umbral(string)]
    title: String,
    author: ForeignKey<OptAuthor>,
    tag: Option<ForeignKey<OptTag>>,
    #[sqlx(skip)]
    #[umbral(m2m = "opttag")]
    tags: M2M<OptTag>,
}

struct Fixture {
    router: axum::Router,
    root: Browser,
    /// `view` on the post, the author and the tag
    full: Browser,
    /// `view` on the post only
    no_related: Browser,
    /// `add` on the post and `view` on the author, nothing else
    adder: Browser,
    /// staff, no grants
    nobody: Browser,
}

static BOOT: OnceCell<Fixture> = OnceCell::const_new();

async fn boot() -> &'static Fixture {
    BOOT.get_or_init(|| async {
        let settings = umbral::Settings::from_env().expect("settings");
        let pool = sqlite_pool("api_options").await;
        let app = umbral::App::builder()
            .settings(settings)
            .database("default", pool)
            .plugin(AuthPlugin::<AuthUser>::default())
            .plugin(SessionsPlugin::default().without_auto_layer())
            .plugin(PermissionsPlugin)
            .plugin(AdminPlugin::default())
            .model::<OptAuthor>()
            .model::<OptTag>()
            .model::<OptPost>()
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

        let pool = umbral::db::pool();
        // Authors 1..=25 ("Author 01"…), then 26 = "Zed", whose secret token is
        // what a search must never reach.
        for n in 1..=25 {
            sqlx::query("INSERT INTO optauthor (name, token) VALUES (?, 'x')")
                .bind(format!("Author {n:02}"))
                .execute(&pool)
                .await
                .expect("seed author");
        }
        sqlx::query("INSERT INTO optauthor (name, token) VALUES ('Zed', 'TOPSECRET')")
            .execute(&pool)
            .await
            .expect("seed zed");
        for (slug, label) in [
            ("a,b", "Comma tag"),
            ("plain", "Plain tag"),
            ("other", "Other tag"),
        ] {
            sqlx::query("INSERT INTO opttag (slug, label) VALUES (?, ?)")
                .bind(slug)
                .bind(label)
                .execute(&pool)
                .await
                .expect("seed tag");
        }

        let root = signed_in(&router, "opt_root", true, true).await;
        let full = signed_in(&router, "opt_full", true, false).await;
        let no_related = signed_in(&router, "opt_no_related", true, false).await;
        let adder = signed_in(&router, "opt_adder", true, false).await;
        let nobody = signed_in(&router, "opt_nobody", true, false).await;
        for (user, grants) in [
            (
                "opt_full",
                &[
                    ("view", "optpost"),
                    ("view", "optauthor"),
                    ("view", "opttag"),
                ][..],
            ),
            ("opt_no_related", &[("view", "optpost")][..]),
            (
                "opt_adder",
                &[("add", "optpost"), ("view", "optauthor")][..],
            ),
        ] {
            let id: i64 = sqlx::query_scalar("SELECT id FROM auth_user WHERE username = ?")
                .bind(user)
                .fetch_one(&pool)
                .await
                .expect("user id");
            for (verb, table) in grants {
                grant_perm(&pool, id, "app", verb, table).await;
            }
        }

        Fixture {
            router,
            root,
            full,
            no_related,
            adder,
            nobody,
        }
    })
    .await
}

async fn options(who: &Browser, field: &str, query: &str) -> Reply {
    let f = boot().await;
    who.get(
        &f.router,
        &format!("/admin/api/models/optpost/{field}/options?{query}"),
    )
    .await
}

async fn resolve(who: &Browser, field: &str, query: &str) -> Reply {
    let f = boot().await;
    who.get(
        &f.router,
        &format!("/admin/api/models/optpost/{field}/options/resolve?{query}"),
    )
    .await
}

fn items(r: &Reply) -> &Vec<Value> {
    r.body["items"]
        .as_array()
        .unwrap_or_else(|| panic!("no `items` array: {}", r.raw))
}

fn labels(r: &Reply) -> Vec<&str> {
    items(r)
        .iter()
        .map(|i| i["label"].as_str().expect("label"))
        .collect()
}

// ---------------------------------------------------------------------------
// A page of options
// ---------------------------------------------------------------------------

#[tokio::test]
async fn the_first_page_is_the_newest_twenty_with_typed_values() {
    let f = boot().await;

    let r = options(&f.full, "author", "").await;

    assert_eq!(r.status.as_u16(), 200, "body: {}", r.raw);
    assert_eq!(items(&r).len(), 20, "{}", r.raw);
    // Newest first: Zed is author 26. The value is a number, as the key is.
    assert_eq!(items(&r)[0], json!({ "value": 26, "label": "Zed" }));
    assert_eq!(r.body["page"], 1, "{}", r.raw);
    assert_eq!(r.body["has_more"], true, "{}", r.raw);
}

#[tokio::test]
async fn the_next_page_finishes_the_list() {
    let f = boot().await;

    let r = options(&f.full, "author", "page=2").await;

    assert_eq!(
        items(&r).len(),
        6,
        "26 authors, 20 on the first page: {}",
        r.raw
    );
    assert_eq!(r.body["page"], 2, "{}", r.raw);
    assert_eq!(r.body["has_more"], false, "{}", r.raw);
}

#[tokio::test]
async fn the_page_size_is_honoured_and_capped() {
    let f = boot().await;

    let small = options(&f.full, "author", "page_size=3").await;
    assert_eq!(items(&small).len(), 3, "{}", small.raw);
    assert_eq!(small.body["has_more"], true, "{}", small.raw);

    let huge = options(&f.full, "author", "page_size=100000").await;
    assert_eq!(
        items(&huge).len(),
        26,
        "every author fits in one capped page"
    );
    assert_eq!(huge.body["has_more"], false, "{}", huge.raw);
}

#[tokio::test]
async fn a_search_matches_in_sql_over_the_labels() {
    let f = boot().await;

    let r = options(&f.full, "author", "search=Author%2007").await;

    assert_eq!(labels(&r), ["Author 07"], "{}", r.raw);
}

#[tokio::test]
async fn a_secret_column_is_neither_searchable_nor_a_label() {
    let f = boot().await;

    let r = options(&f.full, "author", "search=TOPSECRET").await;

    assert!(items(&r).is_empty(), "{}", r.raw);
    // And the label of the row that holds it is its name, never its token.
    let everyone = options(&f.full, "author", "page_size=100").await;
    assert!(!everyone.raw.contains("TOPSECRET"), "{}", everyone.raw);
}

#[tokio::test]
async fn a_string_keyed_target_gives_string_values_even_with_a_comma() {
    let f = boot().await;

    let r = options(&f.full, "tag", "").await;

    assert_eq!(r.status.as_u16(), 200, "body: {}", r.raw);
    let values: Vec<&str> = items(&r)
        .iter()
        .map(|i| i["value"].as_str().expect("a string value"))
        .collect();
    assert!(values.contains(&"a,b"), "{values:?}");
    assert!(labels(&r).contains(&"Comma tag"), "{}", r.raw);
}

#[tokio::test]
async fn a_many_to_many_field_offers_its_target() {
    let f = boot().await;

    let r = options(&f.full, "tags", "").await;

    assert_eq!(r.status.as_u16(), 200, "body: {}", r.raw);
    assert_eq!(items(&r).len(), 3, "{}", r.raw);
}

// ---------------------------------------------------------------------------
// Resolving ids that are already chosen
// ---------------------------------------------------------------------------

#[tokio::test]
async fn resolve_names_a_few_integer_ids_from_a_comma_list() {
    let f = boot().await;

    let r = resolve(&f.full, "author", "ids=3,5,999").await;

    assert_eq!(r.status.as_u16(), 200, "body: {}", r.raw);
    let mut got = labels(&r);
    got.sort();
    assert_eq!(got, ["Author 03", "Author 05"], "an unknown id is omitted");
}

#[tokio::test]
async fn resolve_takes_a_key_with_a_comma_verbatim_by_bracket_or_repeated_parameter() {
    let f = boot().await;

    for query in [
        "ids%5B%5D=a%2Cb&ids%5B%5D=plain",
        "ids=a%2Cb&ids=plain",
        "ids%5B%5D=a%2Cb",
    ] {
        let r = resolve(&f.full, "tag", query).await;
        assert_eq!(r.status.as_u16(), 200, "`{query}`: {}", r.raw);
        let mut got = labels(&r);
        got.sort();
        let expected: &[&str] = if query.contains("plain") {
            &["Comma tag", "Plain tag"]
        } else {
            &["Comma tag"]
        };
        assert_eq!(got, expected, "`{query}`: {}", r.raw);
    }
}

#[tokio::test]
async fn resolve_without_ids_is_refused() {
    let f = boot().await;

    let r = resolve(&f.full, "author", "").await;

    assert_eq!(r.status.as_u16(), 422, "body: {}", r.raw);
    assert_eq!(r.body["error"]["code"], "validation_failed", "{}", r.raw);
    assert!(r.body["error"]["fields"]["ids"].is_array(), "{}", r.raw);
}

#[tokio::test]
async fn resolve_is_capped() {
    let f = boot().await;
    let ids: Vec<String> = (1..=201).map(|n| format!("ids%5B%5D={n}")).collect();

    let r = resolve(&f.full, "author", &ids.join("&")).await;

    assert_eq!(r.status.as_u16(), 422, "body: {}", r.raw);
}

// ---------------------------------------------------------------------------
// Who may ask, and for what
// ---------------------------------------------------------------------------

#[tokio::test]
async fn without_view_on_the_related_model_there_are_no_options() {
    let f = boot().await;

    let list = options(&f.no_related, "author", "").await;
    assert_eq!(list.status.as_u16(), 403, "body: {}", list.raw);
    assert_eq!(list.body["error"]["code"], "forbidden", "{}", list.raw);
    assert!(list.body.get("items").is_none(), "{}", list.raw);

    let named = resolve(&f.no_related, "author", "ids=1").await;
    assert_eq!(named.status.as_u16(), 403, "body: {}", named.raw);
}

#[tokio::test]
async fn a_user_who_may_only_add_a_post_may_fill_its_selectors() {
    let f = boot().await;

    // `add` on the post and `view` on the author: enough to build the form.
    let r = options(&f.adder, "author", "").await;

    assert_eq!(r.status.as_u16(), 200, "body: {}", r.raw);
}

#[tokio::test]
async fn a_user_with_no_rights_on_the_post_is_refused() {
    let f = boot().await;

    let r = options(&f.nobody, "author", "").await;

    assert_eq!(r.status.as_u16(), 403, "body: {}", r.raw);
}

#[tokio::test]
async fn anonymous_unknown_and_non_relation_fields_are_the_usual_errors() {
    let f = boot().await;

    let anonymous = get(&f.router, "/admin/api/models/optpost/author/options", None).await;
    assert_eq!(anonymous.status.as_u16(), 401, "{}", anonymous.raw);

    let unknown = options(&f.root, "nosuch", "").await;
    assert_eq!(unknown.status.as_u16(), 404, "{}", unknown.raw);
    assert_eq!(unknown.body["error"]["code"], "not_found");

    // `title` is a column, not a relation: there is nothing to offer.
    let plain = options(&f.root, "title", "").await;
    assert_eq!(plain.status.as_u16(), 404, "{}", plain.raw);

    let no_model = f
        .root
        .get(&f.router, "/admin/api/models/nosuch/author/options")
        .await;
    assert_eq!(no_model.status.as_u16(), 404, "{}", no_model.raw);
}
