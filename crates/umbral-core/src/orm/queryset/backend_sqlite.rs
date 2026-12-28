//! SQLite-specific helpers extracted out of the queryset module's
//! main body. These functions only exist because the SQLite +
//! Postgres `sqlx::Row` types are distinct concrete types and don't
//! share a trait we could blanket-bound over — so paired with
//! [`super::backend_pg`], not because the SQL logic differs.
//!
//! Everything here is `pub(super)` so only [`super`] (queryset/mod.rs)
//! and its other submodules can reach in.

use serde_json::Value as JsonValue;
use sqlx::Column as _;
use sqlx::Row as _;

use crate::orm::{HydrateRelated, Model};

/// True when the related PK column at `alias` is NULL — i.e. a LEFT JOIN
/// miss. Decodes the PK as **nullable** regardless of its declared
/// non-nullability: a missing row's PK comes back NULL, but SQLite affinity
/// coerces a bare non-`Option` `try_get::<i64>` from NULL to `0` (so a
/// non-nullable decode would read the miss as a present `0`). PK-agnostic
/// (works for i64 / String / Uuid PKs).
pub(super) fn joined_pk_is_null(
    row: &sqlx::sqlite::SqliteRow,
    pk_col: &crate::migrate::Column,
    alias: &str,
) -> bool {
    let mut as_nullable = pk_col.clone();
    as_nullable.nullable = true;
    crate::orm::dynamic::decode_to_json_aliased(row, &as_nullable, alias)
        .map(|v| v.is_null())
        .unwrap_or(true)
}

/// Convert a SQLite row to a `serde_json::Value::Object`. Reads every
/// column by index and maps the SQLite type to the closest JSON
/// primitive.
///
/// Type-cascade uses `Option<T>` for every decode so a NULL column
/// reliably maps to `JsonValue::Null` instead of getting silently
/// coerced to `0` / `false` / etc. The pre-#42 cascade used bare
/// `try_get::<i64>` which SQLite affinity coerces from NULL to 0 —
/// fine when the row never had nullable integer-shaped columns, but
/// wrong as soon as a nullable FK was in scope (the nested
/// `select_related` traversal hit this immediately).
pub(super) fn row_to_json(row: &sqlx::sqlite::SqliteRow) -> JsonValue {
    let mut map = serde_json::Map::new();
    for col in row.columns() {
        let name = col.name().to_string();
        let ord = col.ordinal();
        let val: JsonValue = if let Ok(opt) = row.try_get::<Option<i64>, _>(ord) {
            opt.map_or(JsonValue::Null, |v| JsonValue::Number(v.into()))
        } else if let Ok(opt) = row.try_get::<Option<f64>, _>(ord) {
            opt.map_or(JsonValue::Null, |v| serde_json::json!(v))
        } else if let Ok(opt) = row.try_get::<Option<bool>, _>(ord) {
            opt.map_or(JsonValue::Null, JsonValue::Bool)
        } else if let Ok(opt) = row.try_get::<Option<String>, _>(ord) {
            opt.map_or(JsonValue::Null, JsonValue::String)
        } else {
            JsonValue::Null
        };
        map.insert(name, val);
    }
    JsonValue::Object(map)
}

/// JOIN-path hydration. For each `join_field` in `join_fields`,
/// pulls the `<field>__<col>` aliased columns out of the row into a
/// `serde_json::Value::Object` and calls
/// `HydrateRelated::hydrate_fk` to populate `ForeignKey<U>.resolved`.
///
/// LEFT JOIN miss → the related PK column comes back NULL → skip
/// hydration (the FK stays unresolved, matching the unloaded shape).
/// Unknown fields / unregistered related models / models without a
/// PK are silently skipped — the SQL build path emitted no JOIN for
/// them either, so the columns wouldn't be in the row.
/// Precomputed metadata + column aliases for one `join_related` query, hoisted
/// out of the per-row loop so we don't clone `registered_models()`, re-parse
/// `RelPath`, or `format!` column aliases on every row.
pub(super) struct JoinPlanHop {
    pub(super) meta: &'static crate::migrate::ModelMeta,
    pub(super) pk_idx: usize,
    pub(super) pk_alias: String,
    pub(super) col_aliases: Vec<String>,
    pub(super) onward_key: Option<String>,
}

pub(super) struct JoinPlanField {
    pub(super) root_seg: String,
    /// Stored in outer-to-inner order; iteration walks `.rev()` bottom-up.
    pub(super) hops: Vec<Option<JoinPlanHop>>,
}

pub(super) struct JoinPlan {
    pub(super) fields: Vec<JoinPlanField>,
}

impl JoinPlan {
    pub(super) fn build<T: Model>(join_fields: &[String]) -> Self {
        let mut fields = Vec::with_capacity(join_fields.len());
        for field_name in join_fields {
            let Ok(path) = crate::orm::relation::RelPath::from_path::<T>(field_name) else {
                continue;
            };
            let segs: Vec<&str> = field_name.split("__").collect();
            let mut hops = Vec::with_capacity(path.hops.len());
            for (idx, hop) in path.hops.iter().enumerate() {
                let Some(meta) = crate::migrate::model_meta_ref_for_table(hop.to_table) else {
                    hops.push(None);
                    continue;
                };
                let Some(pk_idx) = meta.fields.iter().position(|c| c.primary_key) else {
                    hops.push(None);
                    continue;
                };
                let prefix = segs[..=idx].join("__");
                let pk_alias = format!("{prefix}__{}", meta.fields[pk_idx].name);
                let col_aliases = meta
                    .fields
                    .iter()
                    .map(|col| format!("{prefix}__{}", col.name))
                    .collect();
                let onward_key = segs.get(idx + 1).map(|s| (*s).to_string());
                hops.push(Some(JoinPlanHop {
                    meta,
                    pk_idx,
                    pk_alias,
                    col_aliases,
                    onward_key,
                }));
            }
            fields.push(JoinPlanField {
                root_seg: segs[0].to_string(),
                hops,
            });
        }
        Self { fields }
    }
}

pub(super) fn hydrate_joined_rels_with_plan<T: Model + HydrateRelated>(
    t: &mut T,
    row: &sqlx::sqlite::SqliteRow,
    plan: &JoinPlan,
) -> Result<(), sqlx::Error> {
    for field in &plan.fields {
        let mut deeper: Option<serde_json::Value> = None;
        let mut hop0_missing = false;
        for (idx, hop_opt) in field.hops.iter().enumerate().rev() {
            let Some(hop) = hop_opt else {
                deeper = None;
                if idx == 0 {
                    hop0_missing = true;
                }
                continue;
            };
            let pk_col = &hop.meta.fields[hop.pk_idx];
            if joined_pk_is_null(row, pk_col, &hop.pk_alias) {
                deeper = None;
                if idx == 0 {
                    hop0_missing = true;
                }
                continue;
            }
            let mut obj = serde_json::Map::with_capacity(hop.meta.fields.len());
            for (col, alias) in hop.meta.fields.iter().zip(hop.col_aliases.iter()) {
                let val = crate::orm::dynamic::decode_to_json_aliased(row, col, alias)?;
                obj.insert(col.name.clone(), val);
            }
            if let Some(child) = deeper.take()
                && let Some(ref next_seg) = hop.onward_key
            {
                obj.insert(next_seg.clone(), child);
            }
            deeper = Some(serde_json::Value::Object(obj));
        }
        if hop0_missing {
            continue;
        }
        if let Some(nested) = deeper {
            t.hydrate_fk(&field.root_seg, &nested);
        }
    }
    Ok(())
}

#[allow(dead_code)]
pub(super) fn hydrate_joined_rels<T: Model + HydrateRelated>(
    t: &mut T,
    row: &sqlx::sqlite::SqliteRow,
    join_fields: &[String],
) -> Result<(), sqlx::Error> {
    let plan = JoinPlan::build::<T>(join_fields);
    hydrate_joined_rels_with_plan(t, row, &plan)
}

/// Extract one M2M child row from a JOIN'd row. `field_name` is the
/// full join path (`"tags"` or the chained `"tags__category"`); the
/// child columns are aliased by the FIRST segment, and any onward FK
/// chain by its cumulative dotted prefix. Returns `Some(JsonValue::Object)`
/// when the child PK column is non-null (= real match) — with the
/// onward FK object nested under its field key so `tag.category`
/// hydrates — or `None` when the LEFT JOIN missed (no junction row for
/// this parent — parent still appears once with all child cols NULL).
pub(super) fn extract_m2m_child_json<T: Model>(
    row: &sqlx::sqlite::SqliteRow,
    field_name: &str,
    child_meta: &crate::migrate::ModelMeta,
) -> Result<Option<JsonValue>, sqlx::Error> {
    let segs: Vec<&str> = field_name.split("__").collect();
    let m2m_seg = segs[0];
    let Some(pk_col) = child_meta.fields.iter().find(|c| c.primary_key) else {
        return Ok(None);
    };
    let pk_alias = format!("{m2m_seg}__{}", pk_col.name);
    // PK-agnostic presence check (see hydrate_joined_rels).
    let pk_null = joined_pk_is_null(row, pk_col, &pk_alias);
    if pk_null {
        return Ok(None);
    }
    let mut obj = serde_json::Map::with_capacity(child_meta.fields.len());
    for col in &child_meta.fields {
        let alias = format!("{m2m_seg}__{}", col.name);
        let val = crate::orm::dynamic::decode_to_json_aliased(row, col, &alias)?;
        obj.insert(col.name.clone(), val);
    }
    // Onward FK chain off the child (`tags__category` -> category).
    // Build the chain bottom-up from its cumulative-prefix aliases and
    // nest it under the child's onward FK key (overriding the raw FK
    // id that was just inserted above). A NULL onward PK leaves the FK
    // as its raw id — unresolved, the LEFT-miss shape.
    // gaps6 #4: onward hops (past the M2M root) read off the same
    // `RelPath::from_path` result `apply_join_related` built the JOIN from —
    // `path.hops[0]` is the M2M hop itself, `path.hops[1..]` its onward FK
    // tail, matching the `<dotted-path>__<col>` aliases 1:1 by construction.
    if let Ok(path) = crate::orm::relation::RelPath::from_path::<T>(field_name) {
        let onward = &path.hops[1..];
        let registered = crate::migrate::registered_models();
        let mut deeper: Option<JsonValue> = None;
        for i in (0..onward.len()).rev() {
            let hop = &onward[i];
            let seg_idx = i + 1;
            let prefix = segs[..=seg_idx].join("__");
            let Some(meta) = registered.iter().find(|m| m.table == hop.to_table) else {
                deeper = None;
                continue;
            };
            let Some(hpk) = meta.fields.iter().find(|c| c.primary_key) else {
                deeper = None;
                continue;
            };
            let hpk_alias = format!("{prefix}__{}", hpk.name);
            let hpk_null = joined_pk_is_null(row, hpk, &hpk_alias);
            if hpk_null {
                deeper = None;
                continue;
            }
            let mut hobj = serde_json::Map::with_capacity(meta.fields.len());
            for col in &meta.fields {
                let alias = format!("{prefix}__{}", col.name);
                let val = crate::orm::dynamic::decode_to_json_aliased(row, col, &alias)?;
                hobj.insert(col.name.clone(), val);
            }
            if let Some(child) = deeper.take()
                && let Some(next_seg) = segs.get(seg_idx + 1)
            {
                hobj.insert((*next_seg).to_string(), child);
            }
            deeper = Some(JsonValue::Object(hobj));
        }
        if let Some(top) = deeper
            && let Some(first_onward_seg) = segs.get(1)
        {
            obj.insert((*first_onward_seg).to_string(), top);
        }
    }
    Ok(Some(JsonValue::Object(obj)))
}

/// Decode a primary-key column to JSON. SQLite stores integers,
/// text, and UUIDs as TEXT-affinity values — the typed try_get
/// paths handle the read; the json! macro takes care of the rest.
pub(super) fn pk_to_json(
    row: &sqlx::sqlite::SqliteRow,
    col_name: &str,
    ty: crate::orm::SqlType,
) -> Result<JsonValue, sqlx::Error> {
    use crate::orm::SqlType::*;
    use serde_json::json;
    Ok(match ty {
        SmallInt | Integer | BigInt | ForeignKey => json!(row.try_get::<i64, _>(col_name)?),
        Text => json!(row.try_get::<String, _>(col_name)?),
        Uuid => json!(row.try_get::<uuid::Uuid, _>(col_name)?.to_string()),
        _ => JsonValue::Null,
    })
}

/// Aggregate result decoder. COUNT always returns BIGINT, AVG always
/// returns DOUBLE (both backends agree). SUM/MAX/MIN inherit the
/// source column's type, so the decoder dispatches on the FieldSpec's
/// SqlType collected at terminal-build time.
pub(super) fn decode_agg(
    row: &sqlx::sqlite::SqliteRow,
    name: &str,
    agg: &crate::orm::Aggregate,
    source_ty: Option<crate::orm::SqlType>,
) -> Result<JsonValue, sqlx::Error> {
    use crate::orm::SqlType::*;
    use crate::orm::aggregate::AggregateKind;
    use serde_json::json;
    Ok(match agg.kind() {
        AggregateKind::Count => json!(row.try_get::<i64, _>(name)?),
        AggregateKind::Avg => row
            .try_get::<Option<f64>, _>(name)?
            .map_or(JsonValue::Null, |f| json!(f)),
        AggregateKind::Sum | AggregateKind::Max | AggregateKind::Min => match source_ty {
            Some(SmallInt | Integer | BigInt | ForeignKey) => row
                .try_get::<Option<i64>, _>(name)?
                .map_or(JsonValue::Null, |n| json!(n)),
            Some(Real | Double) => row
                .try_get::<Option<f64>, _>(name)?
                .map_or(JsonValue::Null, |f| json!(f)),
            // Default to a string read for date/time/text/uuid; SQLite
            // stores them as TEXT, so a MIN/MAX comes back stringified.
            _ => row
                .try_get::<Option<String>, _>(name)?
                .map_or(JsonValue::Null, JsonValue::String),
        },
    })
}
