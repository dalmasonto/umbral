//! `GET <admin_base>/api/schema/models/{table}`: one model as the Rust struct, the `CREATE TABLE`
//! statement and the TypeScript interface, one row per field.
//!
//! The models are real (`#[derive(Model)]`, created by the migration engine), and the statement
//! the endpoint draws is compared with what the engine renders for the migration it wrote: the
//! rows put back together must be the statements `migrate` runs, on both backends, once whitespace
//! is normalised. What else is asserted is what a viewer is told: nothing about a secret column,
//! no link to a model they may not open, and no answer at all for a model they may not view.

mod api_perms;
mod api_support;

use api_perms::{grant, seed_permission};
use api_support::{Reply, get, session_cookie, session_for, sqlite_pool};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::OnceCell;

use umbral::migrate::{MigrationFile, Operation, render_operation_for};
use umbral::orm::{Choices, ForeignKey, M2M};
use umbral_admin::AdminPlugin;
use umbral_auth::{AuthPlugin, AuthUser};
use umbral_permissions::PermissionsPlugin;
use umbral_sessions::SessionsPlugin;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Choices)]
#[choices(rename_all = "lowercase")]
pub enum SmTier {
    Free,
    Pro,
}

/// A String-keyed target: a foreign key to it is a `string`, not a `number`.
#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "smowner")]
pub struct SmOwner {
    #[umbral(primary_key)]
    pub slug: String,
    #[umbral(string, unique, max_length = 40)]
    pub name: String,
}

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "smtag")]
pub struct SmTag {
    pub id: i64,
    pub label: String,
}

/// A model the restricted viewer may not view.
#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "smvault")]
pub struct SmVault {
    pub id: i64,
    pub note: String,
}

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(
    table = "smpost",
    unique_together = [["title", "owner"]],
    indexes = [["title", "score"]]
)]
pub struct SmPost {
    pub id: i64,
    #[umbral(help = "Shown in the browser tab.")]
    pub title: String,
    #[umbral(secret)]
    pub api_key: String,
    #[umbral(on_delete = "cascade")]
    pub owner: ForeignKey<SmOwner>,
    pub vault: Option<ForeignKey<SmVault>>,
    #[umbral(choices, default = "free")]
    pub tier: SmTier,
    pub score: Option<f64>,
    #[umbral(noedit, auto_now_add)]
    pub created_at: chrono::DateTime<chrono::Utc>,
    #[sqlx(skip)]
    #[umbral(m2m = "smtag")]
    pub tags: M2M<SmTag>,
}

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "smownerstats", view = "SELECT slug, name FROM smowner")]
pub struct SmOwnerStats {
    #[umbral(primary_key)]
    pub slug: String,
    pub name: String,
}

struct Fixture {
    router: axum::Router,
    superuser: String,
    /// staff who may view `smpost`, `smowner` and `smtag` only
    restricted: String,
    /// what `makemigrations` wrote: the statements `migrate` ran
    operations: Vec<Operation>,
}

static BOOT: OnceCell<Fixture> = OnceCell::const_new();

async fn boot() -> &'static Fixture {
    BOOT.get_or_init(|| async {
        let settings = umbral::Settings::from_env().expect("settings");
        let pool = sqlite_pool("api_schema_model").await;
        let app = umbral::App::builder()
            .settings(settings)
            .database("default", pool)
            .plugin(AuthPlugin::<AuthUser>::default())
            .plugin(SessionsPlugin::default().without_auto_layer())
            .plugin(PermissionsPlugin)
            .plugin(AdminPlugin::default())
            .model::<SmOwner>()
            .model::<SmTag>()
            .model::<SmVault>()
            .model::<SmPost>()
            .model::<SmOwnerStats>()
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

        let mut operations = Vec::new();
        migration_operations(&migration_dir_path, &mut operations);

        let pool = umbral::db::pool();
        for table in ["smowner", "smtag", "smvault", "smpost", "smownerstats"] {
            seed_permission(&pool, table).await;
        }
        let (_, superuser) = session_for("sm_super", true, true).await;
        let (restricted_id, restricted) = session_for("sm_restricted", true, false).await;
        for codename in ["app.view_smpost", "app.view_smowner", "app.view_smtag"] {
            grant(&pool, restricted_id, codename).await;
        }

        Fixture {
            router: app.into_router(),
            superuser,
            restricted,
            operations,
        }
    })
    .await
}

/// Every operation of every migration file under `dir` (one directory per plugin), in the order
/// the files are found.
fn migration_operations(dir: &std::path::Path, out: &mut Vec<Operation>) {
    let mut entries: Vec<_> = std::fs::read_dir(dir)
        .expect("read migrations")
        .map(|entry| entry.expect("entry").path())
        .collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            migration_operations(&path, out);
        } else if path.extension().is_some_and(|e| e == "json") {
            let file: MigrationFile =
                serde_json::from_slice(&std::fs::read(&path).expect("read migration"))
                    .expect("parse migration");
            out.extend(file.operations);
        }
    }
}

fn ok(r: &Reply) -> &Value {
    assert_eq!(r.status.as_u16(), 200, "status; body: {}", r.raw);
    assert!(r.is_json(), "must be JSON; body: {}", r.raw);
    &r.body
}

fn url(table: &str) -> String {
    format!("/admin/api/schema/models/{table}")
}

/// A row of the response by field name.
fn field<'a>(body: &'a Value, name: &str) -> &'a Value {
    body["fields"]
        .as_array()
        .expect("fields array")
        .iter()
        .find(|f| f["name"] == name)
        .unwrap_or_else(|| panic!("no field `{name}` in {body}"))
}

fn squashed(sql: &str) -> String {
    sql.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// What `migrate` runs to create `table` on `backend`, as the engine renders the migration that
/// `makemigrations` wrote, without the columns named in `leaving_out` (the ones the API hides).
/// One statement to a line, each ended with `;`.
fn real_statements(f: &Fixture, table: &str, backend: &str, leaving_out: &[&str]) -> String {
    let op = f
        .operations
        .iter()
        .find_map(|op| match op {
            Operation::CreateTable {
                table: t,
                columns,
                unique_together,
                indexes,
            } if t == table => Some(Operation::CreateTable {
                table: t.clone(),
                columns: columns
                    .iter()
                    .filter(|c| !leaving_out.contains(&c.name.as_str()))
                    .cloned()
                    .collect(),
                unique_together: unique_together.clone(),
                indexes: indexes.clone(),
            }),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no CreateTable for {table} in the migration"));
    render_operation_for(&op, backend)
        .iter()
        .map(|statement| format!("{statement};"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// The drawn statement, laid out the way the screen lays it out: `open`, the columns each on a
/// line with a comma between them, then `close`.
fn drawn_statements(body: &Value, backend: &str) -> String {
    let columns: Vec<&str> = body["fields"]
        .as_array()
        .expect("fields")
        .iter()
        .filter_map(|f| f["sql"][backend].as_str())
        .collect();
    format!(
        "{}\n{}\n{}",
        body["open"]["sql"][backend].as_str().expect("open.sql"),
        columns.join(",\n"),
        body["close"]["sql"][backend].as_str().expect("close.sql"),
    )
}

#[tokio::test]
async fn the_endpoint_requires_a_staff_session_and_hides_what_the_viewer_may_not_open() {
    let f = boot().await;

    let r = get(&f.router, &url("smpost"), None).await;
    assert_eq!(r.status.as_u16(), 401, "{}", r.raw);
    assert_eq!(r.body["error"]["code"], "unauthenticated");

    let plain = session_cookie("sm_plain", false, false).await;
    let r = get(&f.router, &url("smpost"), Some(&plain)).await;
    assert_eq!(r.status.as_u16(), 403, "{}", r.raw);

    // A model that does not exist and one the viewer may not view are the same answer, so the
    // endpoint cannot be used to learn what the sidebar hides.
    let unknown = get(&f.router, &url("nope"), Some(&f.restricted)).await;
    let hidden = get(&f.router, &url("smvault"), Some(&f.restricted)).await;
    for (r, table) in [(&unknown, "nope"), (&hidden, "smvault")] {
        assert_eq!(r.status.as_u16(), 404, "{table}: {}", r.raw);
        assert_eq!(r.body["error"]["code"], "not_found", "{table}");
        assert_eq!(
            r.body["error"]["message"],
            format!("No model with table `{table}`."),
            "{table}"
        );
    }
    // The superuser may open it.
    ok(&get(&f.router, &url("smvault"), Some(&f.superuser)).await);
}

#[tokio::test]
async fn the_rows_put_together_are_the_statements_migrate_runs() {
    let f = boot().await;
    // `smpost` has a secret column, which is left out of the drawn statement and of the real one
    // it is compared with; the rest are drawn whole.
    for (table, hidden) in [
        ("smowner", &[][..]),
        ("smtag", &[][..]),
        ("smvault", &[][..]),
        ("smpost", &["api_key"][..]),
    ] {
        let r = get(&f.router, &url(table), Some(&f.superuser)).await;
        let body = ok(&r);
        for backend in ["postgres", "sqlite"] {
            assert_eq!(
                squashed(&drawn_statements(body, backend)),
                squashed(&real_statements(f, table, backend, hidden)),
                "{table} on {backend}"
            );
        }
    }
}

#[tokio::test]
async fn a_model_is_described_with_its_owner_database_and_backends() {
    let f = boot().await;
    let r = get(&f.router, &url("smpost"), Some(&f.superuser)).await;
    let body = ok(&r);

    let model = &body["model"];
    assert_eq!(model["name"], "SmPost");
    assert_eq!(model["table"], "smpost");
    assert_eq!(model["plugin"], "app");
    assert_eq!(model["database"], "default");
    assert_eq!(model["audited"], false);
    assert_eq!(model["soft_delete"], false);
    assert_eq!(model["view"], false);
    assert_eq!(model["hidden_columns"], 1);
    assert_eq!(body["backends"], json!(["postgres", "sqlite"]));
    // The test app runs on SQLite.
    assert_eq!(body["active_backend"], "sqlite");

    assert_eq!(body["close"]["rust"], "}");
    assert_eq!(body["close"]["ts"], "}");
    assert_eq!(body["open"]["ts"], "export interface SmPost {");
    assert_eq!(body["open"]["sql"]["postgres"], "CREATE TABLE \"smpost\" (");
    assert_eq!(body["open"]["sql"]["sqlite"], "CREATE TABLE \"smpost\" (");
    let rust: Vec<&str> = body["open"]["rust"]
        .as_array()
        .expect("open.rust")
        .iter()
        .map(|l| l.as_str().expect("line"))
        .collect();
    assert_eq!(rust.first(), Some(&"#[derive(Model)]"));
    assert_eq!(rust.last(), Some(&"pub struct SmPost {"));
    assert!(rust.contains(&"#[umbral(table = \"smpost\")]"), "{rust:?}");
    assert!(
        rust.contains(&"#[umbral(unique_together = [[\"title\", \"owner\"]])]"),
        "{rust:?}"
    );
    assert!(
        rust.contains(&"#[umbral(indexes = [[\"title\", \"score\"]])]"),
        "{rust:?}"
    );
}

#[tokio::test]
async fn each_field_is_one_row_in_the_three_texts() {
    let f = boot().await;
    let r = get(&f.router, &url("smpost"), Some(&f.superuser)).await;
    let body = ok(&r);

    // Columns in declaration order, then the many-to-many fields; the secret column is not one.
    let names: Vec<&str> = body["fields"]
        .as_array()
        .expect("fields")
        .iter()
        .map(|f| f["name"].as_str().expect("name"))
        .collect();
    assert_eq!(
        names,
        [
            "id",
            "title",
            "owner",
            "vault",
            "tier",
            "score",
            "created_at",
            "tags"
        ]
    );

    let id = field(body, "id");
    assert_eq!(id["rust"]["type"], "i64");
    assert_eq!(id["ts"], "number");
    assert_eq!(id["key"], "primary");
    assert_eq!(id["default"], "Auto");
    assert_eq!(id["nullable"], false);
    assert_eq!(id["rust"]["attrs"], json!(["#[umbral(primary_key)]"]));
    assert_eq!(id["sql_type"]["postgres"], "bigserial");
    assert!(
        id["sql"]["postgres"]
            .as_str()
            .is_some_and(|s| s.starts_with("\"id\" bigserial") && s.contains("PRIMARY KEY")),
        "{id}"
    );

    let title = field(body, "title");
    assert_eq!(title["rust"]["type"], "String");
    assert_eq!(title["ts"], "string");
    assert_eq!(title["sql_type"]["postgres"], "text");
    assert_eq!(
        title["rust"]["attrs"],
        json!(["#[umbral(help = \"Shown in the browser tab.\")]"])
    );
    assert_eq!(title["notes"], json!(["Shown in the browser tab."]));

    // A foreign key to a model with a String key is a `string`, typed from the target's key.
    let owner = field(body, "owner");
    assert_eq!(owner["rust"]["type"], "ForeignKey<SmOwner>");
    assert_eq!(owner["ts"], "string");
    assert_eq!(owner["key"], "foreign");
    assert_eq!(
        owner["rust"]["target"],
        json!({ "table": "smowner", "label": "Sm owners" })
    );
    assert!(
        owner["sql"]["postgres"]
            .as_str()
            .is_some_and(|s| s.contains("REFERENCES \"smowner\"(\"slug\")")
                && s.contains("ON DELETE CASCADE")),
        "{owner}"
    );
    assert_eq!(
        owner["rust"]["attrs"],
        json!(["#[umbral(on_delete = \"cascade\")]"])
    );

    let vault = field(body, "vault");
    assert_eq!(vault["rust"]["type"], "Option<ForeignKey<SmVault>>");
    assert_eq!(vault["ts"], "number | null");
    assert_eq!(vault["nullable"], true);

    // A choices column: the union written out, and a CHECK in the constraints.
    let tier = field(body, "tier");
    assert_eq!(tier["ts"], "\"free\" | \"pro\"");
    assert_eq!(tier["default"], "free");
    assert_eq!(
        tier["rust"]["attrs"],
        json!(["#[umbral(choices, default = \"free\")]"])
    );
    assert_eq!(tier["notes"], json!(["Choices: free, pro."]));

    let score = field(body, "score");
    assert_eq!(score["rust"]["type"], "Option<f64>");
    assert_eq!(score["ts"], "number | null");

    let created = field(body, "created_at");
    assert_eq!(created["rust"]["type"], "DateTime<Utc>");
    assert_eq!(created["default"], "Set when created");
    assert_eq!(
        created["rust"]["attrs"],
        json!(["#[umbral(noedit, auto_now_add)]"])
    );
    assert_eq!(
        created["notes"],
        json!(["Set once: it cannot be changed after the record is created."])
    );

    // A many-to-many field has a type and a TypeScript array but no column.
    let tags = field(body, "tags");
    assert_eq!(tags["rust"]["type"], "M2M<SmTag>");
    assert_eq!(tags["ts"], "SmTag[]");
    assert_eq!(tags["sql"], Value::Null);
    assert_eq!(tags["sql_type"], Value::Null);
    assert_eq!(
        tags["sql_note"],
        "Stored in the join table \"smpost_tags\", not in a column here."
    );
    assert_eq!(
        tags["rust"]["target"],
        json!({ "table": "smtag", "label": "Sm tags" })
    );
}

#[tokio::test]
async fn the_constraints_are_the_ones_the_engine_puts_on_the_table() {
    let f = boot().await;
    let r = get(&f.router, &url("smpost"), Some(&f.superuser)).await;
    let body = ok(&r);
    let constraints = body["constraints"].as_array().expect("constraints");
    let has = |column: &str, kind: &str| -> &Value {
        constraints
            .iter()
            .find(|c| c["column"] == column && c["kind"] == kind)
            .unwrap_or_else(|| panic!("no {kind} constraint on {column}: {constraints:?}"))
    };
    assert_eq!(
        has("id", "primary")["detail"],
        "Identifies the record: never empty, never repeated."
    );
    let owner = has("owner", "foreign");
    assert_eq!(owner["detail"], "Foreign key to");
    assert_eq!(
        owner["target"],
        json!({ "table": "smowner", "label": "Sm owners" })
    );
    assert_eq!(has("vault", "foreign")["detail"], "Foreign key to");
    assert_eq!(has("tier", "check")["detail"], "Must be one of free, pro");
    assert_eq!(
        has("title, owner", "unique")["detail"],
        "Together these columns are unique: title, owner."
    );
}

#[tokio::test]
async fn a_link_is_made_only_to_a_model_the_viewer_may_open() {
    let f = boot().await;
    let r = get(&f.router, &url("smpost"), Some(&f.restricted)).await;
    let body = ok(&r);

    // The column is still there, as it is in the table; only the way to open its target is not.
    // The type text and the SQL still name the model it points to (the table has that
    // `REFERENCES`, and the type is the column's type), so only the LINK is withheld.
    let vault = field(body, "vault");
    assert_eq!(vault["rust"]["type"], "Option<ForeignKey<SmVault>>");
    assert_eq!(vault["ts"], "number | null");
    for backend in ["postgres", "sqlite"] {
        assert!(
            vault["sql"][backend]
                .as_str()
                .is_some_and(|sql| sql.contains("REFERENCES \"smvault\"(\"id\")")),
            "{backend}: the column still names its target: {vault}"
        );
    }
    assert_eq!(vault["rust"]["target"], Value::Null);
    let constraint = body["constraints"]
        .as_array()
        .expect("constraints")
        .iter()
        .find(|c| c["column"] == "vault" && c["kind"] == "foreign")
        .expect("foreign key constraint on vault");
    assert_eq!(constraint["target"], Value::Null);
    assert_eq!(constraint["detail"], "Foreign key to \"smvault\"");

    // What they may open keeps its link.
    assert_eq!(
        field(body, "owner")["rust"]["target"],
        json!({ "table": "smowner", "label": "Sm owners" })
    );
}

#[tokio::test]
async fn a_secret_column_is_never_named() {
    let f = boot().await;
    for cookie in [&f.superuser, &f.restricted] {
        let r = get(&f.router, &url("smpost"), Some(cookie)).await;
        let body = ok(&r);
        assert!(
            !r.raw.contains("api_key"),
            "the secret column's name is in the response: {}",
            r.raw
        );
        assert_eq!(body["model"]["hidden_columns"], 1);
    }
}

#[tokio::test]
async fn a_view_has_rows_but_no_statement_to_draw() {
    let f = boot().await;
    let r = get(&f.router, &url("smownerstats"), Some(&f.superuser)).await;
    let body = ok(&r);
    assert_eq!(body["model"]["view"], true);
    for backend in ["postgres", "sqlite"] {
        assert_eq!(body["open"]["sql"][backend], Value::Null);
        assert_eq!(body["close"]["sql"][backend], Value::Null);
    }
    let name = field(body, "name");
    assert_eq!(name["sql"], Value::Null);
    assert_eq!(
        name["sql_note"],
        "A column of the view's SELECT, not of a table."
    );
    assert_eq!(name["rust"]["type"], "String");
    assert_eq!(name["ts"], "string");
    let rust = body["open"]["rust"].as_array().expect("open.rust");
    assert!(
        rust.iter().any(|l| l
            .as_str()
            .is_some_and(|l| l == "#[umbral(view = \"SELECT slug, name FROM smowner\")]")),
        "{rust:?}"
    );
}
