//! `GET <admin_base>/api/search?q=` — record search for the command palette and
//! the Search page.
//!
//! The data is real rows in several models, one of them audited (so the audit
//! table holds text that matches too), and the viewers differ in what they may
//! open. What is asserted is what a viewer is told: the records that match, never
//! a model they may not view (not even by an empty group), never a secret column,
//! never the audit trail, and never more than eight results.

mod api_perms;
mod api_support;

use api_perms::{grant, seed_permission};
use api_support::{Reply, get, session_for, sqlite_pool};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::OnceCell;

use umbral_admin::{AdminModel, AdminPlugin};
use umbral_auth::{AuthPlugin, AuthUser};
use umbral_permissions::PermissionsPlugin;
use umbral_sessions::SessionsPlugin;

/// Audited, with a secret column the admin's search is told to look in.
#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "srchperson", audited)]
struct SrchPerson {
    id: i64,
    #[umbral(max_length = 60)]
    name: String,
    #[umbral(secret)]
    token: Option<String>,
}

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "srchcity")]
struct SrchCity {
    id: i64,
    name: String,
}

/// A model the restricted viewer may not view.
#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "srchvault")]
struct SrchVault {
    id: i64,
    name: String,
}

/// A String primary key.
#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "srchslug")]
struct SrchSlug {
    #[umbral(primary_key)]
    slug: String,
    title: String,
}

/// No text column at all: searched only because the admin names `code`.
#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "srchcode")]
struct SrchCode {
    id: i64,
    code: i64,
}

/// Nothing searchable: no text column, nothing named. Must never be searched on
/// every column.
#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "srchcount")]
struct SrchCount {
    id: i64,
    hits: i64,
}

struct Fixture {
    router: axum::Router,
    superuser: String,
    /// staff who may view `srchperson` and `srchcity` only
    restricted: String,
    /// signed in, but not staff
    plain: String,
    ada: i64,
}

static BOOT: OnceCell<Fixture> = OnceCell::const_new();

async fn boot() -> &'static Fixture {
    BOOT.get_or_init(|| async {
        let settings = umbral::Settings::from_env().expect("settings");
        let pool = sqlite_pool("api_search").await;
        let app = umbral::App::builder()
            .settings(settings)
            .database("default", pool)
            .plugin(AuthPlugin::<AuthUser>::default())
            .plugin(SessionsPlugin::default().without_auto_layer())
            .plugin(PermissionsPlugin)
            .plugin(
                AdminPlugin::default()
                    .register(
                        // `token` is secret: naming it here must not make it searchable.
                        AdminModel::new("srchperson")
                            .label("People")
                            .search_fields(&["name", "token"]),
                    )
                    .register(AdminModel::new("srchcode").search_fields(&["code"])),
            )
            .model::<SrchPerson>()
            .model::<SrchCity>()
            .model::<SrchVault>()
            .model::<SrchSlug>()
            .model::<SrchCode>()
            .model::<SrchCount>()
            .build()
            .expect("App::build");

        // The audit table is created by the migration engine, like in production.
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
        for table in [
            "srchperson",
            "srchcity",
            "srchvault",
            "srchslug",
            "srchcode",
            "srchcount",
        ] {
            seed_permission(&pool, table).await;
        }
        let (_, superuser) = session_for("srch_super", true, true).await;
        let (restricted_id, restricted) = session_for("srch_restricted", true, false).await;
        for codename in ["app.view_srchperson", "app.view_srchcity"] {
            grant(&pool, restricted_id, codename).await;
        }
        let (_, plain) = session_for("srch_plain", false, false).await;

        // People: one with a token the search must never find, one literal `%`.
        let ada = SrchPerson::objects()
            .create(SrchPerson {
                id: 0,
                name: "Ada Lovelace".to_string(),
                token: Some("tok-ada-9f3".to_string()),
            })
            .await
            .expect("ada");
        for name in ["Grace Hopper", "100% organic", "Zorblax Quill"] {
            SrchPerson::objects()
                .create(SrchPerson {
                    id: 0,
                    name: name.to_string(),
                    token: None,
                })
                .await
                .expect("person");
        }
        // Ten rows in each of two models match `zq`: more than eight in all, and
        // more than eight in either one alone would not be needed to be unfair.
        for n in 1..=10 {
            SrchPerson::objects()
                .create(SrchPerson {
                    id: 0,
                    name: format!("zq person {n:02}"),
                    token: None,
                })
                .await
                .expect("zq person");
            SrchCity::objects()
                .create(SrchCity {
                    id: 0,
                    name: format!("zq city {n:02}"),
                })
                .await
                .expect("zq city");
        }
        SrchVault::objects()
            .create(SrchVault {
                id: 0,
                name: "vault zq".to_string(),
            })
            .await
            .expect("vault");
        SrchSlug::objects()
            .create(SrchSlug {
                slug: "alpha-1".to_string(),
                title: "First slug".to_string(),
            })
            .await
            .expect("slug");
        SrchCode::objects()
            .create(SrchCode {
                id: 0,
                code: 424_242,
            })
            .await
            .expect("code");
        SrchCount::objects()
            .create(SrchCount { id: 0, hits: 7 })
            .await
            .expect("count");

        Fixture {
            router: app.into_router(),
            superuser,
            restricted,
            plain,
            ada: ada.id,
        }
    })
    .await
}

/// `GET /admin/api/search?q=<q>` as `cookie`; asserts a 200 JSON answer.
async fn search(q: &str, cookie: &str) -> Value {
    let f = boot().await;
    let r = get(&f.router, &format!("/admin/api/search?q={q}"), Some(cookie)).await;
    assert_eq!(r.status.as_u16(), 200, "q={q}; body: {}", r.raw);
    assert!(r.is_json(), "q={q}: {}", r.raw);
    r.body
}

fn results(body: &Value) -> &Vec<Value> {
    body["results"]
        .as_array()
        .unwrap_or_else(|| panic!("no `results` array: {body}"))
}

fn tables(body: &Value) -> Vec<&str> {
    results(body)
        .iter()
        .map(|r| r["table"].as_str().expect("table"))
        .collect()
}

#[tokio::test]
async fn a_search_finds_the_record_and_names_it_and_its_model() {
    let f = boot().await;
    let body = search("lovelace", &f.superuser).await;
    assert_eq!(
        body,
        json!({
            "results": [{
                "table": "srchperson",
                "id": f.ada.to_string(),
                "label": "Ada Lovelace",
                "model_label": "People",
            }],
            "truncated": false,
        })
    );
}

#[tokio::test]
async fn a_match_is_found_in_any_case() {
    let f = boot().await;
    let body = search("GRACE%20hopper", &f.superuser).await;
    assert_eq!(results(&body).len(), 1, "{body}");
    assert_eq!(results(&body)[0]["label"], "Grace Hopper");
}

#[tokio::test]
async fn a_query_under_two_characters_finds_nothing() {
    let f = boot().await;
    for q in ["", "a", "%20", "%20a%20"] {
        let body = search(q, &f.superuser).await;
        assert_eq!(
            body,
            json!({ "results": [], "truncated": false }),
            "q={q:?}"
        );
    }
    // A missing `q` is the same.
    let r = get(&f.router, "/admin/api/search", Some(&f.superuser)).await;
    assert_eq!(r.status.as_u16(), 200, "{}", r.raw);
    assert_eq!(r.body, json!({ "results": [], "truncated": false }));
}

#[tokio::test]
async fn the_answer_is_capped_and_spread_across_models() {
    let f = boot().await;
    let body = search("zq", &f.superuser).await;
    assert_eq!(results(&body).len(), 8, "{body}");
    assert_eq!(body["truncated"], true);
    // 20 matching rows in two models and one in a third: the first model
    // alphabetically (`srchcity`) must not use up the list.
    let found = tables(&body);
    for table in ["srchcity", "srchperson", "srchvault"] {
        assert!(found.contains(&table), "{table} missing: {found:?}");
    }
}

#[tokio::test]
async fn a_list_that_fits_is_not_marked_truncated() {
    let f = boot().await;
    let body = search("zorblax", &f.superuser).await;
    assert_eq!(results(&body).len(), 1, "{body}");
    assert_eq!(body["truncated"], false);
}

#[tokio::test]
async fn a_model_the_viewer_may_not_view_is_never_searched_or_named() {
    let f = boot().await;
    // The superuser finds the vault row; nothing else matches this query.
    let all = search("vault%20zq", &f.superuser).await;
    assert_eq!(tables(&all), vec!["srchvault"], "{all}");

    // The restricted viewer gets the answer for "nothing matched", byte for byte:
    // the answer cannot be used to learn that the model, or the row, exists.
    let none = search("vault%20zq", &f.restricted).await;
    assert_eq!(none, json!({ "results": [], "truncated": false }));
    let nothing = search("no-such-thing-anywhere", &f.restricted).await;
    assert_eq!(none, nothing);

    // And a query that matches both kinds shows them only what they may open.
    let some = search("zq", &f.restricted).await;
    assert!(!results(&some).is_empty(), "{some}");
    for table in tables(&some) {
        assert!(
            ["srchperson", "srchcity"].contains(&table),
            "{table} is not theirs to see: {some}"
        );
    }
    assert!(!some.to_string().contains("vault"), "{some}");
}

#[tokio::test]
async fn a_secret_column_is_neither_searched_nor_shown() {
    let f = boot().await;
    // The admin names `token` as a search field; it is secret, so that is ignored.
    for who in [&f.superuser, &f.restricted] {
        let body = search("tok-ada-9f3", who).await;
        assert_eq!(body, json!({ "results": [], "truncated": false }), "{body}");
    }
    // Finding the person by name never shows the token.
    let body = search("lovelace", &f.superuser).await;
    assert!(!body.to_string().contains("tok-ada"), "{body}");
}

#[tokio::test]
async fn the_audit_trail_is_not_searched() {
    let f = boot().await;
    // Creating "Zorblax Quill" wrote an audit row whose `changes` mention the
    // name. Only the record itself is a result.
    let body = search("zorblax", &f.superuser).await;
    assert_eq!(tables(&body), vec!["srchperson"], "{body}");
    assert!(!body.to_string().contains("umbral_audit"), "{body}");
    assert!(!body.to_string().contains("admin_audit_log"), "{body}");
}

#[tokio::test]
async fn a_model_with_nothing_searchable_is_skipped_not_searched_on_every_column() {
    let f = boot().await;
    // `srchcount` has one row with `hits = 7` and no text column, and the admin
    // names no field for it: a query of `7` must not find it by guessing columns.
    let body = search("77", &f.superuser).await;
    assert!(
        !tables(&body).contains(&"srchcount"),
        "an unconfigured numeric model was searched: {body}"
    );
    let body = search("07", &f.superuser).await;
    assert!(!tables(&body).contains(&"srchcount"), "{body}");
}

#[tokio::test]
async fn a_string_key_is_a_string_and_a_missing_label_falls_back_to_the_key() {
    let f = boot().await;
    // The record is found by its title, and its String key comes back as a string.
    let by_title = search("first%20slug", &f.superuser).await;
    assert_eq!(
        by_title,
        json!({
            "results": [{
                "table": "srchslug",
                "id": "alpha-1",
                "label": "First slug",
                "model_label": by_title["results"][0]["model_label"].clone(),
            }],
            "truncated": false,
        }),
        "{by_title}"
    );
    assert!(
        by_title["results"][0]["model_label"]
            .as_str()
            .is_some_and(|l| !l.is_empty()),
        "{by_title}"
    );
    // A String primary key is a text column, so with no search fields declared it
    // is searched like any other: a key finds its record, and the answer is the
    // same record.
    let by_key = search("alpha-1", &f.superuser).await;
    assert_eq!(
        by_key, by_title,
        "the key and the title find the same record"
    );

    // A model with no text column has no label; the key stands in for it.
    let coded = search("424242", &f.superuser).await;
    assert_eq!(results(&coded).len(), 1, "{coded}");
    let hit = &results(&coded)[0];
    assert_eq!(hit["table"], "srchcode");
    assert!(hit["id"].is_string(), "{hit}");
    assert_eq!(hit["label"], format!("#{}", hit["id"].as_str().unwrap()));
}

/// `DynQuerySet::search` adds no predicate when the term cannot match any searched
/// column, which would leave a numeric-only model unfiltered. A word must not
/// find every row of `srchcode`.
#[tokio::test]
async fn a_word_does_not_match_every_row_of_a_numeric_only_model() {
    let f = boot().await;
    let body = search("lovelace", &f.superuser).await;
    assert!(
        !tables(&body).contains(&"srchcode"),
        "a numeric-only model matched a word: {body}"
    );
    // A number does find it, as it should.
    let coded = search("424242", &f.superuser).await;
    assert_eq!(tables(&coded), vec!["srchcode"], "{coded}");
}

#[tokio::test]
async fn like_wildcards_in_the_query_match_literally() {
    let f = boot().await;
    // "100% organic" holds one literal percent sign.
    let found = search("100%25", &f.superuser).await;
    assert_eq!(results(&found).len(), 1, "{found}");
    assert_eq!(results(&found)[0]["label"], "100% organic");
    // `%%` is two literal percent signs, which nothing holds; as a wildcard it
    // would match every row.
    let none = search("%25%25", &f.superuser).await;
    assert!(results(&none).is_empty(), "{none}");
    // So is `__` (two underscores).
    let none = search("__", &f.superuser).await;
    assert!(results(&none).is_empty(), "{none}");
}

#[tokio::test]
async fn the_same_query_reads_the_same_every_time() {
    let f = boot().await;
    let first = search("zq", &f.superuser).await;
    let second = search("zq", &f.superuser).await;
    assert_eq!(first, second);
}

async fn raw(uri: &str, cookie: Option<&str>) -> Reply {
    let f = boot().await;
    get(&f.router, uri, cookie).await
}

#[tokio::test]
async fn the_endpoint_requires_a_staff_session() {
    let anonymous = raw("/admin/api/search?q=lovelace", None).await;
    assert_eq!(anonymous.status.as_u16(), 401, "{}", anonymous.raw);
    assert!(anonymous.is_json(), "{}", anonymous.raw);
    assert_eq!(anonymous.body["error"]["code"], "unauthenticated");

    let f = boot().await;
    let not_staff = raw("/admin/api/search?q=lovelace", Some(&f.plain)).await;
    assert_eq!(not_staff.status.as_u16(), 403, "{}", not_staff.raw);
    assert!(not_staff.is_json(), "{}", not_staff.raw);
    assert_eq!(not_staff.body["error"]["code"], "forbidden");
}
