#![allow(dead_code, private_interfaces)]
//! A NEW inline row whose child has a REQUIRED (not null, no default) file or image column.
//!
//! The inline editor has no control for a file column (gaps8 #111), so a row added in place
//! can never carry its picture, and the server has to say so BY NAME: on the row's own
//! field, in a sentence a person can read, with the whole save rolled back. Before this, a
//! row that left the column out (or sent `""`) came back as one non-field message,
//! `Inline `reqpic` row 1 could not be saved: umbral::orm::write: 1 validation error(s)`:
//! nothing was written, but nothing said which field, and the text was ours, not theirs.
//!
//! These pin, against real rows:
//!
//! - a new row with no value for the required column (the key left out, `null`, or `""`) is
//!   refused on `inlines.<inline>.<n>.<column>` with "This file is required.", at the row's
//!   own position, and nothing in the request is written, not even the rows before it;
//! - an existing row whose stored file is cleared keeps its own sentence ("…so it cannot be
//!   removed.");
//! - a link satisfies the column, and an optional file column may be left out;
//! - no row error reaches a response as the ORM's own text: a missing required text column,
//!   a value another row holds in a unique column, are keyed on their field.

mod api_support;

use api_support::{Browser, Reply, signed_in, sqlite_pool};
use axum::http::Method;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::OnceCell;

use umbral::orm::{ForeignKey, ImageField};
use umbral::plugin::Plugin;
use umbral::storage::{Storage, StorageError, StoredFile, set_storage};
use umbral_admin::{AdminModel, AdminPlugin, InlineKind, InlineModel};
use umbral_auth::{AuthPlugin, AuthUser};
use umbral_sessions::SessionsPlugin;

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "reqowner")]
struct ReqOwner {
    id: i64,
    #[umbral(max_length = 20, unique)]
    name: String,
}

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "reqpic")]
struct ReqPic {
    id: i64,
    owner: ForeignKey<ReqOwner>,
    #[umbral(max_length = 20)]
    caption: String,
    /// Required: not null, no default.
    image: ImageField,
    /// Optional.
    thumb: Option<ImageField>,
    /// Unique, so a second row with the same value is refused by the database.
    #[umbral(max_length = 20, unique)]
    code: Option<String>,
}

#[derive(Debug)]
struct NoFiles;

#[umbral::storage::async_trait]
impl Storage for NoFiles {
    async fn store(&self, _: &str, _: &str, _: &[u8]) -> Result<StoredFile, StorageError> {
        Err(StorageError::Backend("not used".into()))
    }
    async fn retrieve(&self, _: &str) -> Result<Vec<u8>, StorageError> {
        Err(StorageError::NotFound)
    }
    async fn delete(&self, _: &str) -> Result<(), StorageError> {
        Ok(())
    }
    fn url(&self, key: &str) -> String {
        format!("https://cdn.test/{key}")
    }
}

struct NoFilesPlugin;

impl Plugin for NoFilesPlugin {
    fn name(&self) -> &'static str {
        "no_files"
    }
    fn provides_storage(&self) -> bool {
        true
    }
    fn on_ready(
        &self,
        _ctx: &umbral::plugin::AppContext,
    ) -> Result<(), umbral::plugin::PluginError> {
        set_storage(std::sync::Arc::new(NoFiles));
        Ok(())
    }
}

struct Fixture {
    router: axum::Router,
    staff: Browser,
}

static BOOT: OnceCell<Fixture> = OnceCell::const_new();

async fn boot() -> &'static Fixture {
    BOOT.get_or_init(|| async {
        let settings = umbral::Settings::from_env().expect("settings");
        let pool = sqlite_pool("api_inline_required_file").await;
        let owners = AdminModel::new("reqowner").inlines(vec![
            InlineModel::new("reqpic", "owner", &["caption", "image", "thumb", "code"])
                .kind(InlineKind::Tabular)
                .extra(1),
        ]);
        let app = umbral::App::builder()
            .settings(settings)
            .database("default", pool)
            .plugin(AuthPlugin::<AuthUser>::default())
            .plugin(SessionsPlugin::default().without_auto_layer())
            .plugin(NoFilesPlugin)
            .plugin(AdminPlugin::default().register(owners))
            .model::<ReqOwner>()
            .model::<ReqPic>()
            .build()
            .expect("App::build");
        umbral::migrate::create_tables_for_tests()
            .await
            .expect("create the test schema");
        let router = app.into_router();
        let staff = signed_in(&router, "req_staff", true, false).await;
        Fixture { router, staff }
    })
    .await
}

async fn seed_owner(name: &str) -> i64 {
    boot().await;
    sqlx::query("INSERT INTO reqowner (name) VALUES (?)")
        .bind(name)
        .execute(&umbral::db::pool())
        .await
        .expect("seed owner")
        .last_insert_rowid()
}

/// A child row as it was stored, bypassing the API.
async fn seed_pic(owner: i64, caption: &str, image: &str, code: Option<&str>) -> i64 {
    boot().await;
    sqlx::query("INSERT INTO reqpic (owner, caption, image, code) VALUES (?, ?, ?, ?)")
        .bind(owner)
        .bind(caption)
        .bind(image)
        .bind(code)
        .execute(&umbral::db::pool())
        .await
        .expect("seed pic")
        .last_insert_rowid()
}

/// `(caption, image)` of every child row of `owner`.
async fn pic_rows(owner: i64) -> Vec<(String, String)> {
    boot().await;
    sqlx::query_as("SELECT caption, image FROM reqpic WHERE owner = ? ORDER BY id")
        .bind(owner)
        .fetch_all(&umbral::db::pool())
        .await
        .expect("read pics")
}

async fn patch_owner(id: i64, body: Value) -> Reply {
    let f = boot().await;
    f.staff
        .send(
            &f.router,
            Method::PATCH,
            &format!("/admin/api/models/reqowner/{id}"),
            Some(body),
        )
        .await
}

fn rows_body(rows: Vec<Value>) -> Value {
    json!({ "inlines": { "reqpic": rows } })
}

fn no_rows() -> Vec<(String, String)> {
    Vec::new()
}

fn field_errors(r: &Reply, key: &str) -> Value {
    r.body["error"]["fields"][key].clone()
}

/// Every sentence the response carries, field errors and non-field alike.
fn every_message(r: &Reply) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    if let Some(fields) = r.body["error"]["fields"].as_object() {
        for messages in fields.values() {
            for m in messages.as_array().into_iter().flatten() {
                out.extend(m.as_str().map(str::to_string));
            }
        }
    }
    for m in r.body["error"]["non_field"]
        .as_array()
        .into_iter()
        .flatten()
    {
        out.extend(m.as_str().map(str::to_string));
    }
    out
}

/// None of the sentences is the ORM's, the driver's or the table's own text.
fn assert_readable(r: &Reply) {
    for message in every_message(r) {
        for leaked in [
            "umbral::orm",
            "validation error(s)",
            "sqlx",
            "UNIQUE constraint",
            "reqpic.",
        ] {
            assert!(
                !message.contains(leaked),
                "`{message}` is not a sentence a person can read ({leaked} leaked): {}",
                r.raw
            );
        }
    }
}

const LINK: &str = "https://pics.example.com/front.png";

#[tokio::test]
async fn a_new_row_with_no_picture_is_refused_on_its_own_field_and_nothing_is_written() {
    for (label, row) in [
        ("key left out", json!({ "caption": "front" })),
        ("null", json!({ "caption": "front", "image": null })),
        ("empty string", json!({ "caption": "front", "image": "" })),
    ] {
        let owner = seed_owner(&format!("none-{label}")).await;
        let r = patch_owner(owner, rows_body(vec![row])).await;
        assert_eq!(r.status.as_u16(), 422, "{label}: {}", r.raw);
        assert_eq!(
            field_errors(&r, "inlines.reqpic.0.image"),
            json!(["This file is required."]),
            "{label}: {}",
            r.raw
        );
        assert_eq!(
            r.body["error"]["non_field"],
            json!([]),
            "{label}: the refusal is on the field, not the form: {}",
            r.raw
        );
        assert_readable(&r);
        assert_eq!(
            pic_rows(owner).await,
            no_rows(),
            "{label}: nothing was written"
        );
    }
}

#[tokio::test]
async fn the_refusal_names_the_rows_own_position_and_rolls_back_the_rows_before_it() {
    let owner = seed_owner("position").await;
    let r = patch_owner(
        owner,
        rows_body(vec![
            json!({ "caption": "first", "image": LINK }),
            json!({ "caption": "second" }),
        ]),
    )
    .await;
    assert_eq!(r.status.as_u16(), 422, "{}", r.raw);
    assert_eq!(
        field_errors(&r, "inlines.reqpic.1.image"),
        json!(["This file is required."]),
        "{}",
        r.raw
    );
    assert!(
        field_errors(&r, "inlines.reqpic.0.image").is_null(),
        "the row that had its picture is not blamed: {}",
        r.raw
    );
    assert_eq!(
        pic_rows(owner).await,
        no_rows(),
        "the good row is not saved on its own"
    );
}

#[tokio::test]
async fn a_link_satisfies_the_required_picture_and_an_optional_one_may_be_left_out() {
    let owner = seed_owner("with-link").await;
    let r = patch_owner(
        owner,
        rows_body(vec![json!({ "caption": "front", "image": LINK })]),
    )
    .await;
    assert_eq!(r.status.as_u16(), 200, "{}", r.raw);
    assert_eq!(
        pic_rows(owner).await,
        vec![("front".to_string(), LINK.to_string())]
    );
}

#[tokio::test]
async fn an_existing_row_cannot_have_its_stored_picture_cleared() {
    let owner = seed_owner("clear").await;
    let id = seed_pic(owner, "kept", "pics/kept.png", None).await;
    let r = patch_owner(
        owner,
        rows_body(vec![json!({ "id": id, "caption": "kept", "image": null })]),
    )
    .await;
    assert_eq!(r.status.as_u16(), 422, "{}", r.raw);
    assert_eq!(
        field_errors(&r, "inlines.reqpic.0.image"),
        json!(["This file is required, so it cannot be removed."]),
        "{}",
        r.raw
    );
    assert_eq!(
        pic_rows(owner).await,
        vec![("kept".to_string(), "pics/kept.png".to_string())],
        "the stored file is untouched"
    );
}

#[tokio::test]
async fn a_missing_required_text_column_is_refused_on_its_field_in_words() {
    let owner = seed_owner("no-caption").await;
    let r = patch_owner(owner, rows_body(vec![json!({ "image": LINK })])).await;
    assert_eq!(r.status.as_u16(), 422, "{}", r.raw);
    assert_eq!(
        field_errors(&r, "inlines.reqpic.0.caption"),
        json!(["This field is required."]),
        "{}",
        r.raw
    );
    assert_readable(&r);
    assert_eq!(pic_rows(owner).await, no_rows());
}

#[tokio::test]
async fn a_value_another_row_holds_in_a_unique_column_is_refused_on_its_field_in_words() {
    let owner = seed_owner("unique").await;
    seed_pic(owner, "old", "pics/old.png", Some("DUP")).await;
    let r = patch_owner(
        owner,
        rows_body(vec![
            json!({ "caption": "new", "image": LINK, "code": "DUP" }),
        ]),
    )
    .await;
    assert_eq!(r.status.as_u16(), 422, "{}", r.raw);
    assert_readable(&r);
    assert_eq!(
        field_errors(&r, "inlines.reqpic.0.code"),
        json!(["Another record already has this value."]),
        "refused on the row's own `code` field, naming no column: {}",
        r.raw
    );
    assert_eq!(
        pic_rows(owner).await,
        vec![("old".to_string(), "pics/old.png".to_string())],
        "nothing new was written"
    );
}
