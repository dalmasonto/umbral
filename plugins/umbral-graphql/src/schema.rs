//! Build a GraphQL schema from the model registry.
//!
//! # Why this is derived from `ModelMeta` and not from the OpenAPI spec
//!
//! The obvious shortcut is to convert the OpenAPI document (which already exists) into a
//! GraphQL schema. It is cheap, and it produces something nobody wants: a flat, RPC-shaped
//! schema of `getPost` / `listPosts`. That is GraphQL in name only. Nobody adopts GraphQL
//! to make the same call with different syntax; they adopt it to ask for a **graph**:
//!
//! ```graphql
//! { post(id: 1) { title author { username } comments { body } } }
//! ```
//!
//! umbral already HAS that graph. `Column::fk_target` names the table a foreign key points
//! at; invert those edges and you have every reverse relation; `ModelMeta::m2m_relations`
//! carries the rest. The registry is a graph, and it is the same registry `typegen`,
//! `gen-client` and OpenAPI already read. So we derive from it directly.
//!
//! # How a row travels
//!
//! Every resolver passes a `serde_json::Value` row down as the parent value. A scalar
//! field reads its key out of that object. A relation field reads the FK column out of it
//! and asks the loader for the target row — batched, so a list of 100 posts costs ONE
//! query for their authors, not 100.

use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;

use async_graphql::dynamic::{
    Field, FieldFuture, FieldValue, InputValue, Object, Schema, SchemaError, TypeRef,
};
use async_graphql::{Name, Value};
use serde_json::Value as Json;
use umbral::migrate::{Column, ModelMeta};
use umbral::orm::SqlType;

use crate::loader::Loaders;

/// A caller-supplied read gate: `true` lets the query through.
pub type AccessFn = Arc<dyn Fn(Option<&umbral::auth::Identity>) -> bool + Send + Sync>;

/// A model exposed to GraphQL, plus how it may be read.
#[derive(Clone)]
pub struct Exposed {
    pub meta: ModelMeta,
    /// `None` = readable by anyone. `Some(f)` = readable only when `f(identity)` is true.
    pub access: Option<AccessFn>,
    /// Columns of this model that are omitted from the schema entirely. See
    /// [`crate::GraphqlPlugin::hide`].
    pub hidden: Vec<String>,
    /// Live updates over WebSocket/SSE. Off by default.
    pub subscribable: bool,
    /// `None` = READ-ONLY. `Some(f)` = writable when `f(identity)` is true.
    ///
    /// A separate opt-in from `access` on purpose: a read you got wrong leaks data, a write
    /// you got wrong destroys it. Exposing a model does not make it writable.
    pub writable: Option<AccessFn>,
    /// `#[umbral(private)]` columns this model can unlock, and for whom.
    /// See [`crate::GraphqlPlugin::allow_private_if`].
    pub private_unlocks: Vec<(String, AccessFn)>,
    /// gaps4 #9: the owner column for row-level mutation scope. `Some("author")`
    /// means an `update`/`delete` also filters `WHERE author = <caller's pk>`,
    /// so a client can only mutate its OWN rows even when the table is mutable.
    /// `None` = table-level (any authorized caller may mutate any row — the
    /// prior behaviour). See [`crate::GraphqlPlugin::owned_by`].
    pub owner_field: Option<String>,
}

/// Whether a column appears in the schema at all.
///
/// Two independent reasons it might not:
///
/// 1. The operator hid it (`GraphqlPlugin::hide`) — configuration.
/// 2. It is hard-denied in core (`password_hash`) — NOT configuration. No combination of
///    builder calls can re-expose it, and that is the point.
///
/// The field is omitted from the SCHEMA, not merely resolved to null: a field that exists
/// and always returns null still tells an attacker the column is there, and still shows up
/// in introspection and in GraphiQL's autocomplete. Absent is a stronger statement than
/// empty.
pub(crate) fn is_visible(e: &Exposed, col_name: &str) -> bool {
    if let Some(col) = e.meta.fields.iter().find(|c| c.name == col_name) {
        // `#[umbral(secret)]` (and every `Masked<T>`) can never be served to anyone. Absent.
        if umbral::orm::is_secret_column(col) {
            return false;
        }
        // `#[umbral(private)]` is absent UNLESS an `allow_private_if` can unlock it. With one,
        // the field is in the schema and NULLABLE — for a caller without the unlock it simply
        // does not arrive. Emitting it as non-null would turn a permission decision into a
        // schema violation at execution time.
        if col.private && !crate::privacy::is_conditional(e, col_name) {
            return false;
        }
    }
    if umbral::orm::is_hard_denied_field(col_name) {
        return false;
    }
    !e.hidden.iter().any(|h| h == col_name)
}

/// The GraphQL type name for a model. `Model::NAME` is already PascalCase.
pub(crate) fn type_name(meta: &ModelMeta) -> String {
    meta.name.clone()
}

/// Plural query field for a model: `post` -> `posts`, `category` -> `categories`.
///
/// English, not a naive `+ "s"`. The first version produced `categorys`, which is the kind
/// of thing a user sees in GraphiQL and immediately distrusts the rest of the schema over.
fn list_field_name(meta: &ModelMeta) -> String {
    plural(&meta.name)
}

/// See [`list_field_name`].
pub(crate) fn plural(model_name: &str) -> String {
    let s = snake(model_name);
    let last = s.chars().last().unwrap_or('x');
    let penult = s.chars().rev().nth(1).unwrap_or('x');

    if last == 'y' && !matches!(penult, 'a' | 'e' | 'i' | 'o' | 'u') {
        // category -> categories, but day -> days
        format!("{}ies", &s[..s.len() - 1])
    } else if s.ends_with('s')
        || s.ends_with('x')
        || s.ends_with('z')
        || s.ends_with("ch")
        || s.ends_with("sh")
    {
        // address -> addresses, box -> boxes
        format!("{s}es")
    } else {
        format!("{s}s")
    }
}

pub(crate) fn snake_name(pascal: &str) -> String {
    snake(pascal)
}

fn snake(pascal: &str) -> String {
    let mut out = String::new();
    for (i, c) in pascal.chars().enumerate() {
        if c.is_uppercase() {
            if i != 0 {
                out.push('_');
            }
            out.extend(c.to_lowercase());
        } else {
            out.push(c);
        }
    }
    out
}

/// Map a column's SQL type to a GraphQL scalar.
///
/// Dates, UUIDs and Decimal cross the wire as `String` — the same choice `typegen` makes
/// for TypeScript, so a client sees one consistent shape whichever API it talks to. A
/// `Json` column is `String` too (serialised), because GraphQL has no `Any`.
pub(crate) fn scalar_for(col: &Column) -> &'static str {
    match umbral::migrate::fk_effective_type(col) {
        SqlType::SmallInt | SqlType::Integer => TypeRef::INT,
        // GraphQL's Int is i32. A BigInt does not fit, and silently truncating someone's
        // primary key is not an option — so it goes over as a String.
        SqlType::BigInt | SqlType::ForeignKey => TypeRef::STRING,
        SqlType::Real | SqlType::Double => TypeRef::FLOAT,
        SqlType::Boolean => TypeRef::BOOLEAN,
        _ => TypeRef::STRING,
    }
}

/// Turn one JSON cell into a GraphQL value of the column's scalar type.
fn json_to_gql(col: &Column, v: &Json) -> Value {
    if v.is_null() {
        return Value::Null;
    }
    match scalar_for(col) {
        TypeRef::INT => v
            .as_i64()
            .map(|n| Value::Number(n.into()))
            .unwrap_or(Value::Null),
        TypeRef::FLOAT => v
            .as_f64()
            .and_then(async_graphql::Number::from_f64)
            .map(Value::Number)
            .unwrap_or(Value::Null),
        TypeRef::BOOLEAN => v.as_bool().map(Value::Boolean).unwrap_or(Value::Null),
        _ => match v {
            Json::String(s) => Value::String(s.clone()),
            other => Value::String(other.to_string().trim_matches('"').to_string()),
        },
    }
}

/// The parent row a resolver receives.
type Row = Json;

/// Conservative default query budgets (gaps4 #10). A public GraphQL endpoint
/// must not accept an unbounded query — one deeply-nested or wide request fans
/// out into thousands of resolver + DB calls. These are deliberately generous
/// for ordinary queries and only bite pathological ones; override per-app with
/// `GraphqlPlugin::max_depth` / `max_complexity`.
pub const DEFAULT_MAX_DEPTH: usize = 12;
pub const DEFAULT_MAX_COMPLEXITY: usize = 500;

/// Build the whole schema from the exposed models, with the default query
/// budget. Used by tests and the simple path.
pub fn build(exposed: &[Exposed]) -> Result<Schema, SchemaError> {
    build_with_limits(
        exposed,
        Some(DEFAULT_MAX_DEPTH),
        Some(DEFAULT_MAX_COMPLEXITY),
    )
}

/// Nested mutation & natural-key lookup configuration (gaps8 #25).
#[derive(Debug, Clone, Default)]
pub struct NestedConfig {
    /// Declared reverse-FK children: `parent_table -> [(field_name, child_table)]`.
    pub nested: umbral::orm::nested::NestedSpec,
    /// `(parent_table, field_name)` pairs explicitly declared as 1:1 single-object
    /// nested inputs via `.nested_one(...)`. Reverse FKs whose child FK column has
    /// `unique == true` (`OneToOneField`) are also treated as 1:1 automatically.
    pub nested_singles: HashSet<(String, String)>,
    /// Natural-key lookup columns per table for idempotent get-or-create on
    /// forward-FK nested objects and M2M object items.
    pub lookups: umbral::orm::nested::LookupSpec,
}

impl NestedConfig {
    pub fn has_nested_or_lookup(&self) -> bool {
        !self.nested.is_empty() || !self.lookups.is_empty()
    }

    /// True when `(parent_table, field_name)` targeting `child_meta` should be
    /// exposed as a single nested object (1:1) rather than a list (1:N).
    pub fn is_single_nested(
        &self,
        parent_table: &str,
        field_name: &str,
        child_meta: &ModelMeta,
    ) -> bool {
        if self
            .nested_singles
            .contains(&(parent_table.to_string(), field_name.to_string()))
        {
            return true;
        }
        let matching_fks: Vec<&Column> = child_meta
            .fields
            .iter()
            .filter(|c| c.fk_target.as_deref() == Some(parent_table))
            .collect();
        matching_fks.len() == 1 && matching_fks[0].unique
    }
}

/// Build the schema, applying the given depth / complexity budget. `None`
/// leaves that dimension uncapped — only sensible on a trusted internal
/// endpoint.
pub fn build_with_limits(
    exposed: &[Exposed],
    max_depth: Option<usize>,
    max_complexity: Option<usize>,
) -> Result<Schema, SchemaError> {
    build_with_config(exposed, max_depth, max_complexity, &NestedConfig::default())
}

/// Build the schema with full depth, complexity, and nested-mutation config.
pub fn build_with_config(
    exposed: &[Exposed],
    max_depth: Option<usize>,
    max_complexity: Option<usize>,
    nested: &NestedConfig,
) -> Result<Schema, SchemaError> {
    let by_table: BTreeMap<String, Exposed> = exposed
        .iter()
        .map(|e| (e.meta.table.clone(), e.clone()))
        .collect();

    let mut query = Object::new("Query");
    let mut objects: Vec<Object> = Vec::new();
    let mut list_multipliers: std::collections::HashMap<String, &'static str> =
        std::collections::HashMap::new();

    for e in exposed {
        let meta = e.meta.clone();
        let tname = type_name(&meta);
        let mut obj = Object::new(&tname);
        let mut emitted_fields: HashSet<String> = HashSet::new();

        // ---- scalar fields -------------------------------------------------
        for col in &meta.fields {
            if !is_visible(e, &col.name) {
                continue;
            }
            // An FK to an EXPOSED model is owned by the relation loop below: it emits the
            // object under the bare name (`author`) and the raw id under `author_id`.
            // Emitting a scalar here too would collide on the name — and async-graphql
            // panics on a duplicate field, which is how this was caught.
            //
            // An FK to an UNEXPOSED model stays a plain scalar: you still see the id, you
            // just cannot traverse into a model the operator withheld.
            if col
                .fk_target
                .as_ref()
                .is_some_and(|t| by_table.contains_key(t))
            {
                continue;
            }
            emitted_fields.insert(col.name.clone());
            let key = col.name.clone();
            let c = col.clone();
            // A conditionally-visible column is nullable whatever the database says: the
            // caller who cannot see it receives nothing, and "nothing" must be a legal value.
            let ty = if col.nullable || crate::privacy::is_conditional(e, &col.name) {
                TypeRef::named(scalar_for(col))
            } else {
                TypeRef::named_nn(scalar_for(col))
            };
            obj = obj.field(Field::new(col.name.clone(), ty, move |ctx| {
                let key = key.clone();
                let c = c.clone();
                FieldFuture::new(async move {
                    let row = ctx.parent_value.try_downcast_ref::<Row>()?;
                    Ok(Some(json_to_gql(&c, row.get(&key).unwrap_or(&Json::Null))))
                })
            }));
        }

        // ---- forward FK: `post.author` -> the AuthUser object ---------------
        //
        // The column is `author` (or `author_id`); the edge is `fk_target`. We only expose
        // the relation when the TARGET is exposed too — otherwise GraphQL would become a
        // side door into a model the operator deliberately withheld.
        for col in &meta.fields {
            let Some(target_table) = col.fk_target.as_ref() else {
                continue;
            };
            let Some(target) = by_table.get(target_table) else {
                continue;
            };
            // Hiding an FK column drops the raw id AND the object edge. Keeping the edge
            // would make `hide` decorative: `{ product { category { id } } }` hands back the
            // very id you just hid, one hop further out.
            if !is_visible(e, &col.name) {
                continue;
            }
            let target_meta = target.meta.clone();
            let target_access = target.access.clone();
            let target_type = type_name(&target_meta);
            let fk_col = col.name.clone();
            // `author_id` -> object `author`; `author` -> object `author`. Either way the
            // OBJECT gets the bare name (that is the point of GraphQL) and the raw id is
            // always available under `<name>_id` for a client that just wants the key.
            let field_name = fk_col.strip_suffix("_id").unwrap_or(&fk_col).to_string();
            let id_field = format!("{field_name}_id");
            emitted_fields.insert(id_field.clone());
            obj = obj.field(Field::new(id_field, TypeRef::named(TypeRef::STRING), {
                let fk_col = fk_col.clone();
                move |ctx| {
                    let fk_col = fk_col.clone();
                    FieldFuture::new(async move {
                        let row = ctx.parent_value.try_downcast_ref::<Row>()?;
                        Ok(Some(scalar_id(row.get(&fk_col))))
                    })
                }
            }));

            let nullable = col.nullable;
            emitted_fields.insert(field_name.clone());
            obj = obj.field(Field::new(
                field_name,
                if nullable {
                    TypeRef::named(&target_type)
                } else {
                    TypeRef::named_nn(&target_type)
                },
                move |ctx| {
                    let fk_col = fk_col.clone();
                    let target_meta = target_meta.clone();
                    let target_access = target_access.clone();
                    FieldFuture::new(async move {
                        crate::guard(&ctx, target_access.as_ref(), &target_meta)?;
                        let row = ctx.parent_value.try_downcast_ref::<Row>()?;
                        let Some(raw) = row.get(&fk_col) else {
                            return Ok(None);
                        };
                        if raw.is_null() {
                            return Ok(None);
                        }
                        let id = id_string(raw);
                        // Batched. A list of 100 posts costs ONE query for their authors.
                        let loaders = ctx.data::<Loaders>()?;
                        let got = loaders.load_by_pk(&target_meta, id).await?;
                        Ok(got.map(FieldValue::owned_any))
                    })
                },
            ));
        }

        // ---- reverse FK: `author.posts` -> [Post], `user.account` -> Account --
        //
        // Derived by INVERTING the forward edges: any exposed model with a column whose
        // fk_target is this table is a child of it (including self-referential trees like
        // Category.parent -> Category). Unique reverse FKs (OneToOneField) emit a singular
        // nullable object; non-unique reverse FKs emit a list.
        let parent_pk = meta
            .pk_column()
            .map(|c| c.name.clone())
            .unwrap_or_else(|| "id".to_string());

        for other in exposed {
            for col in &other.meta.fields {
                if col.fk_target.as_deref() != Some(meta.table.as_str()) {
                    continue;
                }
                // The child hid the FK that forms this edge, so the edge does not exist.
                // Otherwise `author.posts` would quietly reinstate a relation the operator
                // severed from the other side.
                if !is_visible(other, &col.name) {
                    continue;
                }
                let child_meta = other.meta.clone();
                let child_access = other.access.clone();
                let child_type = type_name(&child_meta);
                let fk_col = col.name.clone();
                let is_one_to_one = col.unique && other.meta.table != meta.table;
                let field = if is_one_to_one {
                    snake(&child_type)
                } else {
                    list_field_name(&child_meta)
                };
                if !emitted_fields.insert(field.clone()) {
                    continue;
                }
                if is_one_to_one {
                    let parent_pk_c = parent_pk.clone();
                    obj = obj.field(Field::new(field, TypeRef::named(&child_type), move |ctx| {
                        let child_meta = child_meta.clone();
                        let child_access = child_access.clone();
                        let fk_col = fk_col.clone();
                        let parent_pk = parent_pk_c.clone();
                        FieldFuture::new(async move {
                            crate::guard(&ctx, child_access.as_ref(), &child_meta)?;
                            let row = ctx.parent_value.try_downcast_ref::<Row>()?;
                            let pk = pk_of(row, &parent_pk);
                            let loaders = ctx.data::<Loaders>()?;
                            let rows = loaders.load_children(&child_meta, &fk_col, pk).await?;
                            Ok(rows.into_iter().next().map(FieldValue::owned_any))
                        })
                    }));
                } else {
                    let parent_pk_c = parent_pk.clone();
                    obj = obj.field(Field::new(
                        field,
                        TypeRef::named_nn_list_nn(&child_type),
                        move |ctx| {
                            let child_meta = child_meta.clone();
                            let child_access = child_access.clone();
                            let fk_col = fk_col.clone();
                            let parent_pk = parent_pk_c.clone();
                            FieldFuture::new(async move {
                                crate::guard(&ctx, child_access.as_ref(), &child_meta)?;
                                let row = ctx.parent_value.try_downcast_ref::<Row>()?;
                                let pk = pk_of(row, &parent_pk);
                                let loaders = ctx.data::<Loaders>()?;
                                let rows = loaders.load_children(&child_meta, &fk_col, pk).await?;
                                Ok(Some(FieldValue::list(
                                    rows.into_iter().map(FieldValue::owned_any),
                                )))
                            })
                        },
                    ));
                }
            }
        }

        // ---- declared `.nested(parent, field, child)` aliases ----------------
        //
        // If a developer declared `.nested("user", "profile", "account")` using a custom
        // field name that differs from the auto-derived plural/singular name above, also
        // expose that field on the output Object so mutations and queries speak the same name.
        if let Some(children) = nested.nested.get(&meta.table) {
            for (field_name, child_table) in children {
                if emitted_fields.contains(field_name) {
                    continue;
                }
                let Some(child_exposed) = by_table.get(child_table) else {
                    continue;
                };
                let matching_fks: Vec<&Column> = child_exposed
                    .meta
                    .fields
                    .iter()
                    .filter(|c| {
                        c.fk_target.as_deref() == Some(meta.table.as_str())
                            && is_visible(child_exposed, &c.name)
                    })
                    .collect();
                if matching_fks.len() != 1 {
                    continue;
                }
                let fk_col = matching_fks[0].name.clone();
                let child_meta = child_exposed.meta.clone();
                let child_access = child_exposed.access.clone();
                let child_type = type_name(&child_meta);
                let is_single = nested.is_single_nested(&meta.table, field_name, &child_meta);
                emitted_fields.insert(field_name.clone());
                let parent_pk_c = parent_pk.clone();
                if is_single {
                    obj = obj.field(Field::new(
                        field_name.clone(),
                        TypeRef::named(&child_type),
                        move |ctx| {
                            let child_meta = child_meta.clone();
                            let child_access = child_access.clone();
                            let fk_col = fk_col.clone();
                            let parent_pk = parent_pk_c.clone();
                            FieldFuture::new(async move {
                                crate::guard(&ctx, child_access.as_ref(), &child_meta)?;
                                let row = ctx.parent_value.try_downcast_ref::<Row>()?;
                                let pk = pk_of(row, &parent_pk);
                                let loaders = ctx.data::<Loaders>()?;
                                let rows = loaders.load_children(&child_meta, &fk_col, pk).await?;
                                Ok(rows.into_iter().next().map(FieldValue::owned_any))
                            })
                        },
                    ));
                } else {
                    obj = obj.field(Field::new(
                        field_name.clone(),
                        TypeRef::named_nn_list_nn(&child_type),
                        move |ctx| {
                            let child_meta = child_meta.clone();
                            let child_access = child_access.clone();
                            let fk_col = fk_col.clone();
                            let parent_pk = parent_pk_c.clone();
                            FieldFuture::new(async move {
                                crate::guard(&ctx, child_access.as_ref(), &child_meta)?;
                                let row = ctx.parent_value.try_downcast_ref::<Row>()?;
                                let pk = pk_of(row, &parent_pk);
                                let loaders = ctx.data::<Loaders>()?;
                                let rows = loaders.load_children(&child_meta, &fk_col, pk).await?;
                                Ok(Some(FieldValue::list(
                                    rows.into_iter().map(FieldValue::owned_any),
                                )))
                            })
                        },
                    ));
                }
            }
        }

        // ---- M2M relations: `blog.categories` -> [Category!]! ---------------
        //
        // Exposed only when the target table is also exposed. `DynQuerySet::fetch_as_json`
        // hydrates `row[rel.field_name]` with the target PKs in one batched query per
        // relation; this resolver loads the target rows in one DataLoader batch.
        for rel in &meta.m2m_relations {
            let Some(target) = by_table.get(&rel.target_table) else {
                continue;
            };
            if e.hidden.iter().any(|h| h == &rel.field_name) {
                continue;
            }
            if !emitted_fields.insert(rel.field_name.clone()) {
                continue;
            }
            let target_meta = target.meta.clone();
            let target_access = target.access.clone();
            let target_type = type_name(&target_meta);
            let target_pk = target_meta
                .pk_column()
                .map(|c| c.name.clone())
                .unwrap_or_else(|| "id".to_string());
            let rel_field = rel.field_name.clone();
            obj = obj.field(Field::new(
                rel.field_name.clone(),
                TypeRef::named_nn_list_nn(&target_type),
                move |ctx| {
                    let target_meta = target_meta.clone();
                    let target_access = target_access.clone();
                    let target_pk = target_pk.clone();
                    let rel_field = rel_field.clone();
                    FieldFuture::new(async move {
                        crate::guard(&ctx, target_access.as_ref(), &target_meta)?;
                        let row = ctx.parent_value.try_downcast_ref::<Row>()?;
                        let Some(Json::Array(items)) = row.get(&rel_field) else {
                            return Ok(Some(FieldValue::list(Vec::<FieldValue<'_>>::new())));
                        };
                        let mut ids = Vec::with_capacity(items.len());
                        for item in items {
                            match item {
                                Json::Object(map) => {
                                    if let Some(pk_val) = map.get(&target_pk) {
                                        ids.push(id_string(pk_val));
                                    }
                                }
                                Json::Null => {}
                                other => ids.push(id_string(other)),
                            }
                        }
                        let loaders = ctx.data::<Loaders>()?;
                        let rows = loaders.load_many_by_pk(&target_meta, ids).await?;
                        Ok(Some(FieldValue::list(
                            rows.into_iter().map(FieldValue::owned_any),
                        )))
                    })
                },
            ));
        }

        objects.push(obj);

        // Relay connection types for this model: `ProductEdge` + `ProductConnection`.
        let (edge, conn) = crate::connection::types_for(e);
        objects.push(edge);
        objects.push(conn);
        list_multipliers.insert(format!("{}Connection", plural(&meta.name)), "first");
        query = query.field(crate::connection::query_field(e));

        // ---- Query.post(id:) ------------------------------------------------
        let single_meta = meta.clone();
        let single_access = e.access.clone();
        query = query.field(
            Field::new(snake(&tname), TypeRef::named(&tname), move |ctx| {
                let m = single_meta.clone();
                let access = single_access.clone();
                FieldFuture::new(async move {
                    crate::guard(&ctx, access.as_ref(), &m)?;
                    let id = ctx.args.try_get("id")?.string()?.to_string();
                    let loaders = ctx.data::<Loaders>()?;
                    let got = loaders.load_by_pk(&m, id).await?;
                    Ok(got.map(FieldValue::owned_any))
                })
            })
            .argument(InputValue::new("id", TypeRef::named_nn(TypeRef::ID))),
        );

        // ---- Query.posts(limit:, offset:) -------------------------------------
        let list_meta = meta.clone();
        let list_access = e.access.clone();
        list_multipliers.insert(list_field_name(&meta), "limit");
        query = query.field(
            Field::new(
                list_field_name(&meta),
                TypeRef::named_nn_list_nn(&tname),
                move |ctx| {
                    let m = list_meta.clone();
                    let access = list_access.clone();
                    FieldFuture::new(async move {
                        crate::guard(&ctx, access.as_ref(), &m)?;
                        let limit = ctx
                            .args
                            .get("limit")
                            .and_then(|v| v.u64().ok())
                            .unwrap_or(crate::DEFAULT_LIMIT)
                            .min(crate::MAX_LIMIT);
                        let offset = ctx
                            .args
                            .get("offset")
                            .and_then(|v| v.u64().ok())
                            .unwrap_or(0);
                        let unlocks = crate::privacy::from_ctx(&ctx);
                        let projected =
                            projected_columns_from_selection(&m, ctx.field().selection_set(), &[]);
                        let proj_refs: Vec<&str> = projected.iter().map(String::as_str).collect();
                        let rows = crate::loader::fetch_list_projected(
                            &m,
                            limit,
                            offset,
                            unlocks.for_table(&m.table),
                            Some(&proj_refs),
                        )
                        .await?;
                        Ok(Some(FieldValue::list(
                            rows.into_iter().map(FieldValue::owned_any),
                        )))
                    })
                },
            )
            .argument(InputValue::new("limit", TypeRef::named(TypeRef::INT)))
            .argument(InputValue::new("offset", TypeRef::named(TypeRef::INT))),
        );
    }

    // The Mutation root exists only if something is actually writable. A schema that
    // advertises an empty `Mutation` type is an invitation to go looking for a way in.
    if !exposed.is_empty() {
        // Shared by every connection, so registered once — a second `PageInfo` is a schema
        // build error, not a duplicate.
        objects.push(crate::connection::page_info_type());
    }

    let mutation = crate::mutation::build(exposed, nested);
    let subscription = crate::subscription::build(exposed);
    let mut schema = Schema::build(
        "Query",
        mutation.as_ref().map(|_| "Mutation"),
        subscription.as_ref().map(|_| "Subscription"),
    );
    if let Some(sub) = subscription {
        schema = schema.register(sub);
    }
    for o in objects {
        schema = schema.register(o);
    }
    if let Some((m, inputs)) = mutation {
        for i in inputs {
            schema = schema.register(i);
        }
        schema = schema.register(m);
    }
    schema = schema.register(query);
    // gaps4 #10: apply the query budget before finishing. async-graphql rejects
    // an over-budget query at validation time, before a single resolver runs.
    if let Some(d) = max_depth {
        schema = schema.limit_depth(d);
    }
    if let Some(c) = max_complexity {
        schema = schema.limit_complexity(c);
        // gaps9 #26: async-graphql's dynamic schema builder exposes no
        // per-field `.complexity(...)` hook, so enforce list/connection
        // fan-out multipliers (`limit` / `first`) at parse time using the
        // request's actual variables.
        schema = schema.extension(ListComplexityGuard::new(c, list_multipliers));
    }
    // improvments #6: cache parsed GraphQL ExecutableDocuments by query text
    // so repeated API queries skip parsing on every request.
    schema = schema.extension(QueryParseCache::new(1024));
    schema.finish()
}

/// Enforce query complexity weighted by `limit`/`first` multipliers on root
/// list and Relay connection fields (gaps9 #26).
struct ListComplexityGuard {
    max_complexity: usize,
    multipliers: Arc<std::collections::HashMap<String, &'static str>>,
}

impl ListComplexityGuard {
    fn new(
        max_complexity: usize,
        multipliers: std::collections::HashMap<String, &'static str>,
    ) -> Self {
        Self {
            max_complexity,
            multipliers: Arc::new(multipliers),
        }
    }
}

impl async_graphql::extensions::ExtensionFactory for ListComplexityGuard {
    fn create(&self) -> Arc<dyn async_graphql::extensions::Extension> {
        Arc::new(ListComplexityGuardExt {
            max_complexity: self.max_complexity,
            multipliers: self.multipliers.clone(),
        })
    }
}

struct ListComplexityGuardExt {
    max_complexity: usize,
    multipliers: Arc<std::collections::HashMap<String, &'static str>>,
}

#[async_trait::async_trait]
impl async_graphql::extensions::Extension for ListComplexityGuardExt {
    async fn parse_query(
        &self,
        ctx: &async_graphql::extensions::ExtensionContext<'_>,
        query: &str,
        variables: &async_graphql::Variables,
        next: async_graphql::extensions::NextParseQuery<'_>,
    ) -> async_graphql::ServerResult<async_graphql::parser::types::ExecutableDocument> {
        let doc = next.run(ctx, query, variables).await?;
        let cost = weighted_doc_complexity(&doc, variables, &self.multipliers);
        if cost > self.max_complexity {
            return Err(async_graphql::ServerError::new(
                "Query is too complex.",
                None,
            ));
        }
        Ok(doc)
    }
}

fn weighted_doc_complexity(
    doc: &async_graphql::parser::types::ExecutableDocument,
    variables: &async_graphql::Variables,
    multipliers: &std::collections::HashMap<String, &'static str>,
) -> usize {
    use async_graphql::parser::types::DocumentOperations;
    let ops: Vec<&async_graphql::parser::types::OperationDefinition> = match &doc.operations {
        DocumentOperations::Single(op) => vec![&op.node],
        DocumentOperations::Multiple(map) => map.values().map(|op| &op.node).collect(),
    };
    ops.into_iter()
        .map(|op| {
            let mut visited = HashSet::new();
            weighted_selection_complexity(
                &op.selection_set.node.items,
                doc,
                variables,
                &op.variable_definitions,
                multipliers,
                true,
                &mut visited,
            )
        })
        .max()
        .unwrap_or(0)
}

fn resolve_arg_u64(
    field: &async_graphql::parser::types::Field,
    arg_name: &str,
    variables: &async_graphql::Variables,
    var_defs: &[async_graphql::Positioned<async_graphql::parser::types::VariableDefinition>],
) -> Option<u64> {
    let raw = field
        .arguments
        .iter()
        .find(|(name, _)| name.node.as_str() == arg_name)
        .map(|(_, val)| &val.node)?;
    if let Ok(resolved) = raw.clone().into_const_with(|var_name| {
        if let Some(v) = variables.get(&var_name) {
            return Ok::<_, ()>(v.clone());
        }
        if let Some(def) = var_defs.iter().find(|d| d.node.name.node == var_name)
            && let Some(default) = &def.node.default_value
        {
            return Ok(default.node.clone());
        }
        Err(())
    }) {
        match resolved {
            Value::Number(n) => n.as_u64(),
            _ => None,
        }
    } else {
        None
    }
}

fn weighted_selection_complexity(
    items: &[async_graphql::Positioned<async_graphql::parser::types::Selection>],
    doc: &async_graphql::parser::types::ExecutableDocument,
    variables: &async_graphql::Variables,
    var_defs: &[async_graphql::Positioned<async_graphql::parser::types::VariableDefinition>],
    multipliers: &std::collections::HashMap<String, &'static str>,
    is_root: bool,
    visited_fragments: &mut HashSet<String>,
) -> usize {
    use async_graphql::parser::types::Selection;
    let mut total: usize = 0;
    for item in items {
        match &item.node {
            Selection::Field(field) => {
                let child = weighted_selection_complexity(
                    &field.node.selection_set.node.items,
                    doc,
                    variables,
                    var_defs,
                    multipliers,
                    false,
                    visited_fragments,
                );
                let field_cost = 1usize.saturating_add(child);
                if is_root && let Some(arg_name) = multipliers.get(field.node.name.node.as_str()) {
                    let mult = resolve_arg_u64(&field.node, arg_name, variables, var_defs)
                        .unwrap_or(crate::DEFAULT_LIMIT)
                        .clamp(1, crate::MAX_LIMIT) as usize;
                    total = total.saturating_add(mult.saturating_mul(field_cost));
                } else {
                    total = total.saturating_add(field_cost);
                }
            }
            Selection::InlineFragment(frag) => {
                let cost = weighted_selection_complexity(
                    &frag.node.selection_set.node.items,
                    doc,
                    variables,
                    var_defs,
                    multipliers,
                    is_root,
                    visited_fragments,
                );
                total = total.saturating_add(cost);
            }
            Selection::FragmentSpread(spread) => {
                let name = spread.node.fragment_name.node.as_str();
                if visited_fragments.insert(name.to_string()) {
                    if let Some(frag) = doc.fragments.get(name) {
                        let cost = weighted_selection_complexity(
                            &frag.node.selection_set.node.items,
                            doc,
                            variables,
                            var_defs,
                            multipliers,
                            is_root,
                            visited_fragments,
                        );
                        total = total.saturating_add(cost);
                    }
                    visited_fragments.remove(name);
                }
            }
        }
    }
    total
}

/// Number of parsed-document cache hits across GraphQL requests (improvments #6;
/// used by tests and diagnostics).
#[doc(hidden)]
pub static QUERY_PARSE_CACHE_HITS: std::sync::atomic::AtomicUsize =
    std::sync::atomic::AtomicUsize::new(0);

/// Bounded in-memory parsed-AST cache (`hash -> (query, ExecutableDocument)`)
/// installed as an `async_graphql` extension on every built schema (improvments #6).
struct QueryParseCache {
    max_entries: usize,
    cache: Arc<
        std::sync::Mutex<
            std::collections::HashMap<
                u64,
                (String, async_graphql::parser::types::ExecutableDocument),
            >,
        >,
    >,
}

impl QueryParseCache {
    fn new(max_entries: usize) -> Self {
        Self {
            max_entries: max_entries.max(16),
            cache: Arc::new(std::sync::Mutex::new(std::collections::HashMap::new())),
        }
    }
}

impl async_graphql::extensions::ExtensionFactory for QueryParseCache {
    fn create(&self) -> Arc<dyn async_graphql::extensions::Extension> {
        Arc::new(QueryParseCacheExt {
            max_entries: self.max_entries,
            cache: self.cache.clone(),
        })
    }
}

struct QueryParseCacheExt {
    max_entries: usize,
    cache: Arc<
        std::sync::Mutex<
            std::collections::HashMap<
                u64,
                (String, async_graphql::parser::types::ExecutableDocument),
            >,
        >,
    >,
}

#[async_trait::async_trait]
impl async_graphql::extensions::Extension for QueryParseCacheExt {
    async fn parse_query(
        &self,
        ctx: &async_graphql::extensions::ExtensionContext<'_>,
        query: &str,
        variables: &async_graphql::Variables,
        next: async_graphql::extensions::NextParseQuery<'_>,
    ) -> async_graphql::ServerResult<async_graphql::parser::types::ExecutableDocument> {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        query.hash(&mut h);
        let key = h.finish();

        if let Ok(guard) = self.cache.lock()
            && let Some((cached_query, doc)) = guard.get(&key)
            && cached_query == query
        {
            QUERY_PARSE_CACHE_HITS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            return Ok(doc.clone());
        }

        let doc = next.run(ctx, query, variables).await?;
        if let Ok(mut guard) = self.cache.lock() {
            if guard.len() >= self.max_entries {
                let excess = guard.len() / 8 + 1;
                let victims: Vec<u64> = guard.keys().take(excess).copied().collect();
                for k in victims {
                    guard.remove(&k);
                }
            }
            guard.insert(key, (query.to_string(), doc.clone()));
        }
        Ok(doc)
    }
}

/// Derive the minimal SQL column set needed from `meta` to satisfy a GraphQL
/// `selection_set` (improvments #6). Always retains the model's primary key
/// plus `extra_required` (e.g. cursor sort column) and maps both direct scalar
/// fields and forward-FK relation fields (`author` / `author_id`) back to
/// their underlying SQL column names.
pub(crate) fn projected_columns_from_selection<'a>(
    meta: &ModelMeta,
    selection: impl Iterator<Item = async_graphql::SelectionField<'a>>,
    extra_required: &[&str],
) -> Vec<String> {
    let mut wanted: Vec<String> = Vec::new();
    let mut push_unique = |col: &str| {
        if !wanted.iter().any(|c| c == col) {
            wanted.push(col.to_string());
        }
    };

    if let Some(pk) = meta.pk_column() {
        push_unique(&pk.name);
    }
    for req in extra_required {
        if meta.fields.iter().any(|c| c.name == *req) {
            push_unique(req);
        }
    }

    for field in selection {
        let name = field.name();
        if name.starts_with("__") {
            continue;
        }
        if let Some(col) = meta.fields.iter().find(|c| c.name == name) {
            push_unique(&col.name);
            continue;
        }
        // Forward-FK object field (`author` for `author_id` or `author`) or
        // `<base>_id` raw-id field -> select the underlying FK column.
        for col in &meta.fields {
            if col.fk_target.is_some() {
                let base = col.name.strip_suffix("_id").unwrap_or(&col.name);
                if name == base || name.strip_suffix("_id") == Some(base) {
                    push_unique(&col.name);
                }
            }
        }
    }

    wanted
}

fn pk_of(row: &Json, pk: &str) -> String {
    id_string(row.get(pk).unwrap_or(&Json::Null))
}

/// A primary key as a string, whatever its JSON shape.
///
/// The ORM lifted the i64 PK assumption (gaps3 #59); GraphQL must not put it back. An id
/// is a `String` on the wire for exactly that reason: an i64 does not fit GraphQL's Int,
/// and a Uuid or String key was never an integer to begin with.
pub(crate) fn id_string(v: &Json) -> String {
    match v {
        Json::String(s) => s.clone(),
        Json::Number(n) => n.to_string(),
        other => other.to_string(),
    }
}

fn scalar_id(v: Option<&Json>) -> Value {
    match v {
        Some(j) if !j.is_null() => Value::String(id_string(j)),
        _ => Value::Null,
    }
}

/// Silence an unused import in some cfgs.
#[allow(dead_code)]
fn _name(n: &str) -> Name {
    Name::new(n)
}
