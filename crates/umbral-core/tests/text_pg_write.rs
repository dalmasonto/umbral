//! gaps8 #45 (write half): `#[umbral(xml)]`, `#[umbral(ltree)]` and `#[umbral(bit)]`
//! fields must WRITE through the ORM on Postgres, typed and dynamic.
//!
//! The binder sends these values as text parameters, and Postgres refuses a text
//! parameter for an `xml`, `ltree` or `bit varying` column (SQLSTATE 42804:
//! "column is of type xml but expression is of type text"). The fix casts the bound
//! value in the INSERT / UPDATE (and the RETURNING list) for those three types only.
//!
//! Every write path is listed below against one model that holds all three types,
//! and each result is checked by reading the row back with RAW SQL cast to text, so
//! this file does not depend on the ORM read path it is not testing. The checks run
//! in one test and report every failing path together.
//!
//! Gated on `UMBRAL_TEST_POSTGRES_URL` and the `ltree` extension. Its own binary
//! (`App::build` publishes process-global state) and a single test (a pooled Postgres
//! connection is tied to the runtime that opened it).

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;

use serde_json::{Map, Value, json};
use umbral::orm::DynQuerySet;
use umbral_core::migrate::ModelMeta;

#[derive(Debug, Clone, sqlx::FromRow, serde::Serialize, serde::Deserialize, umbral::orm::Model)]
#[umbral(table = "umbral_f4_write_doc")]
pub struct WriteDoc {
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

type Check<'a> = Pin<Box<dyn Future<Output = Result<(), String>> + 'a>>;

fn check<'a>(f: impl Future<Output = Result<(), String>> + 'a) -> Check<'a> {
    Box::pin(f)
}

fn doc(title: &str, body: &str, path: &str, flags: &str, note: Option<&str>) -> WriteDoc {
    WriteDoc {
        id: 0,
        body: body.to_string(),
        path: path.to_string(),
        flags: flags.to_string(),
        note: note.map(str::to_string),
        title: title.to_string(),
    }
}

/// `(body, path, flags, note)` of the row with this title, read with raw SQL cast to
/// text, so the answer does not depend on the ORM's own read path.
async fn raw(
    pool: &sqlx::PgPool,
    title: &str,
) -> Result<(String, String, String, Option<String>), String> {
    sqlx::query_as::<_, (String, String, String, Option<String>)>(
        "SELECT body::text, path::text, flags::text, note::text \
         FROM umbral_f4_write_doc WHERE title = $1",
    )
    .bind(title)
    .fetch_one(pool)
    .await
    .map_err(|e| format!("no readable row titled {title:?}: {e}"))
}

async fn expect_raw(
    pool: &sqlx::PgPool,
    title: &str,
    want: (&str, &str, &str, Option<&str>),
) -> Result<(), String> {
    let got = raw(pool, title).await?;
    let want = (
        want.0.to_string(),
        want.1.to_string(),
        want.2.to_string(),
        want.3.map(str::to_string),
    );
    if got != want {
        return Err(format!("row {title:?} holds {got:?}, expected {want:?}"));
    }
    Ok(())
}

fn expect_instance(what: &str, got: &WriteDoc, want: &WriteDoc) -> Result<(), String> {
    let same = got.body == want.body
        && got.path == want.path
        && got.flags == want.flags
        && got.note == want.note
        && got.title == want.title;
    if !same {
        return Err(format!(
            "{what}: returned {got:?}, expected the values of {want:?}"
        ));
    }
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs UMBRAL_TEST_POSTGRES_URL + CREATE EXTENSION ltree; run isolated"]
async fn every_write_path_stores_xml_ltree_and_bit_values_on_postgres() {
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
    sqlx::query("DROP TABLE IF EXISTS umbral_f4_write_doc")
        .execute(&pool)
        .await
        .unwrap();

    let mut settings = umbral::Settings::from_env().expect("settings");
    settings.database_url = url.clone();
    umbral::App::builder()
        .settings(settings)
        .database("default", db.clone())
        .model::<WriteDoc>()
        .build()
        .expect("App::build");
    umbral_core::migrate::create_tables_for_tests()
        .await
        .expect("create the test schema");

    // Rows for the UPDATE checks are seeded with raw SQL and hand-written casts, so each
    // UPDATE path is exercised on its own and does not depend on an INSERT path working.
    for (title, body, path, flags, note) in [
        ("s_upd", "<u/>", "U.V", "1", Some("<un/>")),
        ("s_save", "<s/>", "S.V", "0", None),
        ("s_bulk_a", "<ba0/>", "B.A", "1", Some("<p/>")),
        ("s_bulk_b", "<bb0/>", "B.B", "10", None),
        ("s_json", "<j0/>", "J.S", "1000", Some("<jn/>")),
        ("s_form", "<fo/>", "F.S", "11", Some("<fno/>")),
    ] {
        sqlx::query(
            "INSERT INTO umbral_f4_write_doc (body, path, flags, note, title) \
             VALUES ($1::xml, $2::ltree, $3::bit varying, $4::xml, $5)",
        )
        .bind(body)
        .bind(path)
        .bind(flags)
        .bind(note)
        .bind(title)
        .execute(&pool)
        .await
        .expect("seed row");
    }

    let meta = ModelMeta::for_::<WriteDoc>();
    let mut checks: Vec<(&str, Check<'_>)> = Vec::new();

    // ── typed ───────────────────────────────────────────────────────────────

    checks.push((
        "Manager::create (typed INSERT ... RETURNING decodes into the model)",
        check(async {
            let want = doc("t_create", "<a>hi</a>", "Top.Science", "101", Some("<n/>"));
            let got = WriteDoc::objects()
                .create(want.clone())
                .await
                .map_err(|e| e.to_string())?;
            expect_instance("create", &got, &want)?;
            expect_raw(
                &pool,
                "t_create",
                ("<a>hi</a>", "Top.Science", "101", Some("<n/>")),
            )
            .await
        }),
    ));

    checks.push((
        "Manager::create with a NULL nullable xml column",
        check(async {
            let want = doc("t_create_null", "<b/>", "Top.Arts", "0", None);
            let got = WriteDoc::objects()
                .create(want.clone())
                .await
                .map_err(|e| e.to_string())?;
            expect_instance("create(null note)", &got, &want)?;
            expect_raw(&pool, "t_create_null", ("<b/>", "Top.Arts", "0", None)).await
        }),
    ));

    checks.push((
        "Manager::bulk_create (multi-row INSERT)",
        check(async {
            let n = WriteDoc::objects()
                .bulk_create(vec![
                    doc("t_bulk_a", "<x/>", "A.B", "1", Some("<p/>")),
                    doc("t_bulk_b", "<y/>", "A.C", "10", None),
                ])
                .await
                .map_err(|e| e.to_string())?;
            if n != 2 {
                return Err(format!("bulk_create reported {n} rows, expected 2"));
            }
            expect_raw(&pool, "t_bulk_a", ("<x/>", "A.B", "1", Some("<p/>"))).await?;
            expect_raw(&pool, "t_bulk_b", ("<y/>", "A.C", "10", None)).await
        }),
    ));

    checks.push((
        "QuerySet::update_values (typed UPDATE by predicate), including setting NULL",
        check(async {
            let mut set = Map::new();
            set.insert("body".into(), json!("<z>new</z>"));
            set.insert("path".into(), json!("Top.New"));
            set.insert("flags".into(), json!("1111"));
            set.insert("note".into(), Value::Null);
            let n = WriteDoc::objects()
                .filter(write_doc::TITLE.eq("s_upd"))
                .update_values(set)
                .await
                .map_err(|e| e.to_string())?;
            if n != 1 {
                return Err(format!("update_values touched {n} rows, expected 1"));
            }
            expect_raw(&pool, "s_upd", ("<z>new</z>", "Top.New", "1111", None)).await
        }),
    ));

    checks.push((
        "Manager::save (typed UPDATE of an existing row, RETURNING decodes)",
        check(async {
            let mut row = WriteDoc::objects()
                .filter(write_doc::TITLE.eq("s_save"))
                .first()
                .await
                .map_err(|e| e.to_string())?
                .ok_or("the seeded s_save row vanished")?;
            row.body = "<saved/>".into();
            row.path = "Top.Saved".into();
            row.flags = "0101".into();
            row.note = Some("<now/>".into());
            let want = row.clone();
            let got = WriteDoc::objects()
                .save(row)
                .await
                .map_err(|e| e.to_string())?;
            expect_instance("save", &got, &want)?;
            expect_raw(
                &pool,
                "s_save",
                ("<saved/>", "Top.Saved", "0101", Some("<now/>")),
            )
            .await
        }),
    ));

    checks.push((
        "Manager::bulk_update (typed UPDATE ... CASE per row)",
        check(async {
            let mut rows = WriteDoc::objects()
                .filter(write_doc::TITLE.eq("s_bulk_a") | write_doc::TITLE.eq("s_bulk_b"))
                .fetch()
                .await
                .map_err(|e| e.to_string())?;
            rows.sort_by(|a, b| a.title.cmp(&b.title));
            if rows.len() != 2 {
                return Err(format!("expected 2 bulk rows, found {}", rows.len()));
            }
            rows[0].body = "<ba/>".into();
            rows[0].flags = "11".into();
            rows[1].path = "Z.Y".into();
            rows[1].note = Some("<bn/>".into());
            WriteDoc::objects()
                .bulk_update(rows)
                .await
                .map_err(|e| e.to_string())?;
            expect_raw(&pool, "s_bulk_a", ("<ba/>", "B.A", "11", Some("<p/>"))).await?;
            expect_raw(&pool, "s_bulk_b", ("<bb0/>", "Z.Y", "10", Some("<bn/>"))).await
        }),
    ));

    // ── dynamic ─────────────────────────────────────────────────────────────

    checks.push((
        "DynQuerySet::insert_json (REST create; the returned row is decoded)",
        check(async {
            let body = json!({
                "body": "<d>json</d>", "path": "Dyn.Json", "flags": "100",
                "note": "<dn/>", "title": "d_insert_json"
            });
            let returned = DynQuerySet::for_meta(&meta)
                .insert_json(body.as_object().unwrap())
                .await
                .map_err(|e| e.to_string())?;
            for (col, want) in [
                ("body", "<d>json</d>"),
                ("path", "Dyn.Json"),
                ("flags", "100"),
            ] {
                if returned.get(col).and_then(Value::as_str) != Some(want) {
                    return Err(format!(
                        "insert_json returned {:?} for `{col}`, expected {want:?}",
                        returned.get(col)
                    ));
                }
            }
            expect_raw(
                &pool,
                "d_insert_json",
                ("<d>json</d>", "Dyn.Json", "100", Some("<dn/>")),
            )
            .await
        }),
    ));

    checks.push((
        "DynQuerySet::update_json (REST patch), including setting NULL",
        check(async {
            let patch = json!({ "body": "<d>patched</d>", "flags": "1", "note": null });
            let n = DynQuerySet::for_meta(&meta)
                .filter_eq_string("title", "s_json")
                .update_json(patch.as_object().unwrap())
                .await
                .map_err(|e| e.to_string())?;
            if n != 1 {
                return Err(format!("update_json touched {n} rows, expected 1"));
            }
            expect_raw(&pool, "s_json", ("<d>patched</d>", "J.S", "1", None)).await
        }),
    ));

    checks.push((
        "DynQuerySet::insert_form (admin create form, string values)",
        check(async {
            let mut form: HashMap<String, String> = HashMap::new();
            form.insert("body".into(), "<f>form</f>".into());
            form.insert("path".into(), "Dyn.Form".into());
            form.insert("flags".into(), "110".into());
            form.insert("note".into(), "<fn/>".into());
            form.insert("title".into(), "d_insert_form".into());
            DynQuerySet::for_meta(&meta)
                .insert_form(&form, &[])
                .await
                .map_err(|e| e.to_string())?;
            expect_raw(
                &pool,
                "d_insert_form",
                ("<f>form</f>", "Dyn.Form", "110", Some("<fn/>")),
            )
            .await
        }),
    ));

    checks.push((
        "DynQuerySet::update_form (admin edit form, string values)",
        check(async {
            let mut form: HashMap<String, String> = HashMap::new();
            form.insert("body".into(), "<f>edited</f>".into());
            form.insert("path".into(), "Dyn.Edited".into());
            form.insert("flags".into(), "0".into());
            DynQuerySet::for_meta(&meta)
                .filter_eq_string("title", "s_form")
                .update_form(&form, &["note".to_string(), "title".to_string()])
                .await
                .map_err(|e| e.to_string())?;
            expect_raw(
                &pool,
                "s_form",
                ("<f>edited</f>", "Dyn.Edited", "0", Some("<fno/>")),
            )
            .await
        }),
    ));

    // ── the database still validates the value, now that it is cast ────────

    checks.push((
        "a malformed value is REFUSED by Postgres and nothing is written",
        check(async {
            let before: i64 = sqlx::query_scalar("SELECT count(*) FROM umbral_f4_write_doc")
                .fetch_one(&pool)
                .await
                .map_err(|e| e.to_string())?;
            for (what, bad) in [
                ("xml", doc("bad_xml", "<unclosed", "A.B", "1", None)),
                (
                    "ltree",
                    doc("bad_ltree", "<a/>", "not a valid path!", "1", None),
                ),
                ("bit varying", doc("bad_bit", "<a/>", "A.B", "12", None)),
            ] {
                if WriteDoc::objects().create(bad).await.is_ok() {
                    return Err(format!("a malformed {what} value was accepted"));
                }
            }
            let after: i64 = sqlx::query_scalar("SELECT count(*) FROM umbral_f4_write_doc")
                .fetch_one(&pool)
                .await
                .map_err(|e| e.to_string())?;
            if after != before {
                return Err(format!(
                    "{} rows appeared from refused writes",
                    after - before
                ));
            }
            Ok(())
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
        "write paths that do not store xml / ltree / bit varying values on Postgres:\n{}",
        failures.join("\n")
    );
}
