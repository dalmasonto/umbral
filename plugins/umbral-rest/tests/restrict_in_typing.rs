//! `ScopeDecision::RestrictIn` binds its values as STRINGS — the scope hooks
//! speak strings because `Identity` ids are strings by contract. But the
//! scoped column is usually a BIGINT id/FK, and Postgres refuses the mixed
//! comparison outright: `operator does not exist: bigint = text` — every
//! scoped LIST endpoint 500s. SQLite coerces silently, which is why the
//! membership_scope suite (SQLite-backed) never caught it; it surfaced the
//! first time TaskFlow's scoped REST ran against a real Postgres.
//!
//! The fix types the bound values from the COLUMN's `SqlType`:
//!   * integer-family column → parse and bind i64s. A value that does not
//!     parse can never match an integer column, so it is dropped rather than
//!     poisoning the query's types; if EVERY value drops, that is an empty
//!     membership and must stay a deny-all (never unconstrained).
//!   * text/unknown column → bind the strings unchanged (String-PK models
//!     keep working exactly as before).
//!
//! `typed_restrict_in_values` is the pure decision kernel, tested here
//! without a database.

use sea_query::{PostgresQueryBuilder, Query, SimpleExpr, Value as SeaValue};
use serde::{Deserialize, Serialize};
use umbral::orm::{ForeignKey, Model, SqlType};
use umbral_rest::{TypedScopeValues, typed_restrict_expr, typed_restrict_in_values};

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, Model)]
#[umbral(table = "restrict_typing_int_owner")]
struct IntOwner {
    id: i64,
    name: String,
}

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, Model)]
#[umbral(table = "restrict_typing_str_owner")]
struct StrOwner {
    #[umbral(primary_key)]
    id: String,
    name: String,
}

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, Model)]
#[umbral(table = "restrict_typing_uuid_owner")]
struct UuidOwner {
    #[umbral(primary_key)]
    id: uuid::Uuid,
    name: String,
}

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, Model)]
#[umbral(table = "restrict_typing_item")]
struct ScopedItem {
    id: i64,
    owner_bigint: i64,
    owner_int: i32,
    owner_uuid: uuid::Uuid,
    owner_str: String,
    fk_int: ForeignKey<IntOwner>,
    fk_str: ForeignKey<StrOwner>,
    fk_uuid: ForeignKey<UuidOwner>,
}

fn strings(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

fn rendered_values(expr: SimpleExpr) -> Vec<SeaValue> {
    let mut stmt = Query::select();
    stmt.column(sea_query::Alias::new("id"))
        .from(sea_query::Alias::new("restrict_typing_item"))
        .and_where(expr);
    let (_sql, values) = stmt.build(PostgresQueryBuilder);
    values.0
}

#[test]
fn integer_columns_bind_parsed_i64s() {
    for ty in [
        SqlType::BigInt,
        SqlType::Integer,
        SqlType::SmallInt,
        SqlType::ForeignKey,
    ] {
        match typed_restrict_in_values(Some(ty), strings(&["2", "7"])) {
            TypedScopeValues::Ints(ints) => assert_eq!(ints, vec![2, 7], "{ty:?}"),
            other => panic!("{ty:?} must bind ints, got {other:?}"),
        }
    }
}

#[test]
fn uuid_columns_bind_parsed_uuids() {
    let u1 = "550e8400-e29b-41d4-a716-446655440000";
    let u2 = "6ba7b810-9dad-11d1-80b4-00c04fd430c8";
    match typed_restrict_in_values(Some(SqlType::Uuid), strings(&[u1, "bad-uuid", u2])) {
        TypedScopeValues::Uuids(uuids) => {
            assert_eq!(
                uuids,
                vec![
                    uuid::Uuid::parse_str(u1).unwrap(),
                    uuid::Uuid::parse_str(u2).unwrap(),
                ]
            );
        }
        other => panic!("expected Uuids, got {other:?}"),
    }
    assert_eq!(
        typed_restrict_in_values(Some(SqlType::Uuid), strings(&["not-a-uuid"])),
        TypedScopeValues::Deny
    );
}

#[test]
fn non_numeric_values_are_dropped_for_integer_columns() {
    match typed_restrict_in_values(Some(SqlType::BigInt), strings(&["2", "not-a-number"])) {
        TypedScopeValues::Ints(ints) => assert_eq!(ints, vec![2]),
        other => panic!("expected ints, got {other:?}"),
    }
}

/// All values unparseable = the caller belongs to nothing this column can
/// express — that must be DENY, the same fail-closed default as an empty
/// membership list.
#[test]
fn all_unparseable_is_deny_not_unconstrained() {
    match typed_restrict_in_values(Some(SqlType::BigInt), strings(&["nope", "also-no"])) {
        TypedScopeValues::Deny => {}
        other => panic!("expected Deny, got {other:?}"),
    }
}

#[test]
fn text_columns_keep_their_strings() {
    match typed_restrict_in_values(
        Some(SqlType::Text),
        strings(&["user:42", "email:x@y", "001"]),
    ) {
        TypedScopeValues::Strings(vals) => {
            assert_eq!(vals, strings(&["user:42", "email:x@y", "001"]))
        }
        other => panic!("expected strings, got {other:?}"),
    }
}

/// An unknown column (model not in the registry, or a computed column) must
/// not change behavior: bind strings, exactly as before the fix.
#[test]
fn unknown_column_type_keeps_strings() {
    match typed_restrict_in_values(None, strings(&["3"])) {
        TypedScopeValues::Strings(vals) => assert_eq!(vals, strings(&["3"])),
        other => panic!("expected strings, got {other:?}"),
    }
}

#[tokio::test]
async fn restrict_expr_binds_numeric_uuid_and_string_pks_by_column_type() {
    // Boot a minimal app with all four models so `fk_effective_type` resolves
    // FK targets to numeric, string, AND UUID PKs through the real registry.
    let pool = umbral::db::connect("sqlite::memory:").await.unwrap();
    let _app = umbral::App::builder()
        .settings(umbral::Settings::from_env().unwrap())
        .database("default", pool)
        .model::<IntOwner>()
        .model::<StrOwner>()
        .model::<UuidOwner>()
        .model::<ScopedItem>()
        .build_deferred()
        .unwrap();
    let meta = umbral::migrate::model_meta_for_table("restrict_typing_item")
        .expect("ScopedItem registered");

    // BigInt binds as BigInt (never Text, which Postgres rejects with 42883).
    let expr = typed_restrict_expr(Some(&meta), "owner_bigint", "42").expect("valid bigint");
    assert_eq!(rendered_values(expr), vec![SeaValue::BigInt(Some(42))]);
    assert!(
        typed_restrict_expr(Some(&meta), "owner_bigint", "not-a-number").is_none(),
        "unparseable value for bigint column must fail closed (None)"
    );

    // Integer binds as Int.
    let expr = typed_restrict_expr(Some(&meta), "owner_int", "7").expect("valid int");
    assert_eq!(rendered_values(expr), vec![SeaValue::Int(Some(7))]);
    assert!(typed_restrict_expr(Some(&meta), "owner_int", "abc").is_none());

    // Uuid binds as Uuid.
    let raw_uuid = "550e8400-e29b-41d4-a716-446655440000";
    let expected_uuid = uuid::Uuid::parse_str(raw_uuid).unwrap();
    let expr = typed_restrict_expr(Some(&meta), "owner_uuid", raw_uuid).expect("valid uuid");
    assert_eq!(
        rendered_values(expr),
        vec![SeaValue::Uuid(Some(Box::new(expected_uuid)))]
    );
    assert!(typed_restrict_expr(Some(&meta), "owner_uuid", "not-a-uuid").is_none());

    // String PK (even numeric-looking like "001" or "42") stays String!
    let expr = typed_restrict_expr(Some(&meta), "owner_str", "001").expect("valid text");
    assert_eq!(
        rendered_values(expr),
        vec![SeaValue::String(Some(Box::new("001".to_string())))]
    );
    let expr = typed_restrict_expr(Some(&meta), "owner_str", "usr_alice").expect("valid text");
    assert_eq!(
        rendered_values(expr),
        vec![SeaValue::String(Some(Box::new("usr_alice".to_string())))]
    );

    // ForeignKey columns resolve to their TARGET model's PK type!
    let expr = typed_restrict_expr(Some(&meta), "fk_int", "99").expect("fk -> i64");
    assert_eq!(rendered_values(expr), vec![SeaValue::BigInt(Some(99))]);
    assert!(typed_restrict_expr(Some(&meta), "fk_int", "not-int").is_none());

    let expr = typed_restrict_expr(Some(&meta), "fk_str", "007").expect("fk -> String");
    assert_eq!(
        rendered_values(expr),
        vec![SeaValue::String(Some(Box::new("007".to_string())))]
    );
    let expr = typed_restrict_expr(Some(&meta), "fk_str", "usr_bob").expect("fk -> String");
    assert_eq!(
        rendered_values(expr),
        vec![SeaValue::String(Some(Box::new("usr_bob".to_string())))]
    );

    let expr = typed_restrict_expr(Some(&meta), "fk_uuid", raw_uuid).expect("fk -> Uuid");
    assert_eq!(
        rendered_values(expr),
        vec![SeaValue::Uuid(Some(Box::new(expected_uuid)))]
    );
    assert!(typed_restrict_expr(Some(&meta), "fk_uuid", "bad").is_none());

    // Unknown column or missing meta keeps string binding.
    let expr = typed_restrict_expr(Some(&meta), "computed_col", "42").expect("fallback");
    assert_eq!(
        rendered_values(expr),
        vec![SeaValue::String(Some(Box::new("42".to_string())))]
    );
    let expr = typed_restrict_expr(None, "owner_bigint", "42").expect("fallback");
    assert_eq!(
        rendered_values(expr),
        vec![SeaValue::String(Some(Box::new("42".to_string())))]
    );
}
