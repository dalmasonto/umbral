//! `GET <admin base>/api/audit` and `GET <admin base>/api/audit/{id}` — the
//! change history the framework records for `#[umbral(audited)]` models
//! (`umbral_audit`), as JSON.
//!
//! The list answers "who changed what, when": one row per event with its actor,
//! model and record as link targets, and the NAMES of the fields that changed.
//! The detail adds the field-by-field before and after. Every table reference
//! carries a `target` saying which screen it opens (see
//! [`catalog::target_of`](super::catalog::target_of)).
//!
//! What a viewer may read is decided on the server:
//!
//! - they need `view` on the audit model itself, and
//! - they only ever see events for models they may view (absent, not hidden).
//!
//! What a field's recorded values may show is decided from the model's CURRENT
//! definition, never from what was stored (see [`withheld`]). A secret, private,
//! `audit = "redact"` or `audit = "skip"` column is reported as changed with no
//! values, whatever the stored row says, so history written before the
//! framework redacted secrets cannot put a value on the wire. The decision
//! fails closed: a field the current model no longer has, or a model that no
//! longer exists, is withheld too.
//!
//! An app that audits no model has no `umbral_audit` table at all; that is a
//! normal state (`enabled: false`), not an error.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use axum::Router;
use axum::extract::{Path, Query, State};
use axum::routing::get;
use serde_json::{Map, Value, json};
use umbral::migrate::ModelMeta;
use umbral::orm::audit::AUDIT_TABLE;
use umbral::orm::{DynQuerySet, Model, SearchMatch, typed_timestamp_window};
use umbral::routes::RouteSpec;
use umbral::web::{HeaderMap, Json};

use super::catalog::{add_target_note, target_of};
use super::error::ApiError;
use super::window::{Window, parse_window};
use super::{gate, labels};
use crate::AdminState;
use crate::discovery::{discover_models, find_model, pk_column};
use crate::pagination::Pagination;
use crate::permcheck::{AdminPerms, can_read_audit_log, viewable_tables, viewer_codenames};
use crate::rows::effective_search_fields_owned;

const DEFAULT_PAGE_SIZE: usize = 25;
const MAX_PAGE_SIZE: usize = 200;

/// Mount the audit endpoints under `<base>/api/`.
pub(crate) fn mount(router: Router<AdminState>, base: &str) -> Router<AdminState> {
    router
        .route(&format!("{base}/api/audit"), get(list))
        .route(&format!("{base}/api/audit/{{id}}"), get(detail))
}

/// This module's routes for the dev-mode route list (the companion of [`mount`]).
pub(crate) fn route_specs(base: &str) -> Vec<RouteSpec> {
    let at = |suffix: &str| format!("{base}/api{suffix}");
    vec![
        RouteSpec::new(at("/audit"), vec!["GET"]),
        RouteSpec::new(at("/audit/{id}"), vec!["GET"]),
    ]
}

/// Who is asking and what of the audit trail they may read.
struct Reader {
    codenames: Option<HashSet<String>>,
    /// The audit table's own metadata, as registered.
    audit: ModelMeta,
    /// The tables whose history the viewer may read; `None` means every table
    /// (no permissions plugin installed, or a superuser).
    visible: Option<HashSet<String>>,
}

impl Reader {
    fn may_read(&self, table: &str) -> bool {
        self.visible.as_ref().is_none_or(|v| v.contains(table))
    }
}

/// Authenticate and decide what the viewer may read. `Ok(None)` means the app
/// audits nothing, so there is no audit table to read.
///
/// Errors, in order: 401/403 from the staff gate, then 403 when the viewer
/// lacks `view` on the audit model.
async fn authorize(headers: &HeaderMap) -> Result<Option<Reader>, ApiError> {
    let user = gate::staff(headers).await?;
    // The audit table is read from the full registry, not through `find_model`:
    // the generic model screens do not serve it, but this endpoint is the one
    // sanctioned reader, and it must not depend on how they decide that.
    let Some((_, audit)) = discover_models()
        .into_iter()
        .find(|(_, meta)| meta.table == AUDIT_TABLE)
    else {
        return Ok(None);
    };
    let codenames = viewer_codenames(&user).await;
    // The one definition of "may open the audit log", shared with
    // `bootstrap.capabilities.audit_log`, so the flag a client draws the screen
    // by and this check cannot disagree.
    if !can_read_audit_log(codenames.as_ref()) {
        return Err(ApiError::Forbidden(
            "You do not have permission to view the audit trail.",
        ));
    }
    // The one definition of which tables this viewer may see into, shared with the
    // dashboard's audit widgets so a count there never includes an event this
    // endpoint would refuse to list.
    let visible = viewable_tables(codenames.as_ref());
    Ok(Some(Reader {
        codenames,
        audit,
        visible,
    }))
}

/// The answer for an app that audits nothing.
fn disabled() -> Value {
    json!({
        "enabled": false,
        "rows": [],
        "page": Pagination::new(0, 1, DEFAULT_PAGE_SIZE),
    })
}

fn internal(what: &str, e: impl std::fmt::Display) -> ApiError {
    tracing::error!(error = %e, "umbral-admin: api audit: {what} failed");
    ApiError::Internal
}

/// `page` and `page_size` from the query string; `page_size` is clamped.
fn paging(params: &HashMap<String, String>) -> (usize, usize) {
    let page = params
        .get("page")
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(1);
    let size = params
        .get("page_size")
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(DEFAULT_PAGE_SIZE)
        .clamp(1, MAX_PAGE_SIZE);
    (page, size)
}

/// `no_actor` from the query string: `true` asks for only the events nobody was
/// signed in for (a job, the CLI, a script), `false` or an empty value is no
/// restriction. Anything else is refused, not guessed. It contradicts `actor`
/// (one user's events versus no user's), so asking for both is a problem with
/// BOTH parameters.
fn parse_no_actor(
    params: &HashMap<String, String>,
    problems: &mut BTreeMap<String, Vec<String>>,
) -> bool {
    let Some(raw) = params.get("no_actor").filter(|v| !v.is_empty()) else {
        return false;
    };
    match raw.as_str() {
        "true" => {
            if params.get("actor").is_some_and(|v| !v.is_empty()) {
                problems
                    .entry("no_actor".to_string())
                    .or_default()
                    .push("`no_actor` cannot be combined with `actor`.".to_string());
                problems
                    .entry("actor".to_string())
                    .or_default()
                    .push("`actor` cannot be combined with `no_actor`.".to_string());
            }
            true
        }
        "false" => false,
        _ => {
            problems
                .entry("no_actor".to_string())
                .or_default()
                .push("Use `true` to list only events with no user.".to_string());
            false
        }
    }
}

/// What a request's filters ask for beyond the plain exact matches.
#[derive(Debug, Default, PartialEq, Eq)]
struct Filters {
    window: Window,
    /// Only events nobody was signed in for.
    no_actor: bool,
}

/// `start`, `end` and `no_actor` from the query string. Every problem is
/// reported at once (422, keyed by parameter), so a client fixing a request is
/// not walked through its mistakes one at a time. The window's own rules (an
/// offset is required, inclusive start, exclusive end, `end` after `start`) are
/// those of [`super::window::parse_window`].
fn parse_filters(params: &HashMap<String, String>) -> Result<Filters, ApiError> {
    let mut problems: BTreeMap<String, Vec<String>> = BTreeMap::new();
    // The window is read by the one parser every admin endpoint uses
    // (`api::window`), so `GET audit` and a widget's date-time range cannot
    // disagree about what a window is.
    let window = parse_window(params, &mut problems);
    let no_actor = parse_no_actor(params, &mut problems);
    if problems.is_empty() {
        Ok(Filters { window, no_actor })
    } else {
        Err(ApiError::Validation {
            fields: problems,
            non_field: Vec::new(),
        })
    }
}

/// The longest search term the audit log takes (`q`).
const MAX_SEARCH_LEN: usize = 200;
/// At most this many keys per kind of match, so a one-letter term cannot turn
/// into an `IN` list of every user or every record.
const MAX_SEARCH_KEYS: u64 = 500;

/// What the search box (`q`) matched, resolved to the audit table's own
/// columns: the models whose label or table name contains the term, the users
/// whose name or email contains it (only for a viewer who may view users, so
/// the box is not a way to learn who exists), and, per readable audited model,
/// the records whose searchable fields contain it. The record's own primary key
/// is matched too (`row_pk`), so an id typed into the box finds its history.
struct Search {
    term: String,
    tables: Vec<String>,
    actors: Vec<String>,
    records: Vec<(String, Vec<String>)>,
}

async fn resolve_search(
    state: &AdminState,
    reader: &Reader,
    params: &HashMap<String, String>,
) -> Result<Option<Search>, ApiError> {
    let Some(term) = params.get("q").map(|q| q.trim()).filter(|q| !q.is_empty()) else {
        return Ok(None);
    };
    if term.chars().count() > MAX_SEARCH_LEN {
        let mut fields = BTreeMap::new();
        fields.insert(
            "q".to_string(),
            vec![format!("Search for at most {MAX_SEARCH_LEN} characters.")],
        );
        return Err(ApiError::Validation {
            fields,
            non_field: Vec::new(),
        });
    }
    let needle = term.to_lowercase();
    let readable: Vec<(String, ModelMeta)> = discover_models()
        .into_iter()
        .filter(|(_, meta)| meta.table != AUDIT_TABLE && reader.may_read(&meta.table))
        .collect();

    // Models, by the label the sidebar shows or by table name.
    let tables = readable
        .iter()
        .filter(|(_, meta)| {
            meta.table.to_lowercase().contains(&needle)
                || state
                    .registry
                    .label_for(meta)
                    .to_lowercase()
                    .contains(&needle)
        })
        .map(|(_, meta)| meta.table.clone())
        .collect();

    // Actors, only when the viewer may view users (the list names them anyway).
    let user_table = <umbral_auth::AuthUser as Model>::TABLE;
    let mut actors = Vec::new();
    if let Some((plugin, user_meta)) = find_model(user_table)
        && AdminPerms::for_viewer(reader.codenames.as_ref(), &plugin, user_table).can_view
    {
        actors = matching_keys(
            &user_meta,
            &["username", "email", "first_name", "last_name"],
            term,
        )
        .await;
    }

    // Records of audited models, by the fields their own list searches.
    let mut records = Vec::new();
    for (_, meta) in readable.iter().filter(|(_, meta)| meta.audited) {
        let fields = effective_search_fields_owned(state.config_for(&meta.table), meta);
        if fields.is_empty() {
            continue;
        }
        let fields: Vec<&str> = fields.iter().map(String::as_str).collect();
        let keys = matching_keys(meta, &fields, term).await;
        if !keys.is_empty() {
            records.push((meta.table.clone(), keys));
        }
    }

    Ok(Some(Search {
        term: term.to_string(),
        tables,
        actors,
        records,
    }))
}

/// The primary keys of `meta`'s rows whose `fields` (those that exist) contain
/// `term`, at most [`MAX_SEARCH_KEYS`]. A failed lookup is logged and matches
/// nothing: the search still answers from what it could resolve.
async fn matching_keys(meta: &ModelMeta, fields: &[&str], term: &str) -> Vec<String> {
    let Some(pk) = pk_column(meta) else {
        return Vec::new();
    };
    let fields: Vec<String> = fields
        .iter()
        .filter(|name| meta.fields.iter().any(|c| c.name == **name))
        .map(|name| (*name).to_string())
        .collect();
    if fields.is_empty() {
        return Vec::new();
    }
    match DynQuerySet::for_meta(meta)
        .select_cols(std::slice::from_ref(&pk.name))
        .search_or_in(&fields, term, &[])
        .limit(MAX_SEARCH_KEYS)
        .fetch_as_strings()
        .await
    {
        Ok(rows) => rows
            .into_iter()
            .filter_map(|mut row| row.remove(&pk.name))
            .collect(),
        Err(e) => {
            tracing::warn!(table = %meta.table, error = %e, "umbral-admin: api audit: search lookup failed");
            Vec::new()
        }
    }
}

/// The audit query for this viewer and these filters, or `None` when it can
/// match nothing (the viewer may read no model's history).
///
/// Filters are exact matches on `model` (the audited table), `row` (its primary
/// key), `actor` (a user id), `action` and `source`, plus the window on when the
/// event happened and `no_actor` (events with no user, filtered in SQL as
/// `actor IS NULL`). Asking for a model the viewer may not read is a 403, not an
/// empty page, so the screen can say why.
fn query<'a>(
    reader: &'a Reader,
    params: &HashMap<String, String>,
    filters: &Filters,
    search: Option<&Search>,
) -> Result<Option<DynQuerySet<'a>>, ApiError> {
    let window = &filters.window;
    let mut qs = DynQuerySet::for_meta(&reader.audit);
    match params.get("model").filter(|m| !m.is_empty()) {
        Some(table) => {
            if !reader.may_read(table) {
                return Err(ApiError::Forbidden(
                    "You do not have permission to view that model's history.",
                ));
            }
            qs = qs.filter_eq_string("table_name", table);
        }
        None => {
            if let Some(visible) = &reader.visible {
                if visible.is_empty() {
                    return Ok(None);
                }
                let tables: Vec<String> = visible.iter().cloned().collect();
                qs = qs.filter_in_strings("table_name", &tables);
            }
        }
    }
    for (param, column) in [
        ("row", "row_pk"),
        ("actor", "actor"),
        ("action", "action"),
        ("source", "source"),
    ] {
        if let Some(value) = params.get(param).filter(|v| !v.is_empty()) {
            qs = qs.filter_eq_string(column, value);
        }
    }
    if filters.no_actor {
        qs = qs.filter_is_null("actor");
    }
    if let Some(search) = search {
        let mut matches = vec![
            SearchMatch::In {
                column: "table_name",
                values: &search.tables,
            },
            SearchMatch::In {
                column: "actor",
                values: &search.actors,
            },
        ];
        for (table, keys) in &search.records {
            matches.push(SearchMatch::InWhere {
                column: "row_pk",
                values: keys,
                scope_column: "table_name",
                scope_value: table,
            });
        }
        qs = qs.search_or_in(&["row_pk".to_string()], &search.term, &matches);
    }
    if window.start.is_some() || window.end.is_some() {
        // `at` is the audit table's own timestamptz column, so a missing
        // condition here is a bug in this module, not a bad request: say so
        // loudly instead of quietly dropping the filter.
        let Some(condition) = typed_timestamp_window(&reader.audit, "at", window.start, window.end)
        else {
            tracing::error!(
                "umbral-admin: api audit: the audit table has no timestamptz `at` column"
            );
            return Err(ApiError::Internal);
        };
        qs = qs.filter_condition(condition);
    }
    Ok(Some(qs))
}

/// `GET audit` — a page of events, newest first.
pub(crate) async fn list(
    State(state): State<AdminState>,
    headers: HeaderMap,
    Query(params): Query<HashMap<String, String>>,
) -> Result<Json<Value>, ApiError> {
    let Some(reader) = authorize(&headers).await? else {
        return Ok(Json(disabled()));
    };
    let (page, page_size) = paging(&params);
    let filters = parse_filters(&params)?;
    let search = resolve_search(&state, &reader, &params).await?;

    let total = match query(&reader, &params, &filters, search.as_ref())? {
        Some(qs) => qs.count().await.map_err(|e| internal("count", e))? as usize,
        None => 0,
    };
    let pager = Pagination::new(total, page, page_size);

    let rows = match query(&reader, &params, &filters, search.as_ref())? {
        None => Vec::new(),
        Some(qs) => qs
            .order_by_col("at", true)
            .order_by_col("id", true)
            .limit(pager.page_size as u64)
            .offset(pager.offset() as u64)
            .fetch_as_json()
            .await
            .map_err(|e| internal("rows", e))?,
    };

    let ctx = Context::load(&state, &reader, &rows).await;
    Ok(Json(json!({
        "enabled": true,
        "rows": rows.iter().map(|row| shape(row, &ctx, false)).collect::<Vec<_>>(),
        "page": pager,
    })))
}

/// `GET audit/{id}` — one event with its field-by-field changes.
///
/// An event about a model the viewer may not read is a 404, the same as an id
/// that does not exist, so the endpoint is not an oracle for what was audited.
pub(crate) async fn detail(
    State(state): State<AdminState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let not_found = || ApiError::NotFound(format!("No audit entry `{id}`."));
    let Some(reader) = authorize(&headers).await? else {
        return Err(not_found());
    };
    let Ok(numeric) = id.parse::<i64>() else {
        return Err(not_found());
    };

    let rows = DynQuerySet::for_meta(&reader.audit)
        .filter_pk_eq(&json!(numeric))
        .limit(1)
        .fetch_as_json()
        .await
        .map_err(|e| internal("lookup", e))?;
    let Some(row) = rows.first() else {
        return Err(not_found());
    };
    let table = text(row, "table_name");
    if !reader.may_read(&table) {
        return Err(not_found());
    }

    let ctx = Context::load(&state, &reader, &rows).await;
    Ok(Json(shape(row, &ctx, true)))
}

/// Everything a page of events needs besides the events: the sidebar's model
/// labels, the models themselves (to decide what to withhold), and whether and
/// how each audited record, and each actor, can still be named.
struct Context {
    model_labels: HashMap<String, String>,
    metas: HashMap<String, ModelMeta>,
    /// `table -> password_field` for models that declare `AdminModel::password_field(..)`.
    password_fields: HashMap<String, String>,
    /// `table -> (pk -> label)` for the records that still exist. `None` for a
    /// table whose lookup failed (existence is then reported as unknown, never
    /// guessed), and no entry for a model that no longer exists.
    records: HashMap<String, labels::RecordLabels>,
    /// `user id -> username` for the actors the viewer may name.
    actors: HashMap<String, Option<String>>,
    /// `source tag -> how a person reads it`, for the sources this page's events carry.
    source_labels: HashMap<String, String>,
}

/// Where an event came from, in words. `source` is the tag the writer recorded
/// (`"admin"` for the admin's own writes, whatever a program passed to
/// `with_audit_source` otherwise). A tag that names an installed plugin is read as
/// that plugin is everywhere else in the admin, by the title it gives itself; any
/// other tag is a label built the way a field's is (`"nightly_job"` is "Nightly job").
fn source_label(installed: &[umbral::plugin::PluginInfo], source: &str) -> String {
    installed
        .iter()
        .find(|plugin| plugin.name == source)
        .map_or_else(
            || labels::sentence_case(source),
            |plugin| plugin.title.clone(),
        )
}

impl Context {
    async fn load(state: &AdminState, reader: &Reader, rows: &[Map<String, Value>]) -> Self {
        let metas: HashMap<String, ModelMeta> = discover_models()
            .into_iter()
            .map(|(_, meta)| (meta.table.clone(), meta))
            .collect();

        // Row primary keys per audited table, for ONE lookup per table.
        let mut pks: HashMap<String, BTreeSet<String>> = HashMap::new();
        let mut actor_ids: BTreeSet<String> = BTreeSet::new();
        for row in rows {
            pks.entry(text(row, "table_name"))
                .or_default()
                .insert(text(row, "row_pk"));
            if let Some(actor) = text_opt(row, "actor") {
                actor_ids.insert(actor);
            }
        }

        let mut records = HashMap::new();
        for (table, ids) in pks {
            let Some(meta) = metas.get(&table) else {
                continue;
            };
            if !reader.may_read(&table) {
                continue;
            }
            let ids: Vec<String> = ids.into_iter().collect();
            records.insert(table, labels::existing_labels(meta, &ids).await);
        }

        // Actors are named only if the viewer may view users.
        let user_table = <umbral_auth::AuthUser as Model>::TABLE;
        let mut actors = HashMap::new();
        if let Some((plugin, user_meta)) = find_model(user_table) {
            let may_view_users =
                AdminPerms::for_viewer(reader.codenames.as_ref(), &plugin, user_table).can_view;
            if may_view_users && !actor_ids.is_empty() {
                let ids: Vec<String> = actor_ids.into_iter().collect();
                actors = labels::existing_labels(&user_meta, &ids)
                    .await
                    .unwrap_or_default();
            }
        }

        // Named exactly as the sidebar names them: the registry decides labels.
        let model_labels: HashMap<String, String> = metas
            .values()
            .map(|meta| (meta.table.clone(), state.registry.label_for(meta)))
            .collect();

        // One lookup of the installed plugins for the page, one label per distinct source.
        let installed = umbral::migrate::plugin_info();
        let source_labels = rows
            .iter()
            .filter_map(|row| text_opt(row, "source"))
            .filter(|source| !source.is_empty())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .map(|source| {
                let label = source_label(&installed, &source);
                (source, label)
            })
            .collect();

        let password_fields: HashMap<String, String> = metas
            .keys()
            .filter_map(|table| {
                let pw = state.config_for(table)?.password_field.as_ref()?;
                Some((table.clone(), pw.clone()))
            })
            .collect();

        Self {
            model_labels,
            metas,
            password_fields,
            records,
            actors,
            source_labels,
        }
    }
}

fn text(row: &Map<String, Value>, key: &str) -> String {
    row.get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

fn text_opt(row: &Map<String, Value>, key: &str) -> Option<String> {
    row.get(key).and_then(Value::as_str).map(str::to_string)
}

/// One event as the client sees it. `with_changes` adds the field-by-field
/// before and after; the list carries only the names of the changed fields
/// (`fields`) and, in the same order, their labels (`field_labels`).
fn shape(row: &Map<String, Value>, ctx: &Context, with_changes: bool) -> Value {
    let table = text(row, "table_name");
    let pk = text(row, "row_pk");
    let Parsed {
        erased,
        after_unavailable,
        changes,
    } = parse_changes_for(
        row.get("changes"),
        ctx.metas.get(&table),
        ctx.password_fields.get(&table).map(String::as_str),
    );

    let actor = text_opt(row, "actor").map(|id| {
        let user_table = <umbral_auth::AuthUser as Model>::TABLE;
        json!({
            "id": id,
            "table": user_table,
            "target": target_of(user_table),
            "label": ctx.actors.get(&id).cloned().flatten(),
        })
    });
    let record = ctx.records.get(&table);
    let exists = match record {
        Some(Some(found)) => json!(found.contains_key(&pk)),
        _ => Value::Null,
    };
    let label = record
        .and_then(Option::as_ref)
        .and_then(|found| found.get(&pk).cloned().flatten());

    let mut event = json!({
        "id": row.get("id").cloned().unwrap_or(Value::Null),
        "at": row.get("at").cloned().unwrap_or(Value::Null),
        "action": row.get("action").cloned().unwrap_or(Value::Null),
        "actor": actor,
        "model": {
            "table": table,
            "target": target_of(&table),
            "label": ctx.model_labels.get(&table),
        },
        "record": {
            "table": table,
            "target": target_of(&table),
            "id": pk,
            "label": label,
            "exists": exists,
        },
        // The tag as recorded (what the `source` filter takes), and how a person reads it.
        "source": row.get("source").cloned().unwrap_or(Value::Null),
        "source_label": text_opt(row, "source").and_then(|source| ctx.source_labels.get(&source).cloned()),
        "scope": row.get("scope").cloned().unwrap_or(Value::Null),
        "erased": erased,
        "after_unavailable": after_unavailable,
        "fields": changes.iter().map(Change::field).collect::<Vec<_>>(),
        // The same fields, in the same order, as a person reads them.
        "field_labels": changes.iter().map(Change::label).collect::<Vec<_>>(),
    });
    // Only the model carries it: a record of a table with no screen draws no caption.
    add_target_note(&mut event["model"], "target_note", &table);
    if with_changes {
        event["changes"] = json!(changes.iter().map(Change::json).collect::<Vec<_>>());
    }
    event
}

/// One field of an event.
enum Change {
    /// The values may be shown. `after` is `None` when the writer could not read
    /// the row back after the write (see [`Parsed::after_unavailable`]), so the
    /// new value is UNKNOWN, which is not the same as empty.
    Shown {
        field: String,
        label: String,
        before: Value,
        after: Option<Value>,
    },
    /// The field changed; its values are not shown.
    Withheld { field: String, label: String },
}

impl Change {
    fn field(&self) -> &str {
        match self {
            Change::Shown { field, .. } | Change::Withheld { field, .. } => field,
        }
    }

    fn label(&self) -> &str {
        match self {
            Change::Shown { label, .. } | Change::Withheld { label, .. } => label,
        }
    }

    fn json(&self) -> Value {
        match self {
            Change::Shown {
                field,
                label,
                before,
                after: Some(after),
            } => json!({ "field": field, "label": label, "before": before, "after": after }),
            // The new value is unknown: say so by leaving `after` out, never by
            // sending `null`, which a client would read as "became empty".
            Change::Shown {
                field,
                label,
                before,
                after: None,
            } => json!({ "field": field, "label": label, "before": before }),
            Change::Withheld { field, label } => {
                json!({ "field": field, "label": label, "redacted": true })
            }
        }
    }
}

/// What a client calls a changed field: the sentence-case label the schema gives
/// a column of that name, so a sheet can head its rows without a second fetch.
/// A column the model no longer has (or a model that no longer exists) has no
/// label to give, so it is named by its column name, as the event recorded it.
fn change_label(meta: Option<&ModelMeta>, field: &str) -> String {
    match meta.filter(|m| m.fields.iter().any(|c| c.name == field)) {
        Some(_) => labels::sentence_case(field),
        None => field.to_string(),
    }
}

/// Whether the values recorded for `field` must NOT be shown.
///
/// Decided from `meta`, the model as it is NOW, and never from the stored
/// event: a secret recorded in plaintext by an older version, or a field that
/// has since become `audit = "redact"`, must stay off the wire. Fails closed:
/// no model, or a field the model does not have, is withheld.
fn withheld(meta: Option<&ModelMeta>, field: &str, password_field: Option<&str>) -> bool {
    let Some(meta) = meta else {
        return true;
    };
    let Some(column) = meta.fields.iter().find(|c| c.name == field) else {
        return true;
    };
    labels::is_hidden_for(column, password_field)
        || meta.audit_redact_fields.iter().any(|f| f == field)
        || meta.audit_skip_fields.iter().any(|f| f == field)
}

/// One stored event, read for the client.
struct Parsed {
    /// The values were erased for privacy (`erase_record_values`): no fields.
    erased: bool,
    /// The write was recorded, but the row could not be read back afterwards, so
    /// no field has a known new value. The writer marks it with a top-level
    /// `"_after_unavailable": true` and gives each ordinary column
    /// `{ "from": …, "to": "unavailable" }`.
    after_unavailable: bool,
    changes: Vec<Change>,
}

impl Parsed {
    /// An event with nothing to read: no fields, not erased.
    fn empty() -> Self {
        Self {
            erased: false,
            after_unavailable: false,
            changes: Vec::new(),
        }
    }
}

/// The fields of one stored event, and what kind of event it is.
///
/// A field is shown only when [`withheld`] allows it AND the stored entry has
/// the `{ "from", "to" }` shape; the `"changed"` marker the framework writes for
/// redacted fields, and anything unrecognised, is withheld.
///
/// Two top-level keys are about the event, not about a field, and are never
/// listed as one:
///
/// - `{ "_erased": true }`, a privacy erasure, is reported as erased with no
///   fields. It wins over everything else: an erasure removes the field data, so
///   the event reads as erased and nothing about its fields survives.
/// - `"_after_unavailable": true` is reported as `after_unavailable`, and every
///   shown field carries its `before` and NO `after`, whatever its stored `to`
///   says. The writer stores the literal `"unavailable"` there; a client must not
///   be told that is the new value, nor that the field became empty.
#[cfg(test)]
fn parse_changes(raw: Option<&Value>, meta: Option<&ModelMeta>) -> Parsed {
    parse_changes_for(raw, meta, None)
}

fn parse_changes_for(
    raw: Option<&Value>,
    meta: Option<&ModelMeta>,
    password_field: Option<&str>,
) -> Parsed {
    let parsed: Value = match raw {
        Some(Value::String(stored)) => match serde_json::from_str(stored) {
            Ok(value) => value,
            Err(e) => {
                tracing::warn!(error = %e, "umbral-admin: api audit: unreadable `changes` column");
                return Parsed::empty();
            }
        },
        Some(other) => other.clone(),
        None => return Parsed::empty(),
    };
    let Some(map) = parsed.as_object() else {
        return Parsed::empty();
    };
    if map.get("_erased") == Some(&Value::Bool(true)) {
        return Parsed {
            erased: true,
            ..Parsed::empty()
        };
    }
    let after_unavailable = map.get("_after_unavailable") == Some(&Value::Bool(true));
    let mut changes: Vec<Change> = map
        .iter()
        // Event metadata, whatever its value: never a field.
        .filter(|(key, _)| key.as_str() != "_after_unavailable")
        .map(|(field, entry)| {
            let recorded = entry
                .as_object()
                .filter(|o| o.contains_key("from") || o.contains_key("to"));
            match recorded {
                Some(values) if !withheld(meta, field, password_field) => Change::Shown {
                    field: field.clone(),
                    label: change_label(meta, field),
                    before: values.get("from").cloned().unwrap_or(Value::Null),
                    after: if after_unavailable {
                        None
                    } else {
                        Some(values.get("to").cloned().unwrap_or(Value::Null))
                    },
                },
                _ => Change::Withheld {
                    field: field.clone(),
                    label: change_label(meta, field),
                },
            }
        })
        .collect();
    // The stored object is read in key order, which is alphabetical and nobody's
    // order. A person reads the fields as the model declares them, the order its own
    // form and list show them in. The sort is stable, so the columns the model no
    // longer has (or every column, when the model is gone) follow the ones it has, in
    // the order they were stored.
    changes.sort_by_key(|change| declared_position(meta, change.field()));
    Parsed {
        erased: false,
        after_unavailable,
        changes,
    }
}

/// Where `meta` declares the column `field`; a column it does not have sorts after
/// every column it does.
fn declared_position(meta: Option<&ModelMeta>, field: &str) -> usize {
    meta.and_then(|m| m.fields.iter().position(|c| c.name == field))
        .unwrap_or(usize::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{DateTime, Utc};
    use umbral::migrate::Column;

    fn column(name: &str) -> Column {
        Column {
            name: name.to_string(),
            ..Column::default()
        }
    }

    fn model() -> ModelMeta {
        ModelMeta {
            fields: vec![
                column("title"),
                Column {
                    secret: true,
                    ..column("api_key")
                },
                Column {
                    private: true,
                    ..column("internal_note")
                },
                // Not marked secret by the author, but a name the framework
                // never serializes.
                column("password_hash"),
                column("ssn"),
                column("nickname"),
            ],
            audit_redact_fields: vec!["ssn".to_string()],
            audit_skip_fields: vec!["nickname".to_string()],
            ..ModelMeta::default()
        }
    }

    fn stored() -> Value {
        json!({
            "title": { "from": "a", "to": "b" },
            "api_key": { "from": "old-key", "to": "new-key" },
            "internal_note": { "from": "x", "to": "y" },
            "password_hash": { "from": "h1", "to": "h2" },
            "ssn": "changed",
            "nickname": { "from": "n1", "to": "n2" },
            "dropped_column": { "from": "gone", "to": "too" },
        })
    }

    fn as_text(changes: &[Change]) -> String {
        json!(changes.iter().map(Change::json).collect::<Vec<_>>()).to_string()
    }

    #[test]
    fn an_ordinary_field_shows_its_values() {
        let changes = parse_changes(Some(&stored()), Some(&model())).changes;
        let title = changes
            .iter()
            .find(|c| c.field() == "title")
            .expect("title");
        assert_eq!(
            title.json(),
            json!({ "field": "title", "label": "Title", "before": "a", "after": "b" })
        );
    }

    #[test]
    fn plaintext_stored_by_an_older_version_never_reaches_the_wire() {
        // The stored row has plaintext values for secret columns (what
        // 0.0.7-0.0.13 wrote). The current model says they are secret.
        let changes = parse_changes(Some(&stored()), Some(&model())).changes;
        let wire = as_text(&changes);
        for leaked in ["old-key", "new-key", "h1", "h2", "gone", "n1", "n2"] {
            assert!(!wire.contains(leaked), "{leaked} leaked: {wire}");
        }
        for field in [
            "api_key",
            "internal_note",
            "password_hash",
            "ssn",
            "nickname",
        ] {
            let change = changes.iter().find(|c| c.field() == field).expect(field);
            let wire = change.json();
            assert_eq!(wire["field"], field, "{field}");
            assert_eq!(wire["redacted"], true, "{field}");
            assert!(wire["label"].is_string(), "{field}: {wire}");
            assert!(wire.get("before").is_none() && wire.get("after").is_none());
        }
        // A withheld field is still named for a person.
        let key = changes
            .iter()
            .find(|c| c.field() == "api_key")
            .expect("key");
        assert_eq!(
            key.json(),
            json!({ "field": "api_key", "label": "API key", "redacted": true })
        );
    }

    #[test]
    fn a_changed_field_is_labelled_as_the_schema_labels_it() {
        let raw = json!({
            "title": { "from": "a", "to": "b" },
            "external_id": { "from": null, "to": "x" },
        });
        let mut meta = model();
        meta.fields.push(column("external_id"));
        let changes = parse_changes(Some(&raw), Some(&meta)).changes;
        let label_of = |field: &str| {
            let wire = changes
                .iter()
                .find(|c| c.field() == field)
                .expect(field)
                .json();
            wire["label"].as_str().expect("a label").to_string()
        };
        assert_eq!(label_of("title"), "Title");
        assert_eq!(label_of("external_id"), "External ID");
    }

    #[test]
    fn a_column_the_model_no_longer_has_is_named_by_its_column() {
        let changes = parse_changes(Some(&stored()), Some(&model())).changes;
        let dropped = changes
            .iter()
            .find(|c| c.field() == "dropped_column")
            .expect("dropped_column");
        assert_eq!(
            dropped.json(),
            json!({ "field": "dropped_column", "label": "dropped_column", "redacted": true })
        );
        // A model that no longer exists labels nothing: every field is its column.
        let gone = parse_changes(Some(&stored()), None).changes;
        assert!(gone.iter().all(|c| c.json()["label"] == c.field()));
    }

    #[test]
    fn a_field_the_model_no_longer_has_is_withheld() {
        let changes = parse_changes(Some(&stored()), Some(&model())).changes;
        let dropped = changes
            .iter()
            .find(|c| c.field() == "dropped_column")
            .expect("dropped_column");
        assert!(matches!(dropped, Change::Withheld { .. }));
    }

    #[test]
    fn a_model_that_no_longer_exists_withholds_every_value() {
        let changes = parse_changes(Some(&stored()), None).changes;
        assert_eq!(changes.len(), 7);
        assert!(changes.iter().all(|c| matches!(c, Change::Withheld { .. })));
    }

    #[test]
    fn an_unrecognised_entry_is_withheld_not_guessed() {
        let raw = json!({ "title": 5, "body": ["from", "to"] });
        let mut meta = model();
        meta.fields.push(column("body"));
        let changes = parse_changes(Some(&raw), Some(&meta)).changes;
        assert!(changes.iter().all(|c| matches!(c, Change::Withheld { .. })));
    }

    #[test]
    fn a_privacy_erasure_is_reported_as_erased_with_no_fields() {
        let raw = Value::String(r#"{"_erased":true}"#.to_string());
        let parsed = parse_changes(Some(&raw), Some(&model()));
        assert!(parsed.erased);
        assert!(!parsed.after_unavailable);
        assert!(parsed.changes.is_empty());
    }

    #[test]
    fn the_stored_column_is_text_json_and_is_parsed() {
        let raw = Value::String(json!({ "title": { "from": null, "to": "hi" } }).to_string());
        let parsed = parse_changes(Some(&raw), Some(&model()));
        assert!(!parsed.erased);
        assert!(!parsed.after_unavailable);
        assert_eq!(
            parsed.changes[0].json(),
            json!({ "field": "title", "label": "Title", "before": null, "after": "hi" })
        );
    }

    #[test]
    fn an_unreadable_column_yields_no_fields() {
        let raw = Value::String("not json".to_string());
        let parsed = parse_changes(Some(&raw), Some(&model()));
        assert!(!parsed.erased);
        assert!(parsed.changes.is_empty());
    }

    /// What the writer stores when it recorded a write but could not read the
    /// row back: the marker, `{ from, to: "unavailable" }` per ordinary column and
    /// `"changed"` for a secret one.
    fn stored_unavailable() -> Value {
        json!({
            "_after_unavailable": true,
            "title": { "from": "a", "to": "unavailable" },
            "api_key": "changed",
        })
    }

    #[test]
    fn an_after_unavailable_event_is_flagged_and_the_marker_is_not_a_field() {
        let parsed = parse_changes(Some(&stored_unavailable()), Some(&model()));
        assert!(parsed.after_unavailable);
        assert!(!parsed.erased);
        let names: Vec<&str> = parsed.changes.iter().map(Change::field).collect();
        assert_eq!(
            names,
            // In the model's order (`title` is declared before `api_key`).
            vec!["title", "api_key"],
            "no `_after_unavailable` field"
        );
    }

    #[test]
    fn an_after_unavailable_field_has_a_before_and_no_after() {
        let parsed = parse_changes(Some(&stored_unavailable()), Some(&model()));
        let title = parsed
            .changes
            .iter()
            .find(|c| c.field() == "title")
            .expect("title");
        let wire = title.json();
        // `after` is absent, not `null` and not the writer's "unavailable".
        assert_eq!(
            wire,
            json!({ "field": "title", "label": "Title", "before": "a" })
        );
        assert!(wire.get("after").is_none(), "{wire}");
        assert!(!wire.to_string().contains("unavailable"), "{wire}");
        // A secret is still just "changed".
        let key = parsed
            .changes
            .iter()
            .find(|c| c.field() == "api_key")
            .expect("api_key");
        assert_eq!(
            key.json(),
            json!({ "field": "api_key", "label": "API key", "redacted": true })
        );
    }

    #[test]
    fn an_after_unavailable_create_has_a_null_before_and_no_after() {
        let raw = json!({
            "_after_unavailable": true,
            "title": { "from": null, "to": "unavailable" },
        });
        let parsed = parse_changes(Some(&raw), Some(&model()));
        assert_eq!(
            parsed.changes[0].json(),
            json!({ "field": "title", "label": "Title", "before": null })
        );
    }

    #[test]
    fn the_marker_alone_is_an_event_with_no_fields() {
        // Every column the write set was `audit = "skip"`.
        let raw = json!({ "_after_unavailable": true });
        let parsed = parse_changes(Some(&raw), Some(&model()));
        assert!(parsed.after_unavailable);
        assert!(parsed.changes.is_empty());
    }

    #[test]
    fn an_erasure_wins_over_the_marker() {
        // They are never stored together, but if they were, privacy outranks
        // diagnostics: the event reads as erased and nothing else survives.
        let raw = json!({ "_erased": true, "_after_unavailable": true, "title": { "from": "a", "to": "unavailable" } });
        let parsed = parse_changes(Some(&raw), Some(&model()));
        assert!(parsed.erased);
        assert!(!parsed.after_unavailable);
        assert!(parsed.changes.is_empty());
    }

    #[test]
    fn a_marker_that_is_not_true_is_neither_a_flag_nor_a_field() {
        let raw = json!({ "_after_unavailable": false, "title": { "from": "a", "to": "b" } });
        let parsed = parse_changes(Some(&raw), Some(&model()));
        assert!(!parsed.after_unavailable);
        assert_eq!(parsed.changes.len(), 1);
        assert_eq!(
            parsed.changes[0].json(),
            json!({ "field": "title", "label": "Title", "before": "a", "after": "b" })
        );
    }

    fn field_order(changes: &[Change]) -> Vec<&str> {
        changes.iter().map(Change::field).collect()
    }

    /// The stored JSON is read in key order (alphabetical), which is nobody's order:
    /// a person reads the fields in the order the model declares them, the order
    /// its own form and list show them in.
    #[test]
    fn the_changes_follow_the_order_the_model_declares_its_fields() {
        let parsed = parse_changes(Some(&stored()), Some(&model()));
        assert_eq!(
            field_order(&parsed.changes),
            [
                "title",
                "api_key",
                "internal_note",
                "password_hash",
                "ssn",
                "nickname",
                // The model no longer has this column: after every column it has.
                "dropped_column",
            ]
        );
    }

    /// The order is a property of the model's declaration, so a withheld field
    /// (which is listed, without its values) sits where it is declared, not at the
    /// end.
    #[test]
    fn a_withheld_field_keeps_its_declared_place() {
        let parsed = parse_changes(Some(&stored()), Some(&model()));
        let secret = parsed
            .changes
            .iter()
            .position(|c| c.field() == "api_key")
            .expect("api_key");
        let title = parsed
            .changes
            .iter()
            .position(|c| c.field() == "title")
            .expect("title");
        assert!(matches!(parsed.changes[secret], Change::Withheld { .. }));
        assert_eq!(
            (title, secret),
            (0, 1),
            "{:?}",
            field_order(&parsed.changes)
        );
    }

    /// Columns the model has no longer (or a model that is gone) have no declared
    /// place, so they keep the order they were stored in rather than being shuffled.
    #[test]
    fn columns_the_model_does_not_know_keep_their_stored_order() {
        let raw = json!({
            "zebra": { "from": 1, "to": 2 },
            "title": { "from": "a", "to": "b" },
            "apple": { "from": 1, "to": 2 },
        });
        let known = parse_changes(Some(&raw), Some(&model())).changes;
        assert_eq!(field_order(&known), ["title", "apple", "zebra"]);
        let gone = parse_changes(Some(&raw), None).changes;
        assert_eq!(field_order(&gone), ["apple", "title", "zebra"]);
    }

    /// An event says where it came from in words: an installed plugin by the title
    /// it gives itself, anything else (a tag a program chose, such as `"cli"`) as a
    /// label built the way a field's is.
    #[test]
    fn a_source_is_named_by_its_plugins_title_else_as_a_label() {
        use umbral::plugin::PluginInfo;
        let installed = [
            PluginInfo::new("admin"),
            PluginInfo::new("storage").title("File storage"),
        ];
        assert_eq!(source_label(&installed, "admin"), "Admin");
        assert_eq!(source_label(&installed, "storage"), "File storage");
        assert_eq!(source_label(&installed, "api"), "API");
        assert_eq!(source_label(&installed, "nightly_job"), "Nightly job");
        assert_eq!(source_label(&[], "admin"), "Admin");
    }

    fn query_params(pairs: &[(&str, &str)]) -> HashMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    fn utc(text: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(text)
            .expect("test instant")
            .with_timezone(&Utc)
    }

    /// The window a valid request asks for.
    fn window_of(pairs: &[(&str, &str)]) -> Result<Window, ApiError> {
        parse_filters(&query_params(pairs)).map(|f| f.window)
    }

    /// The problems a bad request reports, by parameter.
    fn problems(pairs: &[(&str, &str)]) -> BTreeMap<String, Vec<String>> {
        match parse_filters(&query_params(pairs)) {
            Err(ApiError::Validation { fields, .. }) => fields,
            other => panic!("expected a validation error, got {other:?}"),
        }
    }

    #[test]
    fn a_window_in_any_offset_is_normalised_to_utc() {
        let window = window_of(&[
            ("start", "2026-01-10T15:00:00+03:00"),
            ("end", "2026-01-10T13:00:00Z"),
        ])
        .expect("a valid window");
        assert_eq!(
            window,
            Window {
                start: Some(utc("2026-01-10T12:00:00Z")),
                end: Some(utc("2026-01-10T13:00:00Z")),
            }
        );
    }

    #[test]
    fn either_bound_may_be_absent_and_an_empty_value_is_absent() {
        assert_eq!(window_of(&[]).expect("no window"), Window::default());
        let only_start =
            window_of(&[("start", "2026-01-10T12:00:00Z"), ("end", "")]).expect("open-ended");
        assert_eq!(only_start.start, Some(utc("2026-01-10T12:00:00Z")));
        assert_eq!(only_start.end, None);
    }

    #[test]
    fn an_instant_with_no_offset_is_refused_not_guessed() {
        // A time with no zone names no instant, and a bare date is not a time.
        for bad in ["2026-01-10T12:00:00", "2026-01-10", "yesterday", "12:00"] {
            let found = problems(&[("start", bad)]);
            assert_eq!(found.keys().collect::<Vec<_>>(), vec!["start"], "{bad}");
        }
    }

    #[test]
    fn a_plus_that_a_url_turned_into_a_space_says_how_to_write_it() {
        // `+03:00` unencoded in a query string arrives as ` 03:00`.
        let found = problems(&[("end", "2026-01-10T12:00:00 03:00")]);
        let message = &found["end"][0];
        assert!(message.contains("%2B"), "{message}");
    }

    #[test]
    fn an_end_that_is_not_after_the_start_is_a_problem_with_end() {
        for (start, end) in [
            ("2026-01-10T12:00:00Z", "2026-01-10T12:00:00Z"),
            ("2026-01-10T12:00:00Z", "2026-01-10T11:00:00Z"),
            // The same instant written in two offsets is still equal.
            ("2026-01-10T12:00:00Z", "2026-01-10T15:00:00+03:00"),
        ] {
            let found = problems(&[("start", start), ("end", end)]);
            assert_eq!(
                found.keys().collect::<Vec<_>>(),
                vec!["end"],
                "{start} {end}"
            );
        }
    }

    #[test]
    fn every_problem_is_reported_at_once() {
        let found = problems(&[("start", "nope"), ("end", "also nope")]);
        assert_eq!(found.keys().collect::<Vec<_>>(), vec!["end", "start"]);
    }

    #[test]
    fn no_actor_asks_for_events_nobody_was_signed_in_for() {
        let parsed = |pairs: &[(&str, &str)]| parse_filters(&query_params(pairs)).expect("valid");
        assert!(parsed(&[("no_actor", "true")]).no_actor);
        // Absent, empty and `false` are all "no restriction".
        assert!(!parsed(&[]).no_actor);
        assert!(!parsed(&[("no_actor", "")]).no_actor);
        assert!(!parsed(&[("no_actor", "false")]).no_actor);
        // `false` is not a contradiction with `actor`.
        assert!(!parsed(&[("no_actor", "false"), ("actor", "7")]).no_actor);
    }

    #[test]
    fn no_actor_together_with_actor_is_a_problem_with_both() {
        let found = problems(&[("no_actor", "true"), ("actor", "7")]);
        assert_eq!(found.keys().collect::<Vec<_>>(), vec!["actor", "no_actor"]);
        assert!(found["no_actor"][0].contains("actor"), "{found:?}");
        assert!(found["actor"][0].contains("no_actor"), "{found:?}");
    }

    #[test]
    fn a_no_actor_value_that_is_not_a_boolean_is_refused_not_guessed() {
        for bad in ["1", "yes", "TRUE", "0", "null"] {
            let found = problems(&[("no_actor", bad)]);
            assert_eq!(found.keys().collect::<Vec<_>>(), vec!["no_actor"], "{bad}");
        }
    }

    #[test]
    fn no_actor_problems_are_reported_with_the_window_ones() {
        let found = problems(&[("start", "nope"), ("no_actor", "true"), ("actor", "7")]);
        assert_eq!(
            found.keys().collect::<Vec<_>>(),
            vec!["actor", "no_actor", "start"]
        );
    }

    #[test]
    fn page_size_is_clamped_and_defaults_apply() {
        let p = |pairs: &[(&str, &str)]| -> HashMap<String, String> {
            pairs
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect()
        };
        assert_eq!(paging(&p(&[])), (1, DEFAULT_PAGE_SIZE));
        assert_eq!(paging(&p(&[("page_size", "5000")])), (1, MAX_PAGE_SIZE));
        assert_eq!(paging(&p(&[("page_size", "0")])), (1, 1));
        assert_eq!(paging(&p(&[("page", "3"), ("page_size", "10")])), (3, 10));
        assert_eq!(paging(&p(&[("page", "x")])), (1, DEFAULT_PAGE_SIZE));
    }

    /// The list's rows and the entry are shaped by the same function, so one test covers
    /// both: an event on a table with no screen says why on its `model`, in that table's own
    /// words, and nowhere else (a record of such a table draws no caption).
    #[test]
    fn an_event_on_a_table_with_no_screen_says_why_on_its_model_only() {
        let ctx = Context {
            model_labels: HashMap::new(),
            metas: HashMap::new(),
            password_fields: HashMap::new(),
            records: HashMap::new(),
            actors: HashMap::new(),
            source_labels: HashMap::new(),
        };
        let event_on = |table: &str, with_changes: bool| {
            let row: Map<String, Value> = serde_json::from_value(json!({
                "id": 1,
                "at": "2026-12-24T08:00:00Z",
                "action": "update",
                "table_name": table,
                "row_pk": "1",
            }))
            .expect("a row");
            shape(&row, &ctx, with_changes)
        };

        for with_changes in [false, true] {
            let prefs = event_on("admin_user_pref", with_changes);
            assert_eq!(prefs["model"]["target"], "none");
            let note = prefs["model"]["target_note"].as_str().expect("a note");
            assert!(note.starts_with("Each person's own"), "{note}");
            assert!(prefs["record"].get("target_note").is_none(), "{prefs}");

            let history = event_on("admin_audit_log", with_changes);
            assert_eq!(
                history["model"]["target_note"],
                "Read through each record's History."
            );
            assert_ne!(
                history["model"]["target_note"],
                prefs["model"]["target_note"]
            );

            let ordinary = event_on("post", with_changes);
            assert_eq!(ordinary["model"]["target"], "model");
            assert!(ordinary["model"].get("target_note").is_none(), "{ordinary}");
        }
    }
}
