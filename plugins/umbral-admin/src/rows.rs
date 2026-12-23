//! Row marshalling — turn `ModelMeta` + dynamic column lists into
//! parameterized SQL via [`umbral::orm::DynQuerySet`] and decode result
//! rows into `HashMap<String, String>` for the templates.
//!
//! Read and write helpers both route through `DynQuerySet`, which picks
//! up the ambient backend-aware pool installed by `App::build()`. No
//! helper here takes a pool argument — that was a transitional shape
//! and would panic on Postgres because `umbral::db::pool()` is the
//! SQLite-only accessor.

use std::collections::HashMap;

use umbral::migrate::{Column, ModelMeta};
use umbral::orm::DynQuerySet;

use crate::AdminError;
use crate::config::AdminConfig;

/// Apply the active-filter slice to a [`DynQuerySet`], honouring the
/// admin's three filter shapes:
///   - column eq: `?filter_status=published` → `WHERE status = ?`
///   - column in: `?filter_brand=1,2,3` → `WHERE brand IN (?, ?, ?)`
///   - M2M any: `?filter_tags=1,2,3` → `WHERE id IN (SELECT parent_id
///     FROM <junction> WHERE child_id IN (?, ?, ?))`
///
/// The comma is the URL-level multi-select separator (the FK / choice
/// / M2M dialogs all serialise their pill arrays this way). M2M
/// dispatch is keyed by `model.m2m_relations` membership so a regular
/// scalar column with the same name (impossible by derive contract, but
/// cheap to be defensive about) would still fall through to the
/// column path.
/// True when a column is safe to expose to changelist search, filtering, and
/// sorting — blocks `secret`, `private`, `masked`, and default sensitive names
/// (`password_hash`, `password`, `salt`, `secret*`) so they cannot be used as
/// a blind extraction oracle (gaps7 #9 / ADMIN-2).
pub(crate) fn is_queryable_col(col: &Column) -> bool {
    !col.secret
        && !col.private
        && col.widget.as_deref() != Some("masked")
        && !crate::config::is_sensitive_column(&col.name)
}

/// One list filter: a column and the values it may equal (any of them).
///
/// The values are a LIST, not a comma-joined string, so a value that itself
/// contains a comma (a `String` primary key such as `east,01`) can be named. Only
/// a caller that was handed a comma-joined string splits it, through
/// [`ColumnFilter::from_comma_list`]; the JSON API's `filter_<field>[]=` and an
/// action's `all_matching` filter arrays arrive as lists and are never split.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ColumnFilter {
    pub field: String,
    pub values: Vec<String>,
}

impl ColumnFilter {
    pub(crate) fn new(field: impl Into<String>, values: Vec<String>) -> Self {
        Self {
            field: field.into(),
            values,
        }
    }

    /// The comma spelling older callers send: `a,b` means "a or b". One value
    /// with no comma is kept exactly as sent, and an empty one names nothing.
    pub(crate) fn from_comma_list(field: impl Into<String>, raw: &str) -> Self {
        Self::new(field, split_comma_list(raw))
    }
}

/// The comma spelling of a value list: `a, b` is `["a", "b"]`; one value with no
/// comma is kept exactly as sent; an empty string names nothing.
pub(crate) fn split_comma_list(raw: &str) -> Vec<String> {
    if raw.contains(',') {
        raw.split(',')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect()
    } else if raw.is_empty() {
        Vec::new()
    } else {
        vec![raw.to_string()]
    }
}

/// Whether a list filter may name `field`: a many-to-many relation, or a column
/// the admin may expose. The single definition, so the list, its count and an
/// action's `all_matching` cannot disagree about what is filterable.
pub(crate) fn filterable(model: &ModelMeta, field: &str) -> bool {
    model.m2m_relations.iter().any(|r| r.field_name == field)
        || model
            .fields
            .iter()
            .find(|c| c.name == field)
            .is_some_and(is_queryable_col)
}

/// The filters in `filters` that name a field which is not [`filterable`].
pub(crate) fn unfilterable(model: &ModelMeta, filters: &[ColumnFilter]) -> Vec<String> {
    filters
        .iter()
        .filter(|f| !filterable(model, &f.field))
        .map(|f| f.field.clone())
        .collect()
}

/// The template admin's filters: each one a comma-joined string, as its URLs
/// carry them.
///
/// Unlike the JSON API's, a filter on a field that cannot be filtered on is left
/// out here, not refused: the template list only ever acts on rows the user has
/// explicitly ticked, never on "everything the filters match", so an ignored
/// filter cannot widen a destructive selection.
fn apply_active_filters<'a>(
    qs: DynQuerySet<'a>,
    model: &ModelMeta,
    active_filters: &[(String, String)],
) -> DynQuerySet<'a> {
    let filters: Vec<ColumnFilter> = active_filters
        .iter()
        .map(|(field, raw)| ColumnFilter::from_comma_list(field.clone(), raw))
        .filter(|f| filterable(model, &f.field))
        .collect();
    apply_valid_filters(qs, model, &filters)
}

/// Apply filters that are ALL [`filterable`] (the caller checked; a filter on
/// anything else would fail in SQL, never be skipped): a column equals one
/// value, or is IN several, or (a many-to-many field) is related to any of them.
fn apply_valid_filters<'a>(
    mut qs: DynQuerySet<'a>,
    model: &ModelMeta,
    filters: &[ColumnFilter],
) -> DynQuerySet<'a> {
    for ColumnFilter { field, values } in filters {
        let is_m2m = model.m2m_relations.iter().any(|r| &r.field_name == field);
        if values.is_empty() {
            continue;
        }
        if is_m2m {
            qs = qs.filter_m2m_contains_any(field, values);
        } else if values.len() > 1 {
            qs = qs.filter_in_strings(field, values);
        } else {
            // Single value — same byte-identical path as the pre-
            // multi-select implementation. Keeps any per-type
            // affinity rules in filter_eq_string intact.
            qs = qs.filter_eq_string(field, &values[0]);
        }
    }
    qs
}

/// The columns a changelist search restricts to: an explicit
/// `AdminModel::search_fields(..)` wins; else the model's own declared
/// `SEARCH_FIELDS` (gaps4 #95 — `#[umbral(search)]` markers); else an empty
/// slice, which `DynQuerySet::search` treats as "every searchable column".
/// So a model that declares its searchable columns powers the admin search
/// box with zero per-model admin wiring, still overridable per admin config.
/// Searchable columns restricted to queryable (non-secret/private/masked)
/// fields so `?search=` cannot act as a blind extraction oracle (gaps7 #9).
pub(crate) fn effective_search_fields_owned(
    cfg: Option<&AdminConfig>,
    model: &ModelMeta,
) -> Vec<String> {
    let raw: &[String] = match cfg.map(|c| c.search_fields.as_slice()) {
        Some(s) if !s.is_empty() => s,
        _ => model.search_fields.as_slice(),
    };
    let candidates: Vec<String> = if !raw.is_empty() {
        raw.iter()
            .filter(|name| {
                model
                    .fields
                    .iter()
                    .find(|c| &c.name == *name)
                    .is_some_and(is_queryable_col)
            })
            .cloned()
            .collect()
    } else {
        model
            .fields
            .iter()
            .filter(|c| is_queryable_col(c) && matches!(c.ty, umbral::orm::SqlType::Text))
            .map(|c| c.name.clone())
            .collect()
    };
    candidates
}

/// COUNT(*) for one filtered changelist query. Returns the total so
/// the Pagination footer can compute total_pages.
///
/// Backed by [`DynQuerySet`] — the search / filter clause comes from
/// the same builder the row fetch uses, so the count and the page
/// agree on what "filtered" means.
pub(crate) async fn count_rows_filtered(
    model: &ModelMeta,
    search_term: Option<&str>,
    cfg: Option<&AdminConfig>,
    active_filters: &[(String, String)],
    trash: bool,
) -> Result<usize, AdminError> {
    let mut qs = DynQuerySet::for_meta(model);
    // gaps2 #35: in the trash view, count only soft-deleted rows.
    // `only_deleted()` is a no-op on a non-soft-delete model.
    if trash {
        qs = qs.only_deleted();
    }
    if let Some(term) = search_term {
        let restrict = effective_search_fields_owned(cfg, model);
        if restrict.is_empty() {
            return Ok(0);
        }
        qs = qs.search(&restrict, term);
    }
    qs = apply_active_filters(qs, model, active_filters);
    let count = qs.count().await?;
    Ok(count as usize)
}

/// What the JSON API's list query refused to honour.
///
/// A part of a query the admin cannot honour is REFUSED, never dropped: a
/// dropped filter widens the selection, so an action run against "everything the
/// list matches" would act on every row while the screen still showed a chip for
/// the filter that was ignored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum QueryRefusal {
    /// Filters on fields that cannot be filtered on: not a column of the model,
    /// or one the admin may not expose (secret, private, masked, sensitive). The
    /// two are deliberately not told apart, so a filter cannot probe for a
    /// column that exists but is hidden.
    Filters(Vec<String>),
    /// A search on a model with no searchable column.
    NotSearchable,
}

/// The changelist query for the JSON API: the same trash, search and filter
/// rules as [`count_rows_filtered`] / [`fetch_rows_paged`], returned as a
/// builder so the caller chooses the terminal (a typed `fetch_as_json` for rows,
/// a `count` for the pager) instead of getting every cell as a string.
///
/// The security-relevant parts are the shared helpers, not copies:
/// [`effective_search_fields_owned`] restricts search to queryable columns and
/// [`unfilterable`] rejects filters on secret/private/masked ones, so neither can
/// be used as a blind extraction oracle.
///
/// An unfilterable filter, or a search on a model with nothing searchable, is a
/// [`QueryRefusal`], not an empty or a widened result.
pub(crate) fn list_queryset<'a>(
    model: &'a ModelMeta,
    search_term: Option<&str>,
    cfg: Option<&AdminConfig>,
    filters: &[ColumnFilter],
    trash: bool,
) -> Result<DynQuerySet<'a>, QueryRefusal> {
    let refused = unfilterable(model, filters);
    if !refused.is_empty() {
        return Err(QueryRefusal::Filters(refused));
    }
    let mut qs = DynQuerySet::for_meta(model);
    // `only_deleted()` is a no-op on a model that is not soft-delete.
    if trash {
        qs = qs.only_deleted();
    }
    if let Some(term) = search_term {
        let restrict = effective_search_fields_owned(cfg, model);
        if restrict.is_empty() {
            return Err(QueryRefusal::NotSearchable);
        }
        qs = qs.search(&restrict, term);
    }
    Ok(apply_valid_filters(qs, model, filters))
}

/// Fetch one page of rows for the changelist. Phase 2's paginated
/// counterpart to `fetch_rows_filtered`.
///
/// Backed by [`DynQuerySet`]. `order_clause` carries the same
/// pre-built ORDER BY string the legacy path used (single
/// `"col" ASC|DESC` or comma-joined multi-column); we parse it back
/// out into `(col, descending)` pairs and feed each to
/// `order_by_col` so the ORM owns the rendering.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn fetch_rows_paged(
    model: &ModelMeta,
    display_cols: &[String],
    order_clause: &str,
    search_term: Option<&str>,
    cfg: Option<&AdminConfig>,
    active_filters: &[(String, String)],
    limit: usize,
    offset: usize,
    trash: bool,
) -> Result<Vec<HashMap<String, String>>, AdminError> {
    let mut qs = DynQuerySet::for_meta(model).select_cols(display_cols);
    // gaps2 #35: trash view shows only soft-deleted rows.
    if trash {
        qs = qs.only_deleted();
    }
    if let Some(term) = search_term {
        let restrict = effective_search_fields_owned(cfg, model);
        if restrict.is_empty() {
            return Ok(Vec::new());
        }
        qs = qs.search(&restrict, term);
    }
    qs = apply_active_filters(qs, model, active_filters);
    for (col, desc) in parse_order_clause(order_clause) {
        if model
            .fields
            .iter()
            .find(|c| c.name == col)
            .is_some_and(is_queryable_col)
        {
            qs = qs.order_by_col(&col, desc);
        }
    }
    qs = qs.limit(limit as u64).offset(offset as u64);
    let mut rows = qs.fetch_as_strings().await?;
    apply_max_length_truncation(model, &mut rows);
    Ok(rows)
}

/// Walk every row and truncate cells whose column has a
/// `max_length > 0` hint. Appends an ellipsis (`…`) when truncation
/// happens so the user can see something was cut. UTF-8 safe: we step
/// by char count, not byte count.
fn apply_max_length_truncation(model: &ModelMeta, rows: &mut [HashMap<String, String>]) {
    for row in rows.iter_mut() {
        for col in &model.fields {
            if col.max_length == 0 {
                continue;
            }
            let limit = col.max_length as usize;
            if let Some(val) = row.get_mut(&col.name) {
                if val.chars().count() > limit {
                    let truncated: String = val.chars().take(limit).collect();
                    *val = format!("{truncated}…");
                }
            }
        }
    }
}

/// Parse the legacy `"col" ASC, "col2" DESC` ORDER BY string back into
/// `(column_name, descending)` pairs. Whitespace tolerant; segments
/// that don't parse are silently dropped.
fn parse_order_clause(clause: &str) -> Vec<(String, bool)> {
    if clause.trim().is_empty() {
        return Vec::new();
    }
    clause
        .split(',')
        .filter_map(|part| {
            let trimmed = part.trim();
            if trimmed.is_empty() {
                return None;
            }
            // Format: `"col" ASC` or `"col" DESC`.
            let (col_part, dir_part) = trimmed.rsplit_once(' ')?;
            let col = col_part.trim().trim_matches('"');
            if col.is_empty() {
                return None;
            }
            let descending = dir_part.trim().eq_ignore_ascii_case("DESC");
            Some((col.to_string(), descending))
        })
        .collect()
}

/// Fetch a single row by primary key, projected over `display_cols`.
///
/// Used by the detail / edit / sheet handlers — "one row, every column
/// the caller asks for." Goes through [`DynQuerySet`].
pub(crate) async fn fetch_rows_filtered(
    model: &ModelMeta,
    where_pk: (&str, &str),
    display_cols: &[String],
) -> Result<Vec<HashMap<String, String>>, AdminError> {
    let (col, val) = where_pk;
    let qs = DynQuerySet::for_meta(model)
        .select_cols(display_cols)
        .filter_eq_string(col, val)
        .limit(1);
    Ok(qs.fetch_as_strings().await?)
}

/// Transaction-aware INSERT of one form submission. Same password-hashing +
/// readonly enforcement, but runs the INSERT on the caller's open `tx`
/// so the parent write and its inline children commit (or roll back) as
/// one unit. Returns the new parent PK as a string.
pub(crate) async fn insert_row_in_tx(
    tx: &mut umbral::db::Transaction,
    model: &ModelMeta,
    form: &HashMap<String, String>,
    cfg: Option<&AdminConfig>,
    authorize_privileged: bool,
) -> Result<String, AdminError> {
    // gaps8 #91: the write core every admin create passes through, so a model that
    // opted out of creation (`#[umbral(admin_create = false)]`) is refused here
    // whatever route, permission or superuser flag got the request this far.
    if !model.admin_create {
        return Err(AdminError::Forbidden(NOT_CREATABLE));
    }
    let form_owned: HashMap<String, String>;
    let form = if let Some(pw_col) = cfg.and_then(|c| c.password_field.as_deref()) {
        if let Some(plaintext) = form.get(pw_col).filter(|v| !v.is_empty()) {
            let confirm_key = format!("{pw_col}_confirm");
            let confirm = form.get(&confirm_key).map(|s| s.as_str()).unwrap_or("");
            if plaintext != confirm {
                return Err(AdminError::BadInput("Passwords do not match.".to_string()));
            }
            let hash = umbral_auth::hash_password_async(plaintext)
                .await
                .map_err(|e| AdminError::BadInput(format!("password hashing failed: {e}")))?;
            let mut owned = form.clone();
            owned.insert(pw_col.to_string(), hash);
            form_owned = owned;
            &form_owned
        } else {
            form
        }
    } else {
        form
    };

    let mut skip = readonly_set(model, cfg, WriteMode::Create);
    // gaps7 #11 / ADMIN-4: the password hash above is server-produced from the
    // validated plaintext, so retain `pw_col` even though it is marked `noform`.
    if let Some(pw_col) = cfg.and_then(|c| c.password_field.as_deref()) {
        skip.retain(|c| c != pw_col);
    }
    // gaps4 #26: the ORM now returns the new row's PK in its true shape for every
    // PK type, so the old `match pk_col { non-integer => read it back out of the
    // form }` workaround is gone — an integer PK, a String PK, and a Uuid PK all
    // come back correct straight from the insert.
    let new_pk = allow_privileged_if(DynQuerySet::for_meta(model), model, authorize_privileged)
        .insert_form_in_tx(tx, form, &skip)
        .await?;
    Ok(new_pk.to_string())
}

/// Transaction-aware sibling of [`update_row`].
pub(crate) async fn update_row_in_tx(
    tx: &mut umbral::db::Transaction,
    model: &ModelMeta,
    pk: &Column,
    pk_value: &str,
    form: &HashMap<String, String>,
    cfg: Option<&AdminConfig>,
    authorize_privileged: bool,
) -> Result<(), AdminError> {
    let skip = readonly_set(model, cfg, WriteMode::Update);
    allow_privileged_if(DynQuerySet::for_meta(model), model, authorize_privileged)
        .filter_eq_string(&pk.name, pk_value)
        .update_form_in_tx(tx, form, &skip)
        .await?;
    Ok(())
}

/// Opt a `DynQuerySet` into writing the model's `#[umbral(privileged)]` columns
/// when the acting admin user is authorized (a superuser). Without this the
/// write path default-denies those columns — the mass-assignment guard (audit_2
/// H3) that stops a plain staff user from self-promoting to `is_superuser` via
/// the admin form. A superuser legitimately manages staff/superuser status, so
/// their writes authorize every privileged column on the model.
fn allow_privileged_if<'a>(
    qs: DynQuerySet<'a>,
    model: &ModelMeta,
    authorize: bool,
) -> DynQuerySet<'a> {
    if !authorize {
        return qs;
    }
    let privileged: Vec<&str> = model
        .fields
        .iter()
        .filter(|c| c.privileged)
        .map(|c| c.name.as_str())
        .collect();
    if privileged.is_empty() {
        qs
    } else {
        qs.allow_privileged(&privileged)
    }
}

/// The refusal for a create of a model that opted out of creation through the admin
/// (`#[umbral(admin_create = false)]`, gaps8 #91). One sentence, said by every place
/// that refuses, so the API, the inline rows and the write core agree.
pub(crate) const NOT_CREATABLE: &str =
    "Records of this model are created by the framework, not through the admin.";

/// Whether an admin write CREATES a record or CHANGES an existing one.
///
/// `#[umbral(noedit)]` is a value supplied once and not changed afterwards (an
/// account's `email` or `username`), so the same column is writable on a create and
/// read-only on an update. Every other read-only rule (`noform`, a configured
/// `readonly_fields`, the model's own `readonly`) holds in both modes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum WriteMode {
    Create,
    Update,
}

/// Compute the readonly set (config-supplied + sensitive-column
/// defaults) for write paths so insert / update reject the same
/// columns the form-building layer hid. `mode` decides whether `noedit` columns
/// are in it (see [`WriteMode`]).
pub(crate) fn readonly_set(
    model: &ModelMeta,
    cfg: Option<&AdminConfig>,
    mode: WriteMode,
) -> Vec<String> {
    let all_col_names: Vec<&str> = model.fields.iter().map(|c| c.name.as_str()).collect();
    let mut set: Vec<String> = if let Some(c) = cfg {
        c.effective_readonly_fields(&all_col_names)
            .into_iter()
            .map(|s| s.to_string())
            .collect()
    } else {
        all_col_names
            .iter()
            .filter(|n| crate::config::is_sensitive_column(n))
            .map(|s| s.to_string())
            .collect()
    };
    // gaps4 #95: the model can declare its own READONLY_FIELDS
    // (`#[umbral(readonly)]`), read by every plugin. Fold them into the set so
    // a column marked readonly on the model is enforced in the admin with no
    // per-model admin config. (Explicit config readonly_fields already merged
    // above; this adds the model-declared ones.)
    for col in &model.readonly_fields {
        if !set.iter().any(|s| s == col) {
            set.push(col.clone());
        }
    }
    // Model-level write guards hold regardless of admin config. The
    // form-building layer only *hides* these columns; without echoing
    // them into the write skip-set a crafted POST writes them anyway —
    // classic mass assignment (gaps: WEB-2). `noform` blocks writes
    // entirely (documented); `noedit` renders disabled in the admin with
    // the promise it "can't change through the admin", so the admin must
    // enforce that on an UPDATE. On a create it is the value the record is born
    // with (gaps8 #87: an account's NOT NULL `email` could never be set).
    // REST keeps its own per-field rules (noedit is a UX hint there by design;
    // noform is stripped in insert/update_json).
    for col in &model.fields {
        let blocked = col.noform || (col.noedit && mode == WriteMode::Update);
        if blocked && !set.iter().any(|s| s == &col.name) {
            set.push(col.name.clone());
        }
    }
    set
}

#[cfg(test)]
mod readonly_set_tests {
    use super::*;
    use umbral::orm::SqlType;

    /// Build a bare column with just the flags the readonly-set logic
    /// reads. Every other field is an inert default — the function under
    /// test only inspects `name`, `noform`, and `noedit`.
    fn col(name: &str, noform: bool, noedit: bool) -> Column {
        Column {
            name: name.into(),
            ty: SqlType::Text,
            primary_key: false,
            nullable: false,
            fk_target: None,
            noform,
            privileged: false,
            private: false,
            secret: false,
            db_constraint: true,
            noedit,
            nolink: false,
            auto_user_add: false,
            auto_user: false,
            is_string_repr: false,
            max_length: 0,
            choices: vec![],
            choice_labels: vec![],
            default: String::new(),
            is_multichoice: false,
            unique: false,
            on_delete: umbral::orm::FkAction::NoAction,
            on_update: umbral::orm::FkAction::NoAction,
            index: false,
            auto_now_add: false,
            auto_uuid: false,
            auto_now: false,
            trim: false,
            lowercase: false,
            case_insensitive: false,
            help: String::new(),
            example: String::new(),
            widget: None,
            supported_backends: Vec::new(),
            min: None,
            max: None,
            text_format: None,
            slug_from: None,
        }
    }

    fn meta(fields: Vec<Column>) -> ModelMeta {
        ModelMeta {
            view: None,
            materialized: false,
            name: "M".into(),
            table: "m".into(),
            fields,
            display: "M".into(),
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

    /// WEB-2 regression: a `noform` column must land in the admin write skip-set
    /// in BOTH modes even with no `AdminConfig`, so a crafted POST can't
    /// mass-assign a field the form layer only *hid*. `noedit` is skipped on an
    /// UPDATE (it can't change through the admin) but written on a CREATE (it is
    /// the value the record is born with, gaps8 #87). A plain editable column is
    /// never in the set.
    #[test]
    fn noform_is_always_readonly_and_noedit_only_after_create() {
        let m = meta(vec![
            col("title", false, false),   // editable
            col("locked", true, false),   // noform → hard write block
            col("username", false, true), // noedit → write once
        ]);
        let on_update = readonly_set(&m, None, WriteMode::Update);
        assert!(
            on_update.contains(&"locked".to_string()),
            "noform must be skipped on update: {on_update:?}"
        );
        assert!(
            on_update.contains(&"username".to_string()),
            "noedit must be skipped on update: {on_update:?}"
        );
        assert!(
            !on_update.contains(&"title".to_string()),
            "editable col must be writable: {on_update:?}"
        );

        let on_create = readonly_set(&m, None, WriteMode::Create);
        assert!(
            on_create.contains(&"locked".to_string()),
            "noform must be skipped on create: {on_create:?}"
        );
        assert!(
            !on_create.contains(&"username".to_string()),
            "noedit must be writable on create: {on_create:?}"
        );
        assert!(
            !on_create.contains(&"title".to_string()),
            "editable col must be writable: {on_create:?}"
        );
    }
}
