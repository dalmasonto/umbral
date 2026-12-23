//! `PATCH <admin base>/api/prefs`: the signed-in person's own preferences.
//!
//! The bootstrap document already tells a client the viewer's `prefs`; this is
//! how a client changes them, so the sidebar, the theme and the columns a person
//! turned off follow them across devices instead of living in one browser.
//!
//! The body is any subset of:
//!
//! - `theme`: `"light"`, `"dark"` or `"system"`;
//! - `density`: `"comfortable"` or `"compact"`;
//! - `sidebar_collapsed`: a boolean;
//! - `hidden_columns`: `{ "<table>": ["<column>", ...] }`, the columns this person
//!   hid on each list. A table named here has its list REPLACED (`[]` shows every
//!   column again); tables not named are left alone.
//!
//! Everything is checked before anything is saved, every problem is reported at
//! once, and one `422` keeps the whole change out: a half-applied preference is
//! worse than a refused one. A table or column that does not exist (or a table the
//! person may not view) is refused in the same words, so the answer cannot be used
//! to find a model that is hidden from them.
//!
//! The answer is the preferences as they are now, in the bootstrap's own shape.
//! Only the viewer's own row is ever read or written.

use std::collections::BTreeMap;

use axum::body::Bytes;
use axum::extract::State;
use serde_json::{Map, Value, json};
use umbral::web::{HeaderMap, Json};

use super::error::ApiError;
use super::{csrf, gate, model};
use crate::AdminState;
use crate::discovery::find_model;
use crate::models;
use crate::permcheck::{AdminPerms, viewer_codenames};

const THEMES: [&str; 3] = ["light", "dark", "system"];
const DENSITIES: [&str; 2] = ["comfortable", "compact"];
const KEYS: [&str; 4] = ["theme", "density", "sidebar_collapsed", "hidden_columns"];

fn flag(problems: &mut BTreeMap<String, Vec<String>>, at: &str, message: &str) {
    problems
        .entry(at.to_string())
        .or_default()
        .push(message.to_string());
}

/// What the body asks to change, once every part of it has been checked.
#[derive(Default)]
struct Change {
    theme: Option<String>,
    density: Option<String>,
    sidebar_collapsed: Option<bool>,
    /// `(table, columns to hide)`, in the order the body named them.
    hidden_columns: Vec<(String, Vec<String>)>,
}

/// `value` as one of `allowed`, or a problem on `field`.
fn one_of(
    problems: &mut BTreeMap<String, Vec<String>>,
    field: &str,
    value: &Value,
    allowed: &[&str],
) -> Option<String> {
    match value.as_str() {
        Some(s) if allowed.contains(&s) => Some(s.to_string()),
        _ => {
            flag(
                problems,
                field,
                &format!("Must be one of: {}.", allowed.join(", ")),
            );
            None
        }
    }
}

/// `PATCH /api/prefs`: change the viewer's preferences.
pub(crate) async fn patch(
    State(state): State<AdminState>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Json<Value>, ApiError> {
    csrf::verify(&headers)?;
    let user = gate::staff(&headers).await?;
    let body: Map<String, Value> = match serde_json::from_slice::<Value>(&body) {
        Ok(Value::Object(map)) => map,
        _ => {
            return Err(ApiError::BadRequest(
                "The request body must be a JSON object.".to_string(),
            ));
        }
    };

    let mut problems: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut change = Change::default();
    for key in body.keys().filter(|k| !KEYS.contains(&k.as_str())) {
        flag(&mut problems, key, "Unknown field.");
    }
    if let Some(v) = body.get("theme") {
        change.theme = one_of(&mut problems, "theme", v, &THEMES);
    }
    if let Some(v) = body.get("density") {
        change.density = one_of(&mut problems, "density", v, &DENSITIES);
    }
    if let Some(v) = body.get("sidebar_collapsed") {
        match v.as_bool() {
            Some(b) => change.sidebar_collapsed = Some(b),
            None => flag(&mut problems, "sidebar_collapsed", "Must be true or false."),
        }
    }
    if let Some(v) = body.get("hidden_columns") {
        check_hidden_columns(&state, &user, v, &mut change, &mut problems).await;
    }
    if !problems.is_empty() {
        return Err(ApiError::Validation {
            fields: problems,
            non_field: Vec::new(),
        });
    }

    let mut prefs = models::fetch_or_default(user.id).await.map_err(|e| {
        tracing::error!(error = %e, "umbral-admin: api prefs: reading the preferences failed");
        ApiError::Internal
    })?;
    if let Some(theme) = change.theme {
        prefs.theme = theme;
    }
    if let Some(density) = change.density {
        prefs.density = density;
    }
    if let Some(collapsed) = change.sidebar_collapsed {
        prefs.sidebar_collapsed = collapsed;
    }
    for (table, columns) in &change.hidden_columns {
        models::set_hidden_columns_in(&mut prefs, table, columns).map_err(|e| {
            tracing::error!(error = %e, table, "umbral-admin: api prefs: encoding the hidden columns failed");
            ApiError::Internal
        })?;
    }
    let saved = models::upsert(prefs).await.map_err(|e| {
        tracing::error!(error = %e, "umbral-admin: api prefs: saving the preferences failed");
        ApiError::Internal
    })?;
    Ok(Json(json!({
        "theme": saved.theme,
        "density": saved.density,
        "sidebar_collapsed": saved.sidebar_collapsed,
        "hidden_columns": models::hidden_columns_of(&saved),
    })))
}

/// Check `hidden_columns` against the models the viewer may open and the
/// columns each one lists. Problems are keyed `hidden_columns.<table>`.
async fn check_hidden_columns(
    state: &AdminState,
    user: &umbral_auth::AuthUser,
    value: &Value,
    change: &mut Change,
    problems: &mut BTreeMap<String, Vec<String>>,
) {
    let Some(tables) = value.as_object() else {
        flag(
            problems,
            "hidden_columns",
            "Must be an object of table names to lists of column names.",
        );
        return;
    };
    let codenames = viewer_codenames(user).await;
    for (table, columns) in tables {
        let at = format!("hidden_columns.{table}");
        let listed = match find_model(table) {
            Some((plugin, meta))
                if AdminPerms::for_viewer(codenames.as_ref(), &plugin, table).can_view =>
            {
                model::display_columns(&meta, state.config_for(table))
            }
            // A model that does not exist and one the viewer may not open are
            // refused in the same words.
            _ => {
                flag(problems, &at, "Unknown model.");
                continue;
            }
        };
        let Some(names) = columns.as_array() else {
            flag(problems, &at, "Must be a list of column names.");
            continue;
        };
        let mut hide: Vec<String> = Vec::with_capacity(names.len());
        for name in names {
            match name.as_str() {
                Some(name) if listed.iter().any(|c| c == name) => {
                    if !hide.iter().any(|h| h == name) {
                        hide.push(name.to_string());
                    }
                }
                Some(name) => flag(problems, &at, &format!("Unknown column `{name}`.")),
                None => flag(problems, &at, "Column names must be strings."),
            }
        }
        change.hidden_columns.push((table.clone(), hide));
    }
}
