//! Generate TypeScript types from the model registry.
//!
//! You declared your data once. Every frontend that talks to the app then
//! re-declares it by hand — a `Post` interface, a `PostStatus` union, an `author`
//! that is a `number` because someone remembered it was an FK. That copy drifts
//! on every field change, and the compiler on neither side can see the drift.
//! gaps3 #38 names this the single biggest ongoing tax on an umbral app with a
//! real frontend.
//!
//! So the models emit the types:
//!
//! ```bash
//! cargo run -- typegen --out web/src/api/models.ts
//! ```
//!
//! The output is derived from [`ModelMeta`] — the same registry the ORM, the
//! migration engine, the admin, and umbral-rest read — so it cannot describe a
//! shape the database doesn't have.
//!
//! # What the types describe
//!
//! The JSON `umbral-rest` puts on the wire, which is **column-keyed** from
//! [`ModelMeta`] (not serde-shaped): for a field with `#[sqlx(rename = "...")]`,
//! the emitted TypeScript key matches the database/REST column name rather than
//! the Rust struct field name or a serde rename. Concretely:
//!
//! - Field names stay exactly as declared. No camelCase rewrite: the wire is
//!   snake_case, and a generated type that quietly renames fields is a lie.
//! - `Option<T>` columns become `T | null`.
//! - A `ForeignKey<T>` is the target's **primary-key value**, not a nested
//!   object, so it types as `number` or `string` depending on that PK. The
//!   referenced model is named in a doc comment.
//! - `#[umbral(choices)]` columns become a string-literal union, so a typo in a
//!   status value fails at `tsc`, not in production.
//! - An `M2M<T>` field serialises as `T[]` — the full related rows when the
//!   query used `.prefetch_related(...)`, and `[]` when it didn't.
//! - `#[umbral(help = "...")]` becomes the TSDoc comment.
//!
//! # Scope
//!
//! Types only. This is the ORM's half of gaps3 #38 — the half that is true for
//! every umbral app whether or not it mounts umbral-rest. A generated *client*
//! (request functions, URL builders, and the auth/session plumbing) belongs on
//! top of umbral-openapi, which knows the routes; these types are what it would
//! import.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use crate::migrate::{Column, ModelMeta};
use crate::orm::SqlType;

/// Emit TypeScript for every model in the live registry.
///
/// Requires `App::build()` to have run (that is what populates the registry).
/// The CLI's `typegen` subcommand boots the app for exactly this reason.
pub fn typescript() -> String {
    let mut models = crate::migrate::registered_models();
    models.sort_by(|a, b| a.name.cmp(&b.name));
    let mut out = typescript_for(&models);
    // gaps3 #29 item 5: hand-shaped response structs registered with `#[derive(Dto)]`
    // land in the SAME output as the models. A client that types every model and none
    // of your actual response bodies is a client nobody uses.
    let dtos = registered_dtos();
    if !dtos.is_empty() {
        out.push_str(&typescript_for_dtos(&dtos));
    }
    out
}

/// Emit TypeScript for an explicit model list.
///
/// Pure: no registry, no database, no I/O. `typescript()` is this function fed
/// from the registry, and the tests drive it directly.
///
/// Models are emitted in the order given. FK and M2M targets resolve against
/// this same list, so a slice holding only *some* of an app's models will type
/// a dangling FK as its fallback `number` rather than inventing a name.
pub fn typescript_for(models: &[ModelMeta]) -> String {
    typescript_for_with_optional(models, |_, _| false)
}

/// Like [`typescript_for`], with a caller-supplied predicate deciding whether
/// a row-interface property should be emitted as optional (`name?: T`).
///
/// Layered emitters such as `umbral-openapi`'s `gen-client` use this so
/// conditionally-visible `#[umbral(private)]` columns match the REST response
/// contract (`cost?: string`) instead of falsely claiming the field is always
/// present.
pub fn typescript_for_with_optional(
    models: &[ModelMeta],
    is_optional: impl Fn(&str, &Column) -> bool,
) -> String {
    typescript_resolving(models, models, is_optional)
}

/// Emit TypeScript for `models` ONLY, resolving every foreign-key and
/// many-to-many target against `context`.
///
/// [`typescript_for_with_optional`] resolves against the models it emits, which
/// is right for a whole registry and wrong for a subset: a slice holding one
/// model types its foreign keys to a `String` or `Uuid` primary key as the
/// fallback `number`, because the target is not in the slice. Passing the whole
/// registry as `context` types them correctly without emitting an interface for
/// every model, so a caller can serve ONE model's type (an admin schema screen)
/// without describing the models it points to.
///
/// With `context == models` this is exactly [`typescript_for_with_optional`].
pub fn typescript_resolving(
    models: &[ModelMeta],
    context: &[ModelMeta],
    is_optional: impl Fn(&str, &Column) -> bool,
) -> String {
    let resolver = Resolver::new(context);

    let mut out = String::new();
    out.push_str(HEADER);

    // Every string-literal union, collected first so the interfaces that
    // reference them read top-down without forward declarations. TypeScript
    // hoists type aliases, but a human reading the file should not have to.
    let mut enums: BTreeMap<String, &Column> = BTreeMap::new();
    for model in models {
        for column in &model.fields {
            if let Some(name) = enum_name(model, column) {
                enums.insert(name, column);
            }
        }
    }
    if !enums.is_empty() {
        for (name, column) in &enums {
            out.push('\n');
            push_choice_docs(&mut out, column);
            let _ = writeln!(out, "export type {name} = {};", choice_union(column));
        }
    }

    for model in models {
        out.push('\n');
        push_model_docs(&mut out, model);
        let _ = writeln!(out, "{}", interface_open(model));
        for column in &model.fields {
            push_field(
                &mut out,
                model,
                column,
                &resolver,
                is_optional(&model.table, column),
            );
        }
        for relation in &model.m2m_relations {
            out.push_str(
                "  /** Many-to-many. The related rows when the query used \
                 `.prefetch_related(...)`; `[]` otherwise. */\n",
            );
            let _ = writeln!(
                out,
                "  {}: {};",
                relation.field_name,
                m2m_type(&resolver, relation)
            );
        }
        out.push_str("}\n");
    }

    out
}

const HEADER: &str = "\
// Code generated by `umbral typegen`. DO NOT EDIT.
//
// Regenerate after any model change:
//     cargo run -- typegen --out <this file>
//
// These describe the JSON umbral puts on the wire: the model struct as serde
// serialises it. Field names are snake_case because the wire is snake_case.
// A `ForeignKey<T>` is the target's primary-key value, not a nested object.
";

/// Resolves a table name to the things a generated type needs to know about it:
/// the owning model's TypeScript name, and the type of its primary key.
struct Resolver<'a> {
    model_name: BTreeMap<&'a str, &'a str>,
    pk: BTreeMap<&'a str, (&'a str, SqlType)>,
}

impl<'a> Resolver<'a> {
    fn new(models: &'a [ModelMeta]) -> Self {
        let mut model_name = BTreeMap::new();
        let mut pk = BTreeMap::new();
        for model in models {
            model_name.insert(model.table.as_str(), model.name.as_str());
            if let Some(column) = model.pk_column() {
                pk.insert(model.table.as_str(), (column.name.as_str(), column.ty));
            }
        }
        Self { model_name, pk }
    }

    fn model_name(&self, table: &str) -> Option<&'a str> {
        self.model_name.get(table).copied()
    }

    /// The referenced model's primary-key column name. Not always `id`: a model
    /// can key on a `String` slug or a `Uuid`, and a doc comment that says "the
    /// `id` of" would be describing a column that doesn't exist.
    fn pk_name(&self, table: &str) -> Option<&'a str> {
        self.pk.get(table).map(|(name, _)| *name)
    }

    /// The type an FK column's *value* has: the referenced model's PK type.
    ///
    /// Mirrors [`crate::migrate::fk_effective_type`], but resolves against the
    /// passed model list rather than the ambient registry so this module stays
    /// pure. Falls back to `BigInt` for the same reason that function does — an
    /// unresolvable target is historically an `i64` PK.
    fn fk_value_type(&self, column: &Column) -> SqlType {
        if !matches!(column.ty, SqlType::ForeignKey) {
            return column.ty;
        }
        column
            .fk_target
            .as_deref()
            .and_then(|t| self.pk.get(t))
            .map(|(_, ty)| *ty)
            .unwrap_or(SqlType::BigInt)
    }
}

/// The union type name for a choices column, or `None` when the column has no
/// closed set.
///
/// Multichoice columns are excluded: they carry a *comma-separated subset* of
/// the choices in one string, so `"a" | "b"` would reject the legal value
/// `"a,b"`. They type as `string`, same as umbral-openapi refuses to emit an
/// `enum` for them.
fn enum_name(model: &ModelMeta, column: &Column) -> Option<String> {
    if column.choices.is_empty() || column.is_multichoice {
        return None;
    }
    Some(format!(
        "{}{}",
        model.name,
        umbral_casing::pascal_case_from_ident(&column.name)
    ))
}

fn base_type_with_resolver(resolver: &Resolver<'_>, model: &ModelMeta, column: &Column) -> String {
    match enum_name(model, column) {
        Some(name) => name,
        None => ts_type(resolver.fk_value_type(column)),
    }
}

/// The TypeScript type for a column's value, **without** the `| null` a nullable
/// field adds: the enum union for a `#[umbral(choices)]` column, the resolved
/// target-PK type for a foreign key, or the scalar for everything else.
///
/// Public so a generator layered on top of typegen — the `gen-client` client
/// generator in `umbral-openapi` — emits type references identical to the row
/// interfaces this module produces. A generated `filter({ status })` value and
/// the `Post.status` field must both be exactly `PostStatus`, so they share this
/// one function rather than a re-implemented SqlType→TS mapping. `all_models`
/// supplies the FK-target resolution; `owning_model` names the enum.
pub fn ts_base_type(all_models: &[ModelMeta], owning_model: &ModelMeta, column: &Column) -> String {
    base_type_with_resolver(&Resolver::new(all_models), owning_model, column)
}

fn push_field(
    out: &mut String,
    model: &ModelMeta,
    column: &Column,
    resolver: &Resolver<'_>,
    optional: bool,
) {
    let mut docs: Vec<String> = Vec::new();
    if !column.help.is_empty() {
        docs.push(column.help.clone());
    }
    if let Some(target) = column.fk_target.as_deref() {
        docs.push(
            match (resolver.model_name(target), resolver.pk_name(target)) {
                (Some(name), Some(pk)) => {
                    format!("Foreign key: the `{pk}` of a {name} (`{target}`).")
                }
                _ => format!("Foreign key into `{target}`."),
            },
        );
    }
    if matches!(
        column.ty,
        SqlType::Decimal | SqlType::BigDecimal | SqlType::DecimalN(_)
    ) {
        docs.push(
            "Arbitrary-precision decimal, carried as a string: a JSON number \
             would lose precision."
                .to_string(),
        );
    }
    if !column.example.is_empty() {
        docs.push(format!("Example: `{}`.", column.example));
    }
    push_docs(out, &docs, "  ");

    let ty = field_type(resolver, model, column, false);
    let q = if optional { "?" } else { "" };
    let _ = writeln!(out, "  {}{q}: {ty};", column.name);
}

/// The line that opens a model's interface: `export interface Post {`.
fn interface_open(model: &ModelMeta) -> String {
    format!("export interface {} {{", model.name)
}

/// A choices column's closed set as a TypeScript union: `"free" | "pro"`. The alias an
/// interface refers to (`export type PostTier = ...`) is exactly this.
fn choice_union(column: &Column) -> String {
    column
        .choices
        .iter()
        .map(|c| format!("\"{}\"", escape(c)))
        .collect::<Vec<_>>()
        .join(" | ")
}

/// The type an interface writes after a column's name: the base type (see
/// [`base_type_with_resolver`]) with `| null` for a nullable column. With `inline_choices` a
/// choices column writes its union out (`"free" | "pro"`) where an interface refers to the
/// alias (`PostTier`) declared above it.
fn field_type(
    resolver: &Resolver<'_>,
    model: &ModelMeta,
    column: &Column,
    inline_choices: bool,
) -> String {
    let base = if inline_choices && enum_name(model, column).is_some() {
        choice_union(column)
    } else {
        base_type_with_resolver(resolver, model, column)
    };
    if column.nullable {
        format!("{base} | null")
    } else {
        base
    }
}

/// The type an interface writes for a many-to-many field: the target's interface name in an
/// array, falling back to the name the relation recorded when the target is not in the
/// registry the resolver reads.
fn m2m_type(resolver: &Resolver<'_>, relation: &crate::migrate::M2MRelation) -> String {
    let target = resolver
        .model_name(&relation.target_table)
        .unwrap_or(&relation.target_name);
    format!("{target}[]")
}

/// What an interface writes after a column's name, as `umbral typegen` writes it: `string`,
/// `number | null`, `PostTier`. `all_models` resolves a foreign key's target.
///
/// Public so a screen that draws one model's interface a field at a time shows the text
/// `umbral typegen` writes and cannot drift from it: the interface is built from this same
/// function.
pub fn ts_field_type(all_models: &[ModelMeta], model: &ModelMeta, column: &Column) -> String {
    field_type(&Resolver::new(all_models), model, column, false)
}

/// [`ts_field_type`] with a choices column's union written out (`"free" | "pro"`) in place of
/// the alias an interface refers to, for a screen that has no room for the declaration above
/// the interface.
pub fn ts_field_type_inline(
    all_models: &[ModelMeta],
    model: &ModelMeta,
    column: &Column,
) -> String {
    field_type(&Resolver::new(all_models), model, column, true)
}

/// What an interface writes after a many-to-many field's name: `Tag[]`.
pub fn ts_m2m_type(all_models: &[ModelMeta], relation: &crate::migrate::M2MRelation) -> String {
    m2m_type(&Resolver::new(all_models), relation)
}

/// The line that opens `model`'s interface: `export interface Post {`. Its closing line is `}`.
pub fn ts_interface_open(model: &ModelMeta) -> String {
    interface_open(model)
}

fn push_model_docs(out: &mut String, model: &ModelMeta) {
    let mut docs = Vec::new();
    if !model.display.is_empty() && model.display != model.name {
        docs.push(model.display.clone());
    }
    docs.push(format!(
        "Table `{}`, from the `{}` plugin.",
        model.table, model.app_label
    ));
    push_docs(out, &docs, "");
}

fn push_choice_docs(out: &mut String, column: &Column) {
    // Labels only carry information when they differ from the stored values.
    if column.choice_labels.len() != column.choices.len() || column.choice_labels == column.choices
    {
        return;
    }
    let pairs: Vec<String> = column
        .choices
        .iter()
        .zip(&column.choice_labels)
        .map(|(value, label)| format!("`{value}` = {label}"))
        .collect();
    push_docs(out, &[pairs.join(", ")], "");
}

/// Write a TSDoc block, or nothing when there is nothing to say. One line stays
/// on one line; more than one becomes a `*`-prefixed block.
fn push_docs(out: &mut String, lines: &[String], indent: &str) {
    let lines: Vec<&String> = lines.iter().filter(|l| !l.is_empty()).collect();
    match lines.len() {
        0 => {}
        1 => {
            let _ = writeln!(out, "{indent}/** {} */", lines[0]);
        }
        _ => {
            let _ = writeln!(out, "{indent}/**");
            for line in lines {
                let _ = writeln!(out, "{indent} * {line}");
            }
            let _ = writeln!(out, "{indent} */");
        }
    }
}

/// Map a SQL type onto the TypeScript type of its serialised form.
///
/// Deliberately agrees with `umbral-openapi`'s `openapi_type`: the two describe
/// the same bytes, and a disagreement between the OpenAPI schema and the
/// generated types would be worse than having neither.
fn ts_type(ty: SqlType) -> String {
    match ty {
        SqlType::SmallInt
        | SqlType::Integer
        | SqlType::BigInt
        | SqlType::Real
        | SqlType::Double => "number".to_string(),
        SqlType::Boolean => "boolean".to_string(),
        // Dates and times cross the wire as RFC 3339 / ISO 8601 strings, UUIDs
        // as their hyphenated form, and Decimal as a string to keep precision
        // a JSON number would drop.
        SqlType::Text
        | SqlType::Date
        | SqlType::Time
        | SqlType::Timestamptz
        | SqlType::Timestamp
        | SqlType::Uuid
        | SqlType::Decimal
        | SqlType::BigDecimal
        | SqlType::DecimalN(_)
        | SqlType::Inet
        | SqlType::Cidr
        | SqlType::MacAddr
        | SqlType::Xml
        | SqlType::Ltree
        | SqlType::Bit
        | SqlType::FullText => "string".to_string(),
        // A JSON column holds any JSON value. `unknown` rather than `any`: the
        // consumer must narrow it before use, which is the point of generating
        // types at all.
        SqlType::Json => "unknown".to_string(),
        // umbral-rest serialises BYTEA as a JSON array of bytes, not base64.
        SqlType::Bytes => "number[]".to_string(),
        SqlType::Array(element) => format!("{}[]", ts_type(element.to_sql_type())),
        // PostGIS columns serialise as GeoJSON geometry objects over REST. A
        // structural type keeps generated clients honest without depending on a
        // `@types/geojson` import.
        SqlType::Geometry(_) | SqlType::Geography(_) => {
            "{ type: string; coordinates: unknown }".to_string()
        }
        // Unreachable through `push_field`, which resolves an FK to its target's
        // PK type first. Reached only if a caller maps a raw column type; the
        // historical default PK is `i64`.
        SqlType::ForeignKey => "number".to_string(),
    }
}

/// Escape a choice value for a TypeScript double-quoted string literal.
fn escape(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

// =========================================================================
// DTO registry (gaps3 #29 item 5).
//
// `typegen` / `gen-client` emit TypeScript from `ModelMeta` — which is perfect
// right up to the first handler that returns `Json<MemberCard>` instead of a
// model. At that point the generated client covers everything EXCEPT the shape
// you actually wrote, so you hand-write types for the lot and stop generating
// altogether. That is the cliff the live consumer fell off: three hand-shaped
// response structs and a raw `HashMap`, and `gen-client` adopted not at all.
//
// `#[derive(Dto)]` puts a plain struct into the same output. The TS types are
// computed by the MACRO, at expansion time, where the Rust type tokens are still
// visible — so this registry holds nothing but strings, and a nested DTO resolves
// to its own interface name for free.
// =========================================================================

/// One field of a registered DTO. Both types are already TypeScript.
#[derive(Debug, Clone, Copy)]
pub struct DtoField {
    /// The name as it appears in JSON (post-`#[serde(rename)]`).
    pub name: &'static str,
    /// The TypeScript type, e.g. `string`, `number[]`, `MemberCard`.
    pub ts_type: &'static str,
    /// `Option<T>` — emitted as `name?: T | null`.
    pub optional: bool,
    /// The struct's doc-comment lines, if any.
    pub docs: &'static [&'static str],
}

/// A struct registered by `#[derive(Dto)]`.
#[derive(Debug, Clone, Copy)]
pub struct DtoMeta {
    /// The Rust struct name, used verbatim as the TS interface name.
    pub name: &'static str,
    pub fields: &'static [DtoField],
    pub docs: &'static [&'static str],
}

inventory::collect!(DtoMeta);

/// Every `#[derive(Dto)]` struct linked into this binary, sorted by name.
///
/// Link-time registration (same `inventory` mechanism as `#[derive(Model)]`), so a
/// DTO is in the generated client by virtue of *existing* — there is no registry to
/// remember to add it to, which is the failure mode a registry always has.
pub fn registered_dtos() -> Vec<&'static DtoMeta> {
    let mut dtos: Vec<&'static DtoMeta> = inventory::iter::<DtoMeta>.into_iter().collect();
    dtos.sort_by_key(|d| d.name);
    dtos
}

/// Emit the TS interface for one DTO.
pub fn typescript_for_dtos(dtos: &[&DtoMeta]) -> String {
    let mut out = String::new();
    for dto in dtos {
        let dto_docs: Vec<String> = dto.docs.iter().map(|s| s.to_string()).collect();
        push_docs(&mut out, &dto_docs, "");
        out.push_str(&format!("export interface {} {{\n", dto.name));
        for f in dto.fields {
            let field_docs: Vec<String> = f.docs.iter().map(|s| s.to_string()).collect();
            push_docs(&mut out, &field_docs, "  ");
            if f.optional {
                out.push_str(&format!("  {}?: {} | null;\n", f.name, f.ts_type));
            } else {
                out.push_str(&format!("  {}: {};\n", f.name, f.ts_type));
            }
        }
        out.push_str("}\n\n");
    }
    out
}
