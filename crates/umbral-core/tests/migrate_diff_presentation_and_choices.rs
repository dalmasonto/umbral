//! Pins two claims about the migration DIFF that were only documented or read from the
//! code (Builder #17073, from Scribe's review of the shop example's planned edits):
//!
//! 1. A column that differs ONLY by `widget` (the form-renderer presentation hint) produces
//!    no operation at all, so adding `#[umbral(widget = "text")]` to a model field never
//!    asks for a migration. `Column::widget` documents itself as "excluded from the schema
//!    diff"; this makes the doc a test.
//! 2. A column that differs ONLY by `choice_labels` produces exactly ONE `AlterColumn` and
//!    nothing else, and that op renders NO SQL on SQLite (choices are enforced in Rust
//!    there, so the table is not rebuilt). So relabelling a `Choices` variant is a recorded
//!    migration that is a no-op on SQLite, and a real one on Postgres (the CHECK constraint is
//!    swapped), which is what the shop's checklist expects of `#[choices(label = "USD")]`.
//!
//! `diff` is pure over two snapshots, so these need no database and no booted App. Each
//! test also proves the diff CAN see the table (a real change is detected), so a pass is
//! not an empty diff by accident.

use umbral::migrate::{Column, ModelMeta, Operation, Snapshot, diff, render_operation_for};
use umbral::orm::SqlType;

fn snapshot(columns: Vec<Column>) -> Snapshot {
    Snapshot {
        models: vec![ModelMeta {
            name: "PinProduct".to_string(),
            table: "pin_product".to_string(),
            fields: columns,
            ..ModelMeta::default()
        }],
    }
}

fn id() -> Column {
    Column {
        name: "id".to_string(),
        ty: SqlType::BigInt,
        primary_key: true,
        nullable: false,
        ..Column::default()
    }
}

fn name_column(widget: Option<&str>) -> Column {
    Column {
        name: "name".to_string(),
        ty: SqlType::Text,
        nullable: false,
        max_length: 120,
        widget: widget.map(str::to_string),
        ..Column::default()
    }
}

fn currency_column(labels: &[&str]) -> Column {
    Column {
        name: "currency".to_string(),
        ty: SqlType::Text,
        nullable: false,
        max_length: 8,
        choices: vec!["usd".to_string(), "eur".to_string()],
        choice_labels: labels.iter().map(|l| l.to_string()).collect(),
        ..Column::default()
    }
}

#[test]
fn a_widget_only_change_produces_no_operation() {
    for (before, after) in [
        (None, Some("textarea")),
        (Some("textarea"), None),
        (Some("text"), Some("textarea")),
    ] {
        let prev = snapshot(vec![id(), name_column(before)]);
        let cur = snapshot(vec![id(), name_column(after)]);
        let ops = diff(&prev, &cur).expect("diff the two snapshots");
        assert!(
            ops.is_empty(),
            "widget {before:?} -> {after:?} must not ask for a migration, but the diff made: {ops:?}"
        );
    }

    // The control: the same diff DOES see a real change to this table. The new column is
    // nullable, because the engine refuses to add a NOT NULL column without a default to an
    // existing table (`UnsafeAlter`), which is not what this control is about.
    let prev = snapshot(vec![id(), name_column(None)]);
    let mut extra = name_column(None);
    extra.name = "sku".to_string();
    extra.nullable = true;
    let cur = snapshot(vec![id(), name_column(None), extra]);
    let ops = diff(&prev, &cur).expect("diff the two snapshots");
    assert!(
        matches!(ops.as_slice(), [Operation::AddColumn { column, .. }] if column.name == "sku"),
        "the diff must see an added column; got {ops:?}"
    );
}

#[test]
fn a_choice_label_only_change_is_exactly_one_alter_column() {
    let prev = snapshot(vec![id(), currency_column(&["Usd", "Eur"])]);
    let cur = snapshot(vec![id(), currency_column(&["USD", "EUR"])]);
    let ops = diff(&prev, &cur).expect("diff the two snapshots");

    assert_eq!(
        ops.len(),
        1,
        "relabelling choices must produce exactly one operation; got {ops:?}"
    );
    let Operation::AlterColumn { table, column, .. } = &ops[0] else {
        panic!("the one operation must be an AlterColumn; got {:?}", ops[0]);
    };
    assert_eq!(table, "pin_product");
    assert_eq!(column, "currency");

    // On SQLite the choices are enforced in Rust, so the alter renders NO SQL (the table is
    // not rebuilt for a byte-identical schema).
    assert!(
        render_operation_for(&ops[0], "sqlite").is_empty(),
        "a labels-only alter must render no SQL on SQLite; got {:?}",
        render_operation_for(&ops[0], "sqlite")
    );
}

/// Scribe's checklist says the same op is a CHECK swap on Postgres, read from a code comment
/// and not from the renderer. This pins that it is not silently empty there.
#[test]
fn a_choice_label_only_change_still_renders_sql_on_postgres() {
    let prev = snapshot(vec![id(), currency_column(&["Usd", "Eur"])]);
    let cur = snapshot(vec![id(), currency_column(&["USD", "EUR"])]);
    let ops = diff(&prev, &cur).expect("diff the two snapshots");
    let [op] = ops.as_slice() else {
        panic!("expected exactly one operation; got {ops:?}");
    };
    assert!(
        !render_operation_for(op, "postgres").is_empty(),
        "on Postgres the op is recorded and renders SQL (a CHECK swap); it rendered nothing"
    );
}
