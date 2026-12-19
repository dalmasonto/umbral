//! Writes.
//!
//! # Why this is a separate opt-in from `expose`
//!
//! A read you got wrong leaks data. A write you got wrong *destroys* it. So exposing a model
//! for reading does not make it writable — you say so again, per model, with `mutable`.
//! Nothing is writable until you name it twice.
//!
//! # Everything goes through the ORM
//!
//! `insert_json` / `update_json` / `delete` — the same dynamic write path REST and the admin
//! use. That is not laziness; it is the only way these mutations inherit, for free:
//!
//! - **mass-assignment defence.** `#[umbral(privileged)]` columns (`is_staff`, ownership FKs)
//!   are stripped from any body that did not explicitly authorize them. A client cannot make
//!   itself an admin by adding a field to the mutation.
//! - **validators, cleaners, defaults, `auto_now`,** and the signals other plugins listen on.
//! - **the field policy.** The row echoed back after a write is a serialized response like
//!   any other, so `private` / `secret` columns do not come back in it.
//!
//! Hand-rolling SQL here would have quietly opted out of all four.

use async_graphql::ErrorExtensions;
use async_graphql::dynamic::{
    Field, FieldFuture, FieldValue, InputObject, InputValue, Object, TypeRef,
};
use serde_json::Value as Json;
use umbral::migrate::{Column, ModelMeta};
use umbral::orm::DynQuerySet;

use crate::schema::{Exposed, scalar_for, type_name};

/// Can this column be SET by a client?
///
/// Narrower than "is it visible". A column can be perfectly readable and still be none of a
/// client's business to write:
///
/// - the **primary key** is the database's to assign;
/// - `auto_now` / `auto_now_add` / `auto_user` columns are the framework's to assign — putting
///   them in the input would invite a client to backdate its own `created_at`;
/// - `#[umbral(privileged)]` columns are stripped by the ORM anyway, so offering them in the
///   input would be a *lie*: the client sets `is_staff: true`, gets no error, and nothing
///   happens. An input field that silently does nothing is worse than no input field.
pub(crate) fn is_writable(e: &Exposed, col: &Column) -> bool {
    // `private` is a READ policy, not a write one, so a private column is settable even though
    // it is absent from the output type. GraphQL models this natively: an input field need not
    // exist on the object type. A storefront takes `cost` on create and never shows it back.
    //
    // Which is why this checks write-visibility, not read-visibility: `is_visible` would remove
    // a private column from the INPUT as well, making `private` silently mean "unwritable" —
    // the confusion that produced gaps3 #75 on the REST side.
    if !is_write_visible(e, &col.name) {
        return false;
    }
    // The genuine write guards. `privileged` is the mass-assignment attribute: reach for it
    // when a column must not be settable from an untrusted body.
    !(col.primary_key
        || col.privileged
        || col.noedit
        || col.auto_now
        || col.auto_now_add
        || col.auto_user
        || col.auto_user_add)
}

/// May this column appear in an INPUT type at all?
///
/// Same as [`is_visible`] minus the `private` rule: secret / hard-denied columns
/// (`password_hash`) and explicitly `hide()`-ed ones stay out of writes, but a `private` column
/// is writable by anyone the resource lets write.
fn is_write_visible(e: &Exposed, col_name: &str) -> bool {
    if umbral::orm::is_hard_denied_field(col_name) {
        return false;
    }
    if let Some(col) = e.meta.fields.iter().find(|c| c.name == col_name) {
        if umbral::orm::is_secret_column(col) {
            return false;
        }
    }
    !e.hidden.iter().any(|h| h == col_name)
}

/// Must the client supply this on create?
///
/// NOT NULL, no default, and nothing else is going to fill it in.
fn required_on_create(col: &Column) -> bool {
    !col.nullable && col.default.is_empty()
}

/// `ProductInput` (create) and `ProductPatch` (update).
///
/// Two types, not one, because they mean different things. On create, a NOT NULL column with
/// no default is **required** — and saying so in the schema is the difference between the
/// client's tooling catching it and the database catching it. On update, every field is
/// optional: that is what a patch IS, and marking them required would force a client to
/// re-send the whole row to change one field, which is how you get lost-update bugs.
pub(crate) fn input_types(e: &Exposed) -> (InputObject, InputObject) {
    let tname = type_name(&e.meta);
    let mut create = InputObject::new(format!("{tname}Input"));
    let mut patch = InputObject::new(format!("{tname}Patch"));

    for col in &e.meta.fields {
        if !is_writable(e, col) {
            continue;
        }
        let scalar = scalar_for(col);
        create = create.field(if required_on_create(col) {
            InputValue::new(col.name.clone(), TypeRef::named_nn(scalar))
        } else {
            InputValue::new(col.name.clone(), TypeRef::named(scalar))
        });
        patch = patch.field(InputValue::new(col.name.clone(), TypeRef::named(scalar)));
    }
    (create, patch)
}

/// The GraphQL input object, as a JSON body the ORM's write path understands.
///
/// Only keys the client actually sent survive. An absent key and an explicit `null` are
/// different things on a patch — absent means "leave it alone", null means "set it to null" —
/// and collapsing them would make it impossible to ever null a column out.
fn body_from_args(
    obj: &async_graphql::dynamic::ObjectAccessor<'_>,
    e: &Exposed,
) -> async_graphql::Result<serde_json::Map<String, Json>> {
    let mut body = serde_json::Map::new();
    for col in &e.meta.fields {
        if !is_writable(e, col) {
            continue;
        }
        let Some(v) = obj.get(&col.name) else {
            continue; // absent: not part of this write at all
        };
        // No `private` check here, deliberately. `private` governs who may READ the column, not
        // who may SET it — the write guards are `privileged` / `noedit` / `secret` / `hide`,
        // all of which `is_writable` has already applied. A caller can therefore set `cost` and
        // not be able to read it back, which is the honest reading of "private": the value went
        // in, the API just will not show it to you.
        body.insert(col.name.clone(), v.as_value().clone().into_json()?);
    }
    Ok(body)
}

/// Convert an ORM mutation error into a GraphQL error.
///
/// Validation errors keep their structured `code`, `field_errors`, and
/// `non_field_errors` under `extensions` (matching REST's `WriteError` shape),
/// while raw database and internal failures are logged server-side and replaced
/// with opaque messages so schema/constraint details never leak to clients.
fn write_error_to_graphql(w: umbral::orm::WriteError) -> async_graphql::Error {
    if w.is_validation() {
        let code = w.code();
        let field_errors = w.field_errors();
        let non_field_errors = w.non_field_errors();
        let msg = if matches!(&w, umbral::orm::WriteError::Multiple { .. }) {
            "validation failed".to_string()
        } else {
            w.to_string()
        };
        async_graphql::Error::new(msg).extend_with(|_, ext| {
            ext.set("code", code);
            if let Ok(json) = serde_json::to_value(&field_errors) {
                if let Ok(val) = async_graphql::Value::from_json(json) {
                    ext.set("field_errors", val);
                }
            }
            if !non_field_errors.is_empty() {
                if let Ok(json) = serde_json::to_value(&non_field_errors) {
                    if let Ok(val) = async_graphql::Value::from_json(json) {
                        ext.set("non_field_errors", val);
                    }
                }
            }
        })
    } else if let umbral::orm::WriteError::Sqlx(e) = w {
        tracing::error!(error = %e, "umbral-graphql: mutation database error");
        async_graphql::Error::new("database error")
            .extend_with(|_, ext| ext.set("code", "database_error"))
    } else {
        tracing::error!(error = %w, "umbral-graphql: mutation write error");
        async_graphql::Error::new("internal error")
            .extend_with(|_, ext| ext.set("code", "internal_error"))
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

/// The `Mutation` root: `createProduct`, `updateProduct`, `deleteProduct` per writable model.
///
/// Returns `None` when nothing is writable — a schema advertising an empty `Mutation` type is
/// an invitation to try.
pub(crate) fn build(exposed: &[Exposed]) -> Option<(Object, Vec<InputObject>)> {
    let writable: Vec<&Exposed> = exposed.iter().filter(|e| e.writable.is_some()).collect();
    if writable.is_empty() {
        return None;
    }

    let mut mutation = Object::new("Mutation");
    let mut inputs = Vec::new();

    for e in writable {
        let tname = type_name(&e.meta);
        let snake = crate::schema::snake_name(&tname);
        let (create_in, patch_in) = input_types(e);
        inputs.push(create_in);
        inputs.push(patch_in);

        // ---- create ------------------------------------------------------
        let ec = (*e).clone();
        mutation = mutation.field(
            Field::new(
                format!("create{tname}"),
                TypeRef::named_nn(&tname),
                move |ctx| {
                    let e = ec.clone();
                    FieldFuture::new(async move {
                        crate::guard_write(&ctx, &e)?;
                        let data = ctx.args.try_get("data")?;
                        let unlocks = crate::privacy::from_ctx(&ctx);
                        let mut body = body_from_args(&data.object()?, &e)?;
                        // gaps7 #63 / GRAPHQL-4: enforce owner scope on CREATE
                        // (mirrors update/delete and REST's inject_owner_field).
                        // Anonymous callers are refused on owner-scoped models;
                        // authenticated callers get their own pk injected into
                        // the owner column so ownership can never be forged.
                        match owner_scope(&ctx, &e) {
                            OwnerScope::Unscoped => {}
                            OwnerScope::Owner { column, pk } => {
                                let pk_val = e
                                    .meta
                                    .fields
                                    .iter()
                                    .find(|c| c.name == column)
                                    .and_then(|c| {
                                        if matches!(
                                            c.ty,
                                            umbral::orm::SqlType::SmallInt
                                                | umbral::orm::SqlType::Integer
                                                | umbral::orm::SqlType::BigInt
                                        ) {
                                            pk.parse::<i64>().ok().map(|n| Json::Number(n.into()))
                                        } else {
                                            None
                                        }
                                    })
                                    .unwrap_or(Json::String(pk));
                                body.insert(column, pk_val);
                            }
                            OwnerScope::DenyAnonymous => {
                                return Err(async_graphql::Error::new("authentication required")
                                    .extend_with(|_, ext| ext.set("code", "unauthenticated")));
                            }
                        }
                        let unlocked = unlocks.for_table(&e.meta.table);
                        let refs: Vec<&str> = unlocked.iter().map(String::as_str).collect();
                        // insert_json: strips privileged columns, runs cleaners/validators,
                        // fires signals, and hands back a row that is already redacted —
                        // including the private columns this caller did not unlock.
                        let row = DynQuerySet::for_meta(&e.meta)
                            .allow_private(&refs)
                            .insert_json(&body)
                            .await
                            .map_err(write_error_to_graphql)?;
                        Ok(Some(FieldValue::owned_any(Json::Object(row))))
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
        mutation = mutation.field(
            Field::new(
                format!("update{tname}"),
                TypeRef::named(&tname),
                move |ctx| {
                    let e = eu.clone();
                    FieldFuture::new(async move {
                        crate::guard_write(&ctx, &e)?;
                        let id = ctx.args.try_get("id")?.string()?.to_string();
                        let data = ctx.args.try_get("data")?;
                        let body = body_from_args(&data.object()?, &e)?;
                        let pk = crate::loader::pk_name(&e.meta);

                        // gaps4 #9: row-level ownership scope. When set, the
                        // UPDATE also requires the row's owner column to equal
                        // the caller's pk, so a client can only edit its own
                        // rows. Anonymous + owner-scoped affects zero rows.
                        let mut qs = DynQuerySet::for_meta(&e.meta).filter_eq_string(&pk, &id);
                        match owner_scope(&ctx, &e) {
                            OwnerScope::Unscoped => {}
                            OwnerScope::Owner { column, pk } => {
                                qs = qs.filter_eq_string(&column, &pk);
                            }
                            OwnerScope::DenyAnonymous => return Ok(None),
                        }
                        let n = qs
                            .update_json(&body)
                            .await
                            .map_err(write_error_to_graphql)?;
                        if n == 0 {
                            return Ok(None);
                        }
                        // Read the row BACK rather than echoing the request body: defaults,
                        // `auto_now`, cleaners and database triggers all mean the stored row
                        // is not always the row you sent, and the client should see what is
                        // actually there.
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
                        // filter_eq_string FAILS CLOSED on a type mismatch (gaps3 #56): a
                        // non-numeric id against an integer pk yields `1=0`, never a
                        // predicate-less DELETE that empties the table.
                        let mut qs = DynQuerySet::for_meta(&e.meta).filter_eq_string(&pk, &id);
                        // gaps4 #9: scope the DELETE to the caller's own rows.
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
    /// The model isn't owner-scoped — mutate by primary key alone (the prior,
    /// table-level behaviour).
    Unscoped,
    /// Owner-scoped: also require `owner_column = <this pk>`.
    Owner { column: String, pk: String },
    /// Owner-scoped but the caller is anonymous — there is no "self" to match,
    /// so the mutation must affect zero rows. Denying (not erroring) leaks
    /// nothing about whether the target row exists.
    DenyAnonymous,
}

/// gaps4 #9: resolve the row-level mutation scope for `e` against the caller's
/// identity in `ctx`.
fn owner_scope(ctx: &async_graphql::dynamic::ResolverContext<'_>, e: &Exposed) -> OwnerScope {
    let Some(column) = e.owner_field.clone() else {
        return OwnerScope::Unscoped;
    };
    // The caller's own primary key, stringified — the same shape
    // `filter_eq_string` binds and the same `user_id` the ORM/session store use.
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
