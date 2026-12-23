//! `GET <admin base>/api/system/…` — read-only facts about the running app,
//! for superusers: which plugins are installed and what each one owns, and
//! where every plugin's migrations stand.
//!
//! Nothing here is written or invented. The plugin list, dependencies and
//! commands come from what `App::build()` recorded
//! (`umbral::migrate::plugin_info`), the models from the model registry, the
//! migration state from the same report `umbral showmigrations` prints, and the
//! custom views from the admin's own registrations. Where the framework does
//! not know a fact (a view's owning plugin, a plugin's version), the response
//! does not carry it.
//!
//! These endpoints expose how the app is assembled, so they are
//! superuser-only (403 `forbidden` for other staff), matching the sidebar's
//! System group.

use std::collections::HashMap;

use axum::Router;
use axum::extract::State;
use axum::routing::get;
use serde_json::{Value, json};
use umbral::migrate::{DriftReport, MigrationEntry, MigrationStatus};
use umbral::routes::RouteSpec;
use umbral::web::{HeaderMap, Json};

use super::error::ApiError;
use super::{catalog, gate, labels, sidebar};
use crate::AdminState;
use crate::discovery::discover_models;

/// Mount the system endpoints under `<base>/api/`. All are superuser-only.
pub(crate) fn mount(router: Router<AdminState>, base: &str) -> Router<AdminState> {
    router
        .route(&format!("{base}/api/system/plugins"), get(plugins))
        .route(&format!("{base}/api/system/migrations"), get(migrations))
        .route(&format!("{base}/api/system/databases"), get(databases))
}

/// This module's routes for the dev-mode route list (the companion of [`mount`]).
pub(crate) fn route_specs(base: &str) -> Vec<RouteSpec> {
    let at = |suffix: &str| format!("{base}/api{suffix}");
    vec![
        RouteSpec::new(at("/system/plugins"), vec!["GET"]),
        RouteSpec::new(at("/system/migrations"), vec!["GET"]),
        RouteSpec::new(at("/system/databases"), vec!["GET"]),
    ]
}

/// The signed-in superuser, or the envelope that says why not: 401 with no
/// session, 403 for staff who are not superusers.
async fn superuser(headers: &HeaderMap) -> Result<umbral_auth::AuthUser, ApiError> {
    let user = gate::staff(headers).await?;
    if user.is_superuser {
        Ok(user)
    } else {
        Err(ApiError::Forbidden("Superuser access required."))
    }
}

/// The wire name of a migration's state. These four are exactly the states
/// the migration engine distinguishes; none is merged or renamed.
fn status_key(status: &MigrationStatus) -> &'static str {
    match status {
        MigrationStatus::Applied => "applied",
        MigrationStatus::Pending => "pending",
        MigrationStatus::OutOfOrder => "out_of_order",
        MigrationStatus::AppliedButMissing => "applied_but_missing",
    }
}

/// How many of `entries` are in each state.
fn counts_json(entries: &[&MigrationEntry]) -> Value {
    let count = |wanted: MigrationStatus| entries.iter().filter(|e| e.status == wanted).count();
    json!({
        "applied": count(MigrationStatus::Applied),
        "pending": count(MigrationStatus::Pending),
        "out_of_order": count(MigrationStatus::OutOfOrder),
        "applied_but_missing": count(MigrationStatus::AppliedButMissing),
    })
}

fn entries_json(entries: &[&MigrationEntry]) -> Vec<Value> {
    entries
        .iter()
        .map(|e| json!({ "name": e.name, "status": status_key(&e.status) }))
        .collect()
}

/// The report's entries grouped by the plugin they belong to.
fn by_plugin(report: &DriftReport) -> HashMap<&str, Vec<&MigrationEntry>> {
    let mut grouped: HashMap<&str, Vec<&MigrationEntry>> = HashMap::new();
    for entry in &report.entries {
        grouped
            .entry(entry.plugin.as_str())
            .or_default()
            .push(entry);
    }
    grouped
}

/// `GET system/plugins` — every installed plugin, in the order the migration
/// engine walks them (dependencies first, the implicit `app` plugin last).
///
/// Each plugin carries the plugins it depends on, the models it owns (as
/// `{ table, label }`, the label the sidebar shows; every model is reachable
/// in the admin, so each is a link target), the commands it adds, and its
/// migration state. Custom views are one top-level list: the framework records
/// no owning plugin for a view, so none is claimed.
///
/// A plugin's `migrations` is `null`, and `migrations_available` is `false`,
/// when the migration report could not be built (the cause is logged). The
/// plugin and model listing does not depend on it, so it is still served.
pub(crate) async fn plugins(
    State(state): State<AdminState>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    let user = superuser(&headers).await?;

    let report = match umbral::migrate::drift_report().await {
        Ok(report) => Some(report),
        Err(e) => {
            tracing::error!(
                error = %e,
                "umbral-admin: api system/plugins: migration report failed"
            );
            None
        }
    };
    let grouped = report.as_ref().map(by_plugin);

    // Labels exactly as the sidebar shows them (see `sidebar`).
    let sidebar_labels = sidebar::labels_by_table(&state, &user);

    // Models by their TRUE owner (not by who registered them with the admin),
    // sorted by label. Every model is reachable in the admin, so each one is a
    // link target.
    let mut models: HashMap<String, Vec<(String, Value)>> = HashMap::new();
    for (owner, meta) in discover_models() {
        let label = sidebar_labels
            .get(&meta.table)
            .cloned()
            .unwrap_or_else(|| labels::humanize(&meta.display));
        let model = json!({ "table": meta.table, "label": label });
        models.entry(owner).or_default().push((label, model));
    }

    let plugins: Vec<Value> = umbral::migrate::plugin_info()
        .into_iter()
        .enumerate()
        .map(|(index, info)| {
            let mut owned = models.remove(&info.name).unwrap_or_default();
            owned.sort_by(|a, b| a.0.cmp(&b.0));
            let owned: Vec<Value> = owned.into_iter().map(|(_, model)| model).collect();

            let migrations = match &grouped {
                Some(grouped) => {
                    let entries = grouped
                        .get(info.name.as_str())
                        .map(Vec::as_slice)
                        .unwrap_or(&[]);
                    json!({ "counts": counts_json(entries), "entries": entries_json(entries) })
                }
                None => Value::Null,
            };
            let commands: Vec<Value> = info
                .commands
                .iter()
                .map(|c| json!({ "name": c.name, "about": c.about }))
                .collect();

            json!({
                "name": info.name,
                "order": index + 1,
                "depends_on": info.dependencies,
                "models": owned,
                "commands": commands,
                "migrations": migrations,
            })
        })
        .collect();

    // The sidebar's own filter decides which views this viewer may open
    // (hidden ones never, permission-gated ones only with the codename).
    let views: Vec<Value> = crate::view::view_groups(&state, &user)
        .await
        .into_iter()
        .flat_map(|group| {
            let label = group["label"].clone();
            group["views"]
                .as_array()
                .cloned()
                .unwrap_or_default()
                .into_iter()
                .map(move |v| json!({ "path": v["slug"], "label": v["label"], "group": label }))
                .collect::<Vec<Value>>()
        })
        .collect();

    Ok(Json(json!({
        "plugins": plugins,
        "views": views,
        "migrations_available": report.is_some(),
    })))
}

/// `GET system/migrations` — where every installed plugin's migrations stand,
/// plus the drift the engine detects.
///
/// - `plugins`: each installed plugin that has at least one migration, in
///   migration order, with a count per state and its entries.
/// - `pending`: migrations on disk the database has not applied.
/// - `has_critical_drift`: the database records a migration whose file is
///   missing (the engine refuses to `migrate` over it without `--allow-drift`).
/// - `orphaned`: tracking rows that belong to a plugin that is no longer
///   installed.
///
/// Unlike `system/plugins`, this endpoint IS the migration report, so a report
/// that cannot be built is a 500 (cause logged), never an empty answer.
pub(crate) async fn migrations(headers: HeaderMap) -> Result<Json<Value>, ApiError> {
    superuser(&headers).await?;

    let report = umbral::migrate::drift_report().await.map_err(|e| {
        tracing::error!(
            error = %e,
            "umbral-admin: api system/migrations: migration report failed"
        );
        ApiError::Internal
    })?;

    let installed = umbral::migrate::plugin_order();
    let grouped = by_plugin(&report);
    let plugins: Vec<Value> = installed
        .iter()
        .filter_map(|name| {
            let entries = grouped.get(name.as_str())?;
            Some(json!({
                "plugin": name,
                "counts": counts_json(entries),
                "entries": entries_json(entries),
            }))
        })
        .collect();
    let orphaned: Vec<Value> = report
        .entries
        .iter()
        .filter(|e| !installed.contains(&e.plugin))
        .map(|e| json!({ "plugin": e.plugin, "name": e.name, "status": status_key(&e.status) }))
        .collect();

    Ok(Json(json!({
        "has_critical_drift": report.has_critical_drift(),
        "pending": report.pending().len(),
        "plugins": plugins,
        "orphaned": orphaned,
    })))
}

/// `GET system/databases` — every database the app registered at build, with
/// what the server and its connection pool report about it.
///
/// Each is `{ alias, default, backend, reachable, version, pool, extensions,
/// models }`:
///
/// - `pool` is `{ size, idle, max }`: connections open, idle, and the cap.
/// - `version` and `extensions` come from the server (Postgres lists its
///   installed extensions; SQLite has no such catalogue and reports none). When
///   the database cannot be reached, `reachable` is `false` and both are `null`:
///   "unknown", never an invented value. The cause is logged, not returned,
///   because a driver error can carry connection details.
/// - `models` is how many registered models are declared to live there.
///
/// Databases are probed concurrently, so one slow or dead database does not
/// delay the others by more than the longest wait. Pools registered at runtime
/// for database-per-tenant routing are not listed.
pub(crate) async fn databases(headers: HeaderMap) -> Result<Json<Value>, ApiError> {
    superuser(&headers).await?;

    let mut model_counts: HashMap<String, usize> = HashMap::new();
    for (_, meta) in discover_models() {
        *model_counts.entry(catalog::database_of(&meta)).or_default() += 1;
    }
    let probes = umbral::db::registered_aliases().into_iter().map(|alias| {
        let models = model_counts.get(&alias).copied().unwrap_or(0);
        async move { probe(umbral::db::pool_for_dispatched(&alias), &alias, models).await }
    });
    let databases = futures_util::future::join_all(probes).await;

    Ok(Json(json!({ "databases": databases })))
}

/// One database's entry for [`databases`], read from `pool`.
async fn probe(pool: &umbral::db::DbPool, alias: &str, models: usize) -> Value {
    let (version, extensions) =
        futures_util::future::join(pool.server_version(), pool.installed_extensions()).await;
    let version = match version {
        Ok(version) => Some(version),
        Err(e) => {
            tracing::warn!(
                alias,
                error = %e,
                "umbral-admin: api system/databases: server version failed"
            );
            None
        }
    };
    let reachable = version.is_some();
    let extensions = match extensions {
        Ok(list) if reachable => Some(
            list.into_iter()
                .map(|e| json!({ "name": e.name, "version": e.version }))
                .collect::<Vec<Value>>(),
        ),
        Ok(_) => None,
        Err(e) => {
            tracing::warn!(
                alias,
                error = %e,
                "umbral-admin: api system/databases: extension list failed"
            );
            None
        }
    };
    let stats = pool.stats();
    json!({
        "alias": alias,
        "default": alias == "default",
        "backend": pool.backend_name(),
        "reachable": reachable,
        "version": version,
        "pool": { "size": stats.size, "idle": stats.idle, "max": stats.max },
        "extensions": extensions,
        "models": models,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(plugin: &str, name: &str, status: MigrationStatus) -> MigrationEntry {
        MigrationEntry {
            plugin: plugin.to_string(),
            name: name.to_string(),
            status,
        }
    }

    #[test]
    fn counts_report_each_state_separately() {
        let entries = [
            entry("a", "0001_init", MigrationStatus::Applied),
            entry("a", "0002_more", MigrationStatus::Applied),
            entry("a", "0003_next", MigrationStatus::Pending),
            entry("a", "0000_stray", MigrationStatus::OutOfOrder),
            entry("a", "0004_gone", MigrationStatus::AppliedButMissing),
        ];
        let refs: Vec<&MigrationEntry> = entries.iter().collect();
        assert_eq!(
            counts_json(&refs),
            json!({
                "applied": 2,
                "pending": 1,
                "out_of_order": 1,
                "applied_but_missing": 1,
            })
        );
    }

    #[test]
    fn entries_keep_their_order_and_wire_names() {
        let entries = [
            entry("a", "0001_init", MigrationStatus::Applied),
            entry("a", "0002_gone", MigrationStatus::AppliedButMissing),
        ];
        let refs: Vec<&MigrationEntry> = entries.iter().collect();
        assert_eq!(
            entries_json(&refs),
            vec![
                json!({ "name": "0001_init", "status": "applied" }),
                json!({ "name": "0002_gone", "status": "applied_but_missing" }),
            ]
        );
    }

    async fn memory_pool(max: u32) -> umbral::db::DbPool {
        sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(max)
            .connect("sqlite::memory:")
            .await
            .expect("in-memory sqlite")
            .into()
    }

    #[tokio::test]
    async fn a_reachable_database_reports_its_version_pool_and_models() {
        let pool = memory_pool(2).await;
        let entry = probe(&pool, "default", 4).await;
        assert_eq!(entry["alias"], "default");
        assert_eq!(entry["default"], true);
        assert_eq!(entry["backend"], "sqlite");
        assert_eq!(entry["reachable"], true);
        assert!(
            entry["version"]
                .as_str()
                .is_some_and(|v| v.starts_with(|c: char| c.is_ascii_digit())),
            "{entry}"
        );
        assert_eq!(entry["pool"]["max"], 2);
        assert_eq!(entry["models"], 4);
        // SQLite has no extension catalogue: an empty list, not "unknown".
        assert_eq!(entry["extensions"], json!([]));
    }

    #[tokio::test]
    async fn an_unreachable_database_is_unknown_not_invented() {
        let sqlite = sqlx::sqlite::SqlitePoolOptions::new()
            .connect("sqlite::memory:")
            .await
            .expect("in-memory sqlite");
        sqlite.close().await;
        let entry = probe(&umbral::db::DbPool::from(sqlite), "replica", 0).await;
        assert_eq!(entry["alias"], "replica");
        assert_eq!(entry["default"], false);
        assert_eq!(entry["reachable"], false);
        assert_eq!(entry["version"], Value::Null);
        assert_eq!(entry["extensions"], Value::Null);
        // The pool's own numbers need no query, so they are still reported.
        assert!(entry["pool"]["max"].is_number(), "{entry}");
    }

    #[test]
    fn grouping_splits_a_report_by_plugin() {
        let report = DriftReport {
            entries: vec![
                entry("auth", "0001_init", MigrationStatus::Applied),
                entry("blog", "0001_init", MigrationStatus::Pending),
                entry("auth", "0002_more", MigrationStatus::Applied),
            ],
        };
        let grouped = by_plugin(&report);
        assert_eq!(grouped["auth"].len(), 2);
        assert_eq!(grouped["blog"].len(), 1);
        assert!(!grouped.contains_key("app"));
    }
}
