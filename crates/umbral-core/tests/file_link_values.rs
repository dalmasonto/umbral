//! A file or image column takes an `https://` link as well as an upload, stored as
//! given and never fetched; `#[umbral(nolink)]` turns that off for one column.
//!
//! Real rows in SQLite through the public paths: a typed `create`, the JSON
//! `insert_json` / `update_json` that REST, the admin and GraphQL write with, and a
//! read back. What these pin:
//!
//! - a link round-trips through the TEXT column unchanged, `is_link()` is true and
//!   `url()` is the link itself even with a storage backend registered;
//! - a value shaped like a URL is judged as a link, in Designer's sentences: another
//!   scheme, a user name, and every other malformed link are refused, on the typed
//!   and the JSON path alike;
//! - a key with a colon in it (`<uuid>-report:v2.pdf`) is still a key;
//! - a `nolink` column refuses a link on a create and an update with
//!   "This field does not take a link.", while a link it already holds can be read,
//!   cleared, or sent back unchanged with the rest of the record.
//!
//! Dedicated binary: `set_storage` writes a process-wide OnceLock.

use std::collections::HashMap;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
use umbral::migrate::ModelMeta;
use umbral::orm::write::WriteError;
use umbral::orm::{DynError, DynQuerySet, FileField, ImageField};
use umbral::plugin::Plugin;
use umbral::storage::{Storage, StorageError, StoredFile, set_storage};

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "link_doc")]
pub struct LinkDoc {
    pub id: i64,
    pub name: String,
    pub attachment: Option<FileField>,
    #[umbral(nolink)]
    pub cover: Option<ImageField>,
}

/// A backend whose `url` is not the link, so a link that comes back unchanged proves
/// `url()` never asked it.
#[derive(Debug)]
struct CdnStorage;

#[umbral::storage::async_trait]
impl Storage for CdnStorage {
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

struct StoragePlugin;

impl Plugin for StoragePlugin {
    fn name(&self) -> &'static str {
        "link_storage"
    }
    fn provides_storage(&self) -> bool {
        true
    }
}

const SENTENCE_NOT_A_LINK: &str = "This is not a link.";
const SENTENCE_HTTPS: &str = "The link must start with https://";
const SENTENCE_USERINFO: &str = "The link must not contain a user name or password.";
const SENTENCE_NO_LINKS: &str = "This field does not take a link.";

static BOOT: tokio::sync::OnceCell<()> = tokio::sync::OnceCell::const_new();

async fn boot() {
    BOOT.get_or_init(|| async {
        let settings = umbral::Settings::from_env().expect("settings");
        let tmp = tempfile::tempdir().expect("tempdir");
        let path = tmp.path().join("file_link_values.sqlite");
        std::mem::forget(tmp);
        let pool = SqlitePoolOptions::new()
            .max_connections(5)
            .connect_with(
                SqliteConnectOptions::new()
                    .busy_timeout(std::time::Duration::from_secs(5))
                    .filename(&path)
                    .create_if_missing(true),
            )
            .await
            .expect("pool");
        set_storage(Arc::new(CdnStorage));
        let _app = umbral::App::builder()
            .settings(settings)
            .database("default", pool)
            .model::<LinkDoc>()
            .plugin(StoragePlugin)
            .build()
            .expect("App::build");
        umbral_core::migrate::create_tables_for_tests()
            .await
            .expect("create the test schema");
    })
    .await;
}

fn doc(name: &str, attachment: Option<&str>, cover: Option<&str>) -> LinkDoc {
    LinkDoc {
        id: 0,
        name: name.to_string(),
        attachment: attachment.map(FileField::from),
        cover: cover.map(ImageField::from),
    }
}

fn body(pairs: &[(&str, Value)]) -> Map<String, Value> {
    pairs
        .iter()
        .map(|(k, v)| ((*k).to_string(), v.clone()))
        .collect()
}

/// The refusals of `err` as `(field, message)`.
fn refusals(err: &WriteError) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for (field, messages) in err.field_errors() {
        for message in messages {
            out.push((field.clone(), message));
        }
    }
    out
}

fn expect_refusal(result: Result<impl std::fmt::Debug, WriteError>, field: &str, message: &str) {
    match result {
        Ok(saved) => panic!("a refusal was expected, got {saved:?}"),
        Err(err) => assert_eq!(
            refusals(&err),
            vec![(field.to_string(), message.to_string())],
            "{err}"
        ),
    }
}

async fn read(id: i64) -> LinkDoc {
    LinkDoc::objects()
        .filter(link_doc::ID.eq(id))
        .get()
        .await
        .expect("read the row back")
}

async fn insert_json(pairs: &[(&str, Value)]) -> Result<Map<String, Value>, WriteError> {
    let meta = ModelMeta::for_::<LinkDoc>();
    DynQuerySet::for_meta(&meta).insert_json(&body(pairs)).await
}

async fn update_json(id: i64, pairs: &[(&str, Value)]) -> Result<u64, WriteError> {
    let meta = ModelMeta::for_::<LinkDoc>();
    DynQuerySet::for_meta(&meta)
        .filter_eq_string("id", &id.to_string())
        .update_json(&body(pairs))
        .await
}

/// A row whose `cover` holds `link`, stored the one way that never meets a validator:
/// a typed `update_values`. It is how a link got into a column that took links before
/// the field turned them off.
async fn doc_holding_a_cover_link(name: &str, link: &str) -> i64 {
    let saved = LinkDoc::objects()
        .create(doc(name, None, None))
        .await
        .expect("create");
    LinkDoc::objects()
        .filter(link_doc::ID.eq(saved.id))
        .update_values(body(&[("cover", json!(link))]))
        .await
        .expect("store the link");
    saved.id
}

#[tokio::test]
async fn a_link_round_trips_and_is_its_own_url() {
    boot().await;
    let link = "https://cdn.example.com:8443/files/report.pdf?v=2";

    let saved = LinkDoc::objects()
        .create(doc("round trip", Some(link), None))
        .await
        .expect("a link is a value a file column takes");

    let back = read(saved.id).await;
    let attachment = back.attachment.expect("the attachment");
    assert_eq!(attachment.key(), link, "stored exactly as given");
    assert!(attachment.is_link());
    assert_eq!(attachment.link_host().as_deref(), Some("cdn.example.com"));
    assert_eq!(
        attachment.url(),
        link,
        "the link, not the registered backend's `https://cdn.test/<link>`"
    );
}

#[tokio::test]
async fn a_key_is_still_a_key_and_still_goes_through_the_backend() {
    boot().await;
    let key = "a1b2c3d4-e29b-41d4-a716-446655440000-report:v2.pdf";

    let saved = LinkDoc::objects()
        .create(doc("a key with a colon", Some(key), None))
        .await
        .expect("a key with a colon in the filename is not a link");

    let attachment = read(saved.id).await.attachment.expect("attachment");
    assert!(!attachment.is_link());
    assert_eq!(attachment.url(), format!("https://cdn.test/{key}"));
}

#[tokio::test]
async fn a_malformed_link_is_refused_in_the_form_s_own_sentences_on_both_write_paths() {
    boot().await;
    let cases = [
        ("http://example.com/a.png", SENTENCE_HTTPS),
        ("ftp://example.com/a.png", SENTENCE_HTTPS),
        ("javascript:alert(1)", SENTENCE_HTTPS),
        ("data:text/html,<script>x</script>", SENTENCE_HTTPS),
        ("https://user@example.com/a.png", SENTENCE_USERINFO),
        ("https://user:pw@example.com/a.png", SENTENCE_USERINFO),
        ("https:///a.png", SENTENCE_NOT_A_LINK),
    ];
    for (value, sentence) in cases {
        // The typed create: the only check a typed write has.
        expect_refusal(
            LinkDoc::objects()
                .create(doc("typed refusal", Some(value), None))
                .await,
            "attachment",
            sentence,
        );
        // The JSON insert and update that REST, the admin and GraphQL write with.
        expect_refusal(
            insert_json(&[
                ("name", json!("json refusal")),
                ("attachment", json!(value)),
            ])
            .await,
            "attachment",
            sentence,
        );
        let id = LinkDoc::objects()
            .create(doc("to update", None, None))
            .await
            .expect("create")
            .id;
        expect_refusal(
            update_json(id, &[("attachment", json!(value))]).await,
            "attachment",
            sentence,
        );
        assert!(
            read(id).await.attachment.is_none(),
            "{value}: a refused write changes nothing"
        );
    }
}

#[tokio::test]
async fn a_no_link_column_refuses_a_link_on_every_validated_create() {
    boot().await;
    let link = "https://example.com/cover.png";

    expect_refusal(
        LinkDoc::objects()
            .create(doc("typed", None, Some(link)))
            .await,
        "cover",
        SENTENCE_NO_LINKS,
    );
    expect_refusal(
        insert_json(&[("name", json!("json")), ("cover", json!(link))]).await,
        "cover",
        SENTENCE_NO_LINKS,
    );
    // The sentence is the opt-out's, not a scheme complaint: even a link that would
    // be refused anyway on a column that takes links names the real reason here.
    expect_refusal(
        insert_json(&[
            ("name", json!("json")),
            ("cover", json!("http://x.test/a.png")),
        ])
        .await,
        "cover",
        SENTENCE_NO_LINKS,
    );
    // The column that takes links, on the same model, still does.
    let saved = LinkDoc::objects()
        .create(doc("both", Some(link), None))
        .await
        .expect("the attachment takes a link");
    assert!(
        read(saved.id)
            .await
            .attachment
            .expect("attachment")
            .is_link()
    );
}

#[tokio::test]
async fn a_no_link_column_still_takes_a_key_and_a_clear() {
    boot().await;

    let saved = LinkDoc::objects()
        .create(doc("a key", None, Some("uploads/cover.png")))
        .await
        .expect("an upload's key is not a link");
    assert_eq!(
        read(saved.id).await.cover.expect("cover").key(),
        "uploads/cover.png"
    );

    update_json(saved.id, &[("cover", Value::Null)])
        .await
        .expect("a clear");
    assert!(read(saved.id).await.cover.is_none());
}

#[tokio::test]
async fn a_link_a_no_link_column_already_holds_is_read_cleared_and_may_be_sent_back_unchanged() {
    boot().await;
    let held = "https://example.com/old-cover.png";
    let id = doc_holding_a_cover_link("holds a link", held).await;

    // Reading never refuses.
    let cover = read(id).await.cover.expect("cover");
    assert!(cover.is_link());
    assert_eq!(cover.url(), held);

    // The unchanged link, sent back with another field: not a new link.
    update_json(id, &[("name", json!("renamed")), ("cover", json!(held))])
        .await
        .expect("the stored link, sent back unchanged, is accepted");
    let back = read(id).await;
    assert_eq!(back.name, "renamed");
    assert_eq!(back.cover.expect("cover").key(), held);

    // A changed link is a new link.
    expect_refusal(
        update_json(id, &[("cover", json!("https://example.com/other.png"))]).await,
        "cover",
        SENTENCE_NO_LINKS,
    );
    assert_eq!(
        read(id).await.cover.expect("cover").key(),
        held,
        "the refused write changed nothing"
    );

    // A clear is always allowed.
    update_json(id, &[("cover", Value::Null)])
        .await
        .expect("a stored link can be removed");
    assert!(read(id).await.cover.is_none());
}

#[tokio::test]
async fn an_update_over_several_rows_must_find_the_link_unchanged_on_every_one() {
    boot().await;
    let held = "https://example.com/shared-cover.png";
    let first = doc_holding_a_cover_link("shared one", held).await;
    let second = doc_holding_a_cover_link("shared two", "https://example.com/own-cover.png").await;
    let meta = ModelMeta::for_::<LinkDoc>();

    // One row holds `held`, the other something else: the write would change one.
    let both = DynQuerySet::for_meta(&meta)
        .filter_in_strings("id", &[first.to_string(), second.to_string()])
        .update_json(&body(&[("cover", json!(held))]))
        .await;

    expect_refusal(both, "cover", SENTENCE_NO_LINKS);
    assert_eq!(
        read(second).await.cover.expect("cover").key(),
        "https://example.com/own-cover.png"
    );
}

/// A row whose `attachment` holds `value`, stored the one way that never meets a
/// validator (a typed `update_values`): what a plain `String` column held before it
/// became a file field, a raw-SQL write, an import.
async fn doc_holding_a_raw_attachment(name: &str, value: &str) -> i64 {
    let saved = LinkDoc::objects()
        .create(doc(name, None, None))
        .await
        .expect("create");
    LinkDoc::objects()
        .filter(link_doc::ID.eq(saved.id))
        .update_values(body(&[("attachment", json!(value))]))
        .await
        .expect("store the raw value");
    saved.id
}

/// Values that are neither a key nor an `https://` link: the paths and addresses a
/// plain text column held before it became a file field.
const WRITTEN_BEFORE_THE_RULE: [&str; 6] = [
    "/static/x.png",
    "http://example.com/a.png",
    "uploads\\x.png",
    "../x.png",
    "javascript:alert(1)",
    "https://example.com/a b.png",
];

/// "Existing rows are the test": a column that used to be a plain string holds values
/// the rule would refuse today. Reading them never fails and never changes them; the
/// field reports them invalid, which is how code that shows one tells it from a usable
/// value.
#[tokio::test]
async fn a_value_written_before_the_rule_is_read_back_as_stored_and_reported_invalid() {
    boot().await;
    let meta = ModelMeta::for_::<LinkDoc>();
    for value in WRITTEN_BEFORE_THE_RULE {
        let id = doc_holding_a_raw_attachment("legacy", value).await;

        // The typed read, one row and a list: the value decodes as it was stored.
        let one = read(id).await.attachment.expect("the attachment");
        assert_eq!(one.key(), value, "{value:?} is read back exactly");
        assert!(!one.is_valid(), "{value:?} is reported invalid");
        assert!(!one.is_link(), "{value:?} is not a link");

        let listed = LinkDoc::objects()
            .filter(link_doc::ID.eq(id))
            .fetch()
            .await
            .expect("the list read does not fail on a legacy value");
        assert_eq!(listed.len(), 1);
        assert_eq!(
            listed[0].attachment.as_ref().map(FileField::key),
            Some(value)
        );

        // The late-bound read (the admin and REST read rows this way).
        let rows = DynQuerySet::for_meta(&meta)
            .filter_eq_string("id", &id.to_string())
            .fetch_as_strings()
            .await
            .expect("the dynamic read does not fail on a legacy value");
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].get("attachment").map(String::as_str), Some(value));
    }
}

/// The rule still holds on the way in: a legacy value does not make a new one
/// acceptable. A row that holds one can be corrected (a key, a link) or cleared.
#[tokio::test]
async fn a_legacy_value_is_still_refused_as_a_new_one_and_can_be_replaced_or_cleared() {
    boot().await;
    let id = doc_holding_a_raw_attachment("legacy", "/static/x.png").await;

    // Writing a value that breaks the rule is refused, as before.
    expect_refusal(
        update_json(id, &[("attachment", json!("/static/y.png"))]).await,
        "attachment",
        "storage key must be relative (must not start with `/`)",
    );
    expect_refusal(
        update_json(id, &[("attachment", json!("http://example.com/a.png"))]).await,
        "attachment",
        SENTENCE_HTTPS,
    );
    expect_refusal(
        insert_json(&[
            ("name", json!("new")),
            ("attachment", json!("/static/y.png")),
        ])
        .await,
        "attachment",
        "storage key must be relative (must not start with `/`)",
    );
    assert_eq!(
        read(id).await.attachment.expect("unchanged").key(),
        "/static/x.png",
        "a refused write changes nothing"
    );

    // A usable value replaces it, and null clears it.
    update_json(
        id,
        &[("attachment", json!("https://example.com/fixed.pdf"))],
    )
    .await
    .expect("a valid link replaces a legacy value");
    let fixed = read(id).await.attachment.expect("the link");
    assert!(fixed.is_valid() && fixed.is_link());

    let other = doc_holding_a_raw_attachment("legacy two", "uploads\\x.png").await;
    update_json(other, &[("attachment", Value::Null)])
        .await
        .expect("a legacy value can be cleared");
    assert!(read(other).await.attachment.is_none());
}

/// gaps8 #116, waiting for whoever fixes it. A row the ORM read must come back through
/// its own model's `Deserialize`: that is how the JSON hydration path (a relation the
/// typed fast path does not handle, or `UMBRAL_TYPED_PREFETCH=off`) rebuilds a related
/// row. `FileField`'s `Deserialize` runs the WRITE rules, so a row that holds a value
/// written before them does not round-trip, and the relation stays unresolved with only
/// a warning. The fix moves the rules to where a value enters (create, update,
/// `update_json`, REST and admin input) and lets `Deserialize` read any stored string.
#[tokio::test]
#[ignore = "gaps8 #116: FileField's Deserialize runs the write rules on a stored value"]
async fn gaps8_116_a_row_read_back_as_json_deserializes_into_its_own_model() {
    boot().await;
    let meta = ModelMeta::for_::<LinkDoc>();
    let id = doc_holding_a_raw_attachment("round trip", "/static/x.png").await;
    let rows = DynQuerySet::for_meta(&meta)
        .filter_eq_string("id", &id.to_string())
        .fetch_as_json()
        .await
        .expect("read the row as JSON");
    let row = Value::Object(rows.into_iter().next().expect("the row"));

    let model: LinkDoc = serde_json::from_value(row)
        .expect("a row the ORM read round-trips through its own Deserialize (gaps8 #116)");
    assert_eq!(
        model.attachment.as_ref().map(FileField::key),
        Some("/static/x.png")
    );
}

fn form(pairs: &[(&str, &str)]) -> HashMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

fn write_error(err: DynError) -> WriteError {
    match err {
        DynError::Write(w) => w,
        other => panic!("expected a validation refusal, got {other}"),
    }
}

/// A form write meets the JSON write's rules (gaps8 #115), and that includes the file
/// columns: a link for a column that takes none is refused, a link it already holds,
/// sent back with the rest of the form, is not a new link. Both the pool path and the
/// transaction path, because a plugin may write either.
#[tokio::test]
async fn a_form_update_judges_a_link_for_a_no_link_column_like_a_json_update() {
    boot().await;
    let meta = ModelMeta::for_::<LinkDoc>();
    let held = "https://example.com/form-cover.png";
    let id = doc_holding_a_cover_link("form holds a link", held).await;
    let which = || DynQuerySet::for_meta(&meta).filter_eq_string("id", &id.to_string());

    // Pool: the stored link sent back with another field is accepted.
    which()
        .update_form(&form(&[("name", "renamed by form"), ("cover", held)]), &[])
        .await
        .expect("the stored link, sent back unchanged, is accepted");
    let back = read(id).await;
    assert_eq!(back.name, "renamed by form");
    assert_eq!(back.cover.expect("cover").key(), held);

    // Pool: a different link is a new link.
    let refused = which()
        .update_form(&form(&[("cover", "https://example.com/other.png")]), &[])
        .await
        .map_err(write_error);
    expect_refusal(refused, "cover", SENTENCE_NO_LINKS);

    // Transaction: the same two answers.
    let mut tx = umbral::db::begin().await.expect("begin");
    which()
        .update_form_in_tx(
            &mut tx,
            &form(&[("name", "renamed in tx"), ("cover", held)]),
            &[],
        )
        .await
        .expect("the stored link, sent back unchanged, is accepted in a transaction");
    let refused = which()
        .update_form_in_tx(
            &mut tx,
            &form(&[("cover", "https://example.com/other.png")]),
            &[],
        )
        .await
        .map_err(write_error);
    expect_refusal(refused, "cover", SENTENCE_NO_LINKS);
    tx.commit().await.expect("commit");

    let after = read(id).await;
    assert_eq!(after.name, "renamed in tx");
    assert_eq!(
        after.cover.expect("cover").key(),
        held,
        "neither refused write changed the link"
    );
}

/// A value shaped like a URL that is not a valid link has no URL, with a storage
/// backend registered as without one: asking the backend would build a path out of
/// `javascript:...`, and handing the value back would put it in an `href`.
#[tokio::test]
async fn a_url_shaped_value_that_is_not_a_valid_link_has_no_url_even_with_a_backend() {
    boot().await;
    for value in [
        "http://example.com/a.png",
        "javascript:alert(1)",
        "https://example.com/a b.png",
    ] {
        let id = doc_holding_a_raw_attachment("no url", value).await;
        let held = read(id).await.attachment.expect("the attachment");
        assert_eq!(held.key(), value, "it is still read as stored");
        assert_eq!(held.url(), "", "{value:?} has no URL");
    }
    // A key still resolves through the backend, and a link is its own URL.
    let id = doc_holding_a_raw_attachment("a key", "uploads/ok.pdf").await;
    assert_ne!(read(id).await.attachment.expect("key").url(), "");
}
