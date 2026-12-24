//! Model write-side primitives — INSERT, UPDATE, DELETE.
//!
//! This module owns the conversion path **JSON value → sea_query::Value**
//! that lets the write methods on `Manager` and `QuerySet` accept
//! either a serialized model instance (for create / bulk_create) or a
//! `serde_json::Map<String, Value>` of column-name → value pairs (for
//! `update_values`). Both shapes converge on the same per-SqlType
//! dispatch and the same SQL generation through sea-query.
//!
//! ## Why JSON in the middle
//!
//! Users derive `serde::Serialize` on their models for REST anyway,
//! so `Manager::create(instance)` can call `serde_json::to_value`
//! once and then dispatch each field against its column's `SqlType`.
//! No second derive macro or custom trait method is required.
//!
//! For `QuerySet::update_values(map)` the caller is already producing
//! a `Map<String, Value>` (often from request bodies — admin form
//! posts, REST PATCH payloads), so accepting that shape directly is
//! the least-friction surface.
//!
//! Both paths share [`json_to_sea_value`], so the per-type
//! conversion is written once.
//!
//! ## Why not just bind through sqlx directly
//!
//! Binding JSON values straight to a `sqlx::query::Query` ties you to
//! one driver: the `?` placeholders the SQLite driver expects don't
//! work on Postgres, so that shortcut is sqlite-only. The umbral-core
//! write methods support both backends, so they go through sea-query's
//! typed `Value` enum, which `build_sqlx` then binds against whichever
//! backend the resolved pool dictates. The `umbral-rest` plugin's
//! dynamic writes route through `DynQuerySet::insert_json` /
//! `update_json`, which land here — so REST is backend-agnostic too.

use sea_query::Value as SeaValue;
use serde_json::Value as JsonValue;

use crate::orm::SqlType;

/// Errors that can surface when converting JSON values to bindable
/// sea-query values, when pre-validating against the schema, or
/// when the write itself fails. Every variant that the REST /
/// admin plugins surface as a per-field error has its own
/// structured shape so the boundary translation is a `match`, not
/// a string parse.
#[derive(Debug)]
pub enum WriteError {
    /// A non-nullable field received a JSON `null` (or was absent on
    /// create). Names the offending field.
    RequiredFieldMissing { field: String },
    /// A non-nullable text field received an empty string where a
    /// meaningful value was required (a non-blank text column).
    /// Surfaced by pre-validation in `insert_json`.
    BlankNotAllowed { field: String },
    /// A foreign-key column references a row that doesn't exist in
    /// the target table. Pre-validated against the live DB before
    /// the INSERT/UPDATE so the response keys the error under the
    /// FK column with the offending value.
    ForeignKeyNotFound {
        field: String,
        target_table: String,
        value: serde_json::Value,
    },
    /// DB-side UNIQUE constraint failure. `field` is `Some(col)` when
    /// the message / constraint name names the column (SQLite
    /// always; Postgres via the `<table>_<col>_key` convention);
    /// `None` for unparseable cases. `value` carries the offending
    /// JSON value when the original body is still available.
    UniqueViolation {
        field: Option<String>,
        value: Option<serde_json::Value>,
    },
    /// DB-side NOT NULL constraint failure (caller bypassed pre-
    /// validation, e.g. via a raw transaction).
    NotNullViolation { field: Option<String> },
    /// A naive datetime (no offset) landed on the DST overlap hour, where the
    /// clocks go back and the same wall-clock reading happens twice. There is no
    /// way to know which instant the caller meant, so the write is refused —
    /// silently picking one corrupts half the rows, and picking neither (storing
    /// the reading as if it were UTC) invents a third. Carries both candidates so
    /// the message can offer them. gaps3 #42.
    AmbiguousLocalTime {
        field: String,
        value: String,
        tz: String,
        earlier: String,
        later: String,
    },
    /// A naive datetime landed in the DST spring-forward gap, where the local
    /// clock jumps (`02:00 → 03:00`) and the reading never occurs. gaps3 #42.
    NonexistentLocalTime {
        field: String,
        value: String,
        tz: String,
    },
    /// DB-side CHECK constraint failure. Carries the constraint
    /// name when the engine surfaces it (Postgres does; SQLite
    /// gives just a generic message).
    CheckViolation { constraint: Option<String> },
    /// DB-side foreign-key constraint failure that pre-validation
    /// missed (rare — typically a race where the target row was
    /// deleted between the existence check and the INSERT).
    ForeignKeyViolation { field: Option<String> },
    /// Multiple validation errors at once. Surfaced by
    /// `insert_json` when required + FK checks both fire, so the
    /// caller can render every problem in one response.
    Multiple { errors: Vec<WriteError> },
    /// The JSON value couldn't be coerced to the column's SqlType.
    /// e.g. a string body where an integer was expected.
    TypeMismatch {
        field: String,
        expected: SqlType,
        got: String,
    },
    /// Format validator (`#[umbral(slug)]` / `email` / `url` /
    /// `min = N` / `max = N`) rejected the value.
    Validator { field: String, message: String },
    /// `serde_json` couldn't serialize the instance to a JSON
    /// object (the only shape `Manager::create` accepts).
    NotAnObject,
    /// The model isn't `Serialize`. Surfaced by the trait bound on
    /// `Manager::create`; not actually constructable from runtime.
    /// Kept here for completeness so the variant exists in the docs.
    SerializeFailed(serde_json::Error),
    /// sqlx error during the write. Wraps the driver-level cause.
    Sqlx(sqlx::Error),
    /// `update_values` received a column name that doesn't exist on
    /// the model. Caught early before SQL is built.
    UnknownColumn { field: String },
    /// features #73 — a write was attempted against a model backed by a database
    /// VIEW (`#[umbral(view = "...")]`).
    ///
    /// The database would reject this too, but only after the ORM had built and sent
    /// the statement, and what comes back is a driver-level "cannot insert into view"
    /// that names neither the model nor the reason. Refusing it here means the error
    /// says which model, and why.
    ReadOnlyView { table: String },
}

impl WriteError {
    /// Flatten into a `{field: [messages, ...]}` map.
    /// Used by the REST plugin to render the 400 body; the admin
    /// plugin will use the same shape for inline form errors.
    /// Variants that aren't tied to a specific field (raw sqlx,
    /// NotAnObject, etc.) produce empty maps — the caller's
    /// non-field-error envelope covers those.
    pub fn field_errors(&self) -> std::collections::BTreeMap<String, Vec<String>> {
        let mut out: std::collections::BTreeMap<String, Vec<String>> =
            std::collections::BTreeMap::new();
        self.collect_field_errors(&mut out);
        out
    }

    fn collect_field_errors(&self, out: &mut std::collections::BTreeMap<String, Vec<String>>) {
        use WriteError::*;
        match self {
            RequiredFieldMissing { field } => {
                out.entry(field.clone())
                    .or_default()
                    .push("This field is required.".to_string());
            }
            BlankNotAllowed { field } => {
                out.entry(field.clone())
                    .or_default()
                    .push("This field cannot be blank.".to_string());
            }
            AmbiguousLocalTime {
                field,
                tz,
                earlier,
                later,
                ..
            } => {
                out.entry(field.clone()).or_default().push(format!(
                    "This time happens twice in {tz} (the clocks go back): {earlier} or \
                     {later}. Add a UTC offset to say which you mean."
                ));
            }
            NonexistentLocalTime { field, tz, .. } => {
                out.entry(field.clone()).or_default().push(format!(
                    "This time does not exist in {tz} — the clocks go forward across it."
                ));
            }
            ForeignKeyNotFound {
                field,
                target_table,
                value,
            } => {
                let value_repr = repr_json_value(value);
                out.insert(
                    field.clone(),
                    vec![format!(
                        "Referenced {target_table} row with id={value_repr} not found."
                    )],
                );
            }
            UniqueViolation {
                field: Some(col),
                value,
            } => {
                let value_repr = value.as_ref().map(repr_json_value);
                let msg = match value_repr {
                    Some(v) => format!("A row with {col}={v} already exists."),
                    None => "A row with this value already exists.".to_string(),
                };
                out.insert(col.clone(), vec![msg]);
            }
            NotNullViolation { field: Some(col) } => {
                out.entry(col.clone())
                    .or_default()
                    .push("This field is required.".to_string());
            }
            ForeignKeyViolation { field: Some(col) } => {
                out.insert(
                    col.clone(),
                    vec!["Referenced row does not exist.".to_string()],
                );
            }
            TypeMismatch {
                field,
                expected,
                got,
            } => {
                out.entry(field.clone())
                    .or_default()
                    .push(format!("Expected `{expected:?}`, got `{got}`."));
            }
            Validator { field, message } => {
                // An empty field name marks a non-field (whole-form)
                // validator error — the `From<ValidationErrors>` lift
                // produces these for cross-field failures. Filing it
                // under the literal key "" would make it invisible to
                // every by-field-name consumer (admin inputs, error
                // spans); `collect_non_field_errors` owns it instead.
                if !field.is_empty() {
                    out.entry(field.clone()).or_default().push(message.clone());
                }
            }
            UnknownColumn { field } => {
                out.entry(field.clone())
                    .or_default()
                    .push(format!("Unknown column `{field}` on this model."));
            }
            // Not a field problem — no single field is at fault — so it belongs in
            // the non-field bucket rather than being dropped on the floor.
            ReadOnlyView { .. } => {}
            Multiple { errors } => {
                for e in errors {
                    e.collect_field_errors(out);
                }
            }
            _ => {
                // Sqlx fallthrough, NotAnObject, SerializeFailed, and
                // the `None`-field constraint variants produce no
                // per-field entry — the caller's non-field-error
                // envelope handles those.
            }
        }
    }

    /// Non-field-level errors, for the `non_field_errors`
    /// array. Only populated for the parseable-but-non-keyed
    /// constraint variants and the multi-error wrapper.
    pub fn non_field_errors(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        self.collect_non_field_errors(&mut out);
        out
    }

    fn collect_non_field_errors(&self, out: &mut Vec<String>) {
        use WriteError::*;
        match self {
            UniqueViolation { field: None, .. } => {
                out.push("A row with one or more of these values already exists.".into());
            }
            NotNullViolation { field: None } => {
                out.push("A required field is missing.".into());
            }
            ForeignKeyViolation { field: None } => {
                out.push("One or more foreign-key fields reference rows that don't exist.".into());
            }
            CheckViolation { constraint } => {
                let msg = match constraint {
                    Some(c) => format!("Check constraint `{c}` failed."),
                    None => "A check constraint failed.".to_string(),
                };
                out.push(msg);
            }
            // Empty field name = whole-form validator error (see the
            // matching skip in `collect_field_errors`).
            Validator { field, message } if field.is_empty() => {
                out.push(message.clone());
            }
            ReadOnlyView { table } => {
                out.push(format!(
                    "`{table}` is a database view and cannot be written to."
                ));
            }
            Multiple { errors } => {
                for e in errors {
                    e.collect_non_field_errors(out);
                }
            }
            _ => {}
        }
    }

    /// Like [`field_errors`](Self::field_errors), but every key is prefixed
    /// with `path` (dot-joined) so a NESTED write can report `posts[0].slug`
    /// instead of a bare `slug`. `path` empty → identical to `field_errors`.
    /// Additive (TaskFlow #436 nested drill-down): the un-prefixed methods and
    /// `Multiple` semantics are unchanged.
    pub fn field_errors_prefixed(
        &self,
        path: &str,
    ) -> std::collections::BTreeMap<String, Vec<String>> {
        let base = self.field_errors();
        if path.is_empty() {
            return base;
        }
        base.into_iter()
            .map(|(k, v)| (format!("{path}.{k}"), v))
            .collect()
    }

    /// Re-key this validation error under a nested `path`, returning a flattened
    /// error whose `field_errors()` are all `{path}.{field}` and whose
    /// `non_field_errors()` are preserved (tagged with the path). Used by the
    /// nested-tree writer so a child row's field errors drill down to
    /// `posts[0].slug` while flowing through the SAME `WriteError::Multiple`
    /// machinery and REST mapping unchanged.
    ///
    /// A NON-validation error (raw `Sqlx`, `NotAnObject`, `SerializeFailed`)
    /// passes through UNCHANGED so a genuine 500 is never downgraded to a
    /// path-keyed 400. `path` empty → a flattened equivalent of the original.
    pub fn into_prefixed(self, path: &str) -> WriteError {
        if !self.is_validation() {
            return self;
        }
        let field_map = self.field_errors_prefixed(path);
        let non_field = self.non_field_errors();
        let mut errors: Vec<WriteError> = Vec::new();
        for (field, msgs) in field_map {
            for message in msgs {
                errors.push(WriteError::Validator {
                    field: field.clone(),
                    message,
                });
            }
        }
        for message in non_field {
            // An empty field name routes to the non-field bucket (see
            // `collect_field_errors` / `collect_non_field_errors`); tag the
            // message with the path so it stays locatable.
            let message = if path.is_empty() {
                message
            } else {
                format!("{path}: {message}")
            };
            errors.push(WriteError::Validator {
                field: String::new(),
                message,
            });
        }
        WriteError::Multiple { errors }
    }

    /// Stable machine-readable code for the boundary layer. REST
    /// puts this in the `code` field of the 400 body; admin uses
    /// it to pick an inline error style.
    pub fn code(&self) -> &'static str {
        use WriteError::*;
        match self {
            RequiredFieldMissing { .. } | BlankNotAllowed { .. } | NotNullViolation { .. } => {
                "required_field"
            }
            ReadOnlyView { .. } => "read_only_view",
            ForeignKeyNotFound { .. } | ForeignKeyViolation { .. } => "fk_constraint",
            UniqueViolation { .. } => "unique_constraint",
            CheckViolation { .. } => "check_constraint",
            TypeMismatch { .. } => "type_mismatch",
            // Distinct from `type_mismatch`: the value parsed fine, it just
            // doesn't name one instant in the project timezone. A client can act
            // on that by resending with an offset.
            AmbiguousLocalTime { .. } => "ambiguous_local_time",
            NonexistentLocalTime { .. } => "nonexistent_local_time",
            Validator { .. } => "validator_failed",
            Multiple { .. } => "validation_error",
            UnknownColumn { .. } => "unknown_column",
            NotAnObject => "not_an_object",
            SerializeFailed(_) => "serialize_failed",
            Sqlx(_) => "database_error",
        }
    }

    /// `true` for the variants that represent user-fixable input
    /// problems (renderable as a 400). `false` for genuine
    /// infrastructure / serialization failures (which should
    /// surface as 500s).
    pub fn is_validation(&self) -> bool {
        use WriteError::*;
        !matches!(self, Sqlx(_) | SerializeFailed(_) | NotAnObject)
    }
}

/// JSON-value display used inside error messages. Strings are
/// quoted, numbers / bools / null appear bare, arrays / objects
/// fall back to compact JSON.
fn repr_json_value(v: &serde_json::Value) -> String {
    match v {
        serde_json::Value::String(s) => format!("'{s}'"),
        serde_json::Value::Number(n) => n.to_string(),
        serde_json::Value::Bool(b) => b.to_string(),
        serde_json::Value::Null => "null".to_string(),
        _ => serde_json::to_string(v).unwrap_or_else(|_| "(?)".to_string()),
    }
}

impl std::fmt::Display for WriteError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            WriteError::RequiredFieldMissing { field } => write!(
                f,
                "umbral::orm::write: required field `{field}` is missing or null"
            ),
            WriteError::ReadOnlyView { table } => write!(
                f,
                "umbral::orm::write: `{table}` is backed by a database view \
                 (#[umbral(view = \"...\")]) and is read-only — no insert, update or \
                 delete can run against it. Write to the underlying table instead."
            ),
            WriteError::BlankNotAllowed { field } => {
                write!(f, "umbral::orm::write: field `{field}` cannot be blank")
            }
            WriteError::AmbiguousLocalTime {
                field,
                value,
                tz,
                earlier,
                later,
            } => write!(
                f,
                "umbral::orm::write: field `{field}`: local time '{value}' is ambiguous in \
                 `{tz}` — the clocks go back, so it occurs twice ({earlier} and {later}). \
                 Send an explicit UTC offset to say which you mean."
            ),
            WriteError::NonexistentLocalTime { field, value, tz } => write!(
                f,
                "umbral::orm::write: field `{field}`: local time '{value}' does not exist in \
                 `{tz}` — the clocks go forward across it. Send an explicit UTC offset, or a \
                 time outside the gap."
            ),
            WriteError::ForeignKeyNotFound {
                field,
                target_table,
                value,
            } => write!(
                f,
                "umbral::orm::write: field `{field}` references `{target_table}` row with id={} which does not exist",
                repr_json_value(value),
            ),
            WriteError::UniqueViolation { field, value } => match (field, value) {
                (Some(f_), Some(v)) => write!(
                    f,
                    "umbral::orm::write: unique constraint on `{f_}`={} violated",
                    repr_json_value(v),
                ),
                (Some(f_), None) => {
                    write!(
                        f,
                        "umbral::orm::write: unique constraint on `{f_}` violated"
                    )
                }
                _ => write!(f, "umbral::orm::write: unique constraint violated"),
            },
            WriteError::NotNullViolation { field } => match field {
                Some(f_) => write!(f, "umbral::orm::write: NOT NULL on `{f_}` violated"),
                None => write!(f, "umbral::orm::write: NOT NULL violation"),
            },
            WriteError::CheckViolation { constraint } => match constraint {
                Some(c) => write!(f, "umbral::orm::write: CHECK `{c}` violated"),
                None => write!(f, "umbral::orm::write: CHECK constraint violated"),
            },
            WriteError::ForeignKeyViolation { field } => match field {
                Some(f_) => write!(
                    f,
                    "umbral::orm::write: foreign-key constraint on `{f_}` violated"
                ),
                None => write!(f, "umbral::orm::write: foreign-key constraint violated"),
            },
            WriteError::Multiple { errors } => {
                write!(
                    f,
                    "umbral::orm::write: {} validation error(s)",
                    errors.len()
                )
            }
            WriteError::TypeMismatch {
                field,
                expected,
                got,
            } => write!(
                f,
                "umbral::orm::write: field `{field}` expected `{expected:?}`, got `{got}`",
            ),
            WriteError::Validator { field, message } => {
                write!(f, "umbral::orm::write: field `{field}` {message}")
            }
            WriteError::NotAnObject => write!(
                f,
                "umbral::orm::write: model didn't serialize to a JSON object — make sure your struct uses a flat field layout",
            ),
            WriteError::SerializeFailed(e) => write!(f, "umbral::orm::write: serialize: {e}"),
            WriteError::Sqlx(e) => write!(f, "umbral::orm::write: sqlx: {e}"),
            WriteError::UnknownColumn { field } => {
                write!(f, "umbral::orm::write: unknown column `{field}` on model")
            }
        }
    }
}

impl std::error::Error for WriteError {}

impl From<sqlx::Error> for WriteError {
    fn from(e: sqlx::Error) -> Self {
        Self::Sqlx(e)
    }
}

impl From<serde_json::Error> for WriteError {
    fn from(e: serde_json::Error) -> Self {
        Self::SerializeFailed(e)
    }
}

/// Convert a `serde_json::Value` to a `sea_query::Value` per the
/// column's declared `SqlType`. The `nullable` flag controls how
/// `JsonValue::Null` is handled:
///
/// - `nullable = true`: NULL is bound (the right SeaValue variant
///   with `None`).
/// - `nullable = false`: NULL produces `RequiredFieldMissing`.
///
/// String / number coercions follow the HTML-form-and-REST norms:
/// `"true"` / `"false"` strings coerce to booleans, `"123"` strings
/// coerce to numbers. RFC 3339 timestamps come through as strings on
/// JSON inputs (serde_json doesn't have a native datetime).
///
/// `fk_target_pk` carries the target PK's `SqlType` for a `ForeignKey`
/// column (gaps2 #42). This function can't see `fk_target`, so without
/// it the FK arm couldn't tell an i64-PK FK from a String-PK one and
/// bound every string-valued FK id as TEXT — which a Postgres `bigint`
/// FK column rejects (`column "..." is of type bigint but expression is
/// of type text`). Callers resolve the target PK type and pass it here
/// (`Some(Text)` / `Some(Uuid)` bind as-is; numeric-PK or unresolved
/// targets coerce the string → BigInt). `None` for every non-FK column.
/// True when a column stores encrypt-at-rest `Masked<T>` data. The derive
/// marks such columns with the (forced, non-overridable) `"masked"` widget on a
/// `Text` column, so this is a reliable signal on the dynamic write path where
/// the typed `Masked<T>` sealing (serde `Serialize` / sqlx `Encode`) never runs.
pub fn is_masked_col(col: &crate::migrate::Column) -> bool {
    col.ty == SqlType::Text && col.widget.as_deref() == Some("masked")
}

/// True when a masked column's submitted value carries no new secret — an
/// empty string or the echoed-back redaction marker (`"••••••"`). Such a
/// value must be OMITTED from a write, never sealed: sealing `""` /
/// `"••••••"` over the stored ciphertext crypto-shreds the secret (a
/// routine edit of an unrelated column would destroy it). Mirrors the
/// `Masked` `Deserialize` contract (REDACTED / empty → no change) on the
/// dynamic write path, which never consults it. The form update path
/// applies the same rule inline (gaps4 #5); this covers the JSON path.
pub fn is_masked_no_change(col: &crate::migrate::Column, value: &JsonValue) -> bool {
    is_masked_col(col)
        && value
            .as_str()
            .map(|s| s.is_empty() || s == crate::orm::masked::REDACTED)
            .unwrap_or(false)
}

/// Seal a masked column's plaintext before it is bound, so the dynamic REST /
/// admin write paths (`insert_json`/`update_json`/form-submit) encrypt at rest
/// — not just the typed `Masked<T>` path (audit_2 core-orm C1). Returns
/// `Some(ciphertext-json)` to bind when `col` is masked and `value` is a
/// non-null string; `None` when no sealing applies (bind `value` as-is). A
/// missing/broken keyring fails the write closed rather than storing plaintext.
pub fn seal_masked_json(
    col: &crate::migrate::Column,
    value: &JsonValue,
) -> Result<Option<JsonValue>, WriteError> {
    if !is_masked_col(col) || value.is_null() {
        return Ok(None);
    }
    let plain = coerce_string(value, &col.name)?;
    let sealed = crate::orm::masked::ambient_seal(&plain).map_err(|e| WriteError::Validator {
        field: col.name.clone(),
        message: format!("could not seal masked field: {e}"),
    })?;
    Ok(Some(JsonValue::String(sealed)))
}

/// `true` for a column that holds a file or an image: a `Text` column with the
/// `file` or `image` widget (what `FileField` and `ImageField` derive).
pub(crate) fn is_file_col(col: &crate::migrate::Column) -> bool {
    col.ty == SqlType::Text && matches!(col.widget.as_deref(), Some("file") | Some("image"))
}

/// Validate a `FileField` / `ImageField` value on the dynamic write path
/// (gaps7 #5 / CORE-4). Mirrors `FileField`'s serde `Deserialize` guard so REST
/// and admin writes cannot store absolute paths, `..` traversal, backslashes,
/// or control characters in a key, and cannot store a link that is not a
/// well-formed `https://` address (no other scheme, no userinfo).
pub fn validate_file_field_json(
    col: &crate::migrate::Column,
    value: &JsonValue,
) -> Result<(), WriteError> {
    if !is_file_col(col) || value.is_null() {
        return Ok(());
    }
    let stored = coerce_string(value, &col.name)?;
    crate::orm::file_field::validate_file_value(&stored).map_err(|msg| WriteError::Validator {
        field: col.name.clone(),
        message: msg.to_string(),
    })
}

pub fn json_to_sea_value(
    sql_type: SqlType,
    value: &JsonValue,
    nullable: bool,
    field_name: &str,
    fk_target_pk: Option<SqlType>,
) -> Result<SeaValue, WriteError> {
    // null handling first — applies regardless of expected type.
    if value.is_null() {
        if !nullable {
            return Err(WriteError::RequiredFieldMissing {
                field: field_name.to_string(),
            });
        }
        return Ok(null_for(sql_type));
    }

    match sql_type {
        SqlType::Boolean => coerce_bool(value, field_name),
        SqlType::SmallInt | SqlType::Integer => {
            coerce_i32(value, field_name).map(|v| SeaValue::Int(Some(v)))
        }
        SqlType::BigInt => coerce_i64(value, field_name).map(|v| SeaValue::BigInt(Some(v))),
        // gaps2 #42: bind a `ForeignKey` id against its TARGET PK's
        // type, not the JSON value's runtime shape. Before, a
        // `JsonValue::String("1")` FK id was bound TEXT unconditionally
        // because this function couldn't see `fk_target` — which a
        // Postgres `bigint` FK column rejects ("column ... is of type
        // bigint but expression is of type text"). The caller now
        // resolves the target PK type (via `fk_target_pk_sql_type` /
        // `pk_meta_for_table`) and threads it in as `fk_target_pk`:
        //   - Text-PK target  → bind the id as text;
        //   - Uuid-PK target  → parse + bind a UUID;
        //   - numeric-PK target (or unresolved, the common i64 case)
        //     → coerce the string / number → BigInt.
        // `coerce_i64` already accepts `JsonValue::String("1")`, so a
        // numeric string now binds `BigInt(1)`. This mirrors
        // `form_str_to_sea_value`'s FK arm in `orm/dynamic.rs`.
        SqlType::ForeignKey => match fk_target_pk {
            Some(SqlType::Text) => {
                coerce_string(value, field_name).map(|s| SeaValue::String(Some(Box::new(s))))
            }
            Some(SqlType::Uuid) => match value {
                JsonValue::String(s) => uuid::Uuid::parse_str(s)
                    .map(|u| SeaValue::Uuid(Some(Box::new(u))))
                    .map_err(|_| WriteError::TypeMismatch {
                        field: field_name.to_string(),
                        expected: SqlType::Uuid,
                        got: s.clone(),
                    }),
                _ => coerce_i64(value, field_name).map(|v| SeaValue::BigInt(Some(v))),
            },
            _ => coerce_i64(value, field_name).map(|v| SeaValue::BigInt(Some(v))),
        },
        SqlType::Real => coerce_f32(value, field_name).map(|v| SeaValue::Float(Some(v))),
        SqlType::Double => coerce_f64(value, field_name).map(|v| SeaValue::Double(Some(v))),
        SqlType::Text => {
            coerce_string(value, field_name).map(|s| SeaValue::String(Some(Box::new(s))))
        }
        SqlType::Date => {
            let s = coerce_string(value, field_name)?;
            let d = chrono::NaiveDate::parse_from_str(&s, "%Y-%m-%d").map_err(|_| {
                WriteError::TypeMismatch {
                    field: field_name.to_string(),
                    expected: sql_type,
                    got: format!("{value:?}"),
                }
            })?;
            Ok(SeaValue::ChronoDate(Some(Box::new(d))))
        }
        SqlType::Time => {
            let s = coerce_string(value, field_name)?;
            // Accept, in order: a fractional-second form (`%.f` matches
            // `.123`, `.123456`, `.123456789` — what serde/chrono emit for a
            // sub-second `NaiveTime`), then whole seconds, then HH:MM. Without
            // the `%.f` arm a `NaiveTime` carrying microseconds — the default
            // serde wire shape — could never be written on any backend.
            let t = chrono::NaiveTime::parse_from_str(&s, "%H:%M:%S%.f")
                .or_else(|_| chrono::NaiveTime::parse_from_str(&s, "%H:%M:%S"))
                .or_else(|_| chrono::NaiveTime::parse_from_str(&s, "%H:%M"))
                .map_err(|_| WriteError::TypeMismatch {
                    field: field_name.to_string(),
                    expected: sql_type,
                    got: format!("{value:?}"),
                })?;
            Ok(SeaValue::ChronoTime(Some(Box::new(t))))
        }
        SqlType::Timestamptz => {
            let s = coerce_string(value, field_name)?;
            // Accept several wire shapes that real callers send:
            //   1. RFC3339 with offset / Z — the canonical machine form
            //      and what serde / API clients emit.
            //   2. Naive `YYYY-MM-DDTHH:MM:SS` — common for hand-written
            //      JSON and typical form serializers.
            //   3. Naive `YYYY-MM-DDTHH:MM` — the literal output of HTML
            //      `<input type="datetime-local">`. The admin's
            //      auto-generated forms post exactly this shape, so
            //      rejecting it broke every Timestamptz field edit.
            // Gap 106: naive forms are interpreted in the
            // configured `Settings::time_zone` (falling back to UTC
            // when the setting is absent), then converted to UTC
            // for storage. Tz-bearing RFC3339 inputs win regardless
            // of the project tz — the offset they carry is the
            // ground truth.
            if let Ok(offset_bearing) = chrono::DateTime::parse_from_rfc3339(&s) {
                let utc = offset_bearing.with_timezone(&chrono::Utc);
                return Ok(SeaValue::ChronoDateTimeUtc(Some(Box::new(utc))));
            }

            let naive = chrono::NaiveDateTime::parse_from_str(&s, "%Y-%m-%dT%H:%M:%S")
                .or_else(|_| chrono::NaiveDateTime::parse_from_str(&s, "%Y-%m-%dT%H:%M"))
                .map_err(|_| WriteError::TypeMismatch {
                    field: field_name.to_string(),
                    expected: sql_type,
                    got: format!("{value:?}"),
                })?;

            // gaps3 #42: a wall-clock reading is not a moment in time. Twice a
            // year the project timezone maps one reading to two instants, or to
            // none. This used to `unwrap_or_else(|| naive.and_utc())`, storing
            // the reading as if it were UTC — not one of the two candidates but
            // a third instant, hours from what the user meant. Refuse instead,
            // and tell them to send an offset.
            let tz = crate::timezone::active_tz();
            let dt = crate::timezone::naive_local_to_utc_checked(naive).map_err(|e| match e {
                crate::timezone::LocalTimeError::Ambiguous { earlier, later } => {
                    WriteError::AmbiguousLocalTime {
                        field: field_name.to_string(),
                        value: s.clone(),
                        tz: tz.name().to_string(),
                        earlier: earlier.to_rfc3339(),
                        later: later.to_rfc3339(),
                    }
                }
                crate::timezone::LocalTimeError::Nonexistent => WriteError::NonexistentLocalTime {
                    field: field_name.to_string(),
                    value: s.clone(),
                    tz: tz.name().to_string(),
                },
            })?;
            Ok(SeaValue::ChronoDateTimeUtc(Some(Box::new(dt))))
        }
        // A naive `TIMESTAMP` (no time zone). Unlike `Timestamptz`, the value is
        // a wall-clock reading stored verbatim — NO project-timezone conversion,
        // and an offset-bearing input is rejected rather than silently shifted.
        SqlType::Timestamp => {
            let s = coerce_string(value, field_name)?;
            let naive = chrono::NaiveDateTime::parse_from_str(&s, "%Y-%m-%dT%H:%M:%S%.f")
                .or_else(|_| chrono::NaiveDateTime::parse_from_str(&s, "%Y-%m-%dT%H:%M:%S"))
                .or_else(|_| chrono::NaiveDateTime::parse_from_str(&s, "%Y-%m-%dT%H:%M"))
                .or_else(|_| chrono::NaiveDateTime::parse_from_str(&s, "%Y-%m-%d %H:%M:%S%.f"))
                .map_err(|_| WriteError::TypeMismatch {
                    field: field_name.to_string(),
                    expected: sql_type,
                    got: format!("{value:?}"),
                })?;
            Ok(SeaValue::ChronoDateTime(Some(Box::new(naive))))
        }
        SqlType::Uuid => {
            let s = coerce_string(value, field_name)?;
            let u = uuid::Uuid::parse_str(&s).map_err(|_| WriteError::TypeMismatch {
                field: field_name.to_string(),
                expected: sql_type,
                got: format!("{value:?}"),
            })?;
            Ok(SeaValue::Uuid(Some(Box::new(u))))
        }
        SqlType::Json => {
            // Store the JSON as-is so sqlx binds JSON/JSONB with the
            // backend's typed encoder instead of a plain text parameter.
            Ok(SeaValue::Json(Some(Box::new(value.clone()))))
        }
        // Postgres-only catalogue. Returned as a serialized string;
        // the per-backend bind layer downstream handles the cast.
        // These paths are only reachable for PG-bound models (the
        // field.backend check at App::build blocks SQLite).
        SqlType::Array(_)
        | SqlType::Inet
        | SqlType::Cidr
        | SqlType::MacAddr
        // gaps2 #70: XML / LTREE / BIT VARYING are text-backed — the
        // value arrives as a JSON string and binds as a text parameter;
        // Postgres applies the column's own cast on the way in.
        | SqlType::Xml
        | SqlType::Ltree
        | SqlType::Bit
        | SqlType::FullText => Ok(SeaValue::String(Some(Box::new(coerce_string(
            value, field_name,
        )?)))),
        // BLOB / BYTEA. JSON wire shape: an array of u8 numbers, the
        // natural way to encode a byte string in JSON without picking
        // a base16/base64 convention at the framework level.
        // Hex-encoded JSON strings also accepted as a convenience for
        // human-readable test fixtures.
        SqlType::Bytes => {
            coerce_bytes(value, field_name).map(|b| SeaValue::Bytes(Some(Box::new(b))))
        }
        // BUG-10: NUMERIC. Accept JSON numbers (round-trip through
        // f64 — adequate for most reasonable values; truly large
        // exact decimals come in as strings) AND JSON strings
        // (canonical for money values). Anything else fails the
        // typed coerce.
        SqlType::Decimal | SqlType::DecimalN(_) => coerce_decimal(value, field_name),
        SqlType::BigDecimal => coerce_bigdecimal(value, field_name),
        // PostGIS: bind an EWKT string (`SRID=4326;POINT(…)`) as text — the
        // column's text→geometry cast parses it. The GeoJSON→EWKT conversion
        // lives behind the `postgis` feature (`coerce_geometry`).
        SqlType::Geometry(spec) | SqlType::Geography(spec) => {
            coerce_geometry(value, field_name, spec.srid)
        }
    }
}

/// Convert a geometry write value to an EWKT `SeaValue::String`. Feature-gated:
/// the geo codec only compiles with `postgis`.
#[cfg(feature = "postgis")]
fn coerce_geometry(value: &JsonValue, field_name: &str, srid: i32) -> Result<SeaValue, WriteError> {
    let ewkt =
        crate::orm::gis::coerce_to_ewkt(value, srid).map_err(|e| WriteError::TypeMismatch {
            field: field_name.to_string(),
            expected: SqlType::Geometry(crate::orm::GeometrySpec {
                kind: crate::orm::GeometryKind::Geometry,
                srid,
            }),
            got: e,
        })?;
    Ok(SeaValue::String(Some(Box::new(ewkt))))
}

/// Without the `postgis` feature a geometry column can only arrive from a
/// snapshot/inspectdb (the `Geometry` field type isn't compiled in), so a write
/// to one is a configuration error rather than a value error.
#[cfg(not(feature = "postgis"))]
fn coerce_geometry(
    _value: &JsonValue,
    field_name: &str,
    srid: i32,
) -> Result<SeaValue, WriteError> {
    Err(WriteError::TypeMismatch {
        field: field_name.to_string(),
        expected: SqlType::Geometry(crate::orm::GeometrySpec {
            kind: crate::orm::GeometryKind::Geometry,
            srid,
        }),
        got: "writing a PostGIS geometry requires the `postgis` cargo feature".to_string(),
    })
}

fn coerce_decimal(value: &JsonValue, field_name: &str) -> Result<SeaValue, WriteError> {
    use std::str::FromStr;
    // Round-trip through the serde_json textual representation —
    // serde_json::Number prints integers / floats verbatim, so
    // `n.to_string()` reads back as the same precision the wire
    // value carried. Avoids the f64 trap of "3.10" arriving as
    // 3.1000000000000001.
    let parsed: Option<rust_decimal::Decimal> = match value {
        JsonValue::String(s) => rust_decimal::Decimal::from_str(s).ok(),
        JsonValue::Number(n) => rust_decimal::Decimal::from_str(&n.to_string()).ok(),
        _ => None,
    };
    parsed
        .map(|d| SeaValue::Decimal(Some(Box::new(d))))
        .ok_or_else(|| WriteError::TypeMismatch {
            field: field_name.to_string(),
            expected: SqlType::Decimal,
            got: format!("{value:?}"),
        })
}

/// The [`coerce_decimal`] twin for arbitrary-precision `numeric`. Parses the
/// textual JSON form into a `bigdecimal::BigDecimal`, which — unlike
/// `rust_decimal::Decimal` — carries as many digits as the value needs, so a
/// 40-digit `numeric` written through the typed path is not silently truncated
/// to ~28 significant figures.
fn coerce_bigdecimal(value: &JsonValue, field_name: &str) -> Result<SeaValue, WriteError> {
    use std::str::FromStr;
    let parsed: Option<bigdecimal::BigDecimal> = match value {
        JsonValue::String(s) => bigdecimal::BigDecimal::from_str(s).ok(),
        JsonValue::Number(n) => bigdecimal::BigDecimal::from_str(&n.to_string()).ok(),
        _ => None,
    };
    parsed
        .map(|d| SeaValue::BigDecimal(Some(Box::new(d))))
        .ok_or_else(|| WriteError::TypeMismatch {
            field: field_name.to_string(),
            expected: SqlType::BigDecimal,
            got: format!("{value:?}"),
        })
}

/// Coerce a `serde_json::Value` to `Vec<u8>`. Accepts:
///   - `[1, 2, 3, ...]` — JSON array of u8-shaped numbers.
///   - `"deadbeef"` — lowercase hex string of even length.
fn coerce_bytes(value: &JsonValue, field_name: &str) -> Result<Vec<u8>, WriteError> {
    if let Some(arr) = value.as_array() {
        let mut out = Vec::with_capacity(arr.len());
        for v in arr {
            let n = v.as_u64().ok_or_else(|| WriteError::TypeMismatch {
                field: field_name.to_string(),
                expected: SqlType::Bytes,
                got: format!("{v:?}"),
            })?;
            if n > 255 {
                return Err(WriteError::TypeMismatch {
                    field: field_name.to_string(),
                    expected: SqlType::Bytes,
                    got: format!("element {v} out of u8 range"),
                });
            }
            out.push(n as u8);
        }
        return Ok(out);
    }
    if let Some(s) = value.as_str() {
        if s.len() % 2 != 0 {
            return Err(WriteError::TypeMismatch {
                field: field_name.to_string(),
                expected: SqlType::Bytes,
                got: "hex string has odd length".to_string(),
            });
        }
        let mut out = Vec::with_capacity(s.len() / 2);
        for chunk in s.as_bytes().chunks(2) {
            let high = hex_nibble(chunk[0]).ok_or_else(|| WriteError::TypeMismatch {
                field: field_name.to_string(),
                expected: SqlType::Bytes,
                got: format!("non-hex char `{}`", chunk[0] as char),
            })?;
            let low = hex_nibble(chunk[1]).ok_or_else(|| WriteError::TypeMismatch {
                field: field_name.to_string(),
                expected: SqlType::Bytes,
                got: format!("non-hex char `{}`", chunk[1] as char),
            })?;
            out.push((high << 4) | low);
        }
        return Ok(out);
    }
    Err(WriteError::TypeMismatch {
        field: field_name.to_string(),
        expected: SqlType::Bytes,
        got: format!("{value:?}"),
    })
}

fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(10 + b - b'a'),
        b'A'..=b'F' => Some(10 + b - b'A'),
        _ => None,
    }
}

/// Build the sea-query value the framework substitutes when an
/// `auto_now` / `auto_now_add` column needs to be auto-populated.
/// Used by [`crate::orm::dynamic::DynQuerySet::insert_json`] and
/// `update_json`. Closes BUG-5 from `bugs/tests/testBugs.md`.
///
/// Supported column types: `Timestamptz` (the common case), `Date`,
/// `Time`. Anything else falls back to the SQL NULL form for that
/// column type, since a non-time column tagged `#[umbral(auto_now)]`
/// is a developer mistake — there's no sensible "now" value to
/// produce. The macro could in principle reject the attribute on
/// non-time columns at derive time; we defer that polish to the
/// macro pass where it lands alongside other "wrong attribute on
/// wrong type" diagnostics.
/// Gap 109: slug derivation. Lowercases the input, replaces
/// runs of non-alphanumeric ASCII characters with a single `-`, trims
/// leading/trailing dashes, and collapses repeated dashes. Empty / pure-
/// punctuation input returns the empty string.
///
/// Mirrors what most slug libraries do for the ASCII path; non-ASCII
/// characters are dropped (we don't transliterate at v1 — a unicode
/// transliterator is a heavier dep and our admins typically slugify
/// English-language titles).
pub fn slugify(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut last_was_dash = true; // suppresses leading dashes
    for c in s.chars() {
        if c.is_ascii_alphanumeric() {
            for low in c.to_lowercase() {
                out.push(low);
            }
            last_was_dash = false;
        } else if !last_was_dash {
            out.push('-');
            last_was_dash = true;
        }
    }
    // Trim trailing dash if any.
    while out.ends_with('-') {
        out.pop();
    }
    out
}

/// Gap 109: walk the body and auto-derive slug columns from their
/// configured source field where the slug column is missing or empty.
///
/// Called from the dynamic insert/update entry points BEFORE validation
/// so the validator sees the populated slug. The `is_update` flag
/// constrains the rule: on update, the slug is regenerated only when
/// the source field is also present in the body. Without that guard,
/// editing an unrelated column on an existing row would clobber a hand-
/// tuned slug.
pub fn apply_slug_from(
    fields: &[crate::migrate::Column],
    body: &mut serde_json::Map<String, serde_json::Value>,
    is_update: bool,
) {
    apply_slug_core(
        fields
            .iter()
            .map(|c| (c.name.as_str(), c.slug_from.as_deref())),
        body,
        is_update,
    );
}

/// `FieldSpec` twin of [`apply_slug_from`], for the TYPED write path
/// (`objects().create()` / `bulk_create()`), which carries
/// `&[FieldSpec]` rather than the dynamic path's `&[Column]`. Same safe
/// rule, one shared core — so typed and dynamic writes derive slugs
/// identically (a column that auto-slugs through REST must auto-slug
/// through `create()` too; features #83 closed the same split for
/// `trim`/`lowercase`).
pub fn apply_slug_from_specs(
    fields: &[crate::orm::FieldSpec],
    body: &mut serde_json::Map<String, serde_json::Value>,
    is_update: bool,
) {
    apply_slug_core(
        fields.iter().map(|f| (f.name, f.slug_from)),
        body,
        is_update,
    );
}

/// Shared implementation for [`apply_slug_from`] / [`apply_slug_from_specs`].
/// Takes `(column_name, slug_from_source)` pairs so `Column` (dynamic
/// path) and `FieldSpec` (typed path) feed the same logic.
fn apply_slug_core<'a>(
    cols: impl Iterator<Item = (&'a str, Option<&'a str>)>,
    body: &mut serde_json::Map<String, serde_json::Value>,
    is_update: bool,
) {
    for (name, slug_from) in cols {
        let Some(source) = slug_from else {
            continue;
        };
        // Slug already explicitly supplied (non-empty string) — keep it.
        let explicit = body
            .get(name)
            .and_then(|v| v.as_str())
            .map(|s| !s.is_empty())
            .unwrap_or(false);
        if explicit {
            continue;
        }
        // On update, only regenerate when the source field is in the body.
        let source_value = body
            .get(source)
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        if source_value.is_empty() {
            continue;
        }
        if is_update && !body.contains_key(source) {
            continue;
        }
        let slug = slugify(&source_value);
        if slug.is_empty() {
            continue;
        }
        body.insert(name.to_string(), serde_json::Value::String(slug));
    }
}

/// Fill `#[umbral(auto_uuid)]` columns with a fresh random `Uuid::new_v4()` on
/// INSERT when the body omits them (or leaves the nil UUID). The write-side
/// twin of a DB `gen_random_uuid()` default, but generated in Rust so it works
/// identically on SQLite and Postgres. Update is a no-op — a public id is
/// stable once assigned. Mirrors [`apply_slug_from`]. v4 (fully random) not v7,
/// so a public id can't be ordered back into row-creation sequence.
pub fn apply_auto_uuid(
    fields: &[crate::migrate::Column],
    body: &mut serde_json::Map<String, serde_json::Value>,
    is_update: bool,
) {
    if is_update {
        return;
    }
    const NIL: &str = "00000000-0000-0000-0000-000000000000";
    for col in fields {
        if !col.auto_uuid {
            continue;
        }
        // An explicitly-supplied, non-nil value is kept — the caller chose it.
        let supplied = body
            .get(&col.name)
            .and_then(|v| v.as_str())
            .map(|s| !s.is_empty() && s != NIL)
            .unwrap_or(false);
        if supplied {
            continue;
        }
        body.insert(
            col.name.clone(),
            serde_json::Value::String(uuid::Uuid::new_v4().to_string()),
        );
    }
}

pub fn now_for_column(sql_type: SqlType) -> SeaValue {
    let now = chrono::Utc::now();
    match sql_type {
        SqlType::Timestamptz => SeaValue::ChronoDateTimeUtc(Some(Box::new(now))),
        // Naive `TIMESTAMP`: stamp the current wall-clock without an offset.
        SqlType::Timestamp => SeaValue::ChronoDateTime(Some(Box::new(now.naive_utc()))),
        SqlType::Date => SeaValue::ChronoDate(Some(Box::new(now.date_naive()))),
        SqlType::Time => SeaValue::ChronoTime(Some(Box::new(now.time()))),
        _ => null_for(sql_type),
    }
}

/// The authenticated caller's id, bound as `sql_type` — what
/// `#[umbral(auto_user_add)]` / `#[umbral(auto_user)]` stamp (gaps3 #55).
///
/// The id travels through [`crate::db::route_context::current_user_id`] as a
/// string so the user model's PK shape doesn't leak into the ambient context;
/// it is converted back here to whatever the *stamping* column actually is —
/// `BigInt` for the usual `ForeignKey<AuthUser>`, `Text` for a slug-keyed user,
/// `Uuid` for a uuid-keyed one.
///
/// No user in scope (a background job, the CLI, an anonymous request) → NULL.
/// We stamp nothing rather than invent an author; that is the honest answer, and
/// it is why an `auto_user` column must be nullable.
pub fn user_for_column(sql_type: SqlType) -> SeaValue {
    let Some(id) = crate::db::route_context::current_user_id() else {
        return null_for(sql_type);
    };
    match sql_type {
        SqlType::SmallInt | SqlType::Integer => match id.parse::<i32>() {
            Ok(v) => SeaValue::Int(Some(v)),
            Err(_) => null_for(sql_type),
        },
        SqlType::BigInt => match id.parse::<i64>() {
            Ok(v) => SeaValue::BigInt(Some(v)),
            Err(_) => null_for(sql_type),
        },
        SqlType::Uuid => match id.parse::<uuid::Uuid>() {
            Ok(v) => SeaValue::Uuid(Some(Box::new(v))),
            Err(_) => null_for(sql_type),
        },
        SqlType::Text => SeaValue::String(Some(Box::new(id))),
        // A non-identity column tagged `auto_user` is a declaration error the
        // `model.auto_user` boot check rejects; NULL here so a slipped-through
        // case cannot write a nonsense value.
        _ => null_for(sql_type),
    }
}

/// Apply `#[umbral(trim)]` / `#[umbral(lowercase)]` to a JSON value.
///
/// **The declarative normalizers were dyn-path-only.** REST and the admin honoured
/// them; `Model::objects().create(user)` did not — so the *same* field normalized
/// or didn't depending on who wrote the row, and `alice@x.com` from REST could sit
/// beside `  Alice@X.com  ` written by a seed script or a background job. A
/// case-insensitive unique index then rejects a legitimate signup, or two accounts
/// exist for one human. Declaring the rule on the field has to mean every write
/// path obeys it, or the declaration is a lie.
///
/// Returns `None` when the column declares no normalization (the common case, so
/// the caller can skip a clone).
pub fn normalize_json(trim: bool, lowercase: bool, v: &JsonValue) -> Option<JsonValue> {
    if !(trim || lowercase) {
        return None;
    }
    let s = v.as_str()?;
    let s = if trim { s.trim() } else { s };
    let out = if lowercase {
        s.to_lowercase()
    } else {
        s.to_string()
    };
    Some(JsonValue::String(out))
}

/// Sea-query value representing SQL NULL for the given SqlType. The
/// variant tag matters for sea-query's encoding even when the inner
/// option is `None`.
/// True for the three Postgres-only, text-backed field types that need an explicit cast
/// at the SQL boundary (gaps8 #45, #71): `xml`, `ltree` and `bit varying`.
///
/// They are Rust `String`s, but Postgres refuses a text parameter for such a column on
/// write (SQLSTATE 42804) and sqlx refuses a `String` decode of such a column on read, so
/// writes cast the bound value TO the type and reads / RETURNING cast the column TO text.
pub(crate) fn is_text_backed_pg_type(ty: SqlType) -> bool {
    matches!(ty, SqlType::Xml | SqlType::Ltree | SqlType::Bit)
}

/// The Postgres type a bound value must be cast TO for a text-backed column, or `None`.
///
/// `bit varying` is spelled out (not `varbit`) to match the DDL the migration engine emits.
fn text_backed_cast_name(ty: SqlType) -> Option<&'static str> {
    match ty {
        SqlType::Xml => Some("xml"),
        SqlType::Ltree => Some("ltree"),
        SqlType::Bit => Some("bit varying"),
        _ => None,
    }
}

/// The INSERT / UPDATE expression for one bound column value (gaps8 #45).
///
/// `json_to_sea_value` binds xml / ltree / bit varying as a TEXT parameter, and Postgres
/// refuses a text parameter for such a column (SQLSTATE 42804). Those three are wrapped in
/// `CAST($n AS <type>)`, which also makes Postgres validate the value (a malformed XML
/// document is refused, not stored). Every other column is the plain bound value, so the SQL
/// of every other model is exactly what it was.
pub(crate) fn bound_value_expr(ty: SqlType, value: SeaValue) -> sea_query::SimpleExpr {
    match text_backed_cast_name(ty) {
        Some(name) => sea_query::Expr::val(value).cast_as(sea_query::Alias::new(name)),
        None => value.into(),
    }
}

/// [`returning_with_text_casts`] for a typed model's `FIELDS`.
pub(crate) fn typed_returning<T: crate::orm::Model>() -> Option<sea_query::ReturningClause> {
    returning_with_text_casts(T::FIELDS.iter().map(|f| (f.name, f.ty)))
}

/// A `RETURNING` list that reads xml / ltree / bit varying columns as text, for a
/// statement whose returned rows are decoded as strings.
///
/// `None` when none of `cols` needs the cast: the caller keeps `returning_all()`, so every
/// other model's statement is byte for byte what it was. Column names come from model
/// metadata and are quoted here regardless.
pub(crate) fn returning_with_text_casts<'a>(
    cols: impl IntoIterator<Item = (&'a str, SqlType)>,
) -> Option<sea_query::ReturningClause> {
    let cols: Vec<(&str, SqlType)> = cols.into_iter().collect();
    if !cols.iter().any(|(_, ty)| is_text_backed_pg_type(*ty)) {
        return None;
    }
    let exprs = cols
        .into_iter()
        .map(|(name, ty)| {
            if is_text_backed_pg_type(ty) {
                let quoted = format!("\"{}\"", name.replace('"', "\"\""));
                sea_query::Expr::cust(format!("CAST({quoted} AS text) AS {quoted}"))
            } else {
                sea_query::Expr::col(sea_query::Alias::new(name)).into()
            }
        })
        .collect();
    Some(sea_query::ReturningClause::Exprs(exprs))
}

pub(crate) fn null_for(sql_type: SqlType) -> SeaValue {
    match sql_type {
        SqlType::Boolean => SeaValue::Bool(None),
        SqlType::SmallInt | SqlType::Integer => SeaValue::Int(None),
        SqlType::BigInt | SqlType::ForeignKey => SeaValue::BigInt(None),
        SqlType::Real => SeaValue::Float(None),
        SqlType::Double => SeaValue::Double(None),
        SqlType::Text => SeaValue::String(None),
        SqlType::Json => SeaValue::Json(None),
        SqlType::Date => SeaValue::ChronoDate(None),
        SqlType::Time => SeaValue::ChronoTime(None),
        SqlType::Timestamptz => SeaValue::ChronoDateTimeUtc(None),
        SqlType::Timestamp => SeaValue::ChronoDateTime(None),
        SqlType::Uuid => SeaValue::Uuid(None),
        SqlType::Array(_)
        | SqlType::Inet
        | SqlType::Cidr
        | SqlType::MacAddr
        | SqlType::Xml
        | SqlType::Ltree
        | SqlType::Bit
        | SqlType::FullText => SeaValue::String(None),
        SqlType::Bytes => SeaValue::Bytes(None),
        SqlType::Decimal | SqlType::DecimalN(_) => SeaValue::Decimal(None),
        SqlType::BigDecimal => SeaValue::BigDecimal(None),
        // Geometry binds as EWKT text, so its NULL is a NULL text.
        SqlType::Geometry(_) | SqlType::Geography(_) => SeaValue::String(None),
    }
}

fn coerce_bool(value: &JsonValue, field_name: &str) -> Result<SeaValue, WriteError> {
    match value {
        JsonValue::Bool(b) => Ok(SeaValue::Bool(Some(*b))),
        JsonValue::String(s) => match s.as_str() {
            "true" | "1" | "yes" | "on" => Ok(SeaValue::Bool(Some(true))),
            "false" | "0" | "no" | "off" | "" => Ok(SeaValue::Bool(Some(false))),
            _ => Err(WriteError::TypeMismatch {
                field: field_name.to_string(),
                expected: SqlType::Boolean,
                got: format!("{value:?}"),
            }),
        },
        JsonValue::Number(n) => Ok(SeaValue::Bool(Some(n.as_i64() != Some(0)))),
        _ => Err(WriteError::TypeMismatch {
            field: field_name.to_string(),
            expected: SqlType::Boolean,
            got: format!("{value:?}"),
        }),
    }
}

fn coerce_i32(value: &JsonValue, field_name: &str) -> Result<i32, WriteError> {
    match value {
        JsonValue::Number(n) => n
            .as_i64()
            .and_then(|i| i32::try_from(i).ok())
            .ok_or_else(|| WriteError::TypeMismatch {
                field: field_name.to_string(),
                expected: SqlType::Integer,
                got: format!("{value:?}"),
            }),
        JsonValue::String(s) => s.parse::<i32>().map_err(|_| WriteError::TypeMismatch {
            field: field_name.to_string(),
            expected: SqlType::Integer,
            got: s.clone(),
        }),
        _ => Err(WriteError::TypeMismatch {
            field: field_name.to_string(),
            expected: SqlType::Integer,
            got: format!("{value:?}"),
        }),
    }
}

fn coerce_i64(value: &JsonValue, field_name: &str) -> Result<i64, WriteError> {
    match value {
        JsonValue::Number(n) => n.as_i64().ok_or_else(|| WriteError::TypeMismatch {
            field: field_name.to_string(),
            expected: SqlType::BigInt,
            got: format!("{value:?}"),
        }),
        JsonValue::String(s) => s.parse::<i64>().map_err(|_| WriteError::TypeMismatch {
            field: field_name.to_string(),
            expected: SqlType::BigInt,
            got: s.clone(),
        }),
        _ => Err(WriteError::TypeMismatch {
            field: field_name.to_string(),
            expected: SqlType::BigInt,
            got: format!("{value:?}"),
        }),
    }
}

fn coerce_f32(value: &JsonValue, field_name: &str) -> Result<f32, WriteError> {
    coerce_f64(value, field_name).map(|v| v as f32)
}

fn coerce_f64(value: &JsonValue, field_name: &str) -> Result<f64, WriteError> {
    match value {
        JsonValue::Number(n) => n.as_f64().ok_or_else(|| WriteError::TypeMismatch {
            field: field_name.to_string(),
            expected: SqlType::Double,
            got: format!("{value:?}"),
        }),
        JsonValue::String(s) => s.parse::<f64>().map_err(|_| WriteError::TypeMismatch {
            field: field_name.to_string(),
            expected: SqlType::Double,
            got: s.clone(),
        }),
        _ => Err(WriteError::TypeMismatch {
            field: field_name.to_string(),
            expected: SqlType::Double,
            got: format!("{value:?}"),
        }),
    }
}

fn coerce_string(value: &JsonValue, field_name: &str) -> Result<String, WriteError> {
    match value {
        JsonValue::String(s) => Ok(s.clone()),
        JsonValue::Number(n) => Ok(n.to_string()),
        JsonValue::Bool(b) => Ok(b.to_string()),
        _ => Err(WriteError::TypeMismatch {
            field: field_name.to_string(),
            expected: SqlType::Text,
            got: format!("{value:?}"),
        }),
    }
}

/// Error type for the signal-firing per-instance write methods
/// ([`Manager::save`] and [`Manager::delete_instance`]).
///
/// Wraps [`WriteError`] for the underlying SQL errors and adds one
/// framework-level variant for models with no primary key declared.
#[derive(Debug)]
pub enum SaveError {
    /// The model has no field with `primary_key = true`. Returned
    /// by `save` and `delete_instance` which need the PK to build
    /// the WHERE clause for UPDATE / DELETE.
    NoPrimaryKey,
    /// An underlying write-layer error (type mismatch, sqlx error,
    /// etc.). See [`WriteError`] for the full variant list.
    Write(WriteError),
}

impl std::fmt::Display for SaveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SaveError::NoPrimaryKey => write!(
                f,
                "umbral::orm::save: model has no primary key — cannot determine INSERT vs UPDATE"
            ),
            SaveError::Write(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for SaveError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            SaveError::Write(e) => Some(e),
            _ => None,
        }
    }
}

impl From<WriteError> for SaveError {
    fn from(e: WriteError) -> Self {
        Self::Write(e)
    }
}

/// True when this JSON value represents the "default" PK that should
/// trigger autoincrement rather than be bound as an explicit value.
///
/// Conventions:
/// - Integer PK: 0 is the autoincrement sentinel (matches
///   SQLite's `INTEGER PRIMARY KEY AUTOINCREMENT`).
/// - UUID PK: nil / all-zeros UUID is the sentinel.
/// - String PK: empty string. Users with non-empty string PKs always
///   supply them; an empty string makes no sense as a real PK.
pub fn is_default_pk(sql_type: SqlType, value: &JsonValue) -> bool {
    match (sql_type, value) {
        (SqlType::SmallInt | SqlType::Integer | SqlType::BigInt, JsonValue::Number(n)) => {
            n.as_i64() == Some(0) || n.as_u64() == Some(0)
        }
        (SqlType::Uuid, JsonValue::String(s)) => {
            s == "00000000-0000-0000-0000-000000000000" || s.is_empty()
        }
        (SqlType::Text, JsonValue::String(s)) => s.is_empty(),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// The control for every other model: a column that is not xml / ltree / bit varying binds
    /// as the plain value, exactly what it did before, so no other model's SQL changes.
    #[test]
    fn bound_value_expr_is_the_plain_value_for_every_other_type() {
        let text = SeaValue::String(Some(Box::new("v".to_string())));
        let int = SeaValue::BigInt(Some(7));
        for (ty, value) in [
            (SqlType::Text, text.clone()),
            (SqlType::BigInt, int.clone()),
            (SqlType::Integer, SeaValue::Int(Some(7))),
            (SqlType::Boolean, SeaValue::Bool(Some(true))),
            (
                SqlType::Json,
                SeaValue::Json(Some(Box::new(serde_json::json!({"a": 1})))),
            ),
            (SqlType::ForeignKey, int),
            (SqlType::Inet, text.clone()),
            (SqlType::MacAddr, text.clone()),
            (SqlType::FullText, text.clone()),
            (SqlType::Uuid, SeaValue::Uuid(None)),
            (SqlType::Timestamptz, SeaValue::ChronoDateTimeUtc(None)),
            (SqlType::Bytes, SeaValue::Bytes(None)),
        ] {
            assert_eq!(
                bound_value_expr(ty, value.clone()),
                sea_query::SimpleExpr::from(value),
                "{ty:?} must bind as the plain value"
            );
        }
    }

    #[test]
    fn bound_value_expr_casts_only_the_text_backed_types() {
        use sea_query::{Alias, PostgresQueryBuilder, Query};
        let text = |s: &str| SeaValue::String(Some(Box::new(s.to_string())));
        let (sql, values) = Query::insert()
            .into_table(Alias::new("t"))
            .columns([
                Alias::new("a"),
                Alias::new("b"),
                Alias::new("c"),
                Alias::new("d"),
                Alias::new("e"),
            ])
            .values_panic([
                bound_value_expr(SqlType::Xml, text("<a/>")),
                bound_value_expr(SqlType::Ltree, text("A.B")),
                bound_value_expr(SqlType::Bit, text("101")),
                bound_value_expr(SqlType::Text, text("plain")),
                bound_value_expr(SqlType::Xml, SeaValue::String(None)),
            ])
            .build(PostgresQueryBuilder);
        assert_eq!(
            sql,
            r#"INSERT INTO "t" ("a", "b", "c", "d", "e") VALUES (CAST($1 AS xml), CAST($2 AS ltree), CAST($3 AS bit varying), $4, CAST($5 AS xml))"#
        );
        assert_eq!(values.0.len(), 5, "every value is still a bound parameter");
    }

    #[test]
    fn returning_casts_only_the_text_backed_columns_and_only_when_there_are_some() {
        use sea_query::{Alias, PostgresQueryBuilder, Query};
        let render = |clause: sea_query::ReturningClause| {
            Query::delete()
                .from_table(Alias::new("t"))
                .returning(clause)
                .to_string(PostgresQueryBuilder)
        };
        let with = returning_with_text_casts([
            ("id", SqlType::BigInt),
            ("body", SqlType::Xml),
            ("path", SqlType::Ltree),
            ("flags", SqlType::Bit),
            ("title", SqlType::Text),
        ])
        .expect("a model with text-backed columns gets an explicit list");
        assert_eq!(
            render(with),
            r#"DELETE FROM "t" RETURNING "id", CAST("body" AS text) AS "body", CAST("path" AS text) AS "path", CAST("flags" AS text) AS "flags", "title""#
        );
        assert!(
            returning_with_text_casts([("id", SqlType::BigInt), ("title", SqlType::Text)])
                .is_none(),
            "a model with none of the three types keeps returning_all(), unchanged"
        );
    }

    #[test]
    fn json_to_sea_value_passes_basic_types() {
        let v = json_to_sea_value(SqlType::Integer, &json!(42), false, "x", None).unwrap();
        assert!(matches!(v, SeaValue::Int(Some(42))));
        let v = json_to_sea_value(SqlType::BigInt, &json!(42), false, "x", None).unwrap();
        assert!(matches!(v, SeaValue::BigInt(Some(42))));
        let v = json_to_sea_value(SqlType::Text, &json!("hi"), false, "x", None).unwrap();
        assert!(matches!(v, SeaValue::String(Some(_))));
        let v = json_to_sea_value(SqlType::Boolean, &json!(true), false, "x", None).unwrap();
        assert!(matches!(v, SeaValue::Bool(Some(true))));
        let v =
            json_to_sea_value(SqlType::Json, &json!({ "nested": true }), false, "x", None).unwrap();
        assert!(matches!(v, SeaValue::Json(Some(_))));
    }

    #[test]
    fn json_to_sea_value_coerces_string_booleans() {
        let v = json_to_sea_value(SqlType::Boolean, &json!("true"), false, "x", None).unwrap();
        assert!(matches!(v, SeaValue::Bool(Some(true))));
        let v = json_to_sea_value(SqlType::Boolean, &json!("0"), false, "x", None).unwrap();
        assert!(matches!(v, SeaValue::Bool(Some(false))));
    }

    #[test]
    fn json_to_sea_value_rejects_null_on_required_field() {
        let err = json_to_sea_value(SqlType::Integer, &json!(null), false, "x", None).unwrap_err();
        assert!(matches!(err, WriteError::RequiredFieldMissing { .. }));
    }

    #[test]
    fn json_to_sea_value_accepts_null_on_nullable_field() {
        let v = json_to_sea_value(SqlType::Integer, &json!(null), true, "x", None).unwrap();
        assert!(matches!(v, SeaValue::Int(None)));
        let v = json_to_sea_value(SqlType::Json, &json!(null), true, "x", None).unwrap();
        assert!(matches!(v, SeaValue::Json(None)));
    }

    #[test]
    fn json_to_sea_value_accepts_datetime_local_form_shape() {
        // RFC3339 with offset — the canonical wire form.
        let v = json_to_sea_value(
            SqlType::Timestamptz,
            &json!("2026-06-03T22:24:00Z"),
            false,
            "x",
            None,
        )
        .unwrap();
        let SeaValue::ChronoDateTimeUtc(Some(dt)) = v else {
            panic!("expected ChronoDateTimeUtc");
        };
        assert_eq!(dt.to_rfc3339(), "2026-06-03T22:24:00+00:00");

        // Naive with seconds — common JSON / HTML-form shape.
        let v = json_to_sea_value(
            SqlType::Timestamptz,
            &json!("2026-06-03T22:24:00"),
            false,
            "x",
            None,
        )
        .unwrap();
        let SeaValue::ChronoDateTimeUtc(Some(dt)) = v else {
            panic!("expected ChronoDateTimeUtc");
        };
        assert_eq!(dt.to_rfc3339(), "2026-06-03T22:24:00+00:00");

        // Naive without seconds — the literal HTML
        // `<input type="datetime-local">` shape that the admin's
        // auto-generated forms post. This was the regression.
        let v = json_to_sea_value(
            SqlType::Timestamptz,
            &json!("2026-06-03T22:24"),
            false,
            "x",
            None,
        )
        .unwrap();
        let SeaValue::ChronoDateTimeUtc(Some(dt)) = v else {
            panic!("expected ChronoDateTimeUtc");
        };
        assert_eq!(dt.to_rfc3339(), "2026-06-03T22:24:00+00:00");

        // Garbage still rejected.
        let err = json_to_sea_value(SqlType::Timestamptz, &json!("not a date"), false, "x", None)
            .unwrap_err();
        assert!(matches!(err, WriteError::TypeMismatch { .. }));
    }

    #[test]
    fn is_default_pk_recognises_zero_int_and_nil_uuid() {
        assert!(is_default_pk(SqlType::Integer, &json!(0)));
        assert!(is_default_pk(SqlType::BigInt, &json!(0)));
        assert!(!is_default_pk(SqlType::BigInt, &json!(42)));
        assert!(is_default_pk(
            SqlType::Uuid,
            &json!("00000000-0000-0000-0000-000000000000")
        ));
        assert!(!is_default_pk(SqlType::Uuid, &json!("not-zero")));
    }
}
