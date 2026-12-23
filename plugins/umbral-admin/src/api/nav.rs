//! `GET <admin base>/api/nav` — the sidebar tree, filtered on the server.
//!
//! Models are grouped under the plugin that OWNS them and each carries what
//! the viewer may do with it. A model the viewer may not view is absent, not
//! disabled: the client only ever learns about what it can open. Custom views
//! follow, grouped by their `.with_group(..)`.
//!
//! The owner, not the registration, decides both the grouping and the
//! permission codename (`<owner>.view_<table>`), because that is what every
//! model endpoint enforces. A model registered through `AdminPlugin::register`
//! is recorded under the placeholder plugin `"admin"`; trusting that would list
//! it under a phantom group and gate it on a codename that does not exist.
//!
//! Row counts cost one `COUNT(*)` per model, so they are opt-in
//! (`?counts=1`), computed concurrently, and a count that fails is reported
//! as `null` (and logged) rather than failing the whole sidebar.

use std::cmp::Ordering;
use std::collections::{BTreeMap, HashMap};

use axum::extract::{Query, State};
use serde_json::{Value, json};
use umbral::migrate::ModelMeta;
use umbral::orm::DynQuerySet;
use umbral::web::{HeaderMap, Json};

use super::error::ApiError;
use super::gate;
use super::labels;
use crate::AdminState;
use crate::discovery::discover_models;
use crate::permcheck::{self, AdminPerms};
use crate::registry::AdminRegistration;

/// One model the viewer may see, with what they may do with it.
struct Listed<'a> {
    reg: &'a AdminRegistration,
    perms: AdminPerms,
}

pub(crate) async fn nav(
    State(state): State<AdminState>,
    headers: HeaderMap,
    Query(params): Query<HashMap<String, String>>,
) -> Result<Json<Value>, ApiError> {
    let user = gate::staff(&headers).await?;
    let codenames = permcheck::viewer_codenames(&user).await;

    // Every registered model with its true owner and metadata, gathered ONCE
    // (`find_model` clones every model's metadata per call).
    let discovered = discover_models();
    let metas: HashMap<&str, (&str, &ModelMeta)> = discovered
        .iter()
        .map(|(plugin, meta)| (meta.table.as_str(), (plugin.as_str(), meta)))
        .collect();

    // Unfiltered here (`None`): the registry would filter on the registration's
    // plugin, which is wrong for an explicit `register(..)`. We filter by owner.
    let registered = state.registry.apps(&user, None);
    let mut groups: BTreeMap<String, Vec<Listed>> = BTreeMap::new();
    for app in &registered {
        for reg in &app.models {
            let table = reg.model.table.as_str();
            let owner = metas
                .get(table)
                .map(|(plugin, _)| *plugin)
                .unwrap_or(reg.plugin.as_str());
            let perms = match metas.get(table) {
                Some((_, meta)) => AdminPerms::for_model(codenames.as_ref(), owner, meta),
                None => AdminPerms::for_viewer(codenames.as_ref(), owner, table),
            };
            if !perms.can_view {
                continue;
            }
            groups
                .entry(owner.to_string())
                .or_default()
                .push(Listed { reg, perms });
        }
    }
    for models in groups.values_mut() {
        models.sort_by(|a, b| a.reg.label.cmp(&b.reg.label));
    }
    // Named plugins alphabetically, the implicit `app` bucket last.
    let mut owners: Vec<&String> = groups.keys().collect();
    owners.sort_by(|a, b| match (a.as_str(), b.as_str()) {
        ("app", "app") => Ordering::Equal,
        ("app", _) => Ordering::Greater,
        (_, "app") => Ordering::Less,
        _ => a.cmp(b),
    });

    let want_counts = matches!(params.get("counts").map(String::as_str), Some("1" | "true"));
    let counts = if want_counts {
        let tables: Vec<&str> = groups
            .values()
            .flatten()
            .map(|l| l.reg.model.table.as_str())
            .collect();
        row_counts(tables, &metas).await
    } else {
        HashMap::new()
    };

    let apps_json: Vec<Value> = owners
        .iter()
        .map(|owner| {
            let models: Vec<Value> = groups[owner.as_str()]
                .iter()
                .map(|listed| {
                    let reg = listed.reg;
                    let perms = &listed.perms;
                    let mut model = json!({
                        "table": reg.model.table,
                        "label": reg.label,
                        "icon": reg.icon.clone().unwrap_or_else(|| "table".to_string()),
                        "perms": {
                            "view": perms.can_view,
                            "add": perms.can_add,
                            "change": perms.can_change,
                            "delete": perms.can_delete,
                        },
                    });
                    if want_counts {
                        model["count"] = match counts.get(reg.model.table.as_str()) {
                            Some(Some(n)) => json!(n),
                            _ => Value::Null,
                        };
                    }
                    model
                })
                .collect();
            json!({ "plugin": owner, "label": labels::plugin_title(owner), "models": models })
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

/// `COUNT(*)` for each listed table, concurrently. `None` marks a model whose
/// count could not be taken (logged, never silently zero).
async fn row_counts(
    tables: Vec<&str>,
    metas: &HashMap<&str, (&str, &ModelMeta)>,
) -> HashMap<String, Option<i64>> {
    let counted = tables.into_iter().map(|table| async move {
        let count = match metas.get(table) {
            Some((_, meta)) => match DynQuerySet::for_meta(meta).count().await {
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
