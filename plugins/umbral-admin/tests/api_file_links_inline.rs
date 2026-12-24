#![allow(dead_code, private_interfaces)]
//! A file or image column in an INLINE row is written under the same rules as one on the
//! record itself.
//!
//! Inline rows are written through the form path, which refuses a malformed key and a link
//! that is not a valid `https://` one, but takes any WELL-FORMED storage key: a client could
//! point a child row at somebody else's stored file by naming its key, which the record's
//! own file column never allowed. What these pin, against real rows:
//!
//! - an `https://` link is stored as given, and is read back as a link;
//! - anything else that is a string (a key, a path, another scheme) is refused under the
//!   row's own field name, in the sentences the record's file field uses, and nothing is
//!   stored;
//! - a column that turned links off refuses a new link, and the link object a read returned
//!   means "unchanged" on it;
//! - a row holding a value written before the column was a file field is read as
//!   `{ kind: "invalid" }`, can be echoed back with the record unchanged, and can be
//!   cleared.

mod api_support;

use api_support::{Browser, Reply, signed_in, sqlite_pool};
use axum::http::Method;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::OnceCell;

use umbral::orm::{FileField, ForeignKey, ImageField};
use umbral::plugin::Plugin;
use umbral::storage::{Storage, StorageError, StoredFile, set_storage};
use umbral_admin::{AdminModel, AdminPlugin, InlineKind, InlineModel};
use umbral_auth::{AuthPlugin, AuthUser};
use umbral_sessions::SessionsPlugin;

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "inlowner")]
struct InlOwner {
    id: i64,
    #[umbral(max_length = 20, unique)]
    name: String,
    /// Set once: the record itself, not an inline row, holds a read-only file column.
    #[umbral(noedit)]
    seal: Option<FileField>,
}

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "inldoc")]
struct InlDoc {
    id: i64,
    owner: ForeignKey<InlOwner>,
    #[umbral(max_length = 20)]
    label: String,
    /// Takes a link.
    attachment: Option<FileField>,
    /// Takes an upload only.
    #[umbral(nolink)]
    cover: Option<ImageField>,
}

/// Storage that is only here so the boot check finds a backend: no test stores a file.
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
        let pool = sqlite_pool("api_file_links_inline").await;
        let owners = AdminModel::new("inlowner").inlines(vec![
            InlineModel::new("inldoc", "owner", &["label", "attachment", "cover"])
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
            .model::<InlOwner>()
            .model::<InlDoc>()
            .build()
            .expect("App::build");
        umbral::migrate::create_tables_for_tests()
            .await
            .expect("create the test schema");
        let router = app.into_router();
        let staff = signed_in(&router, "inl_files_staff", true, false).await;
        Fixture { router, staff }
    })
    .await
}

async fn seed_owner(name: &str) -> i64 {
    boot().await;
    sqlx::query("INSERT INTO inlowner (name) VALUES (?)")
        .bind(name)
        .execute(&umbral::db::pool())
        .await
        .expect("seed owner")
        .last_insert_rowid()
}

/// A child row with the given raw `attachment` and `cover`, written the way a plain text
/// column was written before it became a file field: straight into the table.
async fn seed_doc(owner: i64, label: &str, attachment: Option<&str>, cover: Option<&str>) -> i64 {
    boot().await;
    sqlx::query("INSERT INTO inldoc (owner, label, attachment, cover) VALUES (?, ?, ?, ?)")
        .bind(owner)
        .bind(label)
        .bind(attachment)
        .bind(cover)
        .execute(&umbral::db::pool())
        .await
        .expect("seed doc")
        .last_insert_rowid()
}

/// `(label, attachment, cover)` of one child row, straight from the table.
async fn doc(id: i64) -> Option<(String, Option<String>, Option<String>)> {
    boot().await;
    sqlx::query_as("SELECT label, attachment, cover FROM inldoc WHERE id = ?")
        .bind(id)
        .fetch_optional(&umbral::db::pool())
        .await
        .expect("read doc")
        // A cleared column is NULL or the empty string, depending on the write path.
        .map(
            |(label, attachment, cover): (String, Option<String>, Option<String>)| {
                (
                    label,
                    attachment.filter(|v| !v.is_empty()),
                    cover.filter(|v| !v.is_empty()),
                )
            },
        )
}

async fn doc_count(owner: i64) -> i64 {
    boot().await;
    sqlx::query_scalar("SELECT COUNT(*) FROM inldoc WHERE owner = ?")
        .bind(owner)
        .fetch_one(&umbral::db::pool())
        .await
        .expect("count docs")
}

async fn patch_owner(id: i64, body: Value) -> Reply {
    let f = boot().await;
    f.staff
        .send(
            &f.router,
            Method::PATCH,
            &format!("/admin/api/models/inlowner/{id}"),
            Some(body),
        )
        .await
}

async fn read_owner(id: i64) -> Reply {
    let f = boot().await;
    f.staff
        .get(&f.router, &format!("/admin/api/models/inlowner/{id}"))
        .await
}

fn field_errors(r: &Reply, key: &str) -> Value {
    r.body["error"]["fields"][key].clone()
}

const LINK: &str = "https://docs.example.com/files/spec.pdf";

#[tokio::test]
async fn an_inline_row_takes_a_link_and_stores_it_as_given() {
    let owner = seed_owner("inl-link").await;
    let r = patch_owner(
        owner,
        json!({ "inlines": { "inldoc": [ { "label": "spec", "attachment": LINK } ] } }),
    )
    .await;
    assert_eq!(r.status.as_u16(), 200, "body: {}", r.raw);

    let row = r.body["inlines"][0]["rows"][0].clone();
    assert_eq!(
        row["attachment"],
        json!({ "kind": "link", "url": LINK, "host": "docs.example.com" }),
        "read back as a link: {}",
        r.raw
    );
    let id = row["id"].as_i64().expect("the new row's id");
    assert_eq!(
        doc(id).await,
        Some(("spec".to_string(), Some(LINK.to_string()), None)),
        "the column holds exactly what was given"
    );
}

#[tokio::test]
async fn an_inline_row_refuses_a_string_that_is_not_a_link_and_stores_nothing() {
    let owner = seed_owner("inl-refuse").await;
    let key = "inlines.inldoc.0.attachment";
    for (value, sentence) in [
        (
            "/etc/passwd",
            "Upload a file, send an https link, or send null to remove it.",
        ),
        (
            "uploads/somebody-elses-file.pdf",
            "Upload a file, send an https link, or send null to remove it.",
        ),
        (
            "http://docs.example.com/a.pdf",
            "The link must start with https://",
        ),
        ("javascript:alert(1)", "The link must start with https://"),
        (
            "https://user:secret@docs.example.com/a.pdf",
            "The link must not contain a user name or password.",
        ),
    ] {
        let r = patch_owner(
            owner,
            json!({ "inlines": { "inldoc": [ { "label": "bad", "attachment": value } ] } }),
        )
        .await;
        assert_eq!(r.status.as_u16(), 422, "{value}: {}", r.raw);
        assert_eq!(field_errors(&r, key), json!([sentence]), "{value}");
    }
    assert_eq!(doc_count(owner).await, 0, "nothing was stored");
}

#[tokio::test]
async fn an_inline_column_that_turned_links_off_refuses_a_new_link() {
    let owner = seed_owner("inl-nolink").await;
    let r = patch_owner(
        owner,
        json!({ "inlines": { "inldoc": [
            { "label": "cover", "cover": "https://img.example.com/c.png" },
        ] } }),
    )
    .await;
    assert_eq!(r.status.as_u16(), 422, "body: {}", r.raw);
    assert_eq!(
        field_errors(&r, "inlines.inldoc.0.cover"),
        json!(["This field does not take a link."])
    );
    assert_eq!(doc_count(owner).await, 0);
}

#[tokio::test]
async fn an_inline_row_holding_a_legacy_value_is_read_echoed_back_and_cleared() {
    let owner = seed_owner("inl-legacy").await;
    let id = seed_doc(
        owner,
        "legacy",
        Some("/static/x.png"),
        Some("http://img.example.com/old.png"),
    )
    .await;

    // Reading never fails and says what the value is.
    let seen = read_owner(owner).await;
    assert_eq!(seen.status.as_u16(), 200, "body: {}", seen.raw);
    let row = seen.body["inlines"][0]["rows"][0].clone();
    assert_eq!(
        row["attachment"],
        json!({ "kind": "invalid", "value": "/static/x.png" })
    );
    assert_eq!(
        row["cover"],
        json!({ "kind": "invalid", "value": "http://img.example.com/old.png" })
    );

    // The rows sent back as they were read, with the label changed: saved, and the
    // legacy values are untouched.
    let mut echoed = seen.body["inlines"][0]["rows"].clone();
    echoed[0]["label"] = json!("renamed");
    let saved = patch_owner(owner, json!({ "inlines": { "inldoc": echoed } })).await;
    assert_eq!(saved.status.as_u16(), 200, "body: {}", saved.raw);
    assert_eq!(
        doc(id).await,
        Some((
            "renamed".to_string(),
            Some("/static/x.png".to_string()),
            Some("http://img.example.com/old.png".to_string())
        )),
        "an echoed legacy value is unchanged, not rewritten"
    );

    // A NEW value that breaks the rule is still refused.
    let refused = patch_owner(
        owner,
        json!({ "inlines": { "inldoc": [ { "id": id, "attachment": "/static/y.png" } ] } }),
    )
    .await;
    assert_eq!(refused.status.as_u16(), 422, "body: {}", refused.raw);
    assert_eq!(
        doc(id).await.map(|d| d.1),
        Some(Some("/static/x.png".to_string()))
    );

    // Null clears it.
    let cleared = patch_owner(
        owner,
        json!({ "inlines": { "inldoc": [ { "id": id, "attachment": null, "cover": null } ] } }),
    )
    .await;
    assert_eq!(cleared.status.as_u16(), 200, "body: {}", cleared.raw);
    assert_eq!(
        doc(id).await,
        Some(("renamed".to_string(), None, None)),
        "a legacy value can be cleared"
    );
}

#[tokio::test]
async fn an_inline_link_read_back_is_unchanged_on_a_column_that_turned_links_off() {
    let owner = seed_owner("inl-echo").await;
    // How a link got into a column that took links before it opted out.
    let id = seed_doc(
        owner,
        "held",
        None,
        Some("https://img.example.com/held.png"),
    )
    .await;

    let seen = read_owner(owner).await;
    let mut echoed = seen.body["inlines"][0]["rows"].clone();
    assert_eq!(
        echoed[0]["cover"],
        json!({ "kind": "link", "url": "https://img.example.com/held.png", "host": "img.example.com" })
    );
    echoed[0]["label"] = json!("held, renamed");
    let saved = patch_owner(owner, json!({ "inlines": { "inldoc": echoed } })).await;
    assert_eq!(saved.status.as_u16(), 200, "body: {}", saved.raw);
    assert_eq!(
        doc(id).await,
        Some((
            "held, renamed".to_string(),
            None,
            Some("https://img.example.com/held.png".to_string())
        ))
    );
}

// ---------------------------------------------------------------------------
// A `noedit` file column on the record itself (gaps8 #104 meets #1719)
// ---------------------------------------------------------------------------

async fn seed_sealed_owner(name: &str, seal: &str) -> i64 {
    boot().await;
    sqlx::query("INSERT INTO inlowner (name, seal) VALUES (?, ?)")
        .bind(name)
        .bind(seal)
        .execute(&umbral::db::pool())
        .await
        .expect("seed sealed owner")
        .last_insert_rowid()
}

async fn seal_of(id: i64) -> Option<String> {
    boot().await;
    sqlx::query_scalar("SELECT seal FROM inlowner WHERE id = ?")
        .bind(id)
        .fetch_one(&umbral::db::pool())
        .await
        .expect("read seal")
}

const NOEDIT_CHANGED: &str = "This field cannot be changed after it is created.";

/// A set-once file column that holds a value written before the column was a file field:
/// the descriptor a read returned is its own echo (nothing to judge, nothing written),
/// while a different value is a change like any other and is refused as one.
#[tokio::test]
async fn a_set_once_file_column_holding_a_legacy_value_accepts_its_echo_and_refuses_a_change() {
    let owner = seed_sealed_owner("noedit-legacy", "/static/seal.png").await;

    let seen = read_owner(owner).await;
    assert_eq!(
        seen.body["record"]["seal"],
        json!({ "kind": "invalid", "value": "/static/seal.png" })
    );

    // The record as it was read, with another column changed: saved, seal untouched.
    let mut echoed = seen.body["record"].clone();
    echoed["name"] = json!("noedit-legacy-2");
    let saved = patch_owner(owner, echoed).await;
    assert_eq!(saved.status.as_u16(), 200, "body: {}", saved.raw);
    assert_eq!(saved.body["record"]["name"], "noedit-legacy-2");
    assert_eq!(seal_of(owner).await.as_deref(), Some("/static/seal.png"));

    // A different value is a change, whatever it is.
    for value in ["/static/other.png", "https://img.example.com/other.png"] {
        let r = patch_owner(owner, json!({ "seal": value })).await;
        assert_eq!(r.status.as_u16(), 422, "{value}: {}", r.raw);
        assert_eq!(field_errors(&r, "seal"), json!([NOEDIT_CHANGED]), "{value}");
    }
    assert_eq!(seal_of(owner).await.as_deref(), Some("/static/seal.png"));
}

/// The same for a stored link: the object a read returned stands for the link's text, so
/// echoing it is unchanged and any other link is a change.
#[tokio::test]
async fn a_set_once_file_column_holding_a_link_accepts_its_echo_and_refuses_another_link() {
    let held = "https://img.example.com/seal.png";
    let owner = seed_sealed_owner("noedit-link", held).await;

    let seen = read_owner(owner).await;
    assert_eq!(
        seen.body["record"]["seal"],
        json!({ "kind": "link", "url": held, "host": "img.example.com" })
    );
    let mut echoed = seen.body["record"].clone();
    echoed["name"] = json!("noedit-link-2");
    let saved = patch_owner(owner, echoed).await;
    assert_eq!(saved.status.as_u16(), 200, "body: {}", saved.raw);
    assert_eq!(seal_of(owner).await.as_deref(), Some(held));

    let other = patch_owner(
        owner,
        json!({ "seal": { "kind": "link", "url": "https://img.example.com/other.png", "host": "img.example.com" } }),
    )
    .await;
    assert_eq!(other.status.as_u16(), 422, "body: {}", other.raw);
    assert_eq!(field_errors(&other, "seal"), json!([NOEDIT_CHANGED]));
    assert_eq!(seal_of(owner).await.as_deref(), Some(held));

    // A link is stored as given, so one that differs only in form (a trailing slash, the
    // case of the host) is a different value, and a set-once column refuses it.
    for variant in [
        "https://img.example.com/seal.png/",
        "https://IMG.example.com/seal.png",
    ] {
        let r = patch_owner(owner, json!({ "seal": variant })).await;
        assert_eq!(r.status.as_u16(), 422, "{variant}: {}", r.raw);
        assert_eq!(
            field_errors(&r, "seal"),
            json!([NOEDIT_CHANGED]),
            "{variant}"
        );
    }
    assert_eq!(seal_of(owner).await.as_deref(), Some(held));
}

/// The form's blank file input arrives as an empty string, so an inline row clears a
/// nullable file column with `""` as well as with `null` (the record itself clears with
/// `null` only). A required file column still needs a value.
#[tokio::test]
async fn a_blank_file_input_in_an_inline_row_clears_a_nullable_column() {
    let owner = seed_owner("inl-blank").await;
    let id = seed_doc(owner, "blank", Some(LINK), None).await;

    let r = patch_owner(
        owner,
        json!({ "inlines": { "inldoc": [ { "id": id, "attachment": "" } ] } }),
    )
    .await;
    assert_eq!(r.status.as_u16(), 200, "body: {}", r.raw);
    assert_eq!(doc(id).await, Some(("blank".to_string(), None, None)));
    assert!(
        r.body["inlines"][0]["rows"][0]["attachment"].is_null(),
        "read back as no file: {}",
        r.raw
    );
}

/// A client that echoes a record as text, not as the descriptor a read returned, sends
/// the stored link back as a plain string. On an inline row of a column that turned links
/// off that is the link the row already holds, so it saves, exactly as on the record
/// itself; a different link is still a new link.
#[tokio::test]
async fn an_inline_column_that_turned_links_off_takes_its_stored_link_echoed_as_text() {
    let owner = seed_owner("inl-text-echo").await;
    let held = "https://img.example.com/held-as-text.png";
    let id = seed_doc(owner, "held", None, Some(held)).await;

    let saved = patch_owner(
        owner,
        json!({ "inlines": { "inldoc": [
            { "id": id, "label": "held, renamed", "cover": held },
        ] } }),
    )
    .await;
    assert_eq!(saved.status.as_u16(), 200, "body: {}", saved.raw);
    assert_eq!(
        doc(id).await,
        Some((
            "held, renamed".to_string(),
            None,
            Some(held.to_string())
        )),
        "the stored link echoed as text is unchanged"
    );

    let other = patch_owner(
        owner,
        json!({ "inlines": { "inldoc": [
            { "id": id, "cover": "https://img.example.com/other.png" },
        ] } }),
    )
    .await;
    assert_eq!(other.status.as_u16(), 422, "body: {}", other.raw);
    assert_eq!(
        field_errors(&other, "inlines.inldoc.0.cover"),
        json!(["This field does not take a link."])
    );
    assert_eq!(
        doc(id).await.map(|d| d.2),
        Some(Some(held.to_string())),
        "the refused write changed nothing"
    );
}
