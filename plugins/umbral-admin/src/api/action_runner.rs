//! `POST <admin base>/api/models/{table}/actions/{key}`: run an admin action.
//!
//! One endpoint runs every action the actions catalog offers: the developer's
//! own (`AdminModel::actions`), the soft-delete trash built-ins, and the
//! built-in `delete`; against one row or many; against an explicit list of ids
//! or against "everything the list currently matches".
//!
//! The body selects rows, as exactly one of:
//!
//! - `{ "ids": ["1", 2] }`: these rows. Ids that name no row are dropped.
//! - `{ "all_matching": { "search": "", "filters": { "status": ["a", "b"] },
//!   "trash": false } }`: what the list shows for the same query (the list's
//!   own search, filters and queryable-column rules), resolved to primary keys
//!   on the server and capped at [`ALL_MATCHING_CAP`].
//!
//! The answer is `{ "result": { "kind": … }, "matched": N }`, `matched` being
//! the number of rows the action was run against (a handler returns a result,
//! never a count, so that is all the server can truthfully say). A download is
//! the one answer that is not JSON: the response IS the file.
//!
//! Permissions are model-level and decided before the body is read, for the
//! whole request (never a partial run): any custom action needs `change` on
//! the model, an action's own `permission` codename must be held, the
//! destructive built-ins also need `delete`, and the built-in `delete` needs
//! `delete` alone. There is no object-level permission hook in the admin yet;
//! when there is, it plugs into the same pre-check.

use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::HeaderValue;
use axum::http::header::{CONTENT_DISPOSITION, CONTENT_TYPE, HeaderName};
use serde_json::{Value, json};
use umbral::orm::DynQuerySet;
use umbral::web::{HeaderMap, IntoResponse, Json, Response, StatusCode};

use super::error::ApiError;
use super::list::refusal_fields;
use super::model::{self, ModelCx};
use super::records::{delete_failure, scalar_id};
use super::{actions, csrf, labels};
use crate::AdminState;
use crate::config::{Action, ActionInvocation, ActionResult, resolve_actions};
use crate::discovery::pk_column;
use crate::permcheck::Action as Perm;
use crate::rows::{ColumnFilter, list_queryset};

/// `all_matching` (and `ids`) resolve to at most this many rows.
const ALL_MATCHING_CAP: usize = 10_000;

/// How many ids an audit entry lists before it says "and N more".
const AUDIT_IDS: usize = 20;

/// What the built-in delete says it did: it names the thing, in the same words the confirm
/// dialog uses ("Deleted the brand." for one, "Deleted 2 brands." for several), not a
/// count of "record(s)". `singular` and `plural` are the model's labels in sentence case.
fn deleted_message(deleted: u64, singular: &str, plural: &str) -> String {
    if deleted == 1 {
        format!("Deleted the {}.", labels::in_prose(singular))
    } else {
        format!("Deleted {deleted} {}.", labels::in_prose(plural))
    }
}

const REDIRECT_REJECTED: &str = "Action completed; its redirect target was rejected.";

/// The rows a request selects.
enum Selection {
    Ids(Vec<String>),
    AllMatching {
        search: Option<String>,
        /// What the list's filters would be: a field and the values it may
        /// equal. An array stays the list it is (never comma-joined); a single
        /// string is the comma list older callers send.
        filters: Vec<ColumnFilter>,
        trash: bool,
    },
}

/// What was asked to run.
enum Target<'a> {
    /// A configured action (or a trash built-in).
    Custom(&'a Action),
    /// The built-in `delete`.
    Delete,
}

pub(crate) async fn run(
    State(state): State<AdminState>,
    headers: HeaderMap,
    Path((table, key)): Path<(String, String)>,
    body: Bytes,
) -> Result<Response, ApiError> {
    csrf::verify(&headers)?;
    let cx = model::resolve(&headers, &table, Perm::View).await?;
    let cfg = state.config_for(&table);

    // 1. Which action, and may the viewer run it? Decided before the body is
    //    read, so a user who may not run it learns nothing about it.
    let available = resolve_actions(cfg, &table);
    let target = match available.iter().find(|a| a.key() == key) {
        Some(action) => {
            if !actions::permitted(&cx.user, &cx.perms, action).await {
                return Err(ApiError::Forbidden(
                    "You do not have permission to run this action.",
                ));
            }
            Target::Custom(action)
        }
        // The built-in `delete` is in the catalog but not in the configured
        // set. `view` and `edit` are navigation: not runnable, so not found.
        None if key == "delete" => {
            if !cx.perms.can_delete {
                return Err(ApiError::Forbidden(
                    "You do not have permission to delete from this model.",
                ));
            }
            Target::Delete
        }
        None => {
            return Err(ApiError::NotFound(format!(
                "No action `{key}` for `{table}`."
            )));
        }
    };

    // 2. Which rows.
    let selection = parse_selection(&body)?;
    let pks = resolve_rows(&cx, cfg, selection).await?;
    let matched = pks.len();
    if pks.is_empty() {
        return Ok(Json(json!({
            "result": { "kind": "toast", "level": "info", "message": "No rows matched." },
            "matched": 0,
        }))
        .into_response());
    }

    // 3. Run it.
    let result = match target {
        Target::Delete => {
            let pk = pk_column(&cx.meta).ok_or(ApiError::Internal)?;
            let outcome = DynQuerySet::for_meta(&cx.meta)
                .filter_in_strings(&pk.name, &pks)
                .delete()
                .await;
            match outcome {
                Ok(deleted) => Ok(ActionResult::Toast {
                    message: deleted_message(
                        deleted,
                        &labels::model_label_singular(&cx.meta.display),
                        &state.registry.label_for(&cx.meta),
                    ),
                    level: crate::config::ToastLevel::Success,
                }),
                Err(e) => {
                    let why = e.to_string();
                    audit(&cx, &key, &pks, Some(why.as_str())).await;
                    return Err(delete_failure(e));
                }
            }
        }
        Target::Custom(action) => {
            let invocation = ActionInvocation {
                ids: pks.clone(),
                username: cx.user.username.clone(),
                table: table.clone(),
                pool: umbral::db::pool_dispatched().clone(),
            };
            let handler = Arc::clone(&action.handler);
            handler(invocation).await
        }
    };

    // One audit entry per run, whatever the outcome, so the history shows what
    // was invoked and by whom.
    audit(&cx, &key, &pks, result.as_ref().err().map(String::as_str)).await;

    match result {
        Ok(ActionResult::Download {
            filename,
            content_type,
            bytes,
        }) => Ok(file_response(&key, &filename, &content_type, bytes)),
        Ok(other) => Ok(Json(json!({
            "result": result_json(&key, other),
            "matched": matched,
        }))
        .into_response()),
        // A handler's `Err` is the developer's own message for the user (the
        // template admin shows it as an error toast), so it is passed on
        // verbatim. 422: the action refused, the request was fine to retry
        // once the cause is fixed; it is not a server failure.
        Err(message) => {
            tracing::warn!(action = %key, table = %table, %message, "umbral-admin: api action refused");
            Err(ApiError::Validation {
                fields: Default::default(),
                non_field: vec![message],
            })
        }
    }
}

// ---------------------------------------------------------------------------
// Selecting rows
// ---------------------------------------------------------------------------

fn invalid(field: &str, message: &str) -> ApiError {
    let mut fields = std::collections::BTreeMap::new();
    fields.insert(field.to_string(), vec![message.to_string()]);
    ApiError::Validation {
        fields,
        non_field: Vec::new(),
    }
}

fn parse_selection(body: &Bytes) -> Result<Selection, ApiError> {
    let Value::Object(map) = serde_json::from_slice::<Value>(body).map_err(|e| {
        ApiError::BadRequest(format!("The request body must be a JSON object: {e}"))
    })?
    else {
        return Err(ApiError::BadRequest(
            "The request body must be a JSON object.".to_string(),
        ));
    };

    match (map.get("ids"), map.get("all_matching")) {
        (Some(_), Some(_)) => Err(invalid(
            "all_matching",
            "Send either `ids` or `all_matching`, not both.",
        )),
        (None, None) => Err(invalid("ids", "Select rows with `ids` or `all_matching`.")),
        (Some(ids), None) => {
            let Value::Array(items) = ids else {
                return Err(invalid("ids", "Expected a list of ids."));
            };
            if items.is_empty() {
                return Err(invalid("ids", "Select at least one row."));
            }
            if items.len() > ALL_MATCHING_CAP {
                return Err(invalid("ids", &too_many()));
            }
            let mut out: Vec<String> = Vec::with_capacity(items.len());
            for item in items {
                let Some(id) = scalar_id(item) else {
                    return Err(invalid("ids", "Every id must be a string or a number."));
                };
                if !out.contains(&id) {
                    out.push(id);
                }
            }
            Ok(Selection::Ids(out))
        }
        (None, Some(all)) => parse_all_matching(all),
    }
}

fn parse_all_matching(value: &Value) -> Result<Selection, ApiError> {
    let Value::Object(all) = value else {
        return Err(invalid("all_matching", "Expected an object."));
    };
    let search = match all.get("search") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) if s.trim().is_empty() => None,
        Some(Value::String(s)) => Some(s.clone()),
        Some(_) => return Err(invalid("all_matching.search", "Expected a string.")),
    };
    let trash = match all.get("trash") {
        None | Some(Value::Null) => false,
        Some(Value::Bool(flag)) => *flag,
        Some(_) => return Err(invalid("all_matching.trash", "Expected true or false.")),
    };
    let mut filters = Vec::new();
    match all.get("filters") {
        None | Some(Value::Null) => {}
        Some(Value::Object(by_field)) => {
            for (field, raw) in by_field {
                let key = format!("all_matching.filters.{field}");
                match raw {
                    Value::Null => {}
                    Value::String(s) if s.is_empty() => {}
                    Value::String(s) => {
                        filters.push(ColumnFilter::from_comma_list(field.clone(), s));
                    }
                    Value::Array(items) => {
                        let parts: Option<Vec<String>> = items.iter().map(scalar_id).collect();
                        let Some(parts) = parts else {
                            return Err(invalid(&key, "Expected a value or a list of values."));
                        };
                        if !parts.is_empty() {
                            filters.push(ColumnFilter::new(field.clone(), parts));
                        }
                    }
                    _ => return Err(invalid(&key, "Expected a value or a list of values.")),
                }
            }
        }
        Some(_) => return Err(invalid("all_matching.filters", "Expected an object.")),
    }
    Ok(Selection::AllMatching {
        search,
        filters,
        trash,
    })
}

fn too_many() -> String {
    format!("More than {} rows. Narrow the selection.", format_cap())
}

fn format_cap() -> String {
    // 10,000
    let n = ALL_MATCHING_CAP.to_string();
    let (head, tail) = n.split_at(n.len() - 3);
    format!("{head},{tail}")
}

/// The primary keys of the selected rows (strings, in a stable order).
async fn resolve_rows(
    cx: &ModelCx,
    cfg: Option<&crate::config::AdminConfig>,
    selection: Selection,
) -> Result<Vec<String>, ApiError> {
    let meta = &cx.meta;
    let pk = pk_column(meta).ok_or_else(|| {
        tracing::error!(table = %meta.table, "umbral-admin: api action: model has no primary key");
        ApiError::Internal
    })?;
    let fail = |what: &str, e: umbral::orm::DynError| {
        tracing::error!(table = %meta.table, error = %e, "umbral-admin: api action: {what} failed");
        ApiError::Internal
    };

    match selection {
        Selection::Ids(ids) => {
            // Which of the named rows exist. The trash is included: the trash
            // actions (`restore_selected`, `delete_permanently`) address rows
            // a plain query would hide.
            let found = DynQuerySet::for_meta(meta)
                .with_deleted()
                .select_cols(std::slice::from_ref(&pk.name))
                .filter_in_strings(&pk.name, &ids)
                .fetch_as_strings()
                .await
                .map_err(|e| fail("selecting rows", e))?;
            let have: std::collections::HashSet<String> = found
                .into_iter()
                .filter_map(|mut row| row.remove(&pk.name))
                .collect();
            Ok(ids.into_iter().filter(|id| have.contains(id)).collect())
        }
        Selection::AllMatching {
            search,
            filters,
            trash,
        } => {
            // A filter or search the admin cannot honour is refused, never
            // dropped: dropping it would run the action on every row.
            let refuse = |refusal| ApiError::Validation {
                fields: refusal_fields(
                    refusal,
                    |f| format!("all_matching.filters.{f}"),
                    "all_matching.search",
                ),
                non_field: Vec::new(),
            };
            let counting =
                list_queryset(meta, search.as_deref(), cfg, &filters, trash).map_err(refuse)?;
            let total = counting
                .count()
                .await
                .map_err(|e| fail("counting rows", e))?;
            if total as usize > ALL_MATCHING_CAP {
                // Nothing has run: an action never reaches an unbounded set.
                return Err(ApiError::Validation {
                    fields: Default::default(),
                    non_field: vec![format!(
                        "More than {} rows match; narrow the filter.",
                        format_cap()
                    )],
                });
            }
            let fetching =
                list_queryset(meta, search.as_deref(), cfg, &filters, trash).map_err(refuse)?;
            let rows = fetching
                .select_cols(std::slice::from_ref(&pk.name))
                .order_by_col(&pk.name, false)
                .limit(ALL_MATCHING_CAP as u64)
                .fetch_as_strings()
                .await
                .map_err(|e| fail("selecting rows", e))?;
            Ok(rows
                .into_iter()
                .filter_map(|mut row| row.remove(&pk.name))
                .collect())
        }
    }
}

// ---------------------------------------------------------------------------
// Answering
// ---------------------------------------------------------------------------

/// The JSON form of a handler's result (everything but a download).
fn result_json(key: &str, result: ActionResult) -> Value {
    match result {
        ActionResult::Toast { message, level } => {
            json!({ "kind": "toast", "level": level.as_str(), "message": message })
        }
        ActionResult::RefreshTable => json!({ "kind": "refresh" }),
        ActionResult::OpenRecord { table, id } => {
            json!({ "kind": "open_record", "table": table, "id": id })
        }
        // The deprecated variant still answers: it is mapped to `open_record`,
        // with the id as a string like every other primary key on the wire.
        #[allow(deprecated)]
        ActionResult::OpenSheet { table, id } => {
            json!({ "kind": "open_record", "table": table, "id": id.to_string() })
        }
        ActionResult::Redirect { url } => match safe_redirect(&url) {
            Some(path) => json!({ "kind": "redirect", "url": path }),
            None => {
                // The handler has already run, so this is not a failure to
                // report as one (a retry would run it twice): tell the user
                // what happened, and tell the developer loudly.
                tracing::error!(
                    action = %key,
                    url = %url,
                    "umbral-admin: an action returned a Redirect to a target that is not a same-origin path; it was not followed"
                );
                json!({ "kind": "toast", "level": "warning", "message": REDIRECT_REJECTED })
            }
        },
        // Handled before this is called; a download is the response itself.
        ActionResult::Download { .. } => {
            json!({ "kind": "toast", "level": "info", "message": "Done." })
        }
    }
}

/// `Some(url)` only for a same-origin path: it starts with one `/`, is not
/// scheme-relative (`//host`), and holds nothing a browser would reinterpret.
///
/// A backslash is read as a slash by browsers (`/\host` is `//host`), and tabs
/// and newlines are silently dropped inside a URL (`/<tab>/host` is `//host`),
/// so neither is allowed anywhere.
pub(crate) fn safe_redirect(url: &str) -> Option<&str> {
    let rest = url.strip_prefix('/')?;
    if rest.starts_with('/') {
        return None;
    }
    if url.chars().any(|c| c.is_control() || c == '\\') {
        return None;
    }
    Some(url)
}

/// The response for a download: the file itself, with a filename a header can
/// carry whatever the handler passed.
fn file_response(key: &str, filename: &str, content_type: &str, bytes: Vec<u8>) -> Response {
    let mut name: String = filename
        .chars()
        .map(|c| {
            if c.is_ascii_graphic() && c != '"' && c != '\\' || c == ' ' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if name.trim().is_empty() {
        name = "download".to_string();
    }
    let content_type = HeaderValue::from_str(content_type).unwrap_or_else(|_| {
        tracing::warn!(
            action = %key,
            "umbral-admin: an action returned a Content-Type that is not a valid header value; sending application/octet-stream"
        );
        HeaderValue::from_static("application/octet-stream")
    });
    // ASCII graphic characters only, so this cannot fail.
    let disposition = HeaderValue::from_str(&format!("attachment; filename=\"{name}\""))
        .unwrap_or_else(|_| HeaderValue::from_static("attachment"));
    let mut response = (StatusCode::OK, bytes).into_response();
    let headers = response.headers_mut();
    headers.insert(CONTENT_TYPE, content_type);
    headers.insert(CONTENT_DISPOSITION, disposition);
    headers.insert(
        HeaderName::from_static("x-content-type-options"),
        HeaderValue::from_static("nosniff"),
    );
    response
}

/// Write the audit entry for a run: `action:<key>`, naming the first row (like
/// the template dispatcher) and summarising the rest.
async fn audit(cx: &ModelCx, key: &str, pks: &[String], failure: Option<&str>) {
    let shown: Vec<&str> = pks.iter().take(AUDIT_IDS).map(String::as_str).collect();
    let more = pks.len().saturating_sub(AUDIT_IDS);
    let ids = if more > 0 {
        format!("{shown:?} and {more} more")
    } else {
        format!("{shown:?}")
    };
    let summary = match failure {
        None => format!("ran action `{key}` on {} #{ids} (via api)", cx.meta.table),
        Some(why) => format!("action `{key}` on {} failed: {why}", cx.meta.table),
    };
    crate::models::log(
        cx.user.id,
        &format!("action:{key}"),
        &cx.meta.table,
        pks.first().cloned(),
        &summary,
    )
    .await;
}

#[cfg(test)]
mod tests {
    use super::{deleted_message, safe_redirect};

    #[test]
    fn a_same_origin_path_is_followed() {
        assert_eq!(safe_redirect("/admin/post/"), Some("/admin/post/"));
        assert_eq!(safe_redirect("/"), Some("/"));
        assert_eq!(
            safe_redirect("/admin/post/3?tab=history#top"),
            Some("/admin/post/3?tab=history#top")
        );
    }

    #[test]
    fn anything_that_could_leave_the_origin_is_not() {
        for url in [
            "",
            "admin/post/",
            "https://evil.example/",
            "http://evil.example/",
            "//evil.example/",
            "///evil.example/",
            "/\\evil.example/",
            "/admin\\..\\x",
            "javascript:alert(1)",
            "data:text/html,x",
            "/\t/evil.example/",
            "/\n/evil.example/",
            "/\r\n/evil.example/",
            "/admin/\u{0}",
        ] {
            assert_eq!(safe_redirect(url), None, "{url:?} must not be followed");
        }
    }

    #[test]
    fn the_delete_sentence_names_the_thing_not_a_count_of_records() {
        assert_eq!(deleted_message(1, "Brand", "Brands"), "Deleted the brand.");
        assert_eq!(deleted_message(2, "Brand", "Brands"), "Deleted 2 brands.");
        assert_eq!(
            deleted_message(1, "Order line", "Order lines"),
            "Deleted the order line."
        );
        // Nothing left to delete by the time it ran: still plural, still named.
        assert_eq!(deleted_message(0, "Brand", "Brands"), "Deleted 0 brands.");
        // A developer's own label, with an acronym kept.
        assert_eq!(
            deleted_message(3, "API token", "API tokens"),
            "Deleted 3 API tokens."
        );
        assert!(
            !deleted_message(2, "Brand", "Brands").contains("record"),
            "no `record(s)`"
        );
    }
}
