//! Writes (flat + atomic nested graphs, gaps8 #25).
//!
//! # Why this is a separate opt-in from `expose`
//!
//! A read you got wrong leaks data. A write you got wrong *destroys* it. So exposing a model
//! for reading does not make it writable — you say so again, per model, with `mutable`.
//! Nothing is writable until you name it twice.
//!
//! # Everything goes through the ORM
//!
//! Flat mutations go through `insert_json` / `update_json` / `delete`; nested graph mutations
//! (1:1 single objects, 1:N child lists, M2M ID/object lists, and forward-FK `lookup_by`
//! get-or-create objects) delegate to `umbral::orm::nested::write_nested_tree_gated` and
//! `update_nested_tree_gated` on a single transaction with [`GraphqlNestedGate`].
//!
//! That guarantees GraphQL inherits, for free:
//! - **mass-assignment defence** (`#[umbral(privileged)]`, `secret`, `hide`, `noedit`)
//! - **per-child write authorization & row-level `owned_by` scope**
//! - **tree-wide Pass 1 validation** returning ALL structured per-field errors (`extensions.field_errors`)
//! - **atomic single-transaction rollback** if any nested write fails

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use async_graphql::ErrorExtensions;
use async_graphql::dynamic::{
    Field, FieldFuture, FieldValue, InputObject, InputValue, Object, ObjectAccessor, TypeRef,
};
use serde_json::{Map, Value as Json};
use umbral::migrate::{Column, ModelMeta};
use umbral::orm::nested::{
    LookupScope, NestedError, NestedWriteGate, has_object_relations, update_nested_tree_gated,
    write_nested_tree_gated,
};
use umbral::orm::{DynQuerySet, SqlType, WriteError};

use crate::schema::{Exposed, NestedConfig, scalar_for, type_name};

/// Whether the column is being written on a create or an update.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WriteMode {
    Create,
    Update,
}

/// Can this column be SET by a client?
///
/// On [`WriteMode::Create`], `noedit` columns are writable because `noedit`
/// means "set once, at creation" (gaps8 #91, #109). On [`WriteMode::Update`],
/// they are omitted so `{T}Patch` cannot change them.
pub(crate) fn is_writable(e: &Exposed, col: &Column, mode: WriteMode) -> bool {
    if !is_write_visible(e, &col.name) {
        return false;
    }
    !(col.primary_key
        || col.privileged
        || (mode == WriteMode::Update && col.noedit)
        || col.auto_now
        || col.auto_now_add
        || col.auto_user
        || col.auto_user_add)
}

/// May this column appear in an INPUT type at all?
fn is_write_visible(e: &Exposed, col_name: &str) -> bool {
    if umbral::orm::is_hard_denied_field(col_name) {
        return false;
    }
    if let Some(col) = e.meta.fields.iter().find(|c| c.name == col_name)
        && umbral::orm::is_secret_column(col)
    {
        return false;
    }
    !e.hidden.iter().any(|h| h == col_name)
}

/// Must the client supply this on create?
fn required_on_create(col: &Column) -> bool {
    !col.nullable && col.default.is_empty()
}

/// Companion nested-object input field name for a forward FK column:
/// `country` -> `country_input`, `country_id` -> `country_input`.
fn fk_nested_input_name(col_name: &str) -> String {
    let base = col_name.strip_suffix("_id").unwrap_or(col_name);
    format!("{base}_input")
}

/// True when `col` is a forward FK whose target is exposed + writable and the
/// schema has nested/lookup support active.
fn fk_supports_nested_input<'a>(
    col: &'a Column,
    by_table: &'a HashMap<String, Exposed>,
    cfg: &NestedConfig,
) -> Option<&'a Exposed> {
    if !cfg.has_nested_or_lookup() {
        return None;
    }
    let target_table = col.fk_target.as_deref()?;
    let target = by_table.get(target_table)?;
    target.writable.as_ref()?;
    Some(target)
}

/// True when the schema needs `<Type>NestedInput` types generated.
fn needs_nested_input_types(writable: &[&Exposed], cfg: &NestedConfig) -> bool {
    cfg.has_nested_or_lookup() || writable.iter().any(|e| !e.meta.m2m_relations.is_empty())
}

/// Build `<Type>Input` (create), `<Type>Patch` (update), and optionally
/// `<Type>NestedInput` (child/FK/M2M nested object) for one writable model.
fn input_types(
    e: &Exposed,
    by_table: &HashMap<String, Exposed>,
    cfg: &NestedConfig,
    emit_nested_input: bool,
) -> (InputObject, InputObject, Option<InputObject>) {
    let tname = type_name(&e.meta);
    let mut create = InputObject::new(format!("{tname}Input"));
    let mut patch = InputObject::new(format!("{tname}Patch"));
    let mut nested_in = emit_nested_input.then(|| InputObject::new(format!("{tname}NestedInput")));

    let mut used_create: HashSet<String> = HashSet::new();
    let mut used_patch: HashSet<String> = HashSet::new();
    let mut used_nested: HashSet<String> = HashSet::new();

    // Optional PK on `<Type>NestedInput` so nested child upserts inside
    // `update<Parent>` can target an existing child row by id.
    if let Some(ref mut n_obj) = nested_in {
        let pk_col = crate::loader::pk_name(&e.meta);
        *n_obj = std::mem::replace(n_obj, InputObject::new("_"))
            .field(InputValue::new(pk_col.clone(), TypeRef::named(TypeRef::ID)));
        used_nested.insert(pk_col);
    }

    for col in &e.meta.fields {
        if !is_writable(e, col, WriteMode::Create) {
            continue;
        }
        let scalar = scalar_for(col);
        let fk_target = fk_supports_nested_input(col, by_table, cfg);
        // When a forward FK also accepts `<fk>_input: TargetNestedInput`, keep
        // the scalar FK column nullable on `<Type>Input` so the client can
        // pass either the scalar ID or the nested object (Pass 1 ORM validation
        // enforces that one of the two is supplied for NOT NULL columns).
        let is_req = required_on_create(col) && fk_target.is_none();

        if used_create.insert(col.name.clone()) {
            create = create.field(if is_req {
                InputValue::new(col.name.clone(), TypeRef::named_nn(scalar))
            } else {
                InputValue::new(col.name.clone(), TypeRef::named(scalar))
            });
        }
        if is_writable(e, col, WriteMode::Update) && used_patch.insert(col.name.clone()) {
            patch = patch.field(InputValue::new(col.name.clone(), TypeRef::named(scalar)));
        }
        if let Some(ref mut n_obj) = nested_in
            && used_nested.insert(col.name.clone())
        {
            *n_obj = std::mem::replace(n_obj, InputObject::new("_"))
                .field(InputValue::new(col.name.clone(), TypeRef::named(scalar)));
        }

        // Companion forward-FK nested object input (`country_input: CountryNestedInput`).
        if let Some(target) = fk_target {
            let nested_name = fk_nested_input_name(&col.name);
            let target_nested_ty = format!("{}NestedInput", type_name(&target.meta));
            if used_create.insert(nested_name.clone()) {
                create = create.field(InputValue::new(
                    nested_name.clone(),
                    TypeRef::named(&target_nested_ty),
                ));
            }
            if used_patch.insert(nested_name.clone()) {
                patch = patch.field(InputValue::new(
                    nested_name.clone(),
                    TypeRef::named(&target_nested_ty),
                ));
            }
            if let Some(ref mut n_obj) = nested_in
                && used_nested.insert(nested_name.clone())
            {
                *n_obj = std::mem::replace(n_obj, InputObject::new("_")).field(InputValue::new(
                    nested_name,
                    TypeRef::named(&target_nested_ty),
                ));
            }
        }
    }

    // Declared reverse-FK children (`.nested(...)` / `.nested_one(...)`).
    if let Some(children) = cfg.nested.get(&e.meta.table) {
        for (field_name, child_table) in children {
            let Some(child) = by_table.get(child_table) else {
                continue;
            };
            if child.writable.is_none() {
                continue;
            }
            let child_nested_ty = format!("{}NestedInput", type_name(&child.meta));
            let is_single = cfg.is_single_nested(&e.meta.table, field_name, &child.meta);
            let field_ty = || {
                if is_single {
                    TypeRef::named(&child_nested_ty)
                } else {
                    TypeRef::named_nn_list(&child_nested_ty)
                }
            };
            if used_create.insert(field_name.clone()) {
                create = create.field(InputValue::new(field_name.clone(), field_ty()));
            }
            if used_patch.insert(field_name.clone()) {
                patch = patch.field(InputValue::new(field_name.clone(), field_ty()));
            }
            if let Some(ref mut n_obj) = nested_in
                && used_nested.insert(field_name.clone())
            {
                *n_obj = std::mem::replace(n_obj, InputObject::new("_"))
                    .field(InputValue::new(field_name.clone(), field_ty()));
            }
        }
    }

    // M2M relations: `<field>_ids: [ID!]` + `<field>: [<Target>NestedInput!]`.
    for rel in &e.meta.m2m_relations {
        if e.hidden.iter().any(|h| h == &rel.field_name) {
            continue;
        }
        let ids_field = format!("{}_ids", rel.field_name);
        if used_create.insert(ids_field.clone()) {
            create = create.field(InputValue::new(
                ids_field.clone(),
                TypeRef::named_nn_list(TypeRef::ID),
            ));
        }
        if used_patch.insert(ids_field.clone()) {
            patch = patch.field(InputValue::new(
                ids_field.clone(),
                TypeRef::named_nn_list(TypeRef::ID),
            ));
        }
        if let Some(ref mut n_obj) = nested_in
            && used_nested.insert(ids_field.clone())
        {
            *n_obj = std::mem::replace(n_obj, InputObject::new("_")).field(InputValue::new(
                ids_field,
                TypeRef::named_nn_list(TypeRef::ID),
            ));
        }

        if let Some(target) = by_table.get(&rel.target_table)
            && target.writable.is_some()
            && emit_nested_input
        {
            let target_nested_ty = format!("{}NestedInput", type_name(&target.meta));
            if used_create.insert(rel.field_name.clone()) {
                create = create.field(InputValue::new(
                    rel.field_name.clone(),
                    TypeRef::named_nn_list(&target_nested_ty),
                ));
            }
            if used_patch.insert(rel.field_name.clone()) {
                patch = patch.field(InputValue::new(
                    rel.field_name.clone(),
                    TypeRef::named_nn_list(&target_nested_ty),
                ));
            }
            if let Some(ref mut n_obj) = nested_in
                && used_nested.insert(rel.field_name.clone())
            {
                *n_obj = std::mem::replace(n_obj, InputObject::new("_")).field(InputValue::new(
                    rel.field_name.clone(),
                    TypeRef::named_nn_list(&target_nested_ty),
                ));
            }
        }
    }

    (create, patch, nested_in)
}

/// Coerce a GraphQL `ID` JSON value to the target table's PK JSON representation
/// (integer number for integer PKs, string otherwise).
fn coerce_id_for_meta(val: Json, target_meta: Option<&ModelMeta>) -> Json {
    if let Some(meta) = target_meta
        && let Some(pk) = meta.pk_column()
        && matches!(
            pk.ty,
            SqlType::SmallInt | SqlType::Integer | SqlType::BigInt
        )
        && let Json::String(ref s) = val
        && let Ok(n) = s.parse::<i64>()
    {
        return Json::Number(n.into());
    }
    val
}

/// Convert a GraphQL input object recursively into the JSON document shape
/// consumed by `DynQuerySet` and `umbral::orm::nested`.
fn body_from_input_object(
    obj: &ObjectAccessor<'_>,
    e: &Exposed,
    by_table: &HashMap<String, Exposed>,
    cfg: &NestedConfig,
    allow_pk: bool,
    mode: WriteMode,
) -> async_graphql::Result<Map<String, Json>> {
    let mut body = Map::new();

    if allow_pk {
        let pk_col = crate::loader::pk_name(&e.meta);
        if let Some(v) = obj.get(&pk_col)
            && !v.is_null()
        {
            let raw = v.as_value().clone().into_json()?;
            body.insert(pk_col, coerce_id_for_meta(raw, Some(&e.meta)));
        }
    }

    for col in &e.meta.fields {
        if !is_writable(e, col, mode) {
            continue;
        }
        if let Some(v) = obj.get(&col.name) {
            body.insert(col.name.clone(), v.as_value().clone().into_json()?);
        }
        if let Some(target) = fk_supports_nested_input(col, by_table, cfg) {
            let nested_name = fk_nested_input_name(&col.name);
            if let Some(v) = obj.get(&nested_name)
                && !v.is_null()
            {
                if body
                    .get(&col.name)
                    .is_some_and(|existing| !existing.is_null())
                {
                    return Err(async_graphql::Error::new(format!(
                        "cannot supply both `{}` and `{nested_name}`",
                        col.name
                    ))
                    .extend_with(|_, ext| ext.set("code", "bad_input")));
                }
                let child_map = body_from_input_object(
                    &v.object()?,
                    target,
                    by_table,
                    cfg,
                    false,
                    WriteMode::Create,
                )?;
                body.insert(col.name.clone(), Json::Object(child_map));
            }
        }
    }

    // Declared reverse-FK children.
    if let Some(children) = cfg.nested.get(&e.meta.table) {
        for (field_name, child_table) in children {
            let Some(child) = by_table.get(child_table) else {
                continue;
            };
            let Some(v) = obj.get(field_name) else {
                continue;
            };
            if v.is_null() {
                continue;
            }
            if cfg.is_single_nested(&e.meta.table, field_name, &child.meta) {
                let child_map = body_from_input_object(
                    &v.object()?,
                    child,
                    by_table,
                    cfg,
                    true,
                    WriteMode::Create,
                )?;
                body.insert(field_name.clone(), Json::Object(child_map));
            } else {
                let list = v.list()?;
                let mut items = Vec::with_capacity(list.len());
                for item in list.iter() {
                    let child_map = body_from_input_object(
                        &item.object()?,
                        child,
                        by_table,
                        cfg,
                        true,
                        WriteMode::Create,
                    )?;
                    items.push(Json::Object(child_map));
                }
                body.insert(field_name.clone(), Json::Array(items));
            }
        }
    }

    // M2M relations (`<field>_ids` and/or `<field>` object items).
    for rel in &e.meta.m2m_relations {
        if e.hidden.iter().any(|h| h == &rel.field_name) {
            continue;
        }
        let ids_field = format!("{}_ids", rel.field_name);
        let has_ids = obj.get(&ids_field).is_some_and(|v| !v.is_null());
        let has_objs = obj.get(&rel.field_name).is_some_and(|v| !v.is_null());
        if !has_ids && !has_objs {
            continue;
        }
        let target_exposed = by_table.get(&rel.target_table);
        let target_meta = target_exposed.map(|t| &t.meta);
        let mut combined = Vec::new();
        if let Some(v) = obj.get(&ids_field)
            && !v.is_null()
        {
            for elem in v.list()?.iter() {
                let raw = elem.as_value().clone().into_json()?;
                combined.push(coerce_id_for_meta(raw, target_meta));
            }
        }
        if let Some(v) = obj.get(&rel.field_name)
            && !v.is_null()
            && let Some(target) = target_exposed
        {
            for elem in v.list()?.iter() {
                let child_map = body_from_input_object(
                    &elem.object()?,
                    target,
                    by_table,
                    cfg,
                    false,
                    WriteMode::Create,
                )?;
                combined.push(Json::Object(child_map));
            }
        }
        body.insert(rel.field_name.clone(), Json::Array(combined));
    }

    Ok(body)
}

/// True when `body` carries at least one declared reverse-FK nested field or
/// an object-valued forward FK / M2M object item requiring the transactional
/// nested tree walker.
fn needs_nested_write(meta: &ModelMeta, body: &Map<String, Json>, cfg: &NestedConfig) -> bool {
    if has_object_relations(meta, body) {
        return true;
    }
    cfg.nested
        .get(&meta.table)
        .is_some_and(|children| children.iter().any(|(field, _)| body.contains_key(field)))
}

/// Convert an ORM mutation error into a GraphQL error preserving structured
/// `code`, `field_errors`, and `non_field_errors` extensions.
fn write_error_to_graphql(w: WriteError) -> async_graphql::Error {
    if w.is_validation() {
        let code = w.code();
        let field_errors = w.field_errors();
        let non_field_errors = w.non_field_errors();
        let msg = if matches!(&w, WriteError::Multiple { .. }) {
            "validation failed".to_string()
        } else {
            w.to_string()
        };
        async_graphql::Error::new(msg).extend_with(|_, ext| {
            ext.set("code", code);
            if let Ok(json) = serde_json::to_value(&field_errors)
                && let Ok(val) = async_graphql::Value::from_json(json)
            {
                ext.set("field_errors", val);
            }
            if !non_field_errors.is_empty()
                && let Ok(json) = serde_json::to_value(&non_field_errors)
                && let Ok(val) = async_graphql::Value::from_json(json)
            {
                ext.set("non_field_errors", val);
            }
        })
    } else if let WriteError::Sqlx(e) = w {
        tracing::error!(error = %e, "umbral-graphql: mutation database error");
        async_graphql::Error::new("database error")
            .extend_with(|_, ext| ext.set("code", "database_error"))
    } else {
        tracing::error!(error = %w, "umbral-graphql: mutation write error");
        async_graphql::Error::new("internal error")
            .extend_with(|_, ext| ext.set("code", "internal_error"))
    }
}

fn nested_error_to_graphql(err: NestedError) -> async_graphql::Error {
    match err {
        NestedError::Write(w) => write_error_to_graphql(w),
        NestedError::BadInput(msg) => {
            async_graphql::Error::new(msg).extend_with(|_, ext| ext.set("code", "bad_input"))
        }
        NestedError::NotFound(msg) => {
            async_graphql::Error::new(msg).extend_with(|_, ext| ext.set("code", "not_found"))
        }
        NestedError::MaxNodes(n) => async_graphql::Error::new(format!(
            "nested write exceeds the maximum of {n} child rows"
        ))
        .extend_with(|_, ext| ext.set("code", "max_nodes_exceeded")),
        NestedError::MaxDepth(n) => {
            async_graphql::Error::new(format!("nested write exceeds the maximum depth of {n}"))
                .extend_with(|_, ext| ext.set("code", "max_depth_exceeded"))
        }
    }
}

fn dyn_error_to_graphql(err: umbral::orm::DynError) -> async_graphql::Error {
    match err {
        umbral::orm::DynError::Write(w) => write_error_to_graphql(w),
        umbral::orm::DynError::Sqlx(e) => {
            tracing::error!(error = %e, "umbral-graphql: mutation database error");
            async_graphql::Error::new("database error")
                .extend_with(|_, ext| ext.set("code", "database_error"))
        }
    }
}

/// Error adapter so [`GraphqlNestedGate`] satisfies `NestedWriteGate::Error`.
struct GraphqlNestedError(async_graphql::Error);

impl From<NestedError> for GraphqlNestedError {
    fn from(err: NestedError) -> Self {
        Self(nested_error_to_graphql(err))
    }
}

impl From<WriteError> for GraphqlNestedError {
    fn from(err: WriteError) -> Self {
        Self(write_error_to_graphql(err))
    }
}

/// Security gate enforcing GraphQL's per-table `mutable_if`, `hide`,
/// `owned_by`, `private` redaction, and `lookup_by` rules across every node of
/// a nested GraphQL mutation (gaps8 #25).
struct GraphqlNestedGate {
    by_table: Arc<HashMap<String, Exposed>>,
    cfg: Arc<NestedConfig>,
    identity: Option<umbral::auth::Identity>,
    unlocks: Arc<crate::privacy::PrivateUnlocks>,
}

impl GraphqlNestedGate {
    fn owner_pk_json(meta: &ModelMeta, col_name: &str, pk: &str) -> Json {
        meta.fields
            .iter()
            .find(|c| c.name == col_name)
            .and_then(|c| {
                if matches!(c.ty, SqlType::SmallInt | SqlType::Integer | SqlType::BigInt) {
                    pk.parse::<i64>().ok().map(|n| Json::Number(n.into()))
                } else {
                    None
                }
            })
            .unwrap_or_else(|| Json::String(pk.to_string()))
    }
}

#[async_trait::async_trait]
impl NestedWriteGate for GraphqlNestedGate {
    type Error = GraphqlNestedError;

    fn allow_table(&self, table: &str) -> bool {
        self.by_table
            .get(table)
            .is_some_and(|e| e.writable.is_some())
    }

    fn strip_hidden(&self, table: &str, body: &mut Map<String, Json>) {
        let Some(e) = self.by_table.get(table) else {
            return;
        };
        for col in &e.meta.fields {
            if !is_writable(e, col, WriteMode::Create) && !col.primary_key {
                body.remove(&col.name);
            }
        }
    }

    fn check_create(&self, table: &str) -> Result<(), Self::Error> {
        let Some(e) = self.by_table.get(table) else {
            return Err(GraphqlNestedError(
                async_graphql::Error::new(format!("model `{table}` is not writable"))
                    .extend_with(|_, ext| ext.set("code", "forbidden")),
            ));
        };
        let Some(check) = e.writable.as_ref() else {
            return Err(GraphqlNestedError(
                async_graphql::Error::new(format!(
                    "model `{}` is not writable",
                    meta_name(&e.meta)
                ))
                .extend_with(|_, ext| ext.set("code", "forbidden")),
            ));
        };
        if check(self.identity.as_ref()) {
            Ok(())
        } else {
            Err(GraphqlNestedError(
                async_graphql::Error::new(format!(
                    "not authorized to write `{}`",
                    meta_name(&e.meta)
                ))
                .extend_with(|_, ext| ext.set("code", "forbidden")),
            ))
        }
    }

    fn check_update(&self, table: &str) -> Result<(), Self::Error> {
        self.check_create(table)
    }

    fn inject_owner(&self, table: &str, body: &mut Map<String, Json>) -> Result<(), Self::Error> {
        let Some(e) = self.by_table.get(table) else {
            return Ok(());
        };
        let Some(col) = e.owner_field.as_ref() else {
            return Ok(());
        };
        let Some(id) = self.identity.as_ref() else {
            return Err(GraphqlNestedError(
                async_graphql::Error::new("authentication required")
                    .extend_with(|_, ext| ext.set("code", "unauthenticated")),
            ));
        };
        body.insert(col.clone(), Self::owner_pk_json(&e.meta, col, &id.user_id));
        Ok(())
    }

    async fn scope_create(&self, table: &str, body: &Map<String, Json>) -> Result<(), Self::Error> {
        let Some(e) = self.by_table.get(table) else {
            return Ok(());
        };
        let Some(col) = e.owner_field.as_ref() else {
            return Ok(());
        };
        let Some(id) = self.identity.as_ref() else {
            return Err(GraphqlNestedError(
                async_graphql::Error::new("authentication required")
                    .extend_with(|_, ext| ext.set("code", "unauthenticated")),
            ));
        };
        let expected = id.user_id.as_str();
        let actual = body.get(col).map(crate::schema_id_string);
        if actual.as_deref() != Some(expected) {
            return Err(GraphqlNestedError(
                async_graphql::Error::new(format!(
                    "not authorized to write `{}` outside your scope",
                    meta_name(&e.meta)
                ))
                .extend_with(|_, ext| ext.set("code", "forbidden")),
            ));
        }
        Ok(())
    }

    fn apply_overrides(&self, table: &str, row: &mut Map<String, Json>) {
        let Some(e) = self.by_table.get(table) else {
            return;
        };
        let unlocked = self.unlocks.for_table(table);
        for col in &e.meta.fields {
            if umbral::orm::is_hard_denied_field(&col.name)
                || umbral::orm::is_secret_column(col)
                || e.hidden.iter().any(|h| h == &col.name)
                || (col.private && !unlocked.iter().any(|u| u == &col.name))
            {
                row.remove(&col.name);
            }
        }
    }

    fn lookup_keys(&self, table: &str) -> &[String] {
        self.cfg
            .lookups
            .get(table)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    async fn lookup_scope(&self, table: &str) -> LookupScope {
        let Some(e) = self.by_table.get(table) else {
            return LookupScope::DenyAll;
        };
        let Some(col) = e.owner_field.as_ref() else {
            return LookupScope::Unconstrained;
        };
        let Some(id) = self.identity.as_ref() else {
            return LookupScope::DenyAll;
        };
        match umbral::orm::typed_eq_condition(&e.meta, col, &id.user_id) {
            Some(cond) => LookupScope::Filter(cond),
            None => LookupScope::DenyAll,
        }
    }
}

/// Inject the authenticated caller's pk into `body[owner_column]` for flat or
/// root creates on owner-scoped models.
fn apply_root_owner_on_create(
    ctx: &async_graphql::dynamic::ResolverContext<'_>,
    e: &Exposed,
    body: &mut Map<String, Json>,
) -> async_graphql::Result<()> {
    match owner_scope(ctx, e) {
        OwnerScope::Unscoped => Ok(()),
        OwnerScope::Owner { column, pk } => {
            let pk_val = GraphqlNestedGate::owner_pk_json(&e.meta, &column, &pk);
            body.insert(column, pk_val);
            Ok(())
        }
        OwnerScope::DenyAnonymous => Err(async_graphql::Error::new("authentication required")
            .extend_with(|_, ext| ext.set("code", "unauthenticated"))),
    }
}

/// The `Mutation` root: `createProduct`, `updateProduct`, `deleteProduct` per writable model.
pub(crate) fn build(
    exposed: &[Exposed],
    nested_cfg: &NestedConfig,
) -> Option<(Object, Vec<InputObject>)> {
    let writable: Vec<&Exposed> = exposed.iter().filter(|e| e.writable.is_some()).collect();
    if writable.is_empty() {
        return None;
    }

    let by_table: Arc<HashMap<String, Exposed>> = Arc::new(
        exposed
            .iter()
            .map(|e| (e.meta.table.clone(), e.clone()))
            .collect(),
    );
    let cfg = Arc::new(nested_cfg.clone());
    let emit_nested = needs_nested_input_types(&writable, &cfg);

    let mut mutation = Object::new("Mutation");
    let mut inputs = Vec::new();

    for e in writable {
        let tname = type_name(&e.meta);
        let snake = crate::schema::snake_name(&tname);
        let (create_in, patch_in, nested_in) = input_types(e, &by_table, &cfg, emit_nested);
        inputs.push(create_in);
        inputs.push(patch_in);
        if let Some(n) = nested_in {
            inputs.push(n);
        }

        // ---- create ------------------------------------------------------
        let ec = (*e).clone();
        let by_table_c = by_table.clone();
        let cfg_c = cfg.clone();
        mutation = mutation.field(
            Field::new(
                format!("create{tname}"),
                TypeRef::named_nn(&tname),
                move |ctx| {
                    let e = ec.clone();
                    let by_table = by_table_c.clone();
                    let cfg = cfg_c.clone();
                    FieldFuture::new(async move {
                        crate::guard_write(&ctx, &e)?;
                        let data = ctx.args.try_get("data")?;
                        let unlocks = crate::privacy::from_ctx(&ctx);
                        let mut body = body_from_input_object(
                            &data.object()?,
                            &e,
                            &by_table,
                            &cfg,
                            false,
                            WriteMode::Create,
                        )?;
                        apply_root_owner_on_create(&ctx, &e, &mut body)?;

                        let unlocked = unlocks.for_table(&e.meta.table);
                        let refs: Vec<&str> = unlocked.iter().map(String::as_str).collect();

                        if needs_nested_write(&e.meta, &body, &cfg) {
                            let identity = ctx
                                .data_opt::<Option<umbral::auth::Identity>>()
                                .and_then(|o| o.clone());
                            let gate = GraphqlNestedGate {
                                by_table,
                                cfg: cfg.clone(),
                                identity,
                                unlocks: unlocks.clone(),
                            };
                            let mut tx = umbral::db::begin().await.map_err(|err| {
                                tracing::error!(error = %err, "umbral-graphql: failed to begin nested create tx");
                                async_graphql::Error::new("database error")
                                    .extend_with(|_, ext| ext.set("code", "database_error"))
                            })?;
                            let written = write_nested_tree_gated(
                                &gate,
                                &cfg.nested,
                                &e.meta,
                                &mut body,
                                &mut tx,
                            )
                            .await
                            .map_err(|err| err.0)?;
                            tx.commit().await.map_err(|err| {
                                tracing::error!(error = %err, "umbral-graphql: failed to commit nested create tx");
                                async_graphql::Error::new("database error")
                                    .extend_with(|_, ext| ext.set("code", "database_error"))
                            })?;
                            // Reload committed root row so M2M IDs, defaults, and private-column
                            // redaction match the exact post-commit DB state.
                            let pk_col = crate::loader::pk_name(&e.meta);
                            if let Some(pk_val) = written.get(&pk_col) {
                                let pk_str = crate::schema_id_string(pk_val);
                                if let Ok(Some(fresh)) =
                                    crate::loader::load_one_json(&e.meta, &pk_str, unlocked).await
                                {
                                    return Ok(Some(FieldValue::owned_any(Json::Object(fresh))));
                                }
                            }
                            Ok(Some(FieldValue::owned_any(Json::Object(written))))
                        } else {
                            let row = DynQuerySet::for_meta(&e.meta)
                                .allow_private(&refs)
                                .insert_json(&body)
                                .await
                                .map_err(write_error_to_graphql)?;
                            Ok(Some(FieldValue::owned_any(Json::Object(row))))
                        }
                    })
                },
            )
            .argument(InputValue::new(
                "data",
                TypeRef::named_nn(format!("{tname}Input")),
            )),
        );

        // ---- update ------------------------------------------------------
        let eu = (*e).clone();
        let by_table_u = by_table.clone();
        let cfg_u = cfg.clone();
        mutation = mutation.field(
            Field::new(
                format!("update{tname}"),
                TypeRef::named(&tname),
                move |ctx| {
                    let e = eu.clone();
                    let by_table = by_table_u.clone();
                    let cfg = cfg_u.clone();
                    FieldFuture::new(async move {
                        crate::guard_write(&ctx, &e)?;
                        let id = ctx.args.try_get("id")?.string()?.to_string();
                        let data = ctx.args.try_get("data")?;
                        let unlocks = crate::privacy::from_ctx(&ctx);
                        let mut body = body_from_input_object(
                            &data.object()?,
                            &e,
                            &by_table,
                            &cfg,
                            false,
                            WriteMode::Update,
                        )?;
                        let pk = crate::loader::pk_name(&e.meta);

                        let scope = owner_scope(&ctx, &e);
                        if matches!(scope, OwnerScope::DenyAnonymous) {
                            return Ok(None);
                        }
                        // Prevent non-privileged callers from reassigning ownership
                        // of a record they own via `update<T>`.
                        if let Some(ref owner_col) = e.owner_field {
                            let is_privileged = ctx
                                .data_opt::<Option<umbral::auth::Identity>>()
                                .and_then(|o| o.as_ref())
                                .is_some_and(|id| id.is_staff || id.is_superuser);
                            if !is_privileged {
                                body.remove(owner_col);
                                body.remove(&fk_nested_input_name(owner_col));
                            }
                        }

                        if needs_nested_write(&e.meta, &body, &cfg) {
                            // Verify the target row exists AND satisfies owner_scope
                            // before modifying any parent or nested child rows.
                            let mut check_qs =
                                DynQuerySet::for_meta(&e.meta).filter_eq_string(&pk, &id);
                            if let OwnerScope::Owner {
                                ref column,
                                pk: ref owner_pk,
                            } = scope
                            {
                                check_qs = check_qs.filter_eq_string(column, owner_pk);
                            }
                            let exists = check_qs
                                .count()
                                .await
                                .map_err(|err| {
                                    tracing::error!(error = %err, "umbral-graphql: nested update scope check error");
                                    async_graphql::Error::new("database error")
                                        .extend_with(|_, ext| ext.set("code", "database_error"))
                                })?
                                > 0;
                            if !exists {
                                return Ok(None);
                            }

                            let identity = ctx
                                .data_opt::<Option<umbral::auth::Identity>>()
                                .and_then(|o| o.clone());
                            let gate = GraphqlNestedGate {
                                by_table,
                                cfg: cfg.clone(),
                                identity,
                                unlocks: unlocks.clone(),
                            };
                            let mut tx = umbral::db::begin().await.map_err(|err| {
                                tracing::error!(error = %err, "umbral-graphql: failed to begin nested update tx");
                                async_graphql::Error::new("database error")
                                    .extend_with(|_, ext| ext.set("code", "database_error"))
                            })?;
                            update_nested_tree_gated(
                                &gate,
                                &cfg.nested,
                                &e.meta,
                                &pk,
                                &id,
                                &mut body,
                                &mut tx,
                            )
                            .await
                            .map_err(|err| err.0)?;
                            tx.commit().await.map_err(|err| {
                                tracing::error!(error = %err, "umbral-graphql: failed to commit nested update tx");
                                async_graphql::Error::new("database error")
                                    .extend_with(|_, ext| ext.set("code", "database_error"))
                            })?;

                            let unlocked = unlocks.for_table(&e.meta.table);
                            let fresh = crate::loader::load_one_json(&e.meta, &id, unlocked)
                                .await
                                .map_err(|err| {
                                    tracing::error!(error = %err, "umbral-graphql: reload after nested update failed");
                                    async_graphql::Error::new("database error")
                                })?;
                            return Ok(fresh.map(|m| FieldValue::owned_any(Json::Object(m))));
                        }

                        // Flat update path.
                        let mut qs = DynQuerySet::for_meta(&e.meta).filter_eq_string(&pk, &id);
                        if let OwnerScope::Owner { column, pk } = scope {
                            qs = qs.filter_eq_string(&column, &pk);
                        }
                        let n = qs
                            .update_json(&body)
                            .await
                            .map_err(write_error_to_graphql)?;
                        if n == 0 {
                            return Ok(None);
                        }
                        let loaders = ctx.data::<crate::loader::Loaders>()?;
                        let got = loaders.load_by_pk(&e.meta, id).await?;
                        Ok(got.map(FieldValue::owned_any))
                    })
                },
            )
            .argument(InputValue::new("id", TypeRef::named_nn(TypeRef::ID)))
            .argument(InputValue::new(
                "data",
                TypeRef::named_nn(format!("{tname}Patch")),
            )),
        );

        // ---- delete ------------------------------------------------------
        let ed = (*e).clone();
        mutation = mutation.field(
            Field::new(
                format!("delete{tname}"),
                TypeRef::named_nn(TypeRef::BOOLEAN),
                move |ctx| {
                    let e = ed.clone();
                    FieldFuture::new(async move {
                        crate::guard_write(&ctx, &e)?;
                        let id = ctx.args.try_get("id")?.string()?.to_string();
                        let pk = crate::loader::pk_name(&e.meta);
                        let mut qs = DynQuerySet::for_meta(&e.meta).filter_eq_string(&pk, &id);
                        match owner_scope(&ctx, &e) {
                            OwnerScope::Unscoped => {}
                            OwnerScope::Owner { column, pk } => {
                                qs = qs.filter_eq_string(&column, &pk);
                            }
                            OwnerScope::DenyAnonymous => {
                                return Ok(Some(async_graphql::Value::Boolean(false)));
                            }
                        }
                        let n = qs.delete().await.map_err(dyn_error_to_graphql)?;
                        Ok(Some(async_graphql::Value::Boolean(n > 0)))
                    })
                },
            )
            .argument(InputValue::new("id", TypeRef::named_nn(TypeRef::ID))),
        );

        let _ = snake;
    }

    Some((mutation, inputs))
}

/// The outcome of resolving a model's row-level ownership scope for a request.
enum OwnerScope {
    Unscoped,
    Owner { column: String, pk: String },
    DenyAnonymous,
}

/// gaps4 #9: resolve the row-level mutation scope for `e` against the caller's
/// identity in `ctx`.
fn owner_scope(ctx: &async_graphql::dynamic::ResolverContext<'_>, e: &Exposed) -> OwnerScope {
    let Some(column) = e.owner_field.clone() else {
        return OwnerScope::Unscoped;
    };
    match ctx
        .data_opt::<Option<umbral::auth::Identity>>()
        .and_then(|o| o.as_ref())
        .map(|id| id.user_id.clone())
    {
        Some(pk) => OwnerScope::Owner { column, pk },
        None => OwnerScope::DenyAnonymous,
    }
}

/// The model this mutation writes, for the error message.
pub(crate) fn meta_name(meta: &ModelMeta) -> &str {
    &meta.name
}
