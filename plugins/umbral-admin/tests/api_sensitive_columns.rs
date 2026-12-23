//! A column with a sensitive NAME is hidden and unwritable, with no attribute.
//!
//! `password_hash`, `password`, `salt` and anything starting `secret` are treated as
//! secrets by name, so a model that forgot `#[umbral(secret)]` still cannot leak or
//! be mass-assigned through the admin. `api_records.rs`, `api_schema.rs` and
//! `api_list_filters.rs` pin the attribute (`#[umbral(secret)]`); this pins the
//! default, which the template admin's tests used to cover only by rendering the
//! edit form with the field disabled:
//!
//! - the schema and the list never describe or return such a column;
//! - a search or a filter cannot reach it, so it is never an extraction oracle;
//! - a write that names it is refused as an unknown field, and nothing is written.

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
    password_hash: String,
    secret_token: String,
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
    sqlx::query_scalar(&format!(
        "SELECT {column} FROM sencol_account WHERE name = 'Ada'"
    ))
    .fetch_one(&umbral::db::pool())
    .await
    .expect("read back")
}

#[tokio::test]
async fn the_schema_and_the_list_never_carry_such_a_column() {
    let schema = get("/admin/api/models/sencol_account/schema").await;
    assert_eq!(schema.status.as_u16(), 200, "{}", schema.raw);
    let fields: Vec<&str> = schema.body["fields"]
        .as_array()
        .expect("fields")
        .iter()
        .filter_map(|f| f["name"].as_str())
        .collect();
    assert!(fields.contains(&"name"), "{fields:?}");
    for hidden in ["password_hash", "secret_token"] {
        assert!(
            !fields.contains(&hidden),
            "{hidden} was described: {fields:?}"
        );
    }

    let list = get("/admin/api/models/sencol_account").await;
    assert_eq!(list.status.as_u16(), 200, "{}", list.raw);
    for leak in [HASH, TOKEN, "password_hash", "secret_token"] {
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
async fn a_write_that_names_it_is_refused_and_writes_nothing() {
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

    let created = write(
        Method::POST,
        "/admin/api/models/sencol_account",
        json!({ "name": "Mallory", "secret_token": "owned" }),
    )
    .await;
    assert_eq!(created.status.as_u16(), 422, "{}", created.raw);
    assert!(
        created.body["error"]["fields"]["secret_token"][0].is_string(),
        "{}",
        created.raw
    );
    let mallory: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM sencol_account WHERE name = 'Mallory'")
            .fetch_one(&umbral::db::pool())
            .await
            .expect("count");
    assert_eq!(mallory, 0, "a refused create leaves no row");
}
