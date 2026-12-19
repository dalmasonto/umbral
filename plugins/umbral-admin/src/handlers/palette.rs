//! `⌘K` command palette — the menu shell + the global record search.
//!
//! The palette renders a fixed set of models (jump targets), a fixed
//! command list (toggle theme, logout), and — when the user types a
//! 2+ character query — a debounced HTMX call back to
//! `/admin/api/palette/search?q=...` whose results overlay the
//! "Records" section.

use std::collections::HashMap;

use axum::extract::{Query, State};
use minijinja::context;
use umbral::orm::{DynQuerySet, SqlType};
use umbral::web::{HeaderMap, IntoResponse, Response, StatusCode};

use crate::AdminState;
use crate::auth::require_staff;
use crate::discovery::{discover_models, pk_column};
use crate::engine::render;
use crate::util::html_escape;
use crate::view::sidebar_apps;

/// `GET /admin/api/palette` — returns the command palette HTML
/// fragment. Jump targets = registered models from the sidebar; fixed
/// commands = toggle theme + logout.
pub(crate) async fn palette_fragment(
    State(state): State<AdminState>,
    headers: HeaderMap,
) -> Response {
    let user = match require_staff(&headers, "/admin/api/palette").await {
        Ok(u) => u,
        Err(r) => return r,
    };
    let sidebar = sidebar_apps(&state, &user).await;

    let models: Vec<serde_json::Value> = sidebar
        .into_iter()
        .flat_map(|app| app.models)
        .map(|r| {
            serde_json::json!({
                "table": r.table,
                "label": r.label,
                "icon": r.icon,
            })
        })
        .collect();

    let commands = vec![
        serde_json::json!({ "key": "toggle_theme", "label": "Toggle theme", "icon": "sun-moon" }),
        serde_json::json!({ "key": "logout",       "label": "Logout",       "icon": "log-out" }),
    ];

    match render(
        "admin/palette.html",
        context!(
            models   => models,
            commands => commands,
        ),
    ) {
        Ok(html) => html.into_response(),
        Err(e) => e.into_response(),
    }
}

/// `GET /admin/api/palette/search?q=<term>` — search across all
/// registered models that have `search_fields` configured and return
/// up to 10 matching rows as palette items.
///
/// Each model's match runs through [`DynQuerySet::search`] + a
/// `select_cols` projection over `[pk, label_col]` + `limit`.
pub(crate) async fn palette_search(
    State(state): State<AdminState>,
    headers: HeaderMap,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    let user = match require_staff(&headers, "/admin/api/palette/search").await {
        Ok(u) => u,
        Err(r) => return r,
    };
    let query_term = params.get("q").map(|s| s.as_str()).unwrap_or("").trim();
    if query_term.len() < 2 {
        return axum::response::Response::builder()
            .status(StatusCode::OK)
            .header("Content-Type", "text/html")
            .body(axum::body::Body::empty())
            .unwrap_or_else(|_| StatusCode::OK.into_response());
    }

    let mut html = String::new();
    let mut total_found = 0usize;
    const MAX_RESULTS: usize = 10;

    for (plugin_name, model) in discover_models() {
        if total_found >= MAX_RESULTS {
            break;
        }
        // WEB-7: the palette searches rows across every registered model.
        // Without a per-model gate any staff user could read row labels + PKs
        // (usernames, emails, …) for models they have no `view_<model>` right
        // to. Skip models the viewer can't view — mirrors the FK-picker /
        // sidebar gate (a no-permissions install still passes for every model).
        if !crate::permcheck::check(
            &user,
            &plugin_name,
            &model.table,
            crate::permcheck::Action::View,
        )
        .await
        {
            continue;
        }
        let cfg = state.config_for(&model.table);
        // Restrict global palette search to queryable (non-secret/private/
        // masked/sensitive) columns — mirrors the changelist fix (`gaps7 #9`).
        let search_fields = crate::rows::effective_search_fields_owned(cfg, &model);
        if search_fields.is_empty() {
            continue;
        }

        let pk = match pk_column(&model) {
            Some(p) => p.name.clone(),
            None => continue,
        };
        // Fallback label column: first *queryable* non-pk text column, else PK.
        let label_col = model
            .fields
            .iter()
            .find(|c| {
                !c.primary_key
                    && matches!(c.ty, SqlType::Text)
                    && crate::rows::is_queryable_col(c)
            })
            .map(|c| c.name.clone())
            .unwrap_or_else(|| pk.clone());

        let remaining = (MAX_RESULTS - total_found) as u64;
        // Prefer the model's `#[umbral(str = "...")]` (`str_template`) when
        // declared; otherwise project only `[pk, label_col]` for speed.
        // Only queryable columns are ever fetched so hidden/secret/private/
        // masked fields can never leak into the palette label.
        let rows: Vec<serde_json::Map<String, serde_json::Value>> = if model.str_template.is_some()
        {
            let select_cols: Vec<String> = model
                .fields
                .iter()
                .filter(|c| c.primary_key || crate::rows::is_queryable_col(c))
                .map(|c| c.name.clone())
                .collect();
            match DynQuerySet::for_meta(&model)
                .select_cols(&select_cols)
                .search(&search_fields, query_term)
                .limit(remaining)
                .fetch_as_json()
                .await
            {
                Ok(r) => r,
                Err(_) => continue,
            }
        } else {
            let select_cols = if pk == label_col {
                vec![pk.clone()]
            } else {
                vec![pk.clone(), label_col.clone()]
            };
            match DynQuerySet::for_meta(&model)
                .select_cols(&select_cols)
                .search(&search_fields, query_term)
                .limit(remaining)
                .fetch_as_json()
                .await
            {
                Ok(r) => r,
                Err(_) => continue,
            }
        };
        for row in rows {
            if total_found >= MAX_RESULTS {
                break;
            }
            let id = row
                .get(&pk)
                .map(|v| match v {
                    serde_json::Value::String(s) => s.clone(),
                    serde_json::Value::Null => String::new(),
                    other => other.to_string(),
                })
                .unwrap_or_default();
            let label = model
                .render_str(&row)
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .or_else(|| {
                    row.get(&label_col).and_then(|v| match v {
                        serde_json::Value::String(s) if !s.is_empty() => Some(s.clone()),
                        serde_json::Value::Null | serde_json::Value::String(_) => None,
                        other => Some(other.to_string()),
                    })
                })
                .unwrap_or_else(|| format!("#{id}"));
            let item_label = format!("{}: {}", model.name, label);
            let href = format!(
                "{}/{}/{}/sheet",
                crate::branding::current().base_path,
                model.table,
                id
            );
            html.push_str(&format!(
                r#"<li role="option" data-palette-href="{href}" class="palette-item flex items-center gap-sm px-lg py-sm cursor-pointer hover:bg-surface-container-high transition-colors group" onclick="umbral._paletteGo(this)" tabindex="-1">
  <div class="w-8 h-8 rounded-xl bg-primary-container/10 border border-primary/20 flex items-center justify-center flex-shrink-0">
    <i data-lucide="file-search" class="w-4 h-4 text-primary"></i>
  </div>
  <span class="text-body-md text-on-surface">{label}</span>
  <span class="ml-auto text-label-sm text-outline opacity-0 group-hover:opacity-100 transition-opacity">Open</span>
</li>"#,
                href = html_escape(&href),
                label = html_escape(&item_label),
            ));
            total_found += 1;
        }
    }

    axum::response::Response::builder()
        .status(StatusCode::OK)
        .header("Content-Type", "text/html")
        .body(axum::body::Body::from(html))
        .unwrap_or_else(|_| StatusCode::OK.into_response())
}
