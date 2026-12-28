//! `GET <admin base>/api/schema/models/{table}`: one model drawn as the three texts it is.
//!
//! umbral turns a struct into a table, so the schema screen shows that: the Rust struct, the
//! `CREATE TABLE` statement and the TypeScript interface, one row per field, so reading across a
//! row is the type mapping and reading down a column is code you could copy. This endpoint is the
//! data behind it, and it writes nothing itself: every text comes from the engine that produces
//! the real thing.
//!
//! - **SQL** is the migration engine's own rendering ([`umbral::migrate::render_create_table_parts_for`]),
//!   cut at its column definitions. A field's `sql` is the definition `migrate` writes for that
//!   column, `open.sql` and `close.sql` are the rest of the statement and the statements that
//!   follow it, and the three put back together are the statement `migrate` runs (the test
//!   `the_rows_put_together_are_the_statements_migrate_runs` asserts it, on both backends). A
//!   backend that cannot hold a column (SQLite has no `Decimal`) gets `null` for it, and `null`
//!   for the model's `open` and `close` too, because there is no statement to draw.
//! - **TypeScript** is [`umbral::typegen`]'s own: a field's `ts` is the type its interface writes
//!   after the name, and a choices column writes its union out (`"free" | "pro"`) where the file
//!   refers to an alias declared above the interface.
//! - **Rust** is how umbral sees the model, from its metadata alone, not the source file: the type
//!   comes from the column's `SqlType`, its nullability and its foreign-key target, and an
//!   attribute is written only for a flag the column records. Where the metadata does not know
//!   something (the enum behind a choices column) it writes what it does know and nothing more.
//!
//! What a viewer is told is limited to what they may open, the same rule as `schema/graph`: a model
//! they may not view is a 404, the same as one that does not exist, and a foreign key's `target`
//! (the link) is only set when they may open the model it points to. A secret or private column
//! is never described, with its name or its type: the statement drawn is the one for the columns
//! the API shows, and `model.hidden_columns` says how many are left out, so a copied statement is
//! not mistaken for the whole table. Nothing here reads a table or runs SQL.

use std::collections::HashMap;

use axum::Router;
use axum::extract::{Path, State};
use axum::routing::get;
use serde_json::{Value, json};
use umbral::migrate::{
    Column, ModelMeta, Operation, column_supported_on, render_column_sql, render_column_type_sql,
    render_create_table_parts_for,
};
use umbral::orm::{FkAction, SqlType};
use umbral::routes::RouteSpec;
use umbral::web::{HeaderMap, Json};

use super::catalog::{Viewer, database_of, fk_action_key};
use super::error::ApiError;
use super::labels;
use crate::AdminState;

/// The backends a model is drawn for, in the order the screen offers them.
const BACKENDS: [&str; 2] = ["postgres", "sqlite"];

/// Mount the model schema route under `<base>/api/`.
pub(crate) fn mount(router: Router<AdminState>, base: &str) -> Router<AdminState> {
    router.route(
        &format!("{base}/api/schema/models/{{table}}"),
        get(model_schema),
    )
}

/// This module's routes for the dev-mode route list (the companion of [`mount`]).
pub(crate) fn route_specs(base: &str) -> Vec<RouteSpec> {
    vec![RouteSpec::new(
        format!("{base}/api/schema/models/{{table}}"),
        vec!["GET"],
    )]
}

/// `GET schema/models/{table}`: see the module docs for the shape and `describe` for the fields.
///
/// Errors, in order: 401/403 from the staff gate, 404 for a model that does not exist or that
/// the viewer may not view.
pub(crate) async fn model_schema(
    State(state): State<AdminState>,
    headers: HeaderMap,
    Path(table): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let viewer = Viewer::load(&headers).await?;
    let visible = viewer.visible_models();
    let Some((owner, meta)) = visible.iter().find(|(_, meta)| meta.table == table) else {
        return Err(ApiError::NotFound(format!(
            "No model with table `{table}`."
        )));
    };
    let viewable: HashMap<String, String> = visible
        .iter()
        .map(|(_, meta)| (meta.table.clone(), state.registry.label_for(meta)))
        .collect();
    let database = database_of(meta);
    let context = umbral::migrate::registered_models();
    let pw_field = state
        .config_for(&meta.table)
        .and_then(|c| c.password_field.as_deref());
    Ok(Json(describe(&Model {
        meta,
        owner,
        label: state.registry.label_for(meta),
        active_backend: active_backend(&database),
        database,
        context: &context,
        viewable: &viewable,
        password_field: pw_field,
    })))
}

/// The backend the model's database runs: its pool's, or `"postgres"` (the first the screen
/// offers) for an alias with no pool registered, which only a partly built app has.
fn active_backend(database: &str) -> String {
    if umbral::db::pool_alias_registered(database) {
        umbral::db::pool_for_dispatched(database)
            .backend_name()
            .to_string()
    } else {
        BACKENDS[0].to_string()
    }
}

/// What [`describe`] draws a model from.
struct Model<'a> {
    meta: &'a ModelMeta,
    /// The plugin that owns the model.
    owner: &'a str,
    label: String,
    database: String,
    active_backend: String,
    /// Every registered model, to name a foreign key's target and type it.
    context: &'a [ModelMeta],
    /// The tables the viewer may open, with their labels: the only targets a link is made to.
    viewable: &'a HashMap<String, String>,
    /// The model's configured `password_field`, if any.
    password_field: Option<&'a str>,
}

/// The whole response for one model.
fn describe(model: &Model<'_>) -> Value {
    let meta = model.meta;
    let mut shown = meta.clone();
    shown
        .fields
        .retain(|c| !labels::is_hidden_for(c, model.password_field));
    let hidden: Vec<&str> = meta
        .fields
        .iter()
        .filter(|c| labels::is_hidden_for(c, model.password_field))
        .map(|c| c.name.as_str())
        .collect();
    // A composite group that names a column the API hides would draw the column in an index.
    let without_hidden = |groups: &[Vec<String>]| -> Vec<Vec<String>> {
        groups
            .iter()
            .filter(|group| !group.iter().any(|name| hidden.contains(&name.as_str())))
            .cloned()
            .collect()
    };
    shown.unique_together = without_hidden(&meta.unique_together);
    shown.indexes = without_hidden(&meta.indexes);

    let op = Operation::CreateTable {
        table: shown.table.clone(),
        columns: shown.fields.clone(),
        unique_together: shown.unique_together.clone(),
        indexes: shown.indexes.clone(),
    };
    // One rendering per backend, or none: a view has no `CREATE TABLE`, and a backend that
    // cannot hold a column has no statement for the table.
    let parts: Vec<(&str, Option<umbral::migrate::CreateTableParts>)> = BACKENDS
        .iter()
        .map(|&backend| {
            let parts = if meta.view.is_some() {
                None
            } else {
                render_create_table_parts_for(&op, backend)
            };
            (backend, parts)
        })
        .collect();
    let per_backend = |text: &dyn Fn(&umbral::migrate::CreateTableParts) -> String| -> Value {
        let mut out = serde_json::Map::new();
        for (backend, parts) in &parts {
            out.insert(
                (*backend).to_string(),
                parts.as_ref().map_or(Value::Null, |p| json!(text(p))),
            );
        }
        Value::Object(out)
    };

    let mut fields: Vec<Value> = shown
        .fields
        .iter()
        .map(|col| column_row(model, &shown, col))
        .collect();
    fields.extend(
        shown
            .m2m_relations
            .iter()
            .map(|relation| m2m_row(model, &shown, relation)),
    );

    json!({
        "model": {
            "name": meta.name,
            "label": model.label,
            "table": meta.table,
            "plugin": model.owner,
            "database": model.database,
            "audited": meta.audited,
            "soft_delete": meta.soft_delete,
            "view": meta.view.is_some(),
            "hidden_columns": hidden.len(),
        },
        "backends": BACKENDS,
        "active_backend": model.active_backend,
        "open": {
            "rust": open_rust(&shown, meta),
            "sql": per_backend(&|p| open_sql(p)),
            "ts": umbral::typegen::ts_interface_open(&shown),
        },
        "close": {
            "rust": "}",
            "sql": per_backend(&|p| close_sql(p)),
            "ts": "}",
        },
        "fields": fields,
        "constraints": constraints(model, &shown),
    })
}

/// Everything before the first column of the statement: the statements the table needs first
/// (an extension), each ended with `;`, then `CREATE TABLE "t" (`.
fn open_sql(parts: &umbral::migrate::CreateTableParts) -> String {
    let mut lines: Vec<String> = parts.before.iter().map(|s| format!("{s};")).collect();
    lines.push(parts.header.clone());
    lines.join("\n")
}

/// Everything after the last column: `);` and then the statements that follow the table
/// (indexes, and on Postgres the column comments), each ended with `;`.
///
/// The engine writes no table-level line inside the parentheses (a composite unique is an index
/// created after the table, and a foreign key is part of its column), so there is nothing here
/// to put before the `)`.
fn close_sql(parts: &umbral::migrate::CreateTableParts) -> String {
    let mut lines = vec![format!("{};", parts.footer)];
    lines.extend(parts.after.iter().map(|s| format!("{s};")));
    lines.join("\n")
}

/// `#[derive(Model)]` through `pub struct Post {`: the attributes the model's metadata records.
fn open_rust(shown: &ModelMeta, meta: &ModelMeta) -> Vec<String> {
    let mut lines = vec!["#[derive(Model)]".to_string()];

    // Who the model is.
    let mut identity = vec![format!("table = {}", quoted(&meta.table))];
    if !meta.display.is_empty() && meta.display != meta.name {
        identity.push(format!("display = {}", quoted(&meta.display)));
    }
    if let Some(template) = &meta.str_template {
        identity.push(format!("str = {}", quoted(template)));
    }
    if meta.icon != "table" && !meta.icon.is_empty() {
        identity.push(format!("icon = {}", quoted(&meta.icon)));
    }
    if let Some(database) = &meta.database {
        identity.push(format!("database = {}", quoted(database)));
    }
    lines.push(format!("#[umbral({})]", identity.join(", ")));

    // What it does.
    let mut flags = Vec::new();
    if meta.singleton {
        flags.push("singleton".to_string());
    }
    if meta.audited {
        flags.push("audited".to_string());
    }
    if meta.soft_delete {
        flags.push("soft_delete".to_string());
    }
    if !flags.is_empty() {
        lines.push(format!("#[umbral({})]", flags.join(", ")));
    }

    if let Some(select) = &meta.view {
        let attribute = if meta.materialized {
            "materialized_view"
        } else {
            "view"
        };
        let one_line = select.split_whitespace().collect::<Vec<_>>().join(" ");
        lines.push(format!("#[umbral({attribute} = {})]", quoted(&one_line)));
    }
    for (name, groups) in [
        ("unique_together", &shown.unique_together),
        ("indexes", &shown.indexes),
    ] {
        if !groups.is_empty() {
            let groups: Vec<String> = groups
                .iter()
                .map(|group| {
                    let names: Vec<String> = group.iter().map(|c| quoted(c)).collect();
                    format!("[{}]", names.join(", "))
                })
                .collect();
            lines.push(format!("#[umbral({name} = [{}])]", groups.join(", ")));
        }
    }
    if !meta.ordering.is_empty() {
        let names: Vec<String> = meta
            .ordering
            .iter()
            .map(|(column, descending)| {
                quoted(&format!("{}{column}", if *descending { "-" } else { "" }))
            })
            .collect();
        lines.push(format!("#[umbral(ordering = [{}])]", names.join(", ")));
    }

    lines.push(format!("pub struct {} {{", meta.name));
    lines
}

/// One column's row.
fn column_row(model: &Model<'_>, shown: &ModelMeta, col: &Column) -> Value {
    let is_view = model.meta.view.is_some();
    let per_backend = |text: &dyn Fn(&str) -> String| -> Value {
        if is_view {
            return Value::Null;
        }
        let mut out = serde_json::Map::new();
        for backend in BACKENDS {
            out.insert(
                backend.to_string(),
                if column_supported_on(col, backend) {
                    json!(text(backend))
                } else {
                    Value::Null
                },
            );
        }
        Value::Object(out)
    };

    let target = match (col.ty, col.fk_target.as_deref()) {
        (SqlType::ForeignKey, Some(table)) => target_link(model, table),
        _ => None,
    };
    json!({
        "name": col.name,
        "rust": {
            "attrs": column_attrs(col),
            "type": rust_type(col, model.context),
            "target": target,
        },
        "sql": per_backend(&|backend| render_column_sql(col, backend)),
        "sql_note": column_sql_note(col, is_view),
        "ts": umbral::typegen::ts_field_type_inline(model.context, shown, col),
        "sql_type": per_backend(&|backend| render_column_type_sql(col, backend)),
        "nullable": col.nullable,
        "key": column_key(col),
        "default": column_default(col),
        "notes": column_notes(col),
    })
}

/// A many-to-many field's row: it has a type and a TypeScript array but no column, so its `sql`
/// is `null` and the note names the join table that holds it.
fn m2m_row(model: &Model<'_>, shown: &ModelMeta, relation: &umbral::migrate::M2MRelation) -> Value {
    let target_name = model
        .context
        .iter()
        .find(|m| m.table == relation.target_table)
        .map_or(relation.target_name.as_str(), |m| m.name.as_str());
    json!({
        "name": relation.field_name,
        "rust": {
            "attrs": [format!("#[umbral(m2m = {})]", quoted(&relation.target_table))],
            "type": format!("M2M<{target_name}>"),
            "target": target_link(model, &relation.target_table),
        },
        "sql": null,
        "sql_note": format!(
            "Stored in the join table {}, not in a column here.",
            quoted(&format!("{}_{}", shown.table, relation.field_name))
        ),
        "ts": umbral::typegen::ts_m2m_type(model.context, relation),
        "sql_type": null,
        "nullable": true,
        "key": null,
        "default": null,
        "notes": [],
    })
}

/// A link to `table`, when the viewer may open it.
fn target_link(model: &Model<'_>, table: &str) -> Option<Value> {
    model
        .viewable
        .get(table)
        .map(|label| json!({ "table": table, "label": label }))
}

/// A string as a Rust string literal.
fn quoted(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
}

/// The Rust type of a column: the type its `SqlType` stores, `Option` when nullable, and for a
/// foreign key `ForeignKey<Target>` named by the target model (its table when the model is not
/// registered). A choices column is a Rust enum the metadata does not name, so it shows the
/// storage type and carries the `choices` attribute.
fn rust_type(col: &Column, context: &[ModelMeta]) -> String {
    let base = match col.ty {
        SqlType::ForeignKey => {
            let table = col.fk_target.as_deref().unwrap_or("?");
            let name = context
                .iter()
                .find(|m| m.table == table)
                .map_or(table, |m| m.name.as_str());
            format!("ForeignKey<{name}>")
        }
        SqlType::SmallInt => "i16".into(),
        SqlType::Integer => "i32".into(),
        SqlType::BigInt => "i64".into(),
        SqlType::Real => "f32".into(),
        SqlType::Double => "f64".into(),
        SqlType::Boolean => "bool".into(),
        SqlType::Text | SqlType::Xml | SqlType::Ltree => "String".into(),
        SqlType::Date => "NaiveDate".into(),
        SqlType::Time => "NaiveTime".into(),
        SqlType::Timestamptz => "DateTime<Utc>".into(),
        SqlType::Timestamp => "NaiveDateTime".into(),
        SqlType::Uuid => "Uuid".into(),
        SqlType::Json => "serde_json::Value".into(),
        SqlType::Bytes => "Vec<u8>".into(),
        SqlType::Decimal | SqlType::DecimalN(_) => "Decimal".into(),
        SqlType::BigDecimal => "BigDecimal".into(),
        SqlType::Inet | SqlType::Cidr => "IpNetwork".into(),
        SqlType::MacAddr => "MacAddress".into(),
        SqlType::Array(element) => format!(
            "Vec<{}>",
            rust_type(
                &Column {
                    ty: element.to_sql_type(),
                    ..Column::default()
                },
                context
            )
        ),
        other => format!("{other:?}"),
    };
    if col.nullable {
        format!("Option<{base}>")
    } else {
        base
    }
}

/// The `#[umbral(...)]` line for a column: one attribute for every flag the column records, in
/// the order the derive documents them, or no line at all.
fn column_attrs(col: &Column) -> Vec<String> {
    let mut items: Vec<String> = Vec::new();
    let mut flag = |on: bool, text: &str| {
        if on {
            items.push(text.to_string());
        }
    };
    flag(col.primary_key, "primary_key");
    flag(col.is_string_repr, "string");
    flag(col.unique && !col.primary_key, "unique");
    flag(col.index, "index");
    if col.max_length > 0 {
        items.push(format!("max_length = {}", col.max_length));
    }
    if let SqlType::DecimalN(spec) = col.ty {
        items.push(format!("precision = {}", spec.precision));
        items.push(format!("scale = {}", spec.scale));
    }
    if !col.choices.is_empty() {
        items.push("choices".to_string());
    }
    if !col.default.is_empty() {
        items.push(format!("default = {}", quoted(&col.default)));
    }
    if col.ty == SqlType::ForeignKey {
        if col.on_delete != FkAction::NoAction {
            items.push(format!(
                "on_delete = {}",
                quoted(fk_action_key(col.on_delete))
            ));
        }
        if col.on_update != FkAction::NoAction {
            items.push(format!(
                "on_update = {}",
                quoted(fk_action_key(col.on_update))
            ));
        }
        if !col.db_constraint {
            items.push("db_constraint = false".to_string());
        }
    }
    let mut flag = |on: bool, text: &str| {
        if on {
            items.push(text.to_string());
        }
    };
    flag(col.noedit, "noedit");
    flag(col.noform, "noform");
    flag(col.privileged, "privileged");
    flag(col.auto_now_add, "auto_now_add");
    flag(col.auto_now, "auto_now");
    flag(col.auto_uuid, "auto_uuid");
    flag(col.auto_user_add, "auto_user_add");
    flag(col.auto_user, "auto_user");
    flag(col.trim, "trim");
    flag(col.lowercase, "lowercase");
    flag(col.case_insensitive, "case_insensitive");
    if let Some(min) = col.min {
        items.push(format!("min = {min}"));
    }
    if let Some(max) = col.max {
        items.push(format!("max = {max}"));
    }
    if let Some(from) = &col.slug_from {
        items.push(format!("slug_from = {}", quoted(from)));
    }
    if !col.help.is_empty() {
        items.push(format!("help = {}", quoted(&col.help)));
    }
    if !col.example.is_empty() {
        items.push(format!("example = {}", quoted(&col.example)));
    }
    if let Some(widget) = &col.widget {
        items.push(format!("widget = {}", quoted(widget)));
    }
    for backend in &col.supported_backends {
        items.push(format!("backend = {}", quoted(backend)));
    }
    if items.is_empty() {
        Vec::new()
    } else {
        vec![format!("#[umbral({})]", items.join(", "))]
    }
}

/// What the database says about a column that has no SQL for a backend (or for any): a sentence,
/// or `null` when the statement carries it.
fn column_sql_note(col: &Column, is_view: bool) -> Value {
    if is_view {
        return json!("A column of the view's SELECT, not of a table.");
    }
    let missing: Vec<&str> = BACKENDS
        .iter()
        .filter(|backend| !column_supported_on(col, backend))
        .map(|backend| backend_title(backend))
        .collect();
    if missing.is_empty() {
        Value::Null
    } else {
        json!(format!(
            "{} cannot store this column.",
            missing.join(" and ")
        ))
    }
}

/// How a backend's name is written for a person.
fn backend_title(backend: &str) -> &'static str {
    match backend {
        "postgres" => "PostgreSQL",
        "sqlite" => "SQLite",
        _ => "This database",
    }
}

/// `"primary"`, `"foreign"` or `"unique"`, the strongest one that applies, else `null`.
fn column_key(col: &Column) -> Value {
    if col.primary_key {
        json!("primary")
    } else if col.ty == SqlType::ForeignKey {
        json!("foreign")
    } else if col.unique {
        json!("unique")
    } else {
        Value::Null
    }
}

/// The default a column gets when nothing is written to it, as a person reads it, or `null`:
/// the literal for a declared `default`, and a phrase for the values the framework fills in.
fn column_default(col: &Column) -> Value {
    if !col.default.is_empty() {
        json!(col.default)
    } else if col.auto_now {
        json!("Set on every save")
    } else if col.auto_now_add {
        json!("Set when created")
    } else if col.auto_uuid {
        json!("Generated")
    } else if col.auto_user_add || col.auto_user {
        json!("Set to the signed-in user")
    } else if let Some(from) = &col.slug_from {
        json!(format!("Made from {from}"))
    } else if col.primary_key && matches!(col.ty, SqlType::Integer | SqlType::BigInt) {
        json!("Auto")
    } else {
        Value::Null
    }
}

/// Plain sentences about a column: what the type and the attributes do not say at a glance.
fn column_notes(col: &Column) -> Vec<String> {
    let mut notes = Vec::new();
    if col.noedit {
        notes.push("Set once: it cannot be changed after the record is created.".to_string());
    }
    if col.noform {
        notes.push("Not shown in forms.".to_string());
    }
    if col.is_string_repr {
        notes.push("Used as the record's name.".to_string());
    }
    if !col.choices.is_empty() {
        notes.push(format!("Choices: {}.", col.choices.join(", ")));
    }
    if col.max_length > 0 {
        notes.push(format!("At most {} characters.", col.max_length));
    }
    if !col.help.is_empty() {
        notes.push(col.help.clone());
    }
    notes
}

/// The constraints the engine puts on the table, one per column and kind, in column order, then
/// the composite groups.
fn constraints(model: &Model<'_>, shown: &ModelMeta) -> Vec<Value> {
    let mut out = Vec::new();
    for col in &shown.fields {
        if col.primary_key {
            out.push(json!({
                "column": col.name,
                "kind": "primary",
                "target": null,
                "detail": "Identifies the record: never empty, never repeated.",
            }));
        }
        if col.ty == SqlType::ForeignKey {
            let table = col.fk_target.as_deref().unwrap_or("?");
            let target = target_link(model, table);
            out.push(json!({
                "column": col.name,
                "kind": "foreign",
                "target": target,
                "detail": if target.is_some() {
                    "Foreign key to".to_string()
                } else {
                    format!("Foreign key to {}", quoted(table))
                },
            }));
        }
        if col.unique && !col.primary_key {
            out.push(json!({
                "column": col.name,
                "kind": "unique",
                "target": null,
                "detail": "No two records can share this value.",
            }));
        }
        if !col.choices.is_empty() {
            out.push(json!({
                "column": col.name,
                "kind": "check",
                "target": null,
                "detail": format!("Must be one of {}", col.choices.join(", ")),
            }));
        }
        if col.min.is_some() || col.max.is_some() {
            let detail = match (col.min, col.max) {
                (Some(min), Some(max)) => format!("Must be between {min} and {max}"),
                (Some(min), None) => format!("Must be at least {min}"),
                (None, Some(max)) => format!("Must be at most {max}"),
                (None, None) => unreachable!("one of the two is set"),
            };
            out.push(json!({
                "column": col.name,
                "kind": "check",
                "target": null,
                "detail": detail,
            }));
        }
    }
    for group in &shown.unique_together {
        out.push(json!({
            "column": group.join(", "),
            "kind": "unique",
            "target": null,
            "detail": format!("Together these columns are unique: {}.", group.join(", ")),
        }));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use umbral::orm::DecimalSpec;

    fn col(name: &str, ty: SqlType) -> Column {
        Column {
            name: name.to_string(),
            ty,
            ..Column::default()
        }
    }

    fn meta(table: &str, fields: Vec<Column>) -> ModelMeta {
        ModelMeta {
            name: "Ledger".to_string(),
            table: table.to_string(),
            display: "Ledger".to_string(),
            fields,
            ..ModelMeta::default()
        }
    }

    fn drawn(meta: &ModelMeta) -> Value {
        let context = vec![meta.clone()];
        let viewable: HashMap<String, String> = [(meta.table.clone(), "Ledgers".to_string())]
            .into_iter()
            .collect();
        describe(&Model {
            meta,
            owner: "app",
            label: "Ledgers".to_string(),
            database: "default".to_string(),
            active_backend: "postgres".to_string(),
            context: &context,
            viewable: &viewable,
            password_field: None,
        })
    }

    #[test]
    fn a_column_postgres_alone_can_hold_has_no_sqlite_text_and_no_sqlite_statement() {
        let ledger = meta(
            "ledger",
            vec![
                Column {
                    primary_key: true,
                    ..col("id", SqlType::BigInt)
                },
                col(
                    "amount",
                    SqlType::DecimalN(DecimalSpec {
                        precision: 10,
                        scale: 2,
                    }),
                ),
            ],
        );
        let body = drawn(&ledger);
        let amount = body["fields"]
            .as_array()
            .expect("fields")
            .iter()
            .find(|f| f["name"] == "amount")
            .expect("amount");
        assert_eq!(
            amount["sql"]["postgres"],
            "\"amount\" decimal(10, 2) NOT NULL"
        );
        assert_eq!(amount["sql"]["sqlite"], Value::Null);
        assert_eq!(amount["sql_type"]["postgres"], "decimal(10, 2)");
        assert_eq!(amount["sql_type"]["sqlite"], Value::Null);
        assert_eq!(amount["sql_note"], "SQLite cannot store this column.");
        assert_eq!(amount["rust"]["type"], "Decimal");
        assert_eq!(
            amount["rust"]["attrs"],
            json!(["#[umbral(precision = 10, scale = 2)]"])
        );
        // No SQLite statement is drawn for a table SQLite cannot hold, and Postgres still is.
        assert_eq!(body["open"]["sql"]["sqlite"], Value::Null);
        assert_eq!(body["close"]["sql"]["sqlite"], Value::Null);
        assert_eq!(body["open"]["sql"]["postgres"], "CREATE TABLE \"ledger\" (");
        assert_eq!(body["close"]["sql"]["postgres"], ");");
    }

    #[test]
    fn what_a_postgres_table_needs_around_the_statement_is_drawn_with_it() {
        let ledger = meta(
            "ledger",
            vec![
                Column {
                    primary_key: true,
                    ..col("id", SqlType::BigInt)
                },
                Column {
                    case_insensitive: true,
                    unique: true,
                    help: "Who owns it.".to_string(),
                    ..col("handle", SqlType::Text)
                },
            ],
        );
        let body = drawn(&ledger);
        // The extension comes before the table, the index and the comment after it.
        assert_eq!(
            body["open"]["sql"]["postgres"],
            "CREATE EXTENSION IF NOT EXISTS citext;\nCREATE TABLE \"ledger\" ("
        );
        let close = body["close"]["sql"]["postgres"].as_str().expect("close");
        assert!(close.starts_with(");\n"), "{close}");
        assert!(close.contains("COMMENT ON COLUMN"), "{close}");
        assert!(close.lines().all(|l| l.ends_with(';')), "{close}");
        // SQLite has no extension to create.
        assert_eq!(body["open"]["sql"]["sqlite"], "CREATE TABLE \"ledger\" (");
    }

    #[test]
    fn a_group_that_names_a_hidden_column_is_not_drawn() {
        let mut ledger = meta(
            "ledger",
            vec![
                Column {
                    primary_key: true,
                    ..col("id", SqlType::BigInt)
                },
                col("name", SqlType::Text),
                Column {
                    secret: true,
                    ..col("pin", SqlType::Text)
                },
            ],
        );
        ledger.unique_together = vec![
            vec!["name".to_string(), "pin".to_string()],
            vec!["id".to_string(), "name".to_string()],
        ];
        ledger.indexes = vec![vec!["pin".to_string(), "name".to_string()]];
        let body = drawn(&ledger);
        let text = body.to_string();
        assert!(!text.contains("pin"), "the hidden column is named: {text}");
        assert_eq!(body["model"]["hidden_columns"], 1);
        let rust: Vec<&str> = body["open"]["rust"]
            .as_array()
            .expect("open.rust")
            .iter()
            .map(|l| l.as_str().expect("line"))
            .collect();
        assert!(
            rust.contains(&"#[umbral(unique_together = [[\"id\", \"name\"]])]"),
            "{rust:?}"
        );
        assert!(
            !rust.iter().any(|l| l.contains("indexes")),
            "the only index names the hidden column: {rust:?}"
        );
    }

    #[test]
    fn a_columns_rust_type_follows_its_storage_and_nullability() {
        let context = vec![meta("ledger", vec![col("id", SqlType::BigInt)])];
        let ty = |c: Column| rust_type(&c, &context);
        assert_eq!(ty(col("a", SqlType::Text)), "String");
        assert_eq!(
            ty(Column {
                nullable: true,
                ..col("a", SqlType::Integer)
            }),
            "Option<i32>"
        );
        assert_eq!(ty(col("a", SqlType::Timestamptz)), "DateTime<Utc>");
        assert_eq!(ty(col("a", SqlType::Json)), "serde_json::Value");
        assert_eq!(
            ty(Column {
                fk_target: Some("ledger".to_string()),
                ..col("a", SqlType::ForeignKey)
            }),
            "ForeignKey<Ledger>"
        );
        // A target that is not registered is named by its table.
        assert_eq!(
            ty(Column {
                fk_target: Some("elsewhere".to_string()),
                nullable: true,
                ..col("a", SqlType::ForeignKey)
            }),
            "Option<ForeignKey<elsewhere>>"
        );
        assert_eq!(
            ty(col("a", SqlType::Array(umbral::orm::ArrayElement::Integer))),
            "Vec<i32>"
        );
    }

    #[test]
    fn an_attribute_is_written_only_for_a_flag_the_column_records() {
        assert!(column_attrs(&col("plain", SqlType::Text)).is_empty());
        let full = Column {
            unique: true,
            index: true,
            max_length: 16,
            noform: true,
            lowercase: true,
            min: Some(1),
            max: Some(9),
            slug_from: Some("title".to_string()),
            example: "x \"y\"".to_string(),
            supported_backends: vec!["postgres".to_string()],
            ..col("tag", SqlType::Text)
        };
        assert_eq!(
            column_attrs(&full),
            vec![
                "#[umbral(unique, index, max_length = 16, noform, lowercase, min = 1, max = 9, \
                 slug_from = \"title\", example = \"x \\\"y\\\"\", backend = \"postgres\")]"
                    .to_string()
            ]
        );
        let fk = Column {
            fk_target: Some("ledger".to_string()),
            on_delete: FkAction::SetNull,
            db_constraint: false,
            ..col("owner", SqlType::ForeignKey)
        };
        assert_eq!(
            column_attrs(&fk),
            vec!["#[umbral(on_delete = \"set_null\", db_constraint = false)]".to_string()]
        );
    }

    #[test]
    fn a_default_is_what_a_person_reads_not_what_the_column_stores() {
        let default_of = |c: Column| column_default(&c);
        assert_eq!(default_of(col("a", SqlType::Text)), Value::Null);
        assert_eq!(
            default_of(Column {
                default: "free".to_string(),
                ..col("a", SqlType::Text)
            }),
            "free"
        );
        assert_eq!(
            default_of(Column {
                auto_now: true,
                ..col("a", SqlType::Timestamptz)
            }),
            "Set on every save"
        );
        assert_eq!(
            default_of(Column {
                primary_key: true,
                ..col("id", SqlType::BigInt)
            }),
            "Auto"
        );
        // A text key has no sequence to fill it.
        assert_eq!(
            default_of(Column {
                primary_key: true,
                ..col("slug", SqlType::Text)
            }),
            Value::Null
        );
    }
}
