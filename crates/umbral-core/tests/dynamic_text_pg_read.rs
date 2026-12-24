//! gaps8 #71: every DYNAMIC read of an `xml`, `ltree` or `bit varying` column
//! must return the stored text, never `null`.
//!
//! The dynamic decoders read those three Postgres types with
//! `try_get::<Option<String>>(..).ok().flatten()`. sqlx refuses `String` for them,
//! so the error was thrown away and a stored value came back as `null` (JSON) or
//! an empty string (the strings the admin list renders), with nothing logged.
//!
//! One model holds all three types, and EVERY dynamic read entry point is listed
//! below, in one place, against that model, so "every path" is a checkable claim:
//! a read path added later without the cast fails here, by name, instead of on a
//! user's admin page. The checks run in one test and report every failing entry
//! point together, not just the first.
//!
//! Gated on `UMBRAL_TEST_POSTGRES_URL` and the `ltree` extension. Its own binary
//! because `App::build` publishes process-global state (one build per binary), and
//! a single test because a pooled Postgres connection is tied to the runtime that
//! opened it.

use std::future::Future;
use std::pin::Pin;

use serde_json::{Map, Value, json};
use umbral::orm::DynQuerySet;
use umbral::prelude::*;
use umbral_core::migrate::ModelMeta;
use umbral_core::orm::dynamic::{DynError, decode_pg_to_json, decode_pg_to_string};

#[derive(Debug, Clone, sqlx::FromRow, serde::Serialize, serde::Deserialize, umbral::orm::Model)]
#[umbral(table = "umbral_f4_dyn_doc")]
pub struct DynTextDoc {
    pub id: i64,
    #[umbral(xml)]
    pub body: String,
    #[umbral(ltree)]
    pub path: String,
    #[umbral(bit)]
    pub flags: String,
    #[umbral(xml)]
    pub note: Option<String>,
    pub title: String,
}

/// A second model whose FK points at the first, so `select_related` has to
/// hydrate a related row that carries the three types.
#[derive(Debug, Clone, sqlx::FromRow, serde::Serialize, serde::Deserialize, umbral::orm::Model)]
#[umbral(table = "umbral_f4_dyn_note")]
pub struct DynTextNote {
    pub id: i64,
    pub label: String,
    pub doc: ForeignKey<DynTextDoc>,
}

type Check<'a> = Pin<Box<dyn Future<Output = Result<(), String>> + 'a>>;

/// Pins each check's output to `Result<(), String>` so `?` inside the async
/// blocks converts into it without an annotation on every block.
fn check<'a>(f: impl Future<Output = Result<(), String>> + 'a) -> Check<'a> {
    Box::pin(f)
}

fn text(v: Option<&Value>) -> Option<&str> {
    v.and_then(Value::as_str)
}

/// Row 1 holds a value in every column; row 2 has a NULL `note`. Every column that
/// is wrong is reported (not only the first), so one RED run shows all three types.
fn expect_row(entry: &str, row: &Map<String, Value>) -> Result<(), String> {
    let id = row.get("id").and_then(Value::as_i64);
    let (body, path, flags, note): (&str, &str, &str, Option<&str>) = match id {
        Some(1) => ("<a>hi</a>", "Top.Science", "101", Some("<n/>")),
        Some(2) => ("<b/>", "Top.Arts", "0", None),
        other => return Err(format!("{entry}: unexpected id {other:?} in {row:?}")),
    };
    let mut wrong: Vec<String> = Vec::new();
    for (col, want) in [("body", body), ("path", path), ("flags", flags)] {
        if text(row.get(col)) != Some(want) {
            wrong.push(format!("`{col}` is {:?}, expected {want:?}", row.get(col)));
        }
    }
    match (note, row.get("note")) {
        (Some(want), got) if text(got) == Some(want) => {}
        (None, Some(Value::Null)) => {}
        (_, got) => wrong.push(format!("`note` is {got:?}, expected {note:?}")),
    }
    if wrong.is_empty() {
        Ok(())
    } else {
        Err(format!("{entry}: row {id:?}: {}", wrong.join("; ")))
    }
}

fn expect_both(entry: &str, rows: &[Map<String, Value>]) -> Result<(), String> {
    if rows.len() != 2 {
        return Err(format!("{entry}: expected 2 rows, got {}", rows.len()));
    }
    for row in rows {
        expect_row(entry, row)?;
    }
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs UMBRAL_TEST_POSTGRES_URL + CREATE EXTENSION ltree; run isolated"]
async fn every_dynamic_read_path_returns_stored_xml_ltree_and_bit_values() {
    let url =
        std::env::var("UMBRAL_TEST_POSTGRES_URL").expect("UMBRAL_TEST_POSTGRES_URL must be set");
    let db = umbral::db::connect(&url).await.expect("connect");
    let umbral::db::DbPool::Postgres(pool) = &db else {
        panic!("UMBRAL_TEST_POSTGRES_URL must be a Postgres URL");
    };
    let pool = pool.clone();

    sqlx::query("CREATE EXTENSION IF NOT EXISTS ltree")
        .execute(&pool)
        .await
        .expect("ltree extension");
    for t in ["umbral_f4_dyn_note", "umbral_f4_dyn_doc"] {
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "DROP TABLE IF EXISTS {t} CASCADE"
        )))
        .execute(&pool)
        .await
        .unwrap();
    }

    let mut settings = umbral::Settings::from_env().expect("settings");
    settings.database_url = url.clone();
    umbral::App::builder()
        .settings(settings)
        .database("default", db.clone())
        .model::<DynTextDoc>()
        .model::<DynTextNote>()
        .build()
        .expect("App::build");
    umbral_core::migrate::create_tables_for_tests()
        .await
        .expect("create the test schema");

    // Seed with raw SQL and hand-written casts: the point here is the READ side.
    sqlx::query(
        "INSERT INTO umbral_f4_dyn_doc (id, body, path, flags, note, title) VALUES \
         (1, $1::xml, $2::ltree, $3::bit varying, $4::xml, 'hello'), \
         (2, $5::xml, $6::ltree, $7::bit varying, NULL, 'other')",
    )
    .bind("<a>hi</a>")
    .bind("Top.Science")
    .bind("101")
    .bind("<n/>")
    .bind("<b/>")
    .bind("Top.Arts")
    .bind("0")
    .execute(&pool)
    .await
    .expect("seed docs");
    sqlx::query("INSERT INTO umbral_f4_dyn_note (id, label, doc) VALUES (1, 'n1', 1)")
        .execute(&pool)
        .await
        .expect("seed note");

    let doc_meta = ModelMeta::for_::<DynTextDoc>();
    let note_meta = ModelMeta::for_::<DynTextNote>();

    // The delete check at the END of the list deletes row 2: a delete with a `post_delete`
    // subscriber runs `DELETE ... RETURNING *`, and the subscriber must get the stored
    // values, not nulls. The capture is declared BEFORE `checks` so the futures that borrow
    // it are dropped first.
    let seen: std::sync::Arc<std::sync::Mutex<Vec<Value>>> = Default::default();
    {
        let seen = seen.clone();
        umbral::signals::subscribe("post_delete:umbral_f4_dyn_doc", move |payload| {
            seen.lock().unwrap().push(payload.clone());
        });
    }

    let mut checks: Vec<(&str, Check<'_>)> = Vec::new();

    checks.push((
        "DynQuerySet::fetch_as_json",
        check(async {
            let rows = DynQuerySet::for_meta(&doc_meta)
                .fetch_as_json()
                .await
                .map_err(|e| e.to_string())?;
            expect_both("fetch_as_json", &rows)
        }),
    ));

    checks.push((
        "DynQuerySet::first_as_json",
        check(async {
            let row = DynQuerySet::for_meta(&doc_meta)
                .filter_pk_eq(&json!(1))
                .first_as_json()
                .await
                .map_err(|e| e.to_string())?
                .ok_or("first_as_json: no row")?;
            expect_row("first_as_json", &row)
        }),
    ));

    checks.push((
        "DynQuerySet::fetch_as_json_on (explicit pool)",
        check(async {
            let rows = DynQuerySet::for_meta(&doc_meta)
                .fetch_as_json_on(&db)
                .await
                .map_err(|e| e.to_string())?;
            expect_both("fetch_as_json_on", &rows)
        }),
    ));

    checks.push((
        "DynQuerySet::fetch_as_json_bytes (REST list body)",
        check(async {
            let page = DynQuerySet::for_meta(&doc_meta)
                .fetch_as_json_bytes(None, None, false)
                .await
                .map_err(|e| e.to_string())?;
            let parsed: Vec<Map<String, Value>> =
                serde_json::from_slice(&page.results_json).map_err(|e| e.to_string())?;
            expect_both("fetch_as_json_bytes", &parsed)
        }),
    ));

    checks.push((
        "DynQuerySet::fetch_as_strings (admin list cells)",
        check(async {
            let rows = DynQuerySet::for_meta(&doc_meta)
                .fetch_as_strings()
                .await
                .map_err(|e| e.to_string())?;
            if rows.len() != 2 {
                return Err(format!(
                    "fetch_as_strings: expected 2 rows, got {}",
                    rows.len()
                ));
            }
            for row in &rows {
                let (body, path, flags, note) = match row.get("id").map(String::as_str) {
                    Some("1") => ("<a>hi</a>", "Top.Science", "101", "<n/>"),
                    Some("2") => ("<b/>", "Top.Arts", "0", ""),
                    other => return Err(format!("fetch_as_strings: unexpected id {other:?}")),
                };
                for (col, want) in [
                    ("body", body),
                    ("path", path),
                    ("flags", flags),
                    ("note", note),
                ] {
                    let got = row.get(col).map(String::as_str);
                    if got != Some(want) {
                        return Err(format!(
                            "fetch_as_strings: row {:?} `{col}` is {got:?}, expected {want:?}",
                            row.get("id")
                        ));
                    }
                }
            }
            Ok(())
        }),
    ));

    checks.push((
        "DynQuerySet::fetch_distinct_strings (filter options)",
        check(async {
            let mut got = DynQuerySet::for_meta(&doc_meta)
                .fetch_distinct_strings("body")
                .await
                .map_err(|e| e.to_string())?;
            got.sort();
            if got != vec!["<a>hi</a>".to_string(), "<b/>".to_string()] {
                return Err(format!("fetch_distinct_strings(body): got {got:?}"));
            }
            Ok(())
        }),
    ));

    checks.push((
        "DynQuerySet::fetch_one_json_in_tx",
        check(async {
            let one = umbral::db::transaction::<_, _, DynError>(|tx| {
                Box::pin(async move {
                    let meta = ModelMeta::for_::<DynTextDoc>();
                    DynQuerySet::for_meta(&meta)
                        .filter_pk_eq(&json!(1))
                        .fetch_one_json_in_tx(tx)
                        .await
                })
            })
            .await
            .map_err(|e| e.to_string())?;
            expect_row(
                "fetch_one_json_in_tx",
                &one.ok_or("fetch_one_json_in_tx: no row")?,
            )
        }),
    ));

    checks.push((
        "DynQuerySet::fetch_all_json_in_tx",
        check(async {
            let all = umbral::db::transaction::<_, _, DynError>(|tx| {
                Box::pin(async move {
                    let meta = ModelMeta::for_::<DynTextDoc>();
                    DynQuerySet::for_meta(&meta).fetch_all_json_in_tx(tx).await
                })
            })
            .await
            .map_err(|e| e.to_string())?;
            expect_both("fetch_all_json_in_tx", &all)
        }),
    ));

    checks.push((
        "QuerySet::values (typed, JSON rows)",
        check(async {
            let rows = DynTextDoc::objects()
                .values(&["id", "body", "path", "flags", "note"])
                .await
                .map_err(|e| e.to_string())?;
            let maps: Vec<Map<String, Value>> = rows
                .into_iter()
                .map(|v| v.as_object().cloned().ok_or("values: row is not an object"))
                .collect::<Result<_, _>>()?;
            expect_both("values", &maps)
        }),
    ));

    checks.push((
        "DynQuerySet::select_related_dyn (hydrated related row)",
        check(async {
            let rows = DynQuerySet::for_meta(&note_meta)
                .select_related_dyn(&["doc".to_string()])
                .fetch_as_json()
                .await
                .map_err(|e| e.to_string())?;
            let doc = rows
                .first()
                .and_then(|r| r.get("doc"))
                .and_then(Value::as_object)
                .ok_or_else(|| format!("select_related: no hydrated `doc` object in {rows:?}"))?;
            expect_row("select_related_dyn", doc)
        }),
    ));

    // The decoders themselves: a row whose columns were NOT cast must be an
    // ERROR that says what went wrong, never `Ok(null)` / `Ok("")`.
    checks.push((
        "decode_pg_to_json / decode_pg_to_string on an UNCAST row are errors",
        check(async {
            let raw = sqlx::query("SELECT body, note FROM umbral_f4_dyn_doc WHERE id = 1")
                .fetch_one(&pool)
                .await
                .map_err(|e| e.to_string())?;
            let body_col = doc_meta
                .fields
                .iter()
                .find(|c| c.name == "body")
                .ok_or("no body column")?;
            match decode_pg_to_json(&raw, body_col) {
                Ok(v) => return Err(format!("decode_pg_to_json swallowed an uncast xml cell: {v:?}")),
                Err(e) => {
                    let msg = e.to_string();
                    if !(msg.contains("body") && msg.to_lowercase().contains("internal")) {
                        return Err(format!(
                            "the decode error must name the column and say it is an internal ORM bug: {msg}"
                        ));
                    }
                }
            }
            if let Ok(s) = decode_pg_to_string(&raw, body_col) {
                return Err(format!("decode_pg_to_string swallowed an uncast xml cell: {s:?}"));
            }
            Ok(())
        }),
    ));

    checks.push((
        "DynQuerySet::delete with a post_delete subscriber (DELETE ... RETURNING *)",
        check(async {
            let n = DynQuerySet::for_meta(&doc_meta)
                .filter_pk_eq(&json!(2))
                .delete()
                .await
                .map_err(|e| e.to_string())?;
            if n != 1 {
                return Err(format!("delete removed {n} rows, expected 1"));
            }
            let got = seen.lock().unwrap().clone();
            let instance = got
                .first()
                .and_then(|p| p.get("instance"))
                .and_then(Value::as_object)
                .ok_or_else(|| format!("no post_delete payload with an instance: {got:?}"))?;
            expect_row("delete payload", instance)
        }),
    ));

    let mut failures = Vec::new();
    for (name, check) in checks {
        if let Err(why) = check.await {
            failures.push(format!("  - {name}: {why}"));
        }
    }
    assert!(
        failures.is_empty(),
        "dynamic read entry points that do not return the stored xml / ltree / bit values:\n{}",
        failures.join("\n")
    );
}
