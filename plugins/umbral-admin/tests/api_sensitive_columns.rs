//! A column with a sensitive NAME is protected by default, with no attribute.
//!
//! A model that forgot `#[umbral(secret)]` still cannot leak or be mass-assigned
//! through the admin, in two tiers. `api_records.rs`, `api_schema.rs` and
//! `api_list_filters.rs` pin the attribute (`#[umbral(secret)]`); this pins the
//! default, which the template admin's tests used to cover only by rendering the
//! edit form with the field disabled:
//!
//! - `password_hash` is a secret to the core: the schema and the list never describe
//!   or return it, and a write that names it is refused as an unknown field, in the
//!   same words as a column that does not exist;
//! - `password`, `salt` and anything starting `secret` are read-only by default
//!   (`AdminModel::effective_readonly_fields`): the schema says `readonly`, and a
//!   write that names one is skipped, so it cannot be mass-assigned;
//! - a search or a filter cannot reach any of them, so none is an extraction oracle.

#![allow(dead_code, private_interfaces)]

mod api_support;

use api_support::{Browser, Reply, signed_in, sqlite_pool};
use axum::http::Method;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::OnceCell;

use umbral_admin::{AdminModel, AdminPlugin};
use umbral_auth::{AuthPlugin, AuthUser};
use umbral_sessions::SessionsPlugin;

// Neither column carries `#[umbral(secret)]`: their NAMES are what makes them secret.
#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "sencol_account")]
struct SenAccount {
    id: i64,
    #[umbral(string)]
    name: String,
    // Both are nullable so a create can succeed without them: the admin can write
    // neither, and a NOT NULL column it cannot write would make every create a 500.
    password_hash: Option<String>,
    secret_token: Option<String>,
}

struct Fixture {
    router: axum::Router,
    staff: Browser,
}

static BOOT: OnceCell<Fixture> = OnceCell::const_new();

const HASH: &str = "pbkdf2$never-shown";
const TOKEN: &str = "tok-never-shown";

async fn boot() -> &'static Fixture {
    BOOT.get_or_init(|| async {
        let settings = umbral::Settings::from_env().expect("settings");
        let pool = sqlite_pool("api_sensitive_columns").await;
        let app = umbral::App::builder()
            .settings(settings)
            .database("default", pool)
            .plugin(AuthPlugin::<AuthUser>::default())
            .plugin(SessionsPlugin::default().without_auto_layer())
            .plugin(
                AdminPlugin::default().register(
                    // The developer even NAMES the sensitive column as searchable:
                    // the admin must still not search it.
                    AdminModel::new("sencol_account")
                        .list_display(&["name"])
                        .search_fields(&["name", "password_hash"]),
                ),
            )
            .model::<SenAccount>()
            .build()
            .expect("App::build");
        umbral::migrate::create_tables_for_tests()
            .await
            .expect("create the test schema");
        sqlx::query(
            "INSERT INTO sencol_account (name, password_hash, secret_token) VALUES (?, ?, ?)",
        )
        .bind("Ada")
        .bind(HASH)
        .bind(TOKEN)
        .execute(&umbral::db::pool())
        .await
        .expect("seed");
        let router = app.into_router();
        let staff = signed_in(&router, "sencol_staff", true, true).await;
        Fixture { router, staff }
    })
    .await
}

async fn get(uri: &str) -> Reply {
    let f = boot().await;
    f.staff.get(&f.router, uri).await
}

async fn write(method: Method, uri: &str, body: Value) -> Reply {
    let f = boot().await;
    f.staff.send(&f.router, method, uri, Some(body)).await
}

async fn stored(column: &str) -> String {
    boot().await;
    sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT {column} FROM sencol_account WHERE name = 'Ada'"
    )))
    .fetch_one(&umbral::db::pool())
    .await
    .expect("read back")
}

#[tokio::test]
async fn the_hash_is_never_described_and_a_sensitive_name_is_read_only() {
    let schema = get("/admin/api/models/sencol_account/schema").await;
    assert_eq!(schema.status.as_u16(), 200, "{}", schema.raw);
    let fields = schema.body["fields"].as_array().expect("fields");
    let field = |name: &str| fields.iter().find(|f| f["name"] == name);

    // An ordinary column is writable; a column named like a secret is described, and read-only.
    assert_eq!(field("name").map(|f| &f["readonly"]), Some(&json!(false)));
    assert_eq!(
        field("secret_token").map(|f| &f["readonly"]),
        Some(&json!(true)),
        "{}",
        schema.raw
    );
    // The hash is a secret to the core: not described at all.
    assert!(
        field("password_hash").is_none(),
        "password_hash was described: {}",
        schema.raw
    );

    let list = get("/admin/api/models/sencol_account").await;
    assert_eq!(list.status.as_u16(), 200, "{}", list.raw);
    for leak in [HASH, "password_hash"] {
        assert!(
            !list.raw.contains(leak),
            "`{leak}` reached the list: {}",
            list.raw
        );
    }
}

#[tokio::test]
async fn a_search_or_a_filter_cannot_reach_it() {
    // Naming it as searchable does not make it searched: the row is found by its
    // name, and the hash's own text finds nothing.
    let by_name = get("/admin/api/models/sencol_account?search=Ada").await;
    assert_eq!(
        by_name.body["rows"].as_array().map(Vec::len),
        Some(1),
        "{}",
        by_name.raw
    );
    let by_hash = get("/admin/api/models/sencol_account?search=never-shown").await;
    assert_eq!(
        by_hash.body["rows"].as_array().map(Vec::len),
        Some(0),
        "a sensitive column must not be searchable: {}",
        by_hash.raw
    );

    // A filter on it is refused as an unknown field, the same words as for a column
    // that does not exist.
    let filtered = get("/admin/api/models/sencol_account?filter_password_hash=x").await;
    assert_eq!(filtered.status.as_u16(), 422, "{}", filtered.raw);
    assert!(
        filtered.body["error"]["fields"]["filter_password_hash"][0].is_string(),
        "{}",
        filtered.raw
    );
}

#[tokio::test]
async fn a_write_that_names_them_changes_nothing() {
    let id: i64 = {
        boot().await;
        sqlx::query_scalar("SELECT id FROM sencol_account WHERE name = 'Ada'")
            .fetch_one(&umbral::db::pool())
            .await
            .expect("id")
    };

    let patched = write(
        Method::PATCH,
        &format!("/admin/api/models/sencol_account/{id}"),
        json!({ "name": "Ada", "password_hash": "owned" }),
    )
    .await;
    assert_eq!(patched.status.as_u16(), 422, "{}", patched.raw);
    assert_eq!(
        patched.body["error"]["code"], "validation_failed",
        "{}",
        patched.raw
    );
    assert!(
        patched.body["error"]["fields"]["password_hash"][0].is_string(),
        "{}",
        patched.raw
    );
    assert_eq!(stored("password_hash").await, HASH, "nothing was written");

    // A column named like a secret is read-only, so a save skips it: naming it is a
    // no-op, not a way to overwrite it.
    let skipped = write(
        Method::PATCH,
        &format!("/admin/api/models/sencol_account/{id}"),
        json!({ "name": "Ada", "secret_token": "owned" }),
    )
    .await;
    assert_eq!(skipped.status.as_u16(), 200, "{}", skipped.raw);
    assert_eq!(
        stored("secret_token").await,
        TOKEN,
        "a read-only column is not overwritten"
    );

    // A create cannot set either. The hash is refused as an unknown field and no row is
    // made; the read-only column is skipped, so the row is made without it.
    let refused = write(
        Method::POST,
        "/admin/api/models/sencol_account",
        json!({ "name": "Mallory", "password_hash": "owned" }),
    )
    .await;
    assert_eq!(refused.status.as_u16(), 422, "{}", refused.raw);
    assert!(
        refused.body["error"]["fields"]["password_hash"][0].is_string(),
        "{}",
        refused.raw
    );
    let mallory: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM sencol_account WHERE name = 'Mallory'")
            .fetch_one(&umbral::db::pool())
            .await
            .expect("count");
    assert_eq!(mallory, 0, "a refused create leaves no row");

    let created = write(
        Method::POST,
        "/admin/api/models/sencol_account",
        json!({ "name": "Eve", "secret_token": "owned" }),
    )
    .await;
    assert_eq!(created.status.as_u16(), 201, "{}", created.raw);
    let token: Option<String> =
        sqlx::query_scalar("SELECT secret_token FROM sencol_account WHERE name = 'Eve'")
            .fetch_one(&umbral::db::pool())
            .await
            .expect("read back");
    assert_eq!(token, None, "a create cannot set a read-only column");
}
