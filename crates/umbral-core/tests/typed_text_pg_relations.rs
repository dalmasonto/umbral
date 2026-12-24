//! gaps8 #45 (relation reads): a typed read of a RELATED row that holds an
//! `#[umbral(xml)]`, `#[umbral(ltree)]` or `#[umbral(bit)]` column must return the stored
//! values on Postgres.
//!
//! sqlx refuses to decode those three Postgres types as `String`, so every select list
//! that reads them must project `CAST("col" AS text) AS "col"`. The typed base read, the
//! typed write, and the dynamic (JSON) reads were fixed in earlier commits; this file lists
//! the typed RELATION reads, one per way a related row reaches a typed model:
//!
//! - `select_related` (the forward-FK prefetch, typed `FromRow` of the target);
//! - `join_related` (the JOIN projection of the target's columns);
//! - the to-one relation accessor (`book.author().await`, the traversal leaf select);
//! - the reverse-FK relation accessor (`author.book_set()`, the to-many leaf select);
//! - `prefetch_related` of an M2M (the junction + child query);
//! - a DEEP to-one chain (`review.book().author()`, two hops: the traversal resolver's leaf
//!   select) and two DEEP crossing-to-many chains whose to-many hop is the LAST one
//!   (`review.book().labels()`, a to-one prefix then an M2M leaf; `book.author().book_set()`,
//!   a to-one prefix then a reverse-FK leaf: the crossing-to-many leaf select). A SINGLE hop
//!   takes a lighter path that reads through the cast base queryset, so only a chain of two
//!   hops or more reaches the resolver's own select list (gaps8 #45). A reverse FK in the
//!   MIDDLE of a to-many chain (`author.book_set().labels()`) is refused by the ORM on
//!   purpose in Phase 1, so it cannot be tested here;
//! - an `on_tx` typed read, and the plain typed read, as controls that already worked.
//!
//! Every check reads real rows back through the public accessor and compares the three
//! text-backed values; the checks run in one test and report every failing path together.
//!
//! Gated on `UMBRAL_TEST_POSTGRES_URL` and the `ltree` extension. Its own binary
//! (`App::build` publishes process-global state) and a single test (a pooled Postgres
//! connection is tied to the runtime that opened it).

#![allow(dead_code)]

use std::future::Future;
use std::pin::Pin;

use serde::{Deserialize, Serialize};
use umbral::orm::{ForeignKey, M2M};

const BIO: &str = "<bio>ada</bio>";
const PATH: &str = "Top.Science";
const FLAGS: &str = "101";
const BLURB: &str = "<blurb>first</blurb>";
const NOTE: &str = "<note>tagged</note>";

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "umbral_f45_author")]
pub struct Author {
    pub id: i64,
    pub name: String,
    #[umbral(xml)]
    pub bio: String,
    #[umbral(ltree)]
    pub path: String,
    #[umbral(bit)]
    pub flags: String,
}

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "umbral_f45_label")]
pub struct Label {
    pub id: i64,
    pub name: String,
    #[umbral(xml)]
    pub note: String,
}

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "umbral_f45_review")]
pub struct Review {
    pub id: i64,
    pub text: String,
    pub book: ForeignKey<Book>,
}

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "umbral_f45_book")]
pub struct Book {
    pub id: i64,
    pub title: String,
    #[umbral(xml)]
    pub blurb: String,
    pub author: ForeignKey<Author>,
    #[sqlx(skip)]
    #[serde(skip)]
    #[umbral(m2m = "umbral_f45_label")]
    pub labels: M2M<Label>,
}

type Check<'a> = Pin<Box<dyn Future<Output = Result<(), String>> + 'a>>;

fn check<'a>(f: impl Future<Output = Result<(), String>> + 'a) -> Check<'a> {
    Box::pin(f)
}

fn expect_author(what: &str, got: &Author) -> Result<(), String> {
    if got.bio == BIO && got.path == PATH && got.flags == FLAGS && got.name == "ada" {
        Ok(())
    } else {
        Err(format!(
            "{what}: read the author as (bio {:?}, path {:?}, flags {:?}), expected \
             ({BIO:?}, {PATH:?}, {FLAGS:?})",
            got.bio, got.path, got.flags
        ))
    }
}

fn expect_book(what: &str, got: &Book) -> Result<(), String> {
    if got.blurb == BLURB && got.title == "first" {
        Ok(())
    } else {
        Err(format!(
            "{what}: read the book blurb as {:?}, expected {BLURB:?}",
            got.blurb
        ))
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs UMBRAL_TEST_POSTGRES_URL + CREATE EXTENSION ltree; run isolated"]
async fn typed_relation_reads_return_xml_ltree_and_bit_values_on_postgres() {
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
    for table in [
        "umbral_f45_review",
        "umbral_f45_book_labels",
        "umbral_f45_book",
        "umbral_f45_label",
        "umbral_f45_author",
    ] {
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "DROP TABLE IF EXISTS {table} CASCADE"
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
        .model::<Author>()
        .model::<Label>()
        .model::<Book>()
        .model::<Review>()
        .build()
        .expect("App::build");
    umbral_core::migrate::create_tables_for_tests()
        .await
        .expect("create the test schema");

    // Seed through the ORM (the typed write path is fixed and covered by text_pg_write).
    let author = Author::objects()
        .create(Author {
            id: 0,
            name: "ada".into(),
            bio: BIO.into(),
            path: PATH.into(),
            flags: FLAGS.into(),
        })
        .await
        .expect("create author");
    let book = Book::objects()
        .create(Book {
            id: 0,
            title: "first".into(),
            blurb: BLURB.into(),
            author: ForeignKey::new(author.id),
            labels: M2M::empty(),
        })
        .await
        .expect("create book");
    let label = Label::objects()
        .create(Label {
            id: 0,
            name: "tagged".into(),
            note: NOTE.into(),
        })
        .await
        .expect("create label");
    book.labels.add(&label).await.expect("link the label");
    Review::objects()
        .create(Review {
            id: 0,
            text: "great".into(),
            book: ForeignKey::new(book.id),
        })
        .await
        .expect("create review");

    let (author_id, book_id) = (author.id, book.id);
    let mut checks: Vec<(&str, Check<'_>)> = Vec::new();

    // ── controls: these already worked ───────────────────────────────────────

    checks.push((
        "control: the plain typed read",
        check(async {
            let a = Author::objects()
                .filter(author::ID.eq(author_id))
                .first()
                .await
                .map_err(|e| e.to_string())?
                .ok_or("the author is missing")?;
            expect_author("plain read", &a)
        }),
    ));

    checks.push((
        "control: an on_tx typed read",
        check(async {
            let a = umbral::db::transaction::<_, _, sqlx::Error>(move |tx| {
                Box::pin(async move {
                    Author::objects()
                        .filter(author::ID.eq(author_id))
                        .on_tx(tx)
                        .first()
                        .await
                })
            })
            .await
            .map_err(|e| e.to_string())?
            .ok_or("the author is missing inside the transaction")?;
            expect_author("on_tx read", &a)
        }),
    ));

    // ── the typed relation reads ─────────────────────────────────────────────

    checks.push((
        "select_related (typed forward-FK prefetch)",
        check(async {
            let books = Book::objects()
                .filter(book::ID.eq(book_id))
                .select_related("author")
                .fetch()
                .await
                .map_err(|e| e.to_string())?;
            let author = books
                .first()
                .and_then(|b| b.author.__resolved())
                .ok_or("select_related left the author unresolved")?;
            expect_author("select_related", author)
        }),
    ));

    checks.push((
        "join_related (JOIN projection of the target's columns)",
        check(async {
            let books = Book::objects()
                .filter(book::ID.eq(book_id))
                .join_related("author")
                .fetch()
                .await
                .map_err(|e| e.to_string())?;
            let author = books
                .first()
                .and_then(|b| b.author.__resolved())
                .ok_or("join_related left the author unresolved")?;
            expect_author("join_related", author)
        }),
    ));

    checks.push((
        "to-one relation accessor (book.author())",
        check(async {
            let b = Book::objects()
                .filter(book::ID.eq(book_id))
                .first()
                .await
                .map_err(|e| e.to_string())?
                .ok_or("the book is missing")?;
            let a = b.author().await.map_err(|e| e.to_string())?;
            expect_author("book.author()", &a)
        }),
    ));

    checks.push((
        "reverse-FK relation accessor (author.book_set())",
        check(async {
            let a = Author::objects()
                .filter(author::ID.eq(author_id))
                .first()
                .await
                .map_err(|e| e.to_string())?
                .ok_or("the author is missing")?;
            let books = a.book_set().fetch().await.map_err(|e| e.to_string())?;
            let b = books.first().ok_or("author.book_set() returned no books")?;
            expect_book("author.book_set()", b)
        }),
    ));

    checks.push((
        "prefetch_related of an M2M (junction + child query)",
        check(async {
            let books = Book::objects()
                .filter(book::ID.eq(book_id))
                .prefetch_related("labels")
                .fetch()
                .await
                .map_err(|e| e.to_string())?;
            let b = books.first().ok_or("the book is missing")?;
            let labels = b.labels().fetch().await.map_err(|e| e.to_string())?;
            match labels.first() {
                Some(l) if l.note == NOTE => Ok(()),
                other => Err(format!(
                    "M2M prefetch read the label as {other:?}, expected note {NOTE:?}"
                )),
            }
        }),
    ));

    checks.push((
        "deep to-one chain (review.book().author())",
        check(async {
            let r = Review::objects()
                .first()
                .await
                .map_err(|e| e.to_string())?
                .ok_or("the review is missing")?;
            let a = r.book().author().await.map_err(|e| e.to_string())?;
            expect_author("review.book().author()", &a)
        }),
    ));

    checks.push((
        "deep crossing-to-many chain, M2M leaf (review.book().labels())",
        check(async {
            let r = Review::objects()
                .first()
                .await
                .map_err(|e| e.to_string())?
                .ok_or("the review is missing")?;
            let labels = r.book().labels().fetch().await.map_err(|e| e.to_string())?;
            match labels.first() {
                Some(l) if l.note == NOTE => Ok(()),
                other => Err(format!(
                    "review.book().labels() read the label as {other:?}, expected note {NOTE:?}"
                )),
            }
        }),
    ));

    checks.push((
        "deep crossing-to-many chain, reverse-FK leaf (book.author().book_set())",
        check(async {
            let b = Book::objects()
                .filter(book::ID.eq(book_id))
                .first()
                .await
                .map_err(|e| e.to_string())?
                .ok_or("the book is missing")?;
            let books = b
                .author()
                .book_set()
                .fetch()
                .await
                .map_err(|e| e.to_string())?;
            let found = books
                .first()
                .ok_or("book.author().book_set() returned no books")?;
            expect_book("book.author().book_set()", found)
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
        "typed relation reads that do not return the stored xml / ltree / bit values:\n{}",
        failures.join("\n")
    );
}
