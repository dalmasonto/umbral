//! gaps8 #115 — a form write (`insert_form`, `update_form` and their `_in_tx`
//! forms, the paths every admin save takes) runs the same pre-write checks as
//! the JSON write REST and GraphQL take. Before the fix a form write met none
//! of them: a value outside `choices`, a text over `max_length`, a number past
//! `max`, and an FK id naming no row were all written.
//!
//! Each case writes through the real public path, compares the refusal with
//! the one `insert_json` / `update_json` gives for the same value, and reads
//! the table back to prove nothing was written.

#![allow(dead_code)]

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::HashMap;
use tokio::sync::OnceCell;
use umbral::orm::{DynError, DynQuerySet, ForeignKey};
use umbral_core::db;
use umbral_core::migrate::ModelMeta;

#[derive(Debug, Clone, Copy, PartialEq, Eq, umbral::orm::Choices)]
#[choices(rename_all = "snake_case")]
pub enum Stage {
    Draft,
    Live,
}

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "fwv_owner")]
pub struct Owner {
    pub id: i64,
    pub name: String,
}

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "fwv_item")]
pub struct Item {
    pub id: i64,
    #[umbral(max_length = 5)]
    pub code: String,
    #[umbral(choices)]
    pub stage: Stage,
    #[umbral(min = 0, max = 10)]
    pub qty: i64,
    pub owner: ForeignKey<Owner>,
}

static BOOT: OnceCell<i64> = OnceCell::const_new();

/// Boots once and returns the id of a real owner.
async fn boot() -> i64 {
    *BOOT
        .get_or_init(|| async {
            let settings = umbral::Settings::from_env().expect("figment defaults");
            let pool = db::connect_sqlite("sqlite::memory:")
                .await
                .expect("in-memory sqlite");
            umbral::App::builder()
                .settings(settings)
                .database("default", pool)
                .model::<Owner>()
                .model::<Item>()
                .build()
                .expect("App::build");
            umbral_core::migrate::create_tables_for_tests()
                .await
                .expect("create the test schema");
            Owner::objects()
                .create(Owner {
                    id: 0,
                    name: "real".into(),
                })
                .await
                .expect("seed owner")
                .id
        })
        .await
}

fn meta() -> ModelMeta {
    ModelMeta::for_::<Item>()
}

/// A valid item, as a form, with `field` replaced by `value`.
fn form(owner: i64, field: &str, value: &str) -> HashMap<String, String> {
    let mut f: HashMap<String, String> = [("code", "ok"), ("stage", "draft"), ("qty", "3")]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
    f.insert("owner".into(), owner.to_string());
    f.insert(field.into(), value.into());
    f
}

/// The same values as a JSON client sends them: digits as numbers, the rest
/// as text.
fn as_json(form: &HashMap<String, String>) -> Map<String, Value> {
    form.iter()
        .map(|(k, v)| {
            let value = v
                .parse::<i64>()
                .map(Value::from)
                .unwrap_or_else(|_| Value::String(v.clone()));
            (k.clone(), value)
        })
        .collect()
}

/// The tests share one in-memory database and compare what it holds, so they
/// run one at a time.
static LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// The field errors a refusal names, so the form path and the JSON path can be
/// compared message for message.
fn field_errors(e: &DynError) -> std::collections::BTreeMap<String, Vec<String>> {
    match e {
        DynError::Write(w) => w.field_errors(),
        other => panic!("expected a validation refusal, got {other:?}"),
    }
}

/// `(field, bad value)`: each breaks exactly one rule the JSON path enforces.
const BAD: &[(&str, &str)] = &[
    ("stage", "archived"), // not a choice
    ("code", "toolong"),   // over max_length = 5
    ("qty", "11"),         // over max = 10
    ("owner", "999999"),   // no such owner
    ("code", ""),          // a required text left blank
];

async fn codes() -> Vec<String> {
    let mut out: Vec<String> = Item::objects()
        .fetch()
        .await
        .expect("read items")
        .into_iter()
        .map(|i| i.code)
        .collect();
    out.sort();
    out
}

#[tokio::test]
async fn a_form_create_is_refused_as_the_json_create_is() {
    let _serial = LOCK.lock().await;
    let owner = boot().await;
    for (field, value) in BAD {
        let f = form(owner, field, value);
        let before = codes().await;

        let json_err = DynQuerySet::for_meta(&meta())
            .insert_json(&as_json(&f))
            .await
            .expect_err("the JSON create refuses it");
        let expected = json_err.field_errors();
        assert!(
            expected.contains_key(*field),
            "{field}={value:?}: {expected:?}"
        );

        let pool_err = DynQuerySet::for_meta(&meta())
            .insert_form(&f, &[])
            .await
            .expect_err(&format!("insert_form must refuse {field}={value:?}"));
        assert_eq!(
            field_errors(&pool_err),
            expected,
            "insert_form {field}={value:?}"
        );

        let mut tx = db::begin().await.expect("begin");
        let tx_err = DynQuerySet::for_meta(&meta())
            .insert_form_in_tx(&mut tx, &f, &[])
            .await
            .expect_err(&format!("insert_form_in_tx must refuse {field}={value:?}"));
        drop(tx);
        assert_eq!(
            field_errors(&tx_err),
            expected,
            "insert_form_in_tx {field}={value:?}"
        );

        assert_eq!(
            codes().await,
            before,
            "nothing was written for {field}={value:?}"
        );
    }
}

#[tokio::test]
async fn a_form_update_is_refused_as_the_json_update_is() {
    let _serial = LOCK.lock().await;
    let owner = boot().await;
    let id = DynQuerySet::for_meta(&meta())
        .insert_form(&form(owner, "code", "upd"), &[])
        .await
        .expect("a valid form create is still written");
    let id = match id {
        umbral::orm::InsertedPk::Int(n) => n,
        other => panic!("integer pk expected, got {other:?}"),
    };
    let item_meta = meta();
    let id_text = id.to_string();
    let row = || DynQuerySet::for_meta(&item_meta).filter_eq_string("id", &id_text);

    for (field, value) in BAD {
        let patch: HashMap<String, String> = [(field.to_string(), value.to_string())].into();

        let json_err = row()
            .update_json(&as_json(&patch))
            .await
            .expect_err("the JSON update refuses it");
        let expected = json_err.field_errors();
        assert!(
            expected.contains_key(*field),
            "{field}={value:?}: {expected:?}"
        );

        let pool_err = row()
            .update_form(&patch, &[])
            .await
            .expect_err(&format!("update_form must refuse {field}={value:?}"));
        assert_eq!(
            field_errors(&pool_err),
            expected,
            "update_form {field}={value:?}"
        );

        let mut tx = db::begin().await.expect("begin");
        let tx_err = row()
            .update_form_in_tx(&mut tx, &patch, &[])
            .await
            .expect_err(&format!("update_form_in_tx must refuse {field}={value:?}"));
        drop(tx);
        assert_eq!(
            field_errors(&tx_err),
            expected,
            "update_form_in_tx {field}={value:?}"
        );
    }

    let item = Item::objects()
        .filter(item::ID.eq(id))
        .first()
        .await
        .expect("read back")
        .expect("still there");
    assert_eq!(
        (item.code.as_str(), item.stage, item.qty, item.owner.id()),
        ("upd", Stage::Draft, 3, owner),
        "every refused update left the row as it was"
    );
}

#[tokio::test]
async fn a_valid_form_write_and_a_skipped_column_still_go_through() {
    let _serial = LOCK.lock().await;
    let owner = boot().await;
    // A partial update names only what changes; the required columns it does
    // not name are not "missing".
    let item_meta = meta();
    let id = match DynQuerySet::for_meta(&item_meta)
        .insert_form(&form(owner, "stage", "live"), &[])
        .await
        .expect("valid create")
    {
        umbral::orm::InsertedPk::Int(n) => n,
        other => panic!("{other:?}"),
    };
    let patch: HashMap<String, String> = [("qty".to_string(), "10".to_string())].into();
    DynQuerySet::for_meta(&item_meta)
        .filter_eq_string("id", &id.to_string())
        .update_form(&patch, &[])
        .await
        .expect("a partial update at the bound is accepted");

    // A column the caller skips is the caller's to fill, not the client's to
    // supply: a bad value under a skipped name is neither checked nor written.
    let skipped = DynQuerySet::for_meta(&item_meta)
        .filter_eq_string("id", &id.to_string())
        .update_form(&form(owner, "stage", "archived"), &["stage".to_string()])
        .await
        .expect("the skipped column is not validated");
    assert_eq!(skipped, 1);

    let item = Item::objects()
        .filter(item::ID.eq(id))
        .first()
        .await
        .expect("read back")
        .expect("present");
    assert_eq!((item.stage, item.qty), (Stage::Live, 3));
}

/// gaps8 #122: a number sent as a JSON string is the same number to the write, which parses it, so the bound check reads
/// it too: `{"qty": "11"}` and `{"qty": 11}` get the same field error, on create and on update, and neither is written.
#[tokio::test]
async fn a_bound_breaking_number_sent_as_text_is_refused_as_the_number_is() {
    let _serial = LOCK.lock().await;
    let owner = boot().await;
    let item_meta = meta();
    let body = |qty: Value| -> Map<String, Value> {
        let mut b = as_json(&form(owner, "code", "num"));
        b.insert("qty".into(), qty);
        b
    };
    let before = codes().await;
    let as_number = DynQuerySet::for_meta(&item_meta)
        .insert_json(&body(Value::from(11)))
        .await
        .expect_err("11 is over max = 10")
        .field_errors();
    assert!(as_number.contains_key("qty"), "{as_number:?}");
    for text in ["11", " 11 ", "10.5"] {
        let as_text = DynQuerySet::for_meta(&item_meta)
            .insert_json(&body(Value::String(text.into())))
            .await
            .expect_err(&format!("{text:?} is over max = 10"))
            .field_errors();
        assert!(as_text.contains_key("qty"), "create {text:?}: {as_text:?}");
        if text == "11" {
            assert_eq!(as_text, as_number, "the same message as the number");
        }
    }
    assert_eq!(codes().await, before, "nothing was written");

    let id = match DynQuerySet::for_meta(&item_meta)
        .insert_form(&form(owner, "code", "num2"), &[])
        .await
        .expect("valid create")
    {
        umbral::orm::InsertedPk::Int(n) => n,
        other => panic!("{other:?}"),
    };
    let mut patch = Map::new();
    patch.insert("qty".into(), Value::String("-1".into()));
    let err = DynQuerySet::for_meta(&item_meta)
        .filter_eq_string("id", &id.to_string())
        .update_json(&patch)
        .await
        .expect_err("-1 is under min = 0")
        .field_errors();
    assert!(err.contains_key("qty"), "update: {err:?}");
    // A string that is not a number is the coercion's to refuse, not this check's.
    patch.insert("qty".into(), Value::String("many".into()));
    let err = DynQuerySet::for_meta(&item_meta)
        .filter_eq_string("id", &id.to_string())
        .update_json(&patch)
        .await
        .expect_err("not a number")
        .field_errors();
    assert!(err.contains_key("qty"), "update, not a number: {err:?}");
}
