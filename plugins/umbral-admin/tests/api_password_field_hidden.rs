//! A model whose `AdminModel::password_field("pw")` names a column that is
//! NOT called `password_hash` and NOT marked `#[umbral(secret)]` must never
//! leak that column on any admin read path: schema, list, record, options, or
//! history (gaps8 #85).

#![allow(dead_code)]

mod api_support;

use api_support::{Browser, signed_in, sqlite_pool};
use axum::http::Method;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::OnceCell;
use umbral::orm::{ForeignKey, Model};

use umbral_admin::{AdminModel, AdminPlugin};
use umbral_auth::{AuthPlugin, AuthUser};
use umbral_permissions::PermissionsPlugin;
use umbral_sessions::SessionsPlugin;

/// A model whose password column is named `pw` (not `password_hash` and not
/// `#[umbral(secret)]`) and is placed as the first text column so a naive
/// label lookup would pick it.
#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "pw_box")]
struct PwBox {
    id: i64,
    pw: String,
    label: String,
}

/// A model referencing `pw_box` so we can exercise `/options` and `/options/resolve`.
#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "pw_ref")]
struct PwRef {
    id: i64,
    target: Option<ForeignKey<PwBox>>,
    #[umbral(string)]
    note: String,
}

struct Fixture {
    router: axum::Router,
    root: Browser,
}

static BOOT: OnceCell<Fixture> = OnceCell::const_new();

const SECRET_VALUE: &str = "super-secret-pw-value-99";
const STRONG: &str = "Correct-Horse-9-Battery!";

async fn boot() -> &'static Fixture {
    BOOT.get_or_init(|| async {
        let settings = umbral::Settings::from_env().expect("settings");
        let pool = sqlite_pool("api_password_field_hidden").await;
        let app = umbral::App::builder()
            .settings(settings)
            .database("default", pool)
            .plugin(AuthPlugin::<AuthUser>::default())
            .plugin(SessionsPlugin::default().without_auto_layer())
            .plugin(PermissionsPlugin)
            .plugin(
                AdminPlugin::default()
                    .register(
                        AdminModel::new("pw_box")
                            .password_field("pw")
                            .list_display(&["pw", "label"])
                            .list_filter(&["pw"])
                            .search_fields(&["label"]),
                    )
                    .register(AdminModel::new("pw_ref")),
            )
            .model::<PwBox>()
            .model::<PwRef>()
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
        let root = signed_in(&router, "pw_hidden_root", true, true).await;
        Fixture { router, root }
    })
    .await
}

#[tokio::test]
async fn password_field_not_named_password_hash_is_hidden_on_every_read_path() {
    let f = boot().await;

    // 1. Insert a row via POST so a real hash exists and a history entry is recorded.
    let created = f
        .root
        .send(
            &f.router,
            Method::POST,
            "/admin/api/models/pw_box",
            Some(json!({
                "label": "Alpha Box",
                "password": STRONG,
                "password_confirm": STRONG
            })),
        )
        .await;
    assert_eq!(created.status.as_u16(), 201, "{}", created.raw);
    let id = created.body["record"]["id"].as_i64().expect("id");

    // 2. Overwrite `pw` directly with a distinctive marker so any leak stands out.
    sqlx::query("UPDATE pw_box SET pw = ? WHERE id = ?")
        .bind(SECRET_VALUE)
        .bind(id)
        .execute(&umbral::db::pool())
        .await
        .expect("update pw");

    // 3. Schema: `pw` is not in `fields` or `list.display` (write-only `password` is in `fields`).
    let schema = f
        .root
        .get(&f.router, "/admin/api/models/pw_box/schema")
        .await;
    assert_eq!(schema.status.as_u16(), 200, "{}", schema.raw);
    let field_names: Vec<&str> = schema.body["fields"]
        .as_array()
        .expect("fields")
        .iter()
        .filter_map(|f| f["name"].as_str())
        .collect();
    assert!(
        !field_names.contains(&"pw"),
        "schema fields leaked `pw`: {field_names:?}"
    );
    assert!(
        field_names.contains(&"password"),
        "expected write-only `password` field: {field_names:?}"
    );
    let display: Vec<&str> = schema.body["list"]["display"]
        .as_array()
        .expect("list.display")
        .iter()
        .filter_map(Value::as_str)
        .collect();
    assert!(
        !display.contains(&"pw"),
        "schema list.display leaked `pw`: {display:?}"
    );

    // 4. List: `columns`, `facets`, and `rows` omit `pw` and its value.
    let list = f.root.get(&f.router, "/admin/api/models/pw_box").await;
    assert_eq!(list.status.as_u16(), 200, "{}", list.raw);
    assert!(
        !list.raw.contains(SECRET_VALUE),
        "list leaked secret value: {}",
        list.raw
    );
    let col_keys: Vec<&str> = list.body["columns"]
        .as_array()
        .expect("columns")
        .iter()
        .filter_map(|c| c["key"].as_str())
        .collect();
    assert!(
        !col_keys.contains(&"pw"),
        "list columns leaked `pw`: {col_keys:?}"
    );
    let row = &list.body["rows"][0];
    assert!(row.get("pw").is_none(), "list row leaked `pw`: {row}");
    let facet_fields: Vec<&str> = list.body["facets"]
        .as_array()
        .expect("facets")
        .iter()
        .filter_map(|f| f["field"].as_str())
        .collect();
    assert!(
        !facet_fields.contains(&"pw"),
        "list facets leaked `pw`: {facet_fields:?}"
    );

    // Sorting by `pw` is refused like an unknown column.
    let sorted = f
        .root
        .get(&f.router, "/admin/api/models/pw_box?sort=pw")
        .await;
    assert_eq!(sorted.status.as_u16(), 422, "{}", sorted.raw);

    // 5. Record: `record` omits `pw` and its value.
    let record = f
        .root
        .get(&f.router, &format!("/admin/api/models/pw_box/{id}"))
        .await;
    assert_eq!(record.status.as_u16(), 200, "{}", record.raw);
    assert!(
        !record.raw.contains(SECRET_VALUE),
        "record leaked secret value: {}",
        record.raw
    );
    assert!(
        record.body["record"].get("pw").is_none(),
        "record JSON leaked `pw`: {}",
        record.raw
    );

    // 6. Options & resolve: label must not fall back to `pw`!
    let opts = f
        .root
        .get(&f.router, "/admin/api/models/pw_ref/target/options")
        .await;
    assert_eq!(opts.status.as_u16(), 200, "{}", opts.raw);
    assert!(
        !opts.raw.contains(SECRET_VALUE),
        "options leaked secret value: {}",
        opts.raw
    );
    let resolve = f
        .root
        .get(
            &f.router,
            &format!("/admin/api/models/pw_ref/target/options/resolve?ids[]={id}"),
        )
        .await;
    assert_eq!(resolve.status.as_u16(), 200, "{}", resolve.raw);
    assert!(
        !resolve.raw.contains(SECRET_VALUE),
        "options/resolve leaked secret value: {}",
        resolve.raw
    );
    assert!(
        resolve.raw.contains("Alpha Box"),
        "expected option label to use `label`, got: {}",
        resolve.raw
    );

    // 7. History: never mentions `pw` or its secret value.
    let history = f
        .root
        .get(&f.router, &format!("/admin/api/models/pw_box/{id}/history"))
        .await;
    assert_eq!(history.status.as_u16(), 200, "{}", history.raw);
    assert!(
        !history.raw.contains(SECRET_VALUE),
        "history leaked secret value: {}",
        history.raw
    );
    assert!(
        !history.raw.contains("\"pw\""),
        "history leaked `pw`: {}",
        history.raw
    );
    let _ = PwBox::TABLE;
}
