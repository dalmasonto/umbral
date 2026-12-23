//! `DynQuerySet::filter_is_null`: `WHERE <col> IS NULL`, and the way it fails.
//!
//! Real rows through the dynamic insert the admin and REST run on, read back
//! through the same builder, so the SQL the predicate lowers to is what decides
//! the result. The case that matters most is the unknown column: a predicate
//! that is silently dropped widens a query to the whole table, so it must match
//! nothing instead, and a `delete()` behind it must delete nothing (gaps3 #56).

use serde::{Deserialize, Serialize};
use serde_json::json;
use tokio::sync::OnceCell;
use umbral::migrate::ModelMeta;
use umbral::orm::DynQuerySet;

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "isnull_note")]
pub struct IsNullNote {
    pub id: i64,
    pub label: String,
    pub owner: Option<String>,
}

static BOOT: OnceCell<()> = OnceCell::const_new();

/// Four rows, ids 1..=4: `owner` is null on 1 and 3 and set on 2 and 4.
async fn boot() {
    BOOT.get_or_init(|| async {
        let settings = umbral::Settings::from_env().expect("settings");
        let pool = umbral::db::connect_sqlite("sqlite::memory:")
            .await
            .expect("in-memory sqlite");
        umbral::App::builder()
            .settings(settings)
            .database("default", pool)
            .model::<IsNullNote>()
            .build()
            .expect("App::build");
        umbral_core::migrate::create_tables_for_tests()
            .await
            .expect("create the test schema");

        let meta = ModelMeta::for_::<IsNullNote>();
        for (label, owner) in [
            ("orphan a", json!(null)),
            ("owned a", json!("alice")),
            ("orphan b", json!(null)),
            ("owned b", json!("bob")),
        ] {
            DynQuerySet::for_meta(&meta)
                .insert_json(
                    json!({ "label": label, "owner": owner })
                        .as_object()
                        .expect("object"),
                )
                .await
                .expect("insert_json");
        }
    })
    .await;
}

async fn ids(query: DynQuerySet<'_>) -> Vec<i64> {
    query
        .order_by_col("id", false)
        .fetch_as_json()
        .await
        .expect("fetch")
        .iter()
        .map(|row| row["id"].as_i64().expect("id"))
        .collect()
}

#[tokio::test]
async fn only_the_rows_whose_column_is_null_match() {
    boot().await;
    let meta = ModelMeta::for_::<IsNullNote>();
    assert_eq!(
        ids(DynQuerySet::for_meta(&meta).filter_is_null("owner")).await,
        vec![1, 3],
        "the two orphans, and neither of the owned rows"
    );
}

#[tokio::test]
async fn it_counts_the_same_rows_it_fetches() {
    boot().await;
    let meta = ModelMeta::for_::<IsNullNote>();
    let counted = DynQuerySet::for_meta(&meta)
        .filter_is_null("owner")
        .count()
        .await
        .expect("count");
    assert_eq!(counted, 2);
}

#[tokio::test]
async fn it_combines_with_other_filters() {
    boot().await;
    let meta = ModelMeta::for_::<IsNullNote>();
    assert_eq!(
        ids(DynQuerySet::for_meta(&meta)
            .filter_is_null("owner")
            .filter_eq_string("label", "orphan b"))
        .await,
        vec![3]
    );
    // A null-owner row that does not match the other filter stays out.
    assert!(
        ids(DynQuerySet::for_meta(&meta)
            .filter_is_null("owner")
            .filter_eq_string("label", "owned a"))
        .await
        .is_empty()
    );
}

#[tokio::test]
async fn a_column_that_can_never_be_null_matches_nothing() {
    boot().await;
    let meta = ModelMeta::for_::<IsNullNote>();
    assert!(
        ids(DynQuerySet::for_meta(&meta).filter_is_null("label"))
            .await
            .is_empty()
    );
}

/// Fail closed: a column the model does not have must not widen the query.
#[tokio::test]
async fn an_unknown_column_matches_nothing_and_deletes_nothing() {
    boot().await;
    let meta = ModelMeta::for_::<IsNullNote>();
    assert!(
        ids(DynQuerySet::for_meta(&meta).filter_is_null("no_such_column"))
            .await
            .is_empty(),
        "an unknown column must match no row, not every row"
    );

    let deleted = DynQuerySet::for_meta(&meta)
        .filter_is_null("no_such_column")
        .delete()
        .await
        .expect("delete");
    assert_eq!(
        deleted, 0,
        "a dropped predicate would have deleted the table"
    );
    assert_eq!(
        ids(DynQuerySet::for_meta(&meta)).await,
        vec![1, 2, 3, 4],
        "all four rows survive"
    );
}
