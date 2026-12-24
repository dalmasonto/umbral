//! `GET <admin_base>/api/schema/graph`, `GET …/schema/views` and
//! `GET …/models/{table}/typescript`.
//!
//! The data model is real: a foreign key, a nullable foreign key, a one-to-one,
//! a many-to-many, a String-keyed target and a database view, all declared with
//! `#[derive(Model)]` and created by the migration engine. What is asserted is
//! what a viewer is told: the relationships among the models they may open,
//! never a model they may not, and never a secret column.

mod api_perms;
mod api_support;

use api_perms::{grant, seed_permission};
use api_support::{Reply, get, session_for, sqlite_pool};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::OnceCell;

use umbral::orm::{ForeignKey, M2M, OneToOne};
use umbral_admin::AdminPlugin;
use umbral_auth::{AuthPlugin, AuthUser};
use umbral_permissions::PermissionsPlugin;
use umbral_sessions::SessionsPlugin;

/// A String-keyed target: a foreign key to it is a `string`, not a `number`.
#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "catauthor")]
pub struct CatAuthor {
    #[umbral(primary_key)]
    pub slug: String,
    pub name: String,
}

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "cattag")]
pub struct CatTag {
    pub id: i64,
    pub name: String,
}

/// A model the restricted viewer may not view.
#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "catvault")]
pub struct CatVault {
    pub id: i64,
    pub note: String,
}

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "catpost")]
pub struct CatPost {
    pub id: i64,
    pub title: String,
    #[umbral(secret)]
    pub api_key: String,
    pub author: ForeignKey<CatAuthor>,
    pub vault: Option<ForeignKey<CatVault>>,
    #[sqlx(skip)]
    #[umbral(m2m = "cattag")]
    pub tags: M2M<CatTag>,
}

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "catprofile")]
pub struct CatProfile {
    pub id: i64,
    pub author: OneToOne<CatAuthor>,
}

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "catauthorstats", view = "SELECT slug, name FROM catauthor")]
pub struct CatAuthorStats {
    #[umbral(primary_key)]
    pub slug: String,
    pub name: String,
}

struct Fixture {
    router: axum::Router,
    superuser: String,
    /// staff who may view `catpost`, `catauthor` and `cattag` only
    restricted: String,
}

static BOOT: OnceCell<Fixture> = OnceCell::const_new();

async fn boot() -> &'static Fixture {
    BOOT.get_or_init(|| async {
        let settings = umbral::Settings::from_env().expect("settings");
        let pool = sqlite_pool("api_catalog").await;
        let app = umbral::App::builder()
            .settings(settings)
            .database("default", pool)
            .plugin(AuthPlugin::<AuthUser>::default())
            .plugin(SessionsPlugin::default().without_auto_layer())
            .plugin(PermissionsPlugin)
            .plugin(AdminPlugin::default())
            .model::<CatAuthor>()
            .model::<CatTag>()
            .model::<CatVault>()
            .model::<CatPost>()
            .model::<CatProfile>()
            .model::<CatAuthorStats>()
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
        for table in [
            "catauthor",
            "cattag",
            "catvault",
            "catpost",
            "catprofile",
            "catauthorstats",
        ] {
            seed_permission(&pool, table).await;
        }
        let (_, superuser) = session_for("cat_super", true, true).await;
        let (restricted_id, restricted) = session_for("cat_restricted", true, false).await;
        for codename in ["app.view_catpost", "app.view_catauthor", "app.view_cattag"] {
            grant(&pool, restricted_id, codename).await;
        }

        Fixture {
            router: app.into_router(),
            superuser,
            restricted,
        }
    })
    .await
}

fn ok(r: &Reply) -> &Value {
    assert_eq!(r.status.as_u16(), 200, "status; body: {}", r.raw);
    assert!(r.is_json(), "must be JSON; body: {}", r.raw);
    &r.body
}

fn tables(body: &Value, key: &str) -> Vec<String> {
    body[key]
        .as_array()
        .unwrap_or_else(|| panic!("no `{key}` array: {body}"))
        .iter()
        .map(|n| n["table"].as_str().expect("table").to_string())
        .collect()
}

fn edge<'a>(body: &'a Value, from: &str, field: &str) -> Option<&'a Value> {
    body["edges"]
        .as_array()
        .expect("edges array")
        .iter()
        .find(|e| e["from"] == from && e["field"] == field)
}

#[tokio::test]
async fn every_endpoint_requires_a_session() {
    let f = boot().await;
    for url in [
        "/admin/api/schema/graph",
        "/admin/api/schema/views",
        "/admin/api/models/catpost/typescript",
    ] {
        let r = get(&f.router, url, None).await;
        assert_eq!(r.status.as_u16(), 401, "{url}; body: {}", r.raw);
        assert!(r.is_json(), "{url}: {}", r.raw);
        assert_eq!(r.body["error"]["code"], "unauthenticated", "{url}");
    }
}

#[tokio::test]
async fn the_graph_lists_every_model_with_its_owner_and_database() {
    let f = boot().await;
    let r = get(&f.router, "/admin/api/schema/graph", Some(&f.superuser)).await;
    let body = ok(&r);

    let nodes = tables(body, "nodes");
    for table in [
        "catauthor",
        "cattag",
        "catvault",
        "catpost",
        "catprofile",
        "catauthorstats",
        "auth_user",
    ] {
        assert!(
            nodes.contains(&table.to_string()),
            "{table} missing: {nodes:?}"
        );
    }
    let node = |table: &str| -> &Value {
        body["nodes"]
            .as_array()
            .expect("nodes")
            .iter()
            .find(|n| n["table"] == table)
            .unwrap_or_else(|| panic!("{table} not a node"))
    };
    assert_eq!(node("catpost")["plugin"], "app");
    assert_eq!(node("auth_user")["plugin"], "auth");
    // This app audits nothing, so there is no audit table. Every node opens the
    // ordinary model screens except the admin's own trail and its own preferences,
    // which are listed but have no screen of their own.
    for n in body["nodes"].as_array().expect("nodes") {
        let expected = if n["table"] == "admin_audit_log" || n["table"] == "admin_user_pref" {
            "none"
        } else {
            "model"
        };
        assert_eq!(n["target"], expected, "{n}");
    }
    for e in body["edges"].as_array().expect("edges") {
        assert_eq!(e["from_target"], "model", "{e}");
        assert_eq!(e["to_target"], "model", "{e}");
    }
    assert_eq!(node("catpost")["database"], "default");
    assert_eq!(node("catpost")["view"], false);
    assert_eq!(node("catauthorstats")["view"], true);
    // A key that is not `id` is reported as it is.
    assert_eq!(node("catauthor")["primary_key"], "slug");
    assert_eq!(node("catpost")["primary_key"], "id");
    assert!(
        node("catpost")["label"]
            .as_str()
            .is_some_and(|l| !l.is_empty()),
        "{}",
        node("catpost")
    );
}

#[tokio::test]
async fn the_graph_describes_each_kind_of_relation() {
    let f = boot().await;
    let r = get(&f.router, "/admin/api/schema/graph", Some(&f.superuser)).await;
    let body = ok(&r);

    let author = edge(body, "catpost", "author").expect("catpost.author");
    assert_eq!(author["to"], "catauthor");
    assert_eq!(author["kind"], "fk");
    assert_eq!(author["nullable"], false);
    assert!(author["on_delete"].is_string(), "{author}");

    let vault = edge(body, "catpost", "vault").expect("catpost.vault");
    assert_eq!(vault["to"], "catvault");
    assert_eq!(vault["kind"], "fk");
    assert_eq!(vault["nullable"], true);

    let tags = edge(body, "catpost", "tags").expect("catpost.tags");
    assert_eq!(
        tags,
        &json!({
            "from": "catpost",
            "from_target": "model",
            "field": "tags",
            "to": "cattag",
            "to_target": "model",
            "kind": "m2m",
            "nullable": null,
            "on_delete": null,
        })
    );

    let profile = edge(body, "catprofile", "author").expect("catprofile.author");
    assert_eq!(profile["to"], "catauthor");
    assert_eq!(profile["kind"], "o2o");

    // A secret column is not a relation.
    assert!(edge(body, "catpost", "api_key").is_none());
}

#[tokio::test]
async fn a_restricted_viewer_never_learns_of_a_model_they_may_not_view() {
    let f = boot().await;
    let r = get(&f.router, "/admin/api/schema/graph", Some(&f.restricted)).await;
    let body = ok(&r);

    let mut nodes = tables(body, "nodes");
    nodes.sort();
    assert_eq!(nodes, vec!["catauthor", "catpost", "cattag"], "{}", r.raw);

    // Edges between the models they may open stay.
    assert!(edge(body, "catpost", "author").is_some());
    assert!(edge(body, "catpost", "tags").is_some());
    // The edge into the model they may not view is gone, and so is its name.
    assert!(edge(body, "catpost", "vault").is_none());
    assert!(!r.raw.contains("catvault"), "{}", r.raw);
    assert!(!r.raw.contains("catprofile"), "{}", r.raw);
}

#[tokio::test]
async fn views_lists_database_views_with_their_definition() {
    let f = boot().await;
    let r = get(&f.router, "/admin/api/schema/views", Some(&f.superuser)).await;
    let body = ok(&r);

    let views = body["views"].as_array().expect("views array");
    assert_eq!(views.len(), 1, "only the view model is listed: {}", r.raw);
    let view = &views[0];
    assert_eq!(view["table"], "catauthorstats");
    assert_eq!(view["target"], "model");
    assert_eq!(view["plugin"], "app");
    assert_eq!(view["database"], "default");
    assert_eq!(view["materialized"], false);
    assert_eq!(view["definition"], "SELECT slug, name FROM catauthor");
    let fields: Vec<&str> = view["fields"]
        .as_array()
        .expect("fields")
        .iter()
        .map(|f| f["name"].as_str().expect("name"))
        .collect();
    assert_eq!(fields, vec!["slug", "name"]);
}

#[tokio::test]
async fn a_view_the_viewer_may_not_open_is_not_listed() {
    let f = boot().await;
    let r = get(&f.router, "/admin/api/schema/views", Some(&f.restricted)).await;
    assert_eq!(ok(&r)["views"], json!([]), "{}", r.raw);
    assert!(!r.raw.contains("SELECT"), "{}", r.raw);
}

#[tokio::test]
async fn typescript_emits_one_model_with_keys_typed_from_the_registry() {
    let f = boot().await;
    let r = get(
        &f.router,
        "/admin/api/models/catpost/typescript",
        Some(&f.superuser),
    )
    .await;
    let body = ok(&r);

    assert_eq!(body["table"], "catpost");
    assert_eq!(body["name"], "CatPost");
    let ts = body["typescript"].as_str().expect("typescript string");
    assert!(ts.contains("export interface CatPost {"), "{ts}");
    assert!(ts.contains("  title: string;"), "{ts}");
    // The author is keyed by a String slug, so the key is a string: the type
    // came from the registry, not from the one model.
    assert!(ts.contains("  author: string;"), "{ts}");
    assert!(ts.contains("  vault: number | null;"), "{ts}");
    assert!(ts.contains("  tags: CatTag[];"), "{ts}");
    // Only the requested model is described.
    assert!(!ts.contains("export interface CatAuthor"), "{ts}");
    assert!(!ts.contains("export interface CatTag"), "{ts}");
    assert!(!ts.contains("export interface CatVault"), "{ts}");
}

#[tokio::test]
async fn typescript_never_mentions_a_secret_column() {
    let f = boot().await;
    let r = get(
        &f.router,
        "/admin/api/models/catpost/typescript",
        Some(&f.superuser),
    )
    .await;
    assert!(
        !ok(&r)["typescript"]
            .as_str()
            .expect("typescript string")
            .contains("api_key")
    );
}

#[tokio::test]
async fn typescript_follows_the_per_model_permission() {
    let f = boot().await;
    let allowed = get(
        &f.router,
        "/admin/api/models/catpost/typescript",
        Some(&f.restricted),
    )
    .await;
    ok(&allowed);

    let denied = get(
        &f.router,
        "/admin/api/models/catvault/typescript",
        Some(&f.restricted),
    )
    .await;
    assert_eq!(denied.status.as_u16(), 403, "{}", denied.raw);
    assert_eq!(denied.body["error"]["code"], "forbidden");

    let missing = get(
        &f.router,
        "/admin/api/models/no_such_model/typescript",
        Some(&f.superuser),
    )
    .await;
    assert_eq!(missing.status.as_u16(), 404, "{}", missing.raw);
    assert_eq!(missing.body["error"]["code"], "not_found");
}
