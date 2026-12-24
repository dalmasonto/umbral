//! gaps8 #31 follow-up: the audit trail must not become a second copy of a
//! model's secrets, and a change to a secret must still leave a trace.
//!
//! `umbral_audit.changes` stores before/after values for every column of an
//! `audited` model, so a column that is secret everywhere else (never serialized
//! to a client, not filterable, not searchable) was being written in plaintext to
//! a table that is itself one of the most readable in the system. And on the
//! dynamic write path (REST and the admin) the opposite failure: the before/after
//! images are read through the client-facing field policy, which strips secret
//! columns, so a secret changed through REST left NO entry at all.
//!
//! The rule under test, identical on every write path: a secret column
//! (`#[umbral(secret)]`, a `Masked<T>`, or the hard-denied `password_hash` name)
//! that a write SETS is recorded as `"changed"` with no value, exactly like an
//! explicit `audit = "redact"`, while every other column is audited in full.
//!
//! One test per path, each asserting the same `{"<col>": "changed"}` shape and
//! that neither the old nor the new value appears anywhere in the persisted
//! `changes`: typed single-row save, dynamic create, dynamic update, typed bulk
//! `update_values`, typed `update_expr`. Deletes record no marker for a column the
//! delete did not write. And a guard that the machinery never makes a secret
//! column readable through an ordinary read.

use std::sync::atomic::{AtomicU32, Ordering};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use tokio::sync::OnceCell;
use umbral::migrate::ModelMeta;
use umbral::orm::audit::AUDIT_TABLE;
use umbral::orm::{DynQuerySet, F};
use umbral::prelude::*;

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, Model)]
#[umbral(table = "audit_secret_account", audited)]
struct SecretAccount {
    pub id: i64,
    pub label: String,
    /// `secret` and nothing else: no `audit = "redact"`.
    #[umbral(secret, max_length = 128)]
    pub api_key: String,
    /// No annotation at all: protected only by the hard-denied NAME backstop.
    pub password_hash: String,
    /// A numeric secret, so `update_expr` (F-expressions) has one to write.
    #[umbral(secret)]
    pub failed_pins: i64,
}

static BOOT: OnceCell<()> = OnceCell::const_new();
static NEXT: AtomicU32 = AtomicU32::new(1);

async fn boot() {
    BOOT.get_or_init(|| async {
        let tmp = tempfile::tempdir().unwrap();
        let url = format!(
            "sqlite://{}?mode=rwc",
            tmp.path().join("audit_secret_columns.sqlite").display()
        );
        std::mem::forget(tmp);
        let pool = umbral::db::connect(&url).await.unwrap();
        let mut settings = Settings::from_env().unwrap();
        settings.database_url = url.clone();
        let _app = App::builder()
            .settings(settings)
            .database("default", pool)
            .model::<SecretAccount>()
            .build()
            .unwrap();
        umbral::migrate::create_tables_for_tests().await.unwrap();
    })
    .await;
}

/// A tag unique to this call, so every test's plaintext secrets are
/// distinguishable and the tests can run in parallel against one table.
fn tag(what: &str) -> String {
    format!("{what}-{}-PLAINTEXT", NEXT.fetch_add(1, Ordering::SeqCst))
}

/// A fresh account created through the TYPED path (so it has an audit row of its
/// own and a primary key to point the other paths at).
async fn typed_account() -> SecretAccount {
    SecretAccount::objects()
        .save(SecretAccount {
            id: 0,
            label: "Acme".into(),
            api_key: tag("seed-key"),
            password_hash: tag("seed-hash"),
            failed_pins: 0,
        })
        .await
        .unwrap()
}

fn meta() -> ModelMeta {
    ModelMeta::for_::<SecretAccount>()
}

/// The newest audit row for this record and action: `(raw JSON text, parsed)`.
async fn audit_changes(id: i64, action: &str) -> (String, Value) {
    let raw: String = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT changes FROM {AUDIT_TABLE} \
         WHERE table_name = 'audit_secret_account' AND row_pk = ? AND action = ? \
         ORDER BY id DESC LIMIT 1"
    )))
    .bind(id.to_string())
    .bind(action)
    .fetch_one(&umbral::db::pool())
    .await
    .unwrap_or_else(|e| panic!("no `{action}` audit row for audit_secret_account/{id}: {e}"));
    let json = serde_json::from_str(&raw).expect("changes is JSON");
    (raw, json)
}

/// The shape every path must produce for a secret column it wrote.
fn assert_changed_marker(path: &str, raw: &str, changes: &Value, col: &str) {
    assert_eq!(
        changes[col], "changed",
        "{path}: secret column `{col}` must be recorded as the bare string \"changed\": {raw}"
    );
}

fn assert_no_plaintext(path: &str, raw: &str, secrets: &[&str]) {
    for needle in secrets {
        assert!(
            !raw.contains(needle),
            "{path}: the secret value `{needle}` reached umbral_audit: {raw}"
        );
    }
}

// ---------------------------------------------------------------------------
// Typed single-row path
// ---------------------------------------------------------------------------

#[tokio::test]
async fn typed_save_records_secret_columns_as_changed() {
    boot().await;
    let (k1, h1) = (tag("key-one"), tag("hash-one"));
    let (k2, h2) = (tag("key-two"), tag("hash-two"));

    // CREATE.
    let mut account = SecretAccount::objects()
        .save(SecretAccount {
            id: 0,
            label: "Acme".into(),
            api_key: k1.clone(),
            password_hash: h1.clone(),
            failed_pins: 0,
        })
        .await
        .unwrap();
    let (raw, changes) = audit_changes(account.id, "create").await;
    assert_eq!(
        changes["label"]["to"], "Acme",
        "a non-secret column must still be audited in full: {raw}"
    );
    for col in ["api_key", "password_hash", "failed_pins"] {
        assert_changed_marker("typed create", &raw, &changes, col);
    }
    assert_no_plaintext("typed create", &raw, &[&k1, &h1]);

    // UPDATE: both the old AND the new secret value are sensitive.
    account.label = "Acme Ltd".into();
    account.api_key = k2.clone();
    account.password_hash = h2.clone();
    let account = SecretAccount::objects().save(account).await.unwrap();
    let (raw, changes) = audit_changes(account.id, "update").await;
    assert_eq!(
        changes["label"],
        json!({ "from": "Acme", "to": "Acme Ltd" }),
        "a non-secret column must still record from/to: {raw}"
    );
    assert_changed_marker("typed update", &raw, &changes, "api_key");
    assert_changed_marker("typed update", &raw, &changes, "password_hash");
    assert_no_plaintext("typed update", &raw, &[&k1, &h1, &k2, &h2]);

    // DELETE: the last known values are the "from" side; none may be stored.
    SecretAccount::objects()
        .filter(secret_account::ID.eq(account.id))
        .delete()
        .await
        .unwrap();
    let (raw, _) = audit_changes(account.id, "delete").await;
    assert_no_plaintext("typed delete", &raw, &[&k2, &h2]);
}

// ---------------------------------------------------------------------------
// Dynamic path (what REST and the admin run on)
// ---------------------------------------------------------------------------

#[tokio::test]
async fn dynamic_create_records_secret_columns_as_changed() {
    boot().await;
    let (key, hash) = (tag("dyn-create-key"), tag("dyn-create-hash"));
    let meta = meta();

    let mut body = Map::new();
    body.insert("label".into(), json!("Dyn Co"));
    body.insert("api_key".into(), json!(key));
    body.insert("password_hash".into(), json!(hash));
    body.insert("failed_pins".into(), json!(0));
    let row = DynQuerySet::for_meta(&meta)
        .insert_json(&body)
        .await
        .unwrap();
    let id = row["id"].as_i64().expect("created id");

    let (raw, changes) = audit_changes(id, "create").await;
    assert_eq!(
        changes["label"]["to"], "Dyn Co",
        "a non-secret column must still be audited in full: {raw}"
    );
    // The identical shape the typed path produces.
    for col in ["api_key", "password_hash", "failed_pins"] {
        assert_changed_marker("dynamic create", &raw, &changes, col);
    }
    assert_no_plaintext("dynamic create", &raw, &[&key, &hash]);
}

#[tokio::test]
async fn dynamic_update_records_secret_columns_as_changed() {
    boot().await;
    let account = typed_account().await;
    let (key, hash) = (tag("dyn-update-key"), tag("dyn-update-hash"));
    let meta = meta();

    let mut body = Map::new();
    body.insert("label".into(), json!("Renamed"));
    body.insert("api_key".into(), json!(key));
    body.insert("password_hash".into(), json!(hash));
    DynQuerySet::for_meta(&meta)
        .filter_pk_eq(&json!(account.id))
        .update_json(&body)
        .await
        .unwrap();

    let (raw, changes) = audit_changes(account.id, "update").await;
    assert_eq!(
        changes["label"],
        json!({ "from": "Acme", "to": "Renamed" }),
        "a non-secret column must still record from/to: {raw}"
    );
    assert_changed_marker("dynamic update", &raw, &changes, "api_key");
    assert_changed_marker("dynamic update", &raw, &changes, "password_hash");
    assert!(
        changes.get("failed_pins").is_none(),
        "a secret column the write did NOT set must not be marked: {raw}"
    );
    assert_no_plaintext("dynamic update", &raw, &[&key, &hash]);
}

/// The leak's mirror image: the machinery that records a secret write must not
/// make the column readable. An ordinary dynamic read, which is what REST and the
/// admin serve to clients, still excludes every secret column.
#[tokio::test]
async fn recording_a_secret_write_does_not_make_the_column_readable() {
    boot().await;
    let account = typed_account().await;
    let meta = meta();

    let mut body = Map::new();
    body.insert("api_key".into(), json!(tag("guard-key")));
    DynQuerySet::for_meta(&meta)
        .filter_pk_eq(&json!(account.id))
        .update_json(&body)
        .await
        .unwrap();

    let rows = DynQuerySet::for_meta(&meta)
        .filter_pk_eq(&json!(account.id))
        .fetch_as_json()
        .await
        .unwrap();
    assert_eq!(rows.len(), 1);
    let row = &rows[0];
    assert_eq!(row["label"], "Acme", "ordinary columns are still read");
    for col in ["api_key", "password_hash", "failed_pins"] {
        assert!(
            row.get(col).is_none(),
            "secret column `{col}` is readable through an ordinary dynamic read: {row:?}"
        );
    }
}

// ---------------------------------------------------------------------------
// Typed bulk paths
// ---------------------------------------------------------------------------

#[tokio::test]
async fn typed_bulk_update_values_records_secret_columns_as_changed() {
    boot().await;
    let account = typed_account().await;
    let (key, hash) = (tag("bulk-key"), tag("bulk-hash"));

    let mut values = Map::new();
    values.insert("label".into(), json!("Bulk Renamed"));
    values.insert("api_key".into(), json!(key));
    values.insert("password_hash".into(), json!(hash));
    SecretAccount::objects()
        .filter(secret_account::ID.eq(account.id))
        .update_values(values)
        .await
        .unwrap();

    let (raw, changes) = audit_changes(account.id, "update").await;
    assert_eq!(
        changes["label"],
        json!({ "from": "Acme", "to": "Bulk Renamed" }),
        "a non-secret column must still record from/to: {raw}"
    );
    assert_changed_marker("typed bulk update_values", &raw, &changes, "api_key");
    assert_changed_marker("typed bulk update_values", &raw, &changes, "password_hash");
    assert_no_plaintext("typed bulk update_values", &raw, &[&key, &hash]);
}

#[tokio::test]
async fn typed_update_expr_records_a_numeric_secret_as_changed() {
    boot().await;
    let account = typed_account().await;

    SecretAccount::objects()
        .filter(secret_account::ID.eq(account.id))
        .update_expr("failed_pins", F::col("failed_pins").add(1))
        .await
        .unwrap();

    let (raw, changes) = audit_changes(account.id, "update").await;
    assert_changed_marker("typed update_expr", &raw, &changes, "failed_pins");
    // The numeric secret's old and new value ("0" and "1") are in no `from`/`to`.
    assert!(
        changes["failed_pins"].is_string(),
        "a secret column is the bare marker string, never a from/to object: {raw}"
    );
}
