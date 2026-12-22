//! `GET <admin base>/api/nav` — the sidebar tree, filtered on the server.
//!
//! Models are grouped under the plugin that owns them and each carries what
//! the viewer may do with it. A model the viewer may not view is absent, not
//! disabled: the client only ever learns about what it can open. Custom views
//! follow, grouped by their `.with_group(..)`.
//!
//! Row counts cost one `COUNT(*)` per model, so they are opt-in
//! (`?counts=1`), computed concurrently, and a count that fails is reported
//! as `null` (and logged) rather than failing the whole sidebar.

use std::collections::HashMap;

use axum::extract::{Query, State};
use serde_json::{Value, json};
use umbral::orm::DynQuerySet;
use umbral::web::{HeaderMap, Json};

use super::error::ApiError;
use super::gate;
use crate::AdminState;
use crate::permcheck::{self, AdminPerms};
use crate::registry::App;

pub(crate) async fn nav(
    State(state): State<AdminState>,
    headers: HeaderMap,
    Query(params): Query<HashMap<String, String>>,
) -> Result<Json<Value>, ApiError> {
    let user = gate::staff(&headers).await?;
    let codenames = permcheck::viewer_codenames(&user).await;
    let apps = state.registry.apps(&user, codenames.as_ref());

    let want_counts = matches!(params.get("counts").map(String::as_str), Some("1" | "true"));
    let counts = if want_counts {
        row_counts(&apps).await
    } else {
        HashMap::new()
    };

    let apps_json: Vec<Value> = apps
        .iter()
        .map(|app| {
            let models: Vec<Value> = app
                .models
                .iter()
                .map(|reg| {
                    let perms =
                        AdminPerms::for_viewer(codenames.as_ref(), &reg.plugin, &reg.model.table);
                    let mut model = json!({
                        "table": reg.model.table,
                        "label": reg.label,
                        "icon": reg.icon.clone().unwrap_or_else(|| "database".to_string()),
                        "perms": {
                            "view": perms.can_view,
                            "add": perms.can_add,
                            "change": perms.can_change,
                            "delete": perms.can_delete,
                        },
                    });
                    if want_counts {
                        model["count"] = match counts.get(&reg.model.table) {
                            Some(Some(n)) => json!(n),
                            _ => Value::Null,
                        };
                    }
                    model
                })
                .collect();
            json!({ "plugin": app.plugin, "label": app.label, "models": models })
        })
        .collect();

    // The template sidebar already decides which custom views a viewer sees
    // (hidden ones never, permission-gated ones only with the codename) and
    // how they group. Reuse that so the two surfaces cannot disagree; only the
    // shape changes: a view's identity is its `path` (the legacy `href` is a
    // template-admin URL and is dropped).
    let views: Vec<Value> = crate::view::view_groups(&state, &user)
        .await
        .into_iter()
        .map(|group| {
            let views: Vec<Value> = group["views"]
                .as_array()
                .map(|vs| {
                    vs.iter()
                        .map(|v| {
                            json!({ "path": v["slug"], "label": v["label"], "icon": v["icon"] })
                        })
                        .collect()
                })
                .unwrap_or_default();
            json!({ "label": group["label"], "views": views })
        })
        .collect();

    Ok(Json(json!({ "apps": apps_json, "views": views })))
}

/// `COUNT(*)` for every listed model, concurrently. `None` marks a model
/// whose count could not be taken (logged, never silently zero).
async fn row_counts(apps: &[App]) -> HashMap<String, Option<i64>> {
    let tables: Vec<&str> = apps
        .iter()
        .flat_map(|app| app.models.iter().map(|reg| reg.model.table.as_str()))
        .collect();
    let counted = tables.into_iter().map(|table| async move {
        let count = match crate::discovery::find_model(table) {
            Some((_, meta)) => match DynQuerySet::for_meta(&meta).count().await {
                Ok(n) => Some(n),
                Err(e) => {
                    tracing::warn!(table, error = %e, "umbral-admin: api nav: row count failed");
                    None
                }
            },
            None => None,
        };
        (table.to_string(), count)
    });
    futures_util::future::join_all(counted)
        .await
        .into_iter()
        .collect()
}
