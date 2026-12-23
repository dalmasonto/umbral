#![allow(dead_code)]

//! gaps8 #91: `#[umbral(admin_create = false)]` is runtime policy, never schema.
//!
//! A model that opts out says "the framework owns my rows, the admin must not create
//! them". Like `internal` (gaps8 #31) the flag is read from the LIVE registry and must
//! never reach a migration snapshot, or marking a built-in table would make every
//! upgraded app generate a migration for tables nobody touched. Unlike `internal` its
//! default is `true`, which sets a trap this file pins: a `#[serde(skip)]` field is read
//! back with `false`, and here `false` would mean "creation refused", so a snapshot
//! loaded from disk would silently lock every model it describes.
//!
//! 1. the attribute reaches `Model::ADMIN_CREATE` and `ModelMeta::admin_create`, and a
//!    model that does not write it, and a `ModelMeta::default()`, are creatable;
//! 2. the flag is absent from the serialized snapshot, so the snapshot bytes (and the hash
//!    recorded when a migration was applied) are identical whether it is set or not;
//! 3. a deserialized `ModelMeta` is creatable, whatever the live model says;
//! 4. the migration diff of a model that merely flips the flag is empty.

use serde::{Deserialize, Serialize};
use umbral::migrate::{ModelMeta, Snapshot, diff};
use umbral::orm::Model;

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "acf_core_owned", admin_create = false)]
struct Owned {
    id: i64,
    name: String,
}

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "acf_core_plain")]
struct Plain {
    id: i64,
    name: String,
}

/// `admin_create = true` written out is the default, spelled.
#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "acf_core_spelled", admin_create = true)]
struct Spelled {
    id: i64,
    name: String,
}

/// `Model::ADMIN_CREATE`, read through the trait bound the way the admin's generic code reads it.
/// A bare `assert!(<Owned as Model>::ADMIN_CREATE)` is a constant the compiler folds, which
/// `clippy::assertions_on_constants` refuses; going through a generic function keeps a wrong
/// value an ordinary failing test (naming the model) rather than a compile error that hides
/// the other tests in this file.
fn trait_flag<M: Model>() -> bool {
    M::ADMIN_CREATE
}

#[test]
fn the_attribute_reaches_the_trait_and_the_metadata() {
    assert!(!trait_flag::<Owned>(), "admin_create = false");
    assert!(trait_flag::<Plain>(), "default is creatable");
    assert!(trait_flag::<Spelled>(), "admin_create = true");

    assert!(!ModelMeta::for_::<Owned>().admin_create);
    assert!(ModelMeta::for_::<Plain>().admin_create);
    assert!(ModelMeta::for_::<Spelled>().admin_create);
    assert!(
        ModelMeta::default().admin_create,
        "a bare ModelMeta must be creatable, or every test that builds one by hand is locked"
    );
}

#[test]
fn the_flag_never_enters_a_snapshot() {
    let owned = ModelMeta::for_::<Owned>();
    let mut creatable = owned.clone();
    creatable.admin_create = true;

    let off = serde_json::to_string(&owned).expect("serialize");
    let on = serde_json::to_string(&creatable).expect("serialize");
    assert_eq!(
        off, on,
        "setting the flag must not change a single byte of the snapshot"
    );
    assert!(
        !off.contains("admin_create"),
        "the key must not appear at all: {off}"
    );
}

#[test]
fn a_snapshot_read_back_from_disk_is_creatable_whatever_the_live_model_says() {
    let owned = ModelMeta::for_::<Owned>();
    assert!(!owned.admin_create, "the live model refuses creation");

    let json = serde_json::to_value(&owned).expect("serialize");
    let back: ModelMeta = serde_json::from_value(json).expect("deserialize");

    assert!(
        back.admin_create,
        "a skipped field is read back with its default: it must be `true`, \
         not the bool default `false`, which would mean `creation refused`"
    );
}

#[test]
fn flipping_the_flag_is_not_a_schema_change() {
    let plain = ModelMeta::for_::<Plain>();
    let mut flipped = plain.clone();
    flipped.admin_create = false;

    let before = Snapshot {
        models: vec![plain],
    };
    let after = Snapshot {
        models: vec![flipped],
    };

    let ops = diff(&before, &after).expect("diff");
    assert!(
        ops.is_empty(),
        "marking a model admin_create = false must not produce a migration: {ops:?}"
    );
}
