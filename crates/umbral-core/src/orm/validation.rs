//! Pre- and post-DB validation helpers used by
//! [`DynQuerySet::insert_json`] and [`DynQuerySet::update_json`].
//!
//! Three jobs:
//!
//! 1. **Required-field check.** Walks the model's columns and
//!    rejects any required column that's missing or blank in the
//!    body. Empty strings on Text columns count as blank
//!    (a non-blank text column); JSON `{}` does
//!    not (legitimate JSONB value). FK numeric `0` does NOT —
//!    that's the FK existence check's job, where the truthful
//!    message ("row not found") replaces a synthetic "required."
//!
//! 2. **Foreign-key existence check.** For every FK column in the
//!    body, queries the target table to verify the referenced row
//!    exists. Emits a [`WriteError::ForeignKeyNotFound`] per bad
//!    reference so the REST / admin layer can render an inline
//!    "Referenced X row with id=Y not found" message keyed under
//!    the FK column.
//!
//! 3. **SQL constraint classification.** After the INSERT /
//!    UPDATE runs, any [`sqlx::Error::Database`] gets walked
//!    through the SQLite / Postgres error-code tables and turned
//!    into one of `UniqueViolation` / `NotNullViolation` /
//!    `CheckViolation` / `ForeignKeyViolation`. The body-aware
//!    paths thread the original JSON value into the message so
//!    the response says "slug='widget'" rather than the generic
//!    "this value."
//!
//! The REST plugin used to own all of these; centralising them
//! here means the admin plugin and any third-party caller get the
//! same structured errors without re-implementing the wheel.

use sea_query::ExprTrait;
use serde_json::{Map, Value};

use crate::migrate::{Column, ModelMeta};
use crate::orm::model::SqlType;
use crate::orm::write::WriteError;

/// What a write puts in a file or image column that is wrong: a value that breaks the
/// key rules (an absolute path, `..`, a backslash, a control character), a value shaped
/// like a URL that is not a valid `https://` link, and any link at all in a column marked
/// `#[umbral(nolink)]` ("This field does not take a link.").
///
/// This is where those rules run (gaps8 #116). `FileField`'s `Deserialize` reads any
/// stored string, so a row written before the rules can be rebuilt from its own JSON; a
/// value that is being WRITTEN meets [`FileField::value_problem`] here, on every create
/// and update that validates (the typed `create`, `save` and `bulk_create`, and the JSON
/// writes REST, GraphQL and the admin use).
///
/// `stored` is `None` on a create. On an update it is the rows the write would change:
/// a column that already holds exactly the value sent is not being given a new one, so a
/// client that reads a record holding a value written before the rules and sends it back
/// with the rest still saves. When several rows would change, every one must hold it. A
/// different value is judged in full, so a legacy value never makes a new one acceptable.
pub fn validate_file_values(
    meta: &ModelMeta,
    body: &Map<String, Value>,
    stored: Option<&[Map<String, Value>]>,
) -> Vec<WriteError> {
    let mut errors = Vec::new();
    for col in meta
        .fields
        .iter()
        .filter(|c| crate::orm::write::is_file_col(c))
    {
        let Some(Value::String(value)) = body.get(&col.name) else {
            continue;
        };
        let Some(message) = file_value_problem(col, value) else {
            continue;
        };
        let unchanged = stored.is_some_and(|rows| {
            !rows.is_empty()
                && rows
                    .iter()
                    .all(|row| row.get(&col.name).and_then(Value::as_str) == Some(value))
        });
        if unchanged {
            continue;
        }
        errors.push(WriteError::Validator {
            field: col.name.clone(),
            message: message.to_string(),
        });
    }
    errors
}

/// Why `value` cannot be written to the file column `col`, if it cannot.
fn file_value_problem(col: &Column, value: &str) -> Option<&'static str> {
    if col.nolink && crate::orm::file_field::is_link_shaped(value) {
        return Some("This field does not take a link.");
    }
    crate::orm::file_field::validate_file_value(value).err()
}

/// Whether an update's body gives a file column a value that [`validate_file_values`]
/// would refuse, which is the one case that needs the rows it would change to be read
/// before the write is judged (the value may be the one they already hold).
pub fn file_values_need_stored_rows(meta: &ModelMeta, body: &Map<String, Value>) -> bool {
    meta.fields.iter().any(|col| {
        crate::orm::write::is_file_col(col)
            && matches!(body.get(&col.name), Some(Value::String(v)) if file_value_problem(col, v).is_some())
    })
}

/// Run every pre-DB check the ORM owns for a create-shaped body.
/// Returns the merged list of errors so the caller's response can
/// surface required + FK problems in the same round-trip.
///
/// The FK check is async because it queries the target tables;
/// the required check is sync. Callers that want only one or the
/// other reach for the individual helpers.
pub async fn validate_on_create(meta: &ModelMeta, body: &Map<String, Value>) -> Vec<WriteError> {
    let mut errors = validate_required_create(meta, body);
    errors.extend(validate_choices(meta, body));
    errors.extend(validate_text_lengths(meta, body));
    errors.extend(validate_file_values(meta, body, None));
    errors.extend(validate_m2m_relations(meta, body).await);
    let mut fk_errors = validate_fk_references(meta, body).await;
    let fk_fields: std::collections::HashSet<String> = fk_errors
        .iter()
        .filter_map(|e| match e {
            WriteError::ForeignKeyNotFound { field, .. } => Some(field.clone()),
            _ => None,
        })
        .collect();
    // When a field has both a "required" and an "FK not found"
    // error, drop the "required" — the FK message is the more
    // specific failure mode. The client knew to send a value;
    // the value just doesn't reference a real row.
    errors.retain(|e| match e {
        WriteError::RequiredFieldMissing { field } => !fk_fields.contains(field),
        WriteError::BlankNotAllowed { field } => !fk_fields.contains(field),
        _ => true,
    });
    errors.append(&mut fk_errors);
    errors
}

/// Transaction-aware sibling of [`validate_on_create`]. Identical
/// except FK-existence and M2M-existence checks run on the passed
/// transaction so a nested/object-resolved write can validate links
/// pointing at rows inserted earlier on the SAME (still-uncommitted)
/// transaction. Reading on the pool would miss uncommitted targets and
/// reject them as dangling references.
pub async fn validate_on_create_in_tx(
    meta: &ModelMeta,
    body: &Map<String, Value>,
    tx: &mut crate::db::Transaction,
) -> Vec<WriteError> {
    let mut errors = validate_required_create(meta, body);
    errors.extend(validate_choices(meta, body));
    errors.extend(validate_text_lengths(meta, body));
    errors.extend(validate_file_values(meta, body, None));
    errors.extend(validate_m2m_relations_in_tx(meta, body, tx).await);
    let mut fk_errors = validate_fk_references_in_tx(meta, body, tx).await;
    let fk_fields: std::collections::HashSet<String> = fk_errors
        .iter()
        .filter_map(|e| match e {
            WriteError::ForeignKeyNotFound { field, .. } => Some(field.clone()),
            _ => None,
        })
        .collect();
    errors.retain(|e| match e {
        WriteError::RequiredFieldMissing { field } => !fk_fields.contains(field),
        WriteError::BlankNotAllowed { field } => !fk_fields.contains(field),
        _ => true,
    });
    errors.append(&mut fk_errors);
    errors
}

/// Update-shaped equivalent. Required-field check only fires on
/// fields the client EXPLICITLY sent as blank — missing keys are
/// fine per the partial-update contract.
/// Typed-create equivalent of [`validate_on_create`]. Skips the
/// blank-string check (a Rust `String` field set to `""` is the
/// caller's deliberate choice on this path, not a form-default
/// leak), but still runs choices + FK existence + M2M shape —
/// the things a compile-time type can't catch.
pub async fn validate_on_typed_create(
    meta: &ModelMeta,
    body: &Map<String, Value>,
) -> Vec<WriteError> {
    let mut errors = Vec::new();
    errors.extend(validate_choices(meta, body));
    errors.extend(validate_text_lengths(meta, body));
    errors.extend(validate_file_values(meta, body, None));
    errors.extend(validate_m2m_relations(meta, body).await);
    let mut fk_errors = validate_fk_references(meta, body).await;
    let fk_fields: std::collections::HashSet<String> = fk_errors
        .iter()
        .filter_map(|e| match e {
            WriteError::ForeignKeyNotFound { field, .. } => Some(field.clone()),
            _ => None,
        })
        .collect();
    errors.retain(|e| match e {
        WriteError::Validator { field, .. } => !fk_fields.contains(field),
        _ => true,
    });
    errors.append(&mut fk_errors);
    errors
}

/// Transaction-aware sibling of [`validate_on_typed_create`] (gaps7 #39):
/// validates choices + FK/M2M existence against the open transaction so
/// parents inserted earlier in the same tx are visible.
pub async fn validate_on_typed_create_in_tx(
    meta: &ModelMeta,
    body: &Map<String, Value>,
    tx: &mut crate::db::Transaction,
) -> Vec<WriteError> {
    let mut errors = Vec::new();
    errors.extend(validate_choices(meta, body));
    errors.extend(validate_text_lengths(meta, body));
    errors.extend(validate_file_values(meta, body, None));
    errors.extend(validate_m2m_relations_in_tx(meta, body, tx).await);
    let mut fk_errors = validate_fk_references_in_tx(meta, body, tx).await;
    let fk_fields: std::collections::HashSet<String> = fk_errors
        .iter()
        .filter_map(|e| match e {
            WriteError::ForeignKeyNotFound { field, .. } => Some(field.clone()),
            _ => None,
        })
        .collect();
    errors.retain(|e| match e {
        WriteError::Validator { field, .. } => !fk_fields.contains(field),
        _ => true,
    });
    errors.append(&mut fk_errors);
    errors
}

pub async fn validate_on_update(meta: &ModelMeta, body: &Map<String, Value>) -> Vec<WriteError> {
    let mut errors = validate_required_update(meta, body);
    errors.extend(validate_choices(meta, body));
    errors.extend(validate_text_lengths(meta, body));
    errors.extend(validate_m2m_relations(meta, body).await);
    let mut fk_errors = validate_fk_references(meta, body).await;
    let fk_fields: std::collections::HashSet<String> = fk_errors
        .iter()
        .filter_map(|e| match e {
            WriteError::ForeignKeyNotFound { field, .. } => Some(field.clone()),
            _ => None,
        })
        .collect();
    errors.retain(|e| match e {
        WriteError::RequiredFieldMissing { field } | WriteError::BlankNotAllowed { field } => {
            !fk_fields.contains(field)
        }
        _ => true,
    });
    errors.append(&mut fk_errors);
    errors
}

/// Transaction-aware sibling of [`validate_on_update`]. Identical
/// except the FK-existence check runs on the passed transaction, so a
/// bulk update inside one tx validates an FK against rows the same
/// (uncommitted) tx may have just written.
pub async fn validate_on_update_in_tx(
    meta: &ModelMeta,
    body: &Map<String, Value>,
    tx: &mut crate::db::Transaction,
) -> Vec<WriteError> {
    let mut errors = validate_required_update(meta, body);
    errors.extend(validate_choices(meta, body));
    errors.extend(validate_text_lengths(meta, body));
    errors.extend(validate_m2m_relations_in_tx(meta, body, tx).await);
    let mut fk_errors = validate_fk_references_in_tx(meta, body, tx).await;
    let fk_fields: std::collections::HashSet<String> = fk_errors
        .iter()
        .filter_map(|e| match e {
            WriteError::ForeignKeyNotFound { field, .. } => Some(field.clone()),
            _ => None,
        })
        .collect();
    errors.retain(|e| match e {
        WriteError::RequiredFieldMissing { field } | WriteError::BlankNotAllowed { field } => {
            !fk_fields.contains(field)
        }
        _ => true,
    });
    errors.append(&mut fk_errors);
    errors
}

/// Classify a `sqlx::Error::Database` constraint failure into a
/// structured `WriteError`. The original body is used to lift the
/// offending value into the response message. Returns `None`
/// when the error doesn't match a known constraint code; the
/// caller's `WriteError::Sqlx(e)` fallback handles that case
/// (and surfaces as a 500 at the REST boundary).
pub fn classify_sql_error(e: &sqlx::Error, body: &Map<String, Value>) -> Option<WriteError> {
    let db_err = e.as_database_error()?;
    let sql_code = db_err.code()?;
    let sql_code = sql_code.as_ref();
    let message = db_err.message();
    let pg_column = db_err
        .constraint()
        .and_then(|c| parse_pg_column_from_constraint(c, body));

    match sql_code {
        // ---- SQLite ----
        "787" => Some(WriteError::ForeignKeyViolation { field: None }),
        // 2067 = SQLITE_CONSTRAINT_UNIQUE, 1555 = SQLITE_CONSTRAINT_PRIMARYKEY.
        "2067" | "1555" => {
            // "UNIQUE constraint failed: tbl.col[, tbl.col]"
            let cols = sqlite_columns_from_message(message, "UNIQUE constraint failed:");
            // For a single-column UNIQUE we can name a value; for
            // composite uniques we report the first column with
            // no value (multiple ambiguity).
            if cols.len() == 1 {
                let col = cols.into_iter().next().unwrap();
                let value = body.get(&col).cloned();
                Some(WriteError::UniqueViolation {
                    field: Some(col),
                    value,
                })
            } else if !cols.is_empty() {
                Some(WriteError::UniqueViolation {
                    field: Some(cols.into_iter().next().unwrap()),
                    value: None,
                })
            } else {
                Some(WriteError::UniqueViolation {
                    field: None,
                    value: None,
                })
            }
        }
        "1299" => {
            let cols = sqlite_columns_from_message(message, "NOT NULL constraint failed:");
            Some(WriteError::NotNullViolation {
                field: cols.into_iter().next(),
            })
        }
        "275" => Some(WriteError::CheckViolation { constraint: None }),

        // ---- Postgres ----
        "23503" => Some(WriteError::ForeignKeyViolation { field: pg_column }),
        "23505" => {
            let value = pg_column.as_ref().and_then(|c| body.get(c)).cloned();
            Some(WriteError::UniqueViolation {
                field: pg_column,
                value,
            })
        }
        "23502" => Some(WriteError::NotNullViolation { field: pg_column }),
        "23514" => Some(WriteError::CheckViolation {
            constraint: db_err.constraint().map(String::from),
        }),
        _ => None,
    }
}

// =========================================================================
// Internals.
// =========================================================================

fn validate_required_create(meta: &ModelMeta, body: &Map<String, Value>) -> Vec<WriteError> {
    let mut out = Vec::new();
    for col in &meta.fields {
        if !column_is_required(col) {
            continue;
        }
        match body.get(&col.name) {
            None | Some(Value::Null) => {
                out.push(WriteError::RequiredFieldMissing {
                    field: col.name.clone(),
                });
            }
            Some(Value::String(s)) if value_is_blank_for_type(s, col.ty) => {
                if matches!(col.ty, SqlType::Text) {
                    out.push(WriteError::BlankNotAllowed {
                        field: col.name.clone(),
                    });
                } else {
                    // Empty-string placeholder where a typed value
                    // belongs — caller didn't fill the form in.
                    out.push(WriteError::RequiredFieldMissing {
                        field: col.name.clone(),
                    });
                }
            }
            _ => {}
        }
    }
    out
}

fn validate_required_update(meta: &ModelMeta, body: &Map<String, Value>) -> Vec<WriteError> {
    let mut out = Vec::new();
    for col in &meta.fields {
        if !column_is_required(col) {
            continue;
        }
        // Update: only complain when the client EXPLICITLY sent a
        // blank value. Missing keys preserve the existing row.
        let Some(value) = body.get(&col.name) else {
            continue;
        };
        match value {
            Value::Null => {
                out.push(WriteError::RequiredFieldMissing {
                    field: col.name.clone(),
                });
            }
            Value::String(s) if value_is_blank_for_type(s, col.ty) => {
                if matches!(col.ty, SqlType::Text) {
                    out.push(WriteError::BlankNotAllowed {
                        field: col.name.clone(),
                    });
                } else {
                    out.push(WriteError::RequiredFieldMissing {
                        field: col.name.clone(),
                    });
                }
            }
            _ => {}
        }
    }
    out
}

/// Reject body values that don't match a column's declared
/// `choices` set. Catches the typo case (`"usdd"` for a column
/// constrained to `["usd","eur","gbp",...]`) before the row
/// reaches the DB's CHECK constraint — the CHECK would still
/// catch it, but with a generic message; here we emit
/// `WriteError::Validator { field, message }` with the offending
/// value and the allowed set spelled out.
///
/// Blank / null / missing values are skipped — those are the
/// required-field check's job. Columns with an empty `choices`
/// list are unrestricted.
/// Stringify a JSON number for choices comparison. An integer-valued
/// float (`2.0`, which serde parses as a `Number` with a fractional
/// representation) renders as `"2"` so it matches a choice declared
/// `"2"`; a genuine fractional value (`2.5`) keeps its decimal form and
/// will correctly fail the membership test against integer choices.
fn normalize_number_repr(n: &serde_json::Number) -> String {
    if let Some(i) = n.as_i64() {
        return i.to_string();
    }
    if let Some(u) = n.as_u64() {
        return u.to_string();
    }
    if let Some(f) = n.as_f64() {
        if f.is_finite() && f.fract() == 0.0 && f.abs() < i64::MAX as f64 {
            return (f as i64).to_string();
        }
        return f.to_string();
    }
    n.to_string()
}

fn validate_choices(meta: &ModelMeta, body: &Map<String, Value>) -> Vec<WriteError> {
    let mut out = Vec::new();
    for col in &meta.fields {
        if col.choices.is_empty() {
            continue;
        }
        let Some(value) = body.get(&col.name) else {
            continue;
        };
        if value.is_null() {
            continue;
        }
        let value_repr = match value {
            Value::String(s) if s.is_empty() => continue,
            Value::String(s) => s.clone(),
            Value::Number(n) => normalize_number_repr(n),
            Value::Bool(b) => b.to_string(),
            _ => continue, // odd shape — let the DB sort it out
        };
        if col.choices.iter().any(|c| c == &value_repr) {
            continue;
        }
        out.push(WriteError::Validator {
            field: col.name.clone(),
            message: format!(
                "'{value_repr}' is not a valid choice. Allowed: {}.",
                col.choices.join(", "),
            ),
        });
    }
    out
}

/// Reject numeric body values that fall outside a column's declared
/// `min` / `max` bounds. Mirrors [`validate_choices`]: a *collecting*
/// pass that walks every column and pushes one
/// `WriteError::Validator` per out-of-range field, so a payload with
/// several out-of-bounds numbers surfaces all of them in one response
/// (TaskFlow #436) instead of stopping at the first.
///
/// JSON numbers are checked, and on a numeric column a string that
/// parses as a number too (gaps8 #122: the write parses it, so `"11"`
/// is 11). Any other string is the coercion step's problem, and null /
/// absent is the required-field check's. A single value can't be both below `min`
/// and above `max`, so at most one bound error per field is produced;
/// the guarantee that matters is that EVERY out-of-range field
/// surfaces, not that both bounds fire for one field.
pub fn validate_numeric_bounds(meta: &ModelMeta, body: &Map<String, Value>) -> Vec<WriteError> {
    let mut out = Vec::new();
    for col in &meta.fields {
        if col.min.is_none() && col.max.is_none() {
            continue;
        }
        let Some(value) = body.get(&col.name) else {
            continue;
        };
        // gaps8 #122: a numeric column's write parses a numeric string, so a
        // number sent as text (`"11"`) is the same number here; any other
        // string is the coercion step's to refuse.
        let parsed = match value {
            Value::String(s)
                if matches!(
                    col.ty,
                    SqlType::SmallInt
                        | SqlType::Integer
                        | SqlType::BigInt
                        | SqlType::Real
                        | SqlType::Double
                ) =>
            {
                s.trim().parse::<f64>().ok().filter(|n| n.is_finite())
            }
            _ => value.as_f64(),
        };
        let Some(n) = parsed else {
            continue;
        };
        if let Some(min) = col.min {
            if n < min as f64 {
                out.push(WriteError::Validator {
                    field: col.name.clone(),
                    message: format!("must be >= {min} (got {n})."),
                });
                continue;
            }
        }
        if let Some(max) = col.max {
            if n > max as f64 {
                out.push(WriteError::Validator {
                    field: col.name.clone(),
                    message: format!("must be <= {max} (got {n})."),
                });
            }
        }
    }
    out
}

/// Reject string body values that exceed a column's declared
/// `max_length` (`#[umbral(max_length = N)]`, `0` = uncapped, gaps6 #22).
///
/// Counts Unicode scalar values (`chars().count()`, matching Postgres
/// `VARCHAR(N)` and `umbral_core::validate::check_max_length`) on the
/// post-normalization (`trim`/`lowercase`) value so an over-long string
/// surfaces as a structured 400 `WriteError::Validator` on every backend
/// instead of hitting Postgres `22001` as a 500.
pub fn validate_text_lengths(meta: &ModelMeta, body: &Map<String, Value>) -> Vec<WriteError> {
    let mut out = Vec::new();
    for col in &meta.fields {
        if col.max_length == 0 || !matches!(col.ty, SqlType::Text) {
            continue;
        }
        let Some(value) = body.get(&col.name) else {
            continue;
        };
        if !value.is_string() {
            continue;
        }
        let normalized = crate::orm::write::normalize_json(col.trim, col.lowercase, value);
        let Some(s) = normalized.as_ref().unwrap_or(value).as_str() else {
            continue;
        };
        let len = s.chars().count();
        if len > col.max_length as usize {
            out.push(WriteError::Validator {
                field: col.name.clone(),
                message: format!("Must be at most {} characters (got {len}).", col.max_length),
            });
        }
    }
    out
}

/// Reject string body values that fail a column's declared
/// `text_format` marker (`email` / `url` / `slug`). Collecting pass,
/// same contract as [`validate_numeric_bounds`]: one
/// `WriteError::Validator` per malformed field so multiple bad
/// formats surface together (TaskFlow #436).
///
/// Only string values are checked; a non-string where a formatted
/// string belongs falls through to the coercion step. Blank strings
/// are left to the required-field check.
pub fn validate_text_format(meta: &ModelMeta, body: &Map<String, Value>) -> Vec<WriteError> {
    let mut out = Vec::new();
    for col in &meta.fields {
        let Some(fmt) = col.text_format.as_deref() else {
            continue;
        };
        let Some(value) = body.get(&col.name) else {
            continue;
        };
        let Some(s) = value.as_str() else {
            continue;
        };
        if let Err(e) = crate::orm::validators::validate_text_format(fmt, s) {
            out.push(WriteError::Validator {
                field: col.name.clone(),
                message: e.to_string(),
            });
        }
    }
    out
}

/// Validate every M2M relation on the parent.
///
/// `Post.tags: M2M<Tag>` doesn't live on `model.fields` (it has
/// no column on `post`); it lives on `model.m2m_relations`. Two
/// failure modes:
///
/// - **Shape**: the body value must be an array (or null /
///   missing). `tags: 1` is wrong — caught as a structured type
///   error keyed under the M2M field name.
/// - **Existence**: every id in the array must reference a real
///   row in the target table. Missing rows surface keyed under
///   the M2M field with the full list of bad ids.
///
/// Both messages name the offending value so the client knows
/// exactly what to fix.
async fn validate_m2m_relations(meta: &ModelMeta, body: &Map<String, Value>) -> Vec<WriteError> {
    let mut out = Vec::new();
    for rel in &meta.m2m_relations {
        let Some(value) = body.get(&rel.field_name) else {
            continue;
        };
        if value.is_null() {
            continue;
        }
        // Shape: must be an array.
        let Some(items) = value.as_array() else {
            out.push(WriteError::Validator {
                field: rel.field_name.clone(),
                message: format!(
                    "Expected an array of `{}` ids, got {}.",
                    rel.target_name,
                    json_kind(value),
                ),
            });
            continue;
        };
        // Skip the registry lookup when there's nothing to check
        // — also avoids touching the registry in unit tests that
        // exercise the shape branch without booting an App.
        let to_check: Vec<&Value> = items.iter().filter(|v| !v.is_null()).collect();
        if to_check.is_empty() {
            continue;
        }
        // Existence: each id in the array must reference a real
        // row in the target table.
        let Some(target_meta) = model_meta_by_table(&rel.target_table) else {
            // Target not registered; fall back to silent skip —
            // the migration engine would have caught a real
            // typo at boot.
            continue;
        };
        let mut missing: Vec<Value> = Vec::new();
        for item in to_check {
            match check_fk_row_exists(&target_meta, item).await {
                Ok(true) => {}
                Ok(false) => missing.push(item.clone()),
                Err(e) => {
                    out.push(e);
                    missing.clear();
                    break;
                }
            }
        }
        if !missing.is_empty() {
            let listed = missing
                .iter()
                .map(repr_json_value_local)
                .collect::<Vec<_>>()
                .join(", ");
            out.push(WriteError::Validator {
                field: rel.field_name.clone(),
                message: format!(
                    "Some referenced `{}` rows do not exist: {listed}.",
                    rel.target_name,
                ),
            });
        }
    }
    out
}

/// Transaction-aware sibling of [`validate_m2m_relations`]: verifies each M2M
/// target ID against `tx` so rows created earlier in the same uncommitted
/// transaction (e.g. via nested natural-key get-or-create) are visible.
async fn validate_m2m_relations_in_tx(
    meta: &ModelMeta,
    body: &Map<String, Value>,
    tx: &mut crate::db::Transaction,
) -> Vec<WriteError> {
    let mut out = Vec::new();
    for rel in &meta.m2m_relations {
        let Some(value) = body.get(&rel.field_name) else {
            continue;
        };
        if value.is_null() {
            continue;
        }
        let Some(items) = value.as_array() else {
            out.push(WriteError::Validator {
                field: rel.field_name.clone(),
                message: format!(
                    "Expected an array of `{}` ids, got {}.",
                    rel.target_name,
                    json_kind(value),
                ),
            });
            continue;
        };
        let to_check: Vec<&Value> = items.iter().filter(|v| !v.is_null()).collect();
        if to_check.is_empty() {
            continue;
        }
        let Some(target_meta) = model_meta_by_table(&rel.target_table) else {
            continue;
        };
        let mut missing: Vec<Value> = Vec::new();
        for item in to_check {
            match check_fk_row_exists_in_tx(&target_meta, item, tx).await {
                Ok(true) => {}
                Ok(false) => missing.push(item.clone()),
                Err(e) => {
                    out.push(e);
                    missing.clear();
                    break;
                }
            }
        }
        if !missing.is_empty() {
            let listed = missing
                .iter()
                .map(repr_json_value_local)
                .collect::<Vec<_>>()
                .join(", ");
            out.push(WriteError::Validator {
                field: rel.field_name.clone(),
                message: format!(
                    "Some referenced `{}` rows do not exist: {listed}.",
                    rel.target_name,
                ),
            });
        }
    }
    out
}

/// Lightweight string label for the JSON value's kind. Used in
/// shape-mismatch messages so the response reads
/// "got number" / "got object" instead of leaking the full
/// rendered value.
fn json_kind(v: &Value) -> &'static str {
    match v {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

/// Same shape as the `repr_json_value` helper in `write.rs` but
/// usable inside this module without an extra pub. Strings get
/// quoted; numbers / bools / null bare; arrays / objects fall
/// back to compact JSON.
fn repr_json_value_local(v: &Value) -> String {
    match v {
        Value::String(s) => format!("'{s}'"),
        Value::Number(n) => n.to_string(),
        Value::Bool(b) => b.to_string(),
        Value::Null => "null".to_string(),
        _ => serde_json::to_string(v).unwrap_or_else(|_| "(?)".to_string()),
    }
}

async fn validate_fk_references(meta: &ModelMeta, body: &Map<String, Value>) -> Vec<WriteError> {
    let mut out = Vec::new();
    for col in &meta.fields {
        let Some(target_table) = col.fk_target.as_deref() else {
            continue;
        };
        let Some(value) = body.get(&col.name) else {
            continue;
        };
        if value.is_null() {
            continue;
        }
        let Some(target_meta) = model_meta_by_table(target_table) else {
            // Target not registered with the migration engine;
            // fall back to DB-side enforcement.
            continue;
        };
        match check_fk_row_exists(&target_meta, value).await {
            Ok(true) => {}
            Ok(false) => {
                out.push(WriteError::ForeignKeyNotFound {
                    field: col.name.clone(),
                    target_table: target_table.to_string(),
                    value: value.clone(),
                });
            }
            Err(e) => out.push(e),
        }
    }
    out
}

/// Transaction-aware sibling of [`validate_fk_references`]. The only
/// difference is the existence check runs through the open
/// transaction so an FK at an uncommitted parent resolves.
async fn validate_fk_references_in_tx(
    meta: &ModelMeta,
    body: &Map<String, Value>,
    tx: &mut crate::db::Transaction,
) -> Vec<WriteError> {
    let mut out = Vec::new();
    for col in &meta.fields {
        let Some(target_table) = col.fk_target.as_deref() else {
            continue;
        };
        let Some(value) = body.get(&col.name) else {
            continue;
        };
        if value.is_null() {
            continue;
        }
        let Some(target_meta) = model_meta_by_table(target_table) else {
            continue;
        };
        match check_fk_row_exists_in_tx(&target_meta, value, tx).await {
            Ok(true) => {}
            Ok(false) => {
                out.push(WriteError::ForeignKeyNotFound {
                    field: col.name.clone(),
                    target_table: target_table.to_string(),
                    value: value.clone(),
                });
            }
            Err(e) => out.push(e),
        }
    }
    out
}

fn column_is_required(col: &Column) -> bool {
    !col.primary_key
        && !col.noform
        && !col.nullable
        && col.default.is_empty()
        && !col.auto_now
        && !col.auto_now_add
}

/// `true` when the JSON string is "blank" in the sense of "the
/// caller sent a placeholder where a value should be." Empty
/// strings on Text columns count; whitespace-only on typed
/// columns counts; everything else is a real value.
fn value_is_blank_for_type(s: &str, ty: SqlType) -> bool {
    if s.is_empty() {
        return true;
    }
    matches!(
        ty,
        SqlType::SmallInt
            | SqlType::Integer
            | SqlType::BigInt
            | SqlType::Real
            | SqlType::Double
            | SqlType::Boolean
            | SqlType::Date
            | SqlType::Time
            | SqlType::Timestamptz
            | SqlType::Timestamp
            | SqlType::Uuid
            | SqlType::ForeignKey,
    ) && s.trim().is_empty()
}

/// Look up a [`ModelMeta`] by SQL table name. Walks the migration
/// registry — same source the REST plugin's allow/deny check uses.
fn model_meta_by_table(table: &str) -> Option<ModelMeta> {
    for plugin in crate::migrate::registered_plugins() {
        for meta in crate::migrate::models_for_plugin(&plugin) {
            if meta.table == table {
                return Some(meta);
            }
        }
    }
    None
}

/// Single-row existence check against the FK target table. Uses
/// `DynQuerySet::count` so both SQLite and Postgres work without
/// raw SQL.
async fn check_fk_row_exists(target: &ModelMeta, value: &Value) -> Result<bool, WriteError> {
    let Some(pk) = target.fields.iter().find(|c| c.primary_key) else {
        return Ok(true);
    };
    let pk_repr = match value {
        Value::Number(n) => n.to_string(),
        Value::String(s) => s.clone(),
        Value::Bool(b) => b.to_string(),
        _ => return Ok(true),
    };
    // gaps7 #44 / CORE-15: match `check_fk_row_exists_in_tx` (default: exists,
    // including soft-deleted rows) so ambient and transactional FK validation
    // agree on the exact same body.
    let count = crate::orm::dynamic::DynQuerySet::for_meta(target)
        .with_deleted()
        .filter_eq_string(&pk.name, &pk_repr)
        .count()
        .await
        .map_err(|e| match e {
            crate::orm::dynamic::DynError::Write(e) => e,
            crate::orm::dynamic::DynError::Sqlx(e) => WriteError::Sqlx(e),
        })?;
    Ok(count > 0)
}

/// Transaction-aware existence check. Mirrors [`check_fk_row_exists`]
/// but the COUNT runs on the open transaction so an uncommitted
/// parent inserted earlier on the same tx is visible. Built with
/// sea-query so SQLite and Postgres share one code path; dispatch is
/// on the transaction's backend name.
async fn check_fk_row_exists_in_tx(
    target: &ModelMeta,
    value: &Value,
    tx: &mut crate::db::Transaction,
) -> Result<bool, WriteError> {
    use sea_query::{Alias, Expr, Func, PostgresQueryBuilder, Query, SqliteQueryBuilder};
    use sea_query_sqlx::SqlxBinder;

    let Some(pk) = target.fields.iter().find(|c| c.primary_key) else {
        return Ok(true);
    };
    // Build the PK predicate as a typed sea-query value so binding
    // works on both backends (a string PK binds as TEXT, an integer
    // PK as the right integer width).
    let pk_value = match crate::orm::write::json_to_sea_value(pk.ty, value, false, &pk.name, None) {
        Ok(v) => v,
        // A value that won't coerce to the PK type can't match a real
        // row; treat as "not found" so the FK error surfaces rather
        // than a panic.
        Err(_) => return Ok(false),
    };
    let mut q = Query::select();
    q.from(crate::db::router::schema_qualified_table(&target.table))
        .expr(Func::count(Expr::col(Alias::new(&pk.name))))
        .and_where(Expr::col(Alias::new(&pk.name)).eq(pk_value));

    match tx.backend_name() {
        "sqlite" => {
            let Some(inner) = tx.as_sqlite_mut() else {
                return Ok(true);
            };
            let (sql, values) = q.build_sqlx(SqliteQueryBuilder);
            match sqlx::query_scalar_with::<_, i64, _>(sqlx::AssertSqlSafe(sql.as_str()), values)
                .fetch_one(&mut **inner)
                .await
            {
                Ok(n) => Ok(n > 0),
                Err(e) => Err(WriteError::Sqlx(e)),
            }
        }
        _ => {
            let Some(inner) = tx.as_pg_mut() else {
                return Ok(true);
            };
            let (sql, values) = q.build_sqlx(PostgresQueryBuilder);
            match sqlx::query_scalar_with::<_, i64, _>(sqlx::AssertSqlSafe(sql), values)
                .fetch_one(&mut **inner)
                .await
            {
                Ok(n) => Ok(n > 0),
                Err(e) => Err(WriteError::Sqlx(e)),
            }
        }
    }
}

/// Parse SQLite constraint messages of the form
/// `<prefix> tbl.col1[, tbl.col2 ...]` into a `Vec<col>`.
fn sqlite_columns_from_message(message: &str, prefix: &str) -> Vec<String> {
    let trimmed_prefix = prefix.trim();
    let Some(suffix) = message
        .strip_prefix(trimmed_prefix)
        .or_else(|| message.strip_prefix(prefix))
    else {
        return Vec::new();
    };
    suffix
        .split(',')
        .map(str::trim)
        .filter_map(|seg| seg.split('.').nth(1))
        .map(str::to_string)
        .collect()
}

/// Pull the column name out of a Postgres constraint identifier
/// shaped like `<table>_<col>_<kind>` where `<kind>` is one of
/// `fkey` / `key` (unique) / `check`.
///
/// gaps7 #46: multi-word table names (`blog_post_slug_key`) contain `_`, so
/// splitting at the first underscore yielded `"post_slug"` instead of `"slug"`.
/// Prefer the longest matching key present in `body` (`_<col>` suffix or exact
/// match); fall back to splitting at the first underscore when `body` lacks it.
fn parse_pg_column_from_constraint(constraint: &str, body: &Map<String, Value>) -> Option<String> {
    for suffix in ["_fkey", "_key", "_check"] {
        if let Some(rest) = constraint.strip_suffix(suffix) {
            let matched = body
                .keys()
                .filter(|k| {
                    let ks = k.as_str();
                    rest == ks
                        || rest
                            .strip_suffix(ks)
                            .is_some_and(|prefix| prefix.ends_with('_'))
                })
                .max_by_key(|k| k.len());
            if let Some(col) = matched {
                return Some(col.clone());
            }
            return rest.split_once('_').map(|(_, col)| col.to_string());
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::migrate::Column;

    fn col(name: &str, choices: &[&str]) -> Column {
        Column {
            name: name.to_string(),
            ty: SqlType::Text,
            primary_key: false,
            nullable: false,
            noform: false,
            privileged: false,
            private: false,
            secret: false,
            db_constraint: true,
            noedit: false,
            nolink: false,
            auto_user_add: false,
            auto_user: false,
            is_string_repr: false,
            max_length: 0,
            fk_target: None,
            on_delete: crate::orm::model::FkAction::NoAction,
            on_update: crate::orm::model::FkAction::NoAction,
            unique: false,
            default: String::new(),
            choices: choices.iter().map(|s| s.to_string()).collect(),
            choice_labels: Vec::new(),
            is_multichoice: false,
            min: None,
            max: None,
            text_format: None,
            slug_from: None,
            auto_now: false,
            trim: false,
            lowercase: false,
            case_insensitive: false,
            auto_now_add: false,
            auto_uuid: false,
            help: String::new(),
            example: String::new(),
            widget: None,
            index: false,
            supported_backends: Vec::new(),
        }
    }

    fn meta_with(cols: Vec<Column>) -> ModelMeta {
        ModelMeta {
            view: None,
            materialized: false,
            name: "Test".into(),
            table: "test".into(),
            fields: cols,
            display: "Test".into(),
            str_template: None,
            icon: "database".into(),
            database: None,
            singleton: false,
            unique_together: Vec::new(),
            indexes: Vec::new(),
            ordering: Vec::new(),
            m2m_relations: Vec::new(),
            soft_delete: false,
            audited: false,
            app_label: "app".into(),
            ..Default::default()
        }
    }

    #[test]
    fn choices_validator_catches_typo_against_allowed_set() {
        let meta = meta_with(vec![col("currency", &["usd", "eur", "gbp"])]);
        let mut body = serde_json::Map::new();
        body.insert("currency".into(), serde_json::Value::String("usdd".into()));
        let errors = validate_choices(&meta, &body);
        assert_eq!(errors.len(), 1, "expected one error, got {errors:?}");
        match &errors[0] {
            WriteError::Validator { field, message } => {
                assert_eq!(field, "currency");
                assert!(
                    message.contains("'usdd'"),
                    "message should name the offending value; got {message:?}",
                );
                assert!(
                    message.contains("usd, eur, gbp"),
                    "message should list the allowed set; got {message:?}",
                );
            }
            other => panic!("expected Validator, got {other:?}"),
        }
    }

    #[test]
    fn choices_validator_accepts_a_known_value() {
        let meta = meta_with(vec![col("status", &["draft", "active", "archived"])]);
        let mut body = serde_json::Map::new();
        body.insert("status".into(), serde_json::Value::String("active".into()));
        assert!(validate_choices(&meta, &body).is_empty());
    }

    #[test]
    fn choices_validator_skips_blank_and_missing() {
        let meta = meta_with(vec![col("status", &["draft", "active"])]);
        // Missing key — required-field check handles it; choices
        // shouldn't double-report.
        assert!(validate_choices(&meta, &serde_json::Map::new()).is_empty());
        // Explicit null — same.
        let mut body = serde_json::Map::new();
        body.insert("status".into(), serde_json::Value::Null);
        assert!(validate_choices(&meta, &body).is_empty());
        // Empty string — required-field check's territory.
        let mut body = serde_json::Map::new();
        body.insert("status".into(), serde_json::Value::String(String::new()));
        assert!(validate_choices(&meta, &body).is_empty());
    }

    #[test]
    fn choices_validator_accepts_integer_valued_float() {
        // A column with numeric-looking string choices, fed a JSON number.
        let meta = meta_with(vec![col("level", &["1", "2", "3"])]);
        // serde parses `2` as an integer Number, `2.0` as a float Number —
        // both must normalise to "2" and pass against choice "2".
        let mut body = serde_json::Map::new();
        body.insert("level".into(), serde_json::json!(2));
        assert!(
            validate_choices(&meta, &body).is_empty(),
            "integer 2 should match choice \"2\"",
        );
        let mut body = serde_json::Map::new();
        body.insert("level".into(), serde_json::json!(2.0));
        assert!(
            validate_choices(&meta, &body).is_empty(),
            "float 2.0 should normalise to \"2\" and match",
        );
    }

    #[test]
    fn choices_validator_rejects_fractional_value() {
        let meta = meta_with(vec![col("level", &["1", "2", "3"])]);
        let mut body = serde_json::Map::new();
        body.insert("level".into(), serde_json::json!(2.5));
        let errors = validate_choices(&meta, &body);
        assert_eq!(errors.len(), 1, "2.5 is not a valid choice; got {errors:?}");
    }

    #[test]
    fn choices_validator_skips_columns_without_choices() {
        let meta = meta_with(vec![col("name", &[])]);
        let mut body = serde_json::Map::new();
        body.insert("name".into(), serde_json::Value::String("anything".into()));
        assert!(validate_choices(&meta, &body).is_empty());
    }

    // -------------------------------------------------------------
    // M2M shape validation. The existence check needs a registered
    // ModelMeta on the target table — not feasible here without
    // booting an App, so we exercise the shape branch only. The
    // happy-path FK-existence behaviour is covered by the live
    // integration tests in the REST plugin.
    // -------------------------------------------------------------

    fn meta_with_m2m(field_name: &str, target_table: &str, target_name: &str) -> ModelMeta {
        let mut meta = meta_with(vec![]);
        meta.m2m_relations.push(crate::migrate::M2MRelation {
            field_name: field_name.to_string(),
            target_table: target_table.to_string(),
            target_name: target_name.to_string(),
        });
        meta
    }

    #[tokio::test]
    async fn m2m_rejects_a_scalar_where_an_array_was_expected() {
        let meta = meta_with_m2m("tags", "tag", "Tag");
        let mut body = serde_json::Map::new();
        // `tags: 1` is the bug — a scalar where an array of ids
        // belongs. The framework should call this out, not let
        // the value silently disappear.
        body.insert("tags".into(), serde_json::Value::Number(1.into()));
        let errors = validate_m2m_relations(&meta, &body).await;
        assert_eq!(errors.len(), 1, "expected one shape error, got {errors:?}");
        match &errors[0] {
            WriteError::Validator { field, message } => {
                assert_eq!(field, "tags");
                assert!(
                    message.contains("array")
                        && message.contains("Tag")
                        && message.contains("number"),
                    "message should name the expected shape, the target, and \
                     the kind of the bad value; got {message:?}",
                );
            }
            other => panic!("expected Validator, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn m2m_accepts_an_empty_array() {
        let meta = meta_with_m2m("tags", "tag", "Tag");
        let mut body = serde_json::Map::new();
        body.insert("tags".into(), serde_json::Value::Array(Vec::new()));
        // Empty array is the "no children selected" shape — must
        // not produce an error; the framework just won't write any
        // junction rows.
        assert!(validate_m2m_relations(&meta, &body).await.is_empty());
    }

    #[tokio::test]
    async fn m2m_skips_null_and_missing_values() {
        let meta = meta_with_m2m("tags", "tag", "Tag");
        // Missing key — required-field path is the right home for
        // this (and M2M slots aren't required). Skipped here.
        assert!(
            validate_m2m_relations(&meta, &serde_json::Map::new())
                .await
                .is_empty()
        );
        // Explicit null — same.
        let mut body = serde_json::Map::new();
        body.insert("tags".into(), serde_json::Value::Null);
        assert!(validate_m2m_relations(&meta, &body).await.is_empty());
    }

    #[tokio::test]
    async fn m2m_rejects_an_object_too() {
        let meta = meta_with_m2m("tags", "tag", "Tag");
        let mut body = serde_json::Map::new();
        body.insert("tags".into(), serde_json::json!({ "id": 1 }));
        let errors = validate_m2m_relations(&meta, &body).await;
        assert_eq!(errors.len(), 1);
        match &errors[0] {
            WriteError::Validator { field, message } => {
                assert_eq!(field, "tags");
                assert!(message.contains("object"));
            }
            other => panic!("expected Validator, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn sqlite_primary_key_clash_maps_to_unique_violation() {
        let pool = sqlx::SqlitePool::connect("sqlite::memory:").await.unwrap();
        sqlx::query("CREATE TABLE pk_clash (id TEXT PRIMARY KEY)")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("INSERT INTO pk_clash (id) VALUES ('abc')")
            .execute(&pool)
            .await
            .unwrap();
        let err = sqlx::query("INSERT INTO pk_clash (id) VALUES ('abc')")
            .execute(&pool)
            .await
            .unwrap_err();
        let mut body = serde_json::Map::new();
        body.insert("id".into(), serde_json::json!("abc"));
        match classify_sql_error(&err, &body) {
            Some(WriteError::UniqueViolation { field, value }) => {
                assert_eq!(field.as_deref(), Some("id"));
                assert_eq!(value, Some(serde_json::json!("abc")));
            }
            other => panic!("expected UniqueViolation, got {other:?}"),
        }
    }

    #[test]
    fn pg_constraint_parser_handles_multi_word_tables() {
        let mut body = serde_json::Map::new();
        body.insert("slug".into(), serde_json::json!("hello"));
        body.insert("author_id".into(), serde_json::json!(1));
        body.insert("id".into(), serde_json::json!(9));
        assert_eq!(
            parse_pg_column_from_constraint("blog_post_slug_key", &body).as_deref(),
            Some("slug")
        );
        // Longest matching body key wins (`author_id` over `id`).
        assert_eq!(
            parse_pg_column_from_constraint("blog_post_author_id_fkey", &body).as_deref(),
            Some("author_id")
        );
        // Fallback when the column is absent from `body`.
        assert_eq!(
            parse_pg_column_from_constraint("post_email_key", &serde_json::Map::new()).as_deref(),
            Some("email")
        );
    }
}
