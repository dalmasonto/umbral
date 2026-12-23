//! gaps8 #104: `DynQuerySet::update_json` refuses a body that CHANGES a `#[umbral(noedit)]` column.
//!
//! `noedit` is a value supplied once, when the record is created (gaps8 #87 / #91). The JSON
//! update path is what REST, the nested-tree writer and every other untrusted-body caller runs
//! on, and it stripped `noform` columns while writing `noedit` ones, so the rule held in the
//! admin and not anywhere else. Putting the refusal here, once, covers every caller.
//!
//! The refusal is a `WriteError::Validator` naming the column (a field error every surface
//! already knows how to render), and it refuses the WHOLE write, so no other column of the body
//! lands either. A value equal to the stored one is not a change (a PUT carries the whole object,
//! so a client echoing a record back sends every `noedit` column unchanged); "equal" is judged
//! after the same normalisation the write applies (`trim`, `lowercase`), so `"  ADA "` is the
//! stored `"ada"`. Four things must NOT change, and are pinned as controls:
//!
//! - an insert writes a `noedit` column (it is the value the record is created with);
//! - a body that echoes the stored value writes nothing to the column and the rest still lands;
//! - an update that does not name the column still works;
//! - the server-side single-column write (`update_server_column`, for values the framework
//!   produced itself) is not an untrusted body and still reaches a `noedit` column.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use sqlx::sqlite::SqlitePoolOptions;
use tokio::sync::OnceCell;
use umbral::migrate::ModelMeta;
use umbral::orm::DynQuerySet;
use umbral::orm::write::WriteError;

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "dne_account")]
pub struct DneAccount {
    pub id: i64,
    #[umbral(noedit, unique, trim, lowercase, max_length = 40)]
    pub handle: String,
    #[umbral(max_length = 60)]
    pub display: String,
}

/// A `noedit` PRIMARY KEY (the way `Permission.codename` is declared): a client echoing a record
/// back names it, and the rule must not read that as a change to the key.
#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "dne_code")]
pub struct DneCode {
    #[umbral(primary_key, string, noedit, max_length = 30)]
    pub code: String,
    #[umbral(max_length = 60)]
    pub label: String,
}

static BOOT: OnceCell<()> = OnceCell::const_new();

async fn boot() {
    BOOT.get_or_init(|| async {
        let settings = umbral::Settings::from_env().expect("figment defaults");
        // The default pool size, like every other in-memory test here: a `DynQuerySet` write holds
        // a transaction while it reads through the pool, so one connection is not enough (and an
        // in-memory database is gone once its last connection closes).
        let pool = SqlitePoolOptions::new()
            .connect("sqlite::memory:")
            .await
            .expect("pool");
        umbral::App::builder()
            .settings(settings)
            .database("default", pool)
            .model::<DneAccount>()
            .model::<DneCode>()
            .build()
            .expect("App::build");
        umbral_core::migrate::create_tables_for_tests()
            .await
            .expect("create the test schema");
    })
    .await;
}

fn body(v: Value) -> Map<String, Value> {
    v.as_object().expect("an object").clone()
}

/// Insert through the dynamic path and return the new id.
async fn insert(handle: &str, display: &str) -> i64 {
    boot().await;
    let meta = ModelMeta::for_::<DneAccount>();
    let row = DynQuerySet::for_meta(&meta)
        .insert_json(&body(json!({ "handle": handle, "display": display })))
        .await
        .expect("insert");
    row["id"].as_i64().expect("new id")
}

async fn row(id: i64) -> (String, String) {
    sqlx::query_as("SELECT handle, display FROM dne_account WHERE id = ?")
        .bind(id)
        .fetch_one(&umbral::db::pool())
        .await
        .expect("read account")
}

fn update_of(id: i64) -> DynQuerySet<'static> {
    // `for_meta` borrows the meta; leak one per call so the set can be returned (test-only).
    let meta: &'static ModelMeta = Box::leak(Box::new(ModelMeta::for_::<DneAccount>()));
    DynQuerySet::for_meta(meta).filter_eq_string("id", &id.to_string())
}

#[tokio::test]
async fn an_insert_writes_a_noedit_column() {
    let id = insert("ada", "Ada").await;

    assert_eq!(row(id).await, ("ada".to_string(), "Ada".to_string()));
}

#[tokio::test]
async fn an_update_body_that_changes_a_noedit_column_is_refused_by_name_and_writes_nothing() {
    let id = insert("grace", "Grace").await;

    let err = update_of(id)
        .update_json(&body(json!({ "handle": "hopper", "display": "Grace H." })))
        .await
        .expect_err("a body that names a noedit column must be refused");

    match &err {
        WriteError::Validator { field, message } => {
            assert_eq!(field, "handle", "the refusal names the column");
            assert!(
                message.contains("after it is created"),
                "the message says why; got: {message}"
            );
        }
        other => panic!("expected a Validator error naming `handle`, got {other:?}"),
    }
    assert_eq!(
        row(id).await,
        ("grace".to_string(), "Grace".to_string()),
        "the whole write is refused: `display` did not change either"
    );
}

#[tokio::test]
async fn echoing_the_stored_noedit_value_is_not_a_change() {
    let id = insert("hedy", "Hedy").await;

    let changed = update_of(id)
        .update_json(&body(json!({ "handle": "hedy", "display": "Hedy L." })))
        .await
        .expect("an equal value is accepted");

    assert_eq!(changed, 1);
    assert_eq!(
        row(id).await,
        ("hedy".to_string(), "Hedy L.".to_string()),
        "`display` changed; `handle` is as it was"
    );
}

#[tokio::test]
async fn equal_is_judged_after_the_normalisation_the_write_applies() {
    let id = insert("lovelace", "Lovelace").await;

    // `trim` + `lowercase` make this the stored "lovelace": not a change.
    let same = update_of(id)
        .update_json(&body(json!({ "handle": "  LOVELACE ", "display": "A" })))
        .await
        .expect("equal once normalised");
    assert_eq!(same, 1);
    assert_eq!(row(id).await, ("lovelace".to_string(), "A".to_string()));

    // A different value that normalises to something else is a change.
    let err = update_of(id)
        .update_json(&body(json!({ "handle": " BYRON ", "display": "B" })))
        .await
        .expect_err("a different value is refused");
    assert!(
        matches!(&err, WriteError::Validator { field, .. } if field == "handle"),
        "got {err:?}"
    );
    assert_eq!(row(id).await, ("lovelace".to_string(), "A".to_string()));
}

#[tokio::test]
async fn an_update_body_that_does_not_name_it_still_writes() {
    let id = insert("katherine", "Katherine").await;

    let changed = update_of(id)
        .update_json(&body(json!({ "display": "Katherine J." })))
        .await
        .expect("an update that leaves the noedit column alone");

    assert_eq!(changed, 1);
    assert_eq!(
        row(id).await,
        ("katherine".to_string(), "Katherine J.".to_string())
    );
}

#[tokio::test]
async fn a_server_side_write_to_a_noedit_column_is_not_an_untrusted_body() {
    let id = insert("dorothy", "Dorothy").await;

    let changed = update_of(id)
        .update_server_column("handle", "dorothy-v")
        .await
        .expect("the framework's own single-column write");

    assert_eq!(changed, 1);
    assert_eq!(
        row(id).await,
        ("dorothy-v".to_string(), "Dorothy".to_string()),
        "`update_server_column` is for values the framework produced; it bypasses the guard"
    );
}

#[tokio::test]
async fn a_noedit_primary_key_echoed_back_in_an_update_is_not_refused() {
    boot().await;
    let meta: &'static ModelMeta = Box::leak(Box::new(ModelMeta::for_::<DneCode>()));
    DynQuerySet::for_meta(meta)
        .insert_json(&body(json!({ "code": "c1", "label": "L" })))
        .await
        .expect("insert");

    let changed = DynQuerySet::for_meta(meta)
        .filter_eq_string("code", "c1")
        .update_json(&body(json!({ "code": "c1", "label": "L2" })))
        .await
        .expect("a key echoed back is not a change to it");

    assert_eq!(changed, 1);
    let stored: (String, String) = sqlx::query_as("SELECT code, label FROM dne_code")
        .fetch_one(&umbral::db::pool())
        .await
        .expect("read back");
    assert_eq!(stored, ("c1".to_string(), "L2".to_string()));
}
