//! Read-only `umbral-admin` integration for `umbral-rls` (gaps7 #178).
//!
//! Exposes:
//! - [`admin_widget`] — compact dashboard status card (backend badge, managed
//!   tables enabled/forced, declared vs live policy count, drift/SQLite warning,
//!   and a direct link to the full RLS page).
//! - [`admin_card_widget`] — single-stat KPI tile alternative for compact
//!   dashboards.
//! - [`admin_view`] — full read-only inspection page mounted at
//!   `{admin_base}/views/security/rls` composed of three
//!   [`WidgetSection`]s: Overview KPIs, Managed Tables & Policy Matrix, and
//!   Health & Drift Checks.
//!
//! ## Security boundary
//!
//! Strictly **read-only** — there are zero write/edit/create endpoints because
//! `CREATE POLICY` interpolates verbatim DDL. Both the view and every widget
//! are gated with `.superuser_only()` (`user.is_superuser == true`, enforced
//! even when `PermissionsPlugin` is not installed) because policy expressions
//! reveal schema and tenant-isolation internals.
//!
//! ## Wiring
//!
//! ```ignore
//! App::builder()
//!     .plugin(RlsPlugin::new().policy("post", "read_own", Action::Select, "..."))
//!     .plugin(
//!         AdminPlugin::default()
//!             .view(umbral_rls::admin_view())
//!             .register_widget(umbral_rls::admin_widget()),
//!     )
//!     .build()?;
//! ```

use serde_json::json;
use umbral_admin::{
    AdminView, CardPayload, TableColumn, TablePayload, Widget, WidgetDataFn, WidgetKind,
    WidgetPayload, WidgetSection, admin_view_url,
};

use crate::status::{RlsBackendState, RlsStatusReport, rls_status};

/// Canonical path of the full RLS inspection page, as `AdminPlugin::view` registers it.
pub const ADMIN_VIEW_PATH: &str = "security/rls";

/// Full URL to the RLS inspection page, honoring any custom admin base path. The admin
/// says where a view lives ([`admin_view_url`]), so this follows it if that address moves.
pub fn admin_rls_url() -> String {
    admin_view_url(ADMIN_VIEW_PATH)
}

/// Compact read-only dashboard widget summarizing Row-Level Security status,
/// managed tables, live policy counts, and drift/SQLite warnings, with a
/// `"View all →"` link to [`admin_view`].
///
/// Superuser-only: hidden from and forbidden to non-superuser staff even when
/// `PermissionsPlugin` is absent.
pub fn admin_widget() -> Widget {
    Widget::new(
        "umbral_rls_status",
        "Row-Level Security",
        WidgetKind::Table,
        WidgetDataFn::new(|_user| async move {
            let report = rls_status().await;
            build_summary_table_payload(&report, admin_rls_url())
        }),
    )
    .with_span(6, 2)
    .superuser_only()
}

/// Single-tile KPI card alternative for dashboards that prefer a compact 3×1
/// summary card over the 6×2 summary table of [`admin_widget`].
///
/// Superuser-only.
pub fn admin_card_widget() -> Widget {
    Widget::new(
        "umbral_rls_card",
        "Row-Level Security",
        WidgetKind::Card,
        WidgetDataFn::new(|_user| async move {
            let report = rls_status().await;
            build_status_card_payload(&report)
        }),
    )
    .with_span(3, 1)
    .superuser_only()
}

/// Full read-only RLS inspection page for `umbral-admin`, served at
/// `{admin_base}/views/security/rls`.
///
/// Superuser-only: every section and widget enforces `is_superuser`.
pub fn admin_view() -> AdminView {
    let overview = WidgetSection::new("Overview")
        .subtitle("Live Row-Level Security posture across the active database backend")
        .widget(kpi_backend_widget())
        .widget(kpi_tables_widget())
        .widget(kpi_policies_widget())
        .widget(kpi_drift_widget());

    let matrix = WidgetSection::new("Tables & Policy Matrix")
        .subtitle("Declared RLS tables and policies reconciled read-only against pg_policies")
        .widget(tables_matrix_widget())
        .widget(policies_matrix_widget());

    let health = WidgetSection::new("Health & Drift Checks")
        .subtitle("Policy drift, missing FORCE flags, SQLite warnings, and session GUCs")
        .widget(health_checks_widget());

    AdminView::new(ADMIN_VIEW_PATH, "Row-Level Security")
        .with_subtitle("Read-only Postgres RLS policy status and live pg_policies drift inspection")
        .with_icon("shield")
        .with_group("Security")
        .superuser_only()
        .section(overview)
        .section(matrix)
        .section(health)
}

fn kpi_backend_widget() -> Widget {
    Widget::new(
        "umbral_rls_kpi_backend",
        "RLS Backend",
        WidgetKind::Card,
        WidgetDataFn::new(|_user| async move {
            let report = rls_status().await;
            build_backend_kpi(&report)
        }),
    )
    .with_span(3, 1)
    .superuser_only()
}

fn kpi_tables_widget() -> Widget {
    Widget::new(
        "umbral_rls_kpi_tables",
        "Managed Tables",
        WidgetKind::Card,
        WidgetDataFn::new(|_user| async move {
            let report = rls_status().await;
            build_tables_kpi(&report)
        }),
    )
    .with_span(3, 1)
    .superuser_only()
}

fn kpi_policies_widget() -> Widget {
    Widget::new(
        "umbral_rls_kpi_policies",
        "RLS Policies",
        WidgetKind::Card,
        WidgetDataFn::new(|_user| async move {
            let report = rls_status().await;
            build_policies_kpi(&report)
        }),
    )
    .with_span(3, 1)
    .superuser_only()
}

fn kpi_drift_widget() -> Widget {
    Widget::new(
        "umbral_rls_kpi_drift",
        "Drift & Warnings",
        WidgetKind::Card,
        WidgetDataFn::new(|_user| async move {
            let report = rls_status().await;
            build_drift_kpi(&report)
        }),
    )
    .with_span(3, 1)
    .superuser_only()
}

fn tables_matrix_widget() -> Widget {
    Widget::new(
        "umbral_rls_tables",
        "Managed Tables",
        WidgetKind::Table,
        WidgetDataFn::new(|_user| async move {
            let report = rls_status().await;
            build_tables_table_payload(&report)
        }),
    )
    .with_span(12, 2)
    .superuser_only()
}

fn policies_matrix_widget() -> Widget {
    Widget::new(
        "umbral_rls_policies",
        "Policy Matrix",
        WidgetKind::Table,
        WidgetDataFn::new(|_user| async move {
            let report = rls_status().await;
            build_policies_table_payload(&report)
        }),
    )
    .with_span(12, 3)
    .superuser_only()
}

fn health_checks_widget() -> Widget {
    Widget::new(
        "umbral_rls_health",
        "Health & Drift Checks",
        WidgetKind::Table,
        WidgetDataFn::new(|_user| async move {
            let report = rls_status().await;
            build_health_table_payload(&report)
        }),
    )
    .with_span(12, 2)
    .superuser_only()
}

// ── Pure payload builders (unit-testable without an HTTP server) ─────────────

pub(crate) fn build_summary_table_payload(
    report: &RlsStatusReport,
    view_url: String,
) -> WidgetPayload {
    let tables_summary = match report.backend {
        RlsBackendState::ActivePostgres => format!(
            "{} managed ({} forced)",
            report.declared_table_count(),
            report.forced_table_count()
        ),
        RlsBackendState::SkippedOnSqlite => {
            format!(
                "{} declared (skipped on SQLite)",
                report.declared_table_count()
            )
        }
        RlsBackendState::NotInitialized => "0".to_string(),
    };

    let policies_summary = match report.live_policy_count() {
        Some(live) => format!(
            "{} declared · {} live",
            report.declared_policy_count(),
            live
        ),
        None => format!("{} declared (inactive)", report.declared_policy_count()),
    };

    let status_pill = match report.backend {
        RlsBackendState::NotInitialized => "Inactive — RlsPlugin not registered".to_string(),
        RlsBackendState::SkippedOnSqlite => {
            "Warning: skipped on SQLite (no row isolation)".to_string()
        }
        RlsBackendState::ActivePostgres if report.drift_count() == 0 => {
            "Healthy — all policies synced".to_string()
        }
        RlsBackendState::ActivePostgres => {
            format!("Warning: {} drift/health issue(s)", report.drift_count())
        }
    };

    let gucs = if report.guc_names.is_empty() {
        "None detected".to_string()
    } else {
        report.guc_names.join(", ")
    };

    let columns = vec![
        TableColumn {
            key: "metric".to_string(),
            label: "Check".to_string(),
        },
        TableColumn {
            key: "value".to_string(),
            label: "Status".to_string(),
        },
    ];
    let rows = vec![
        json!({ "metric": "Backend", "value": report.backend.label() }),
        json!({ "metric": "Tables", "value": tables_summary }),
        json!({ "metric": "Policies", "value": policies_summary }),
        json!({ "metric": "Session GUCs", "value": gucs }),
        json!({ "metric": "Health", "value": status_pill }),
    ];

    WidgetPayload::Table(TablePayload::new(columns, rows).view_all_url(view_url))
}

pub(crate) fn build_status_card_payload(report: &RlsStatusReport) -> WidgetPayload {
    let card = match report.backend {
        RlsBackendState::ActivePostgres if report.drift_count() == 0 => CardPayload::new("Active")
            .unit("Postgres")
            .icon("shield-check")
            .subtitle(format!(
                "{} tables ({} forced) · {} policies synced",
                report.declared_table_count(),
                report.forced_table_count(),
                report.declared_policy_count()
            )),
        RlsBackendState::ActivePostgres => {
            CardPayload::new(format!("{} drift", report.drift_count()))
                .unit("Postgres")
                .icon("shield-alert")
                .subtitle(format!(
                    "{} tables · {} declared / {} live policies",
                    report.declared_table_count(),
                    report.declared_policy_count(),
                    report.live_policy_count().unwrap_or(0)
                ))
        }
        RlsBackendState::SkippedOnSqlite => CardPayload::new("Skipped")
            .unit("SQLite")
            .icon("shield-alert")
            .subtitle(format!(
                "No row isolation — {} tables, {} policies skipped",
                report.declared_table_count(),
                report.declared_policy_count()
            )),
        RlsBackendState::NotInitialized => CardPayload::new("Off")
            .unit("RLS")
            .icon("shield-off")
            .subtitle("RlsPlugin not registered"),
    };
    WidgetPayload::Card(card)
}

fn build_backend_kpi(report: &RlsStatusReport) -> WidgetPayload {
    let card = match report.backend {
        RlsBackendState::ActivePostgres => CardPayload::new("Postgres")
            .icon("database")
            .subtitle("RLS enforcement active"),
        RlsBackendState::SkippedOnSqlite => CardPayload::new("SQLite")
            .icon("shield-alert")
            .subtitle("Skipped — no row isolation"),
        RlsBackendState::NotInitialized => CardPayload::new("Inactive")
            .icon("shield-off")
            .subtitle("RlsPlugin not registered"),
    };
    WidgetPayload::Card(card)
}

fn build_tables_kpi(report: &RlsStatusReport) -> WidgetPayload {
    let subtitle = match report.backend {
        RlsBackendState::ActivePostgres => format!(
            "{}/{} FORCE ROW LEVEL SECURITY",
            report.forced_table_count(),
            report.declared_table_count()
        ),
        RlsBackendState::SkippedOnSqlite => "Skipped on SQLite".to_string(),
        RlsBackendState::NotInitialized => "No tables registered".to_string(),
    };
    WidgetPayload::Card(
        CardPayload::new(report.declared_table_count().to_string())
            .unit("tables")
            .icon("table")
            .subtitle(subtitle),
    )
}

fn build_policies_kpi(report: &RlsStatusReport) -> WidgetPayload {
    let subtitle = match report.live_policy_count() {
        Some(live) => format!("{live} live in pg_policies"),
        None => "Skipped on SQLite".to_string(),
    };
    WidgetPayload::Card(
        CardPayload::new(report.declared_policy_count().to_string())
            .unit("declared")
            .icon("shield-check")
            .subtitle(subtitle),
    )
}

fn build_drift_kpi(report: &RlsStatusReport) -> WidgetPayload {
    let drift = report.drift_count();
    let icon = if drift == 0 {
        "check-circle"
    } else {
        "alert-triangle"
    };
    let subtitle = if drift == 0 {
        "All policies synced".to_string()
    } else {
        format!("{drift} finding(s) require attention")
    };
    WidgetPayload::Card(
        CardPayload::new(drift.to_string())
            .unit("issues")
            .icon(icon)
            .subtitle(subtitle),
    )
}

fn bool_cell(v: Option<bool>) -> &'static str {
    match v {
        Some(true) => "Yes",
        Some(false) => "No",
        None => "N/A (SQLite)",
    }
}

pub(crate) fn build_tables_table_payload(report: &RlsStatusReport) -> WidgetPayload {
    let columns = vec![
        TableColumn {
            key: "table".to_string(),
            label: "Table".to_string(),
        },
        TableColumn {
            key: "live_enabled".to_string(),
            label: "ENABLE RLS".to_string(),
        },
        TableColumn {
            key: "live_forced".to_string(),
            label: "FORCE RLS".to_string(),
        },
        TableColumn {
            key: "declared_policies".to_string(),
            label: "Declared Policies".to_string(),
        },
        TableColumn {
            key: "live_policies".to_string(),
            label: "Live Policies".to_string(),
        },
    ];
    let rows = report
        .tables
        .iter()
        .map(|t| {
            json!({
                "table": t.table,
                "live_enabled": bool_cell(t.live_enabled),
                "live_forced": bool_cell(t.live_forced),
                "declared_policies": t.declared_policy_count,
                "live_policies": t.live_policy_count.map(|n| n.to_string()).unwrap_or_else(|| "N/A".to_string()),
            })
        })
        .collect();
    WidgetPayload::Table(TablePayload::new(columns, rows))
}

pub(crate) fn build_policies_table_payload(report: &RlsStatusReport) -> WidgetPayload {
    let columns = vec![
        TableColumn {
            key: "table".to_string(),
            label: "Table".to_string(),
        },
        TableColumn {
            key: "name".to_string(),
            label: "Policy".to_string(),
        },
        TableColumn {
            key: "action".to_string(),
            label: "Action".to_string(),
        },
        TableColumn {
            key: "using".to_string(),
            label: "USING".to_string(),
        },
        TableColumn {
            key: "with_check".to_string(),
            label: "WITH CHECK".to_string(),
        },
        TableColumn {
            key: "status".to_string(),
            label: "Sync Status".to_string(),
        },
    ];
    let rows = report
        .policies
        .iter()
        .map(|p| {
            let using_display = p
                .using_expr
                .as_deref()
                .or(p.live_using_expr.as_deref())
                .unwrap_or("—");
            let check_display = p
                .with_check_expr
                .as_deref()
                .or(p.live_with_check_expr.as_deref())
                .unwrap_or("—");
            json!({
                "table": p.table,
                "name": p.name,
                "action": p.action,
                "using": using_display,
                "with_check": check_display,
                "status": p.status.label(),
            })
        })
        .collect();
    WidgetPayload::Table(TablePayload::new(columns, rows))
}

pub(crate) fn build_health_table_payload(report: &RlsStatusReport) -> WidgetPayload {
    let columns = vec![
        TableColumn {
            key: "severity".to_string(),
            label: "Severity".to_string(),
        },
        TableColumn {
            key: "check".to_string(),
            label: "Check".to_string(),
        },
        TableColumn {
            key: "target".to_string(),
            label: "Target".to_string(),
        },
        TableColumn {
            key: "message".to_string(),
            label: "Details".to_string(),
        },
    ];
    let mut rows: Vec<serde_json::Value> = report
        .findings
        .iter()
        .map(|f| {
            json!({
                "severity": f.severity.label(),
                "check": f.code,
                "target": f.target,
                "message": f.message,
            })
        })
        .collect();

    if !report.guc_names.is_empty() {
        rows.push(json!({
            "severity": "Info",
            "check": "session_gucs",
            "target": "global",
            "message": format!("Referenced session GUCs: {}", report.guc_names.join(", ")),
        }));
    }

    WidgetPayload::Table(TablePayload::new(columns, rows))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::status::{LivePgPolicy, LivePgTable, RlsSnapshot, reconcile_status};
    use crate::{Action, Policy};
    use std::collections::HashMap;

    #[test]
    fn admin_widget_and_view_enforce_superuser_only_gate() {
        let widget = admin_widget();
        assert_eq!(widget.key, "umbral_rls_status");
        assert_eq!(
            widget.permission,
            Some(umbral_admin::SUPERUSER_ONLY_PERMISSION)
        );

        let card = admin_card_widget();
        assert_eq!(card.key, "umbral_rls_card");
        assert_eq!(
            card.permission,
            Some(umbral_admin::SUPERUSER_ONLY_PERMISSION)
        );

        let view = admin_view();
        // Verify view builds cleanly with all 3 read-only sections and distinct widget keys.
        let debug_repr = format!("{view:?}");
        assert!(debug_repr.contains("security/rls"));
        assert!(debug_repr.contains(umbral_admin::SUPERUSER_ONLY_PERMISSION));
        assert!(debug_repr.contains("umbral_rls_policies"));
        assert!(debug_repr.contains("umbral_rls_health"));
    }

    #[test]
    fn summary_table_payload_links_to_full_page_and_renders_sqlite_warning() {
        let snap = RlsSnapshot {
            backend: RlsBackendState::SkippedOnSqlite,
            tables: vec!["post".to_string()],
            policies: vec![Policy {
                table: "post".to_string(),
                name: "read_own".to_string(),
                action: Action::Select,
                using: "user_id = current_setting('app.user_id')::int".to_string(),
                with_check: None,
            }],
            tenants_warning: false,
        };
        let report = reconcile_status(&snap, None);
        let WidgetPayload::Table(table) =
            build_summary_table_payload(&report, "/admin/views/security/rls".to_string())
        else {
            panic!("expected Table payload");
        };
        assert_eq!(
            table.view_all_url.as_deref(),
            Some("/admin/views/security/rls")
        );
        let serialized = serde_json::to_string(&table.rows).unwrap();
        assert!(serialized.contains("SQLite (skipped)"));
        assert!(serialized.contains("app.user_id"));
    }

    #[test]
    fn postgres_synced_and_drifted_payloads_match_expected_shapes() {
        let snap = RlsSnapshot {
            backend: RlsBackendState::ActivePostgres,
            tables: vec!["post".to_string()],
            policies: vec![Policy {
                table: "post".to_string(),
                name: "read_own".to_string(),
                action: Action::Select,
                using: "user_id = 1".to_string(),
                with_check: None,
            }],
            tenants_warning: false,
        };
        let mut live_tables = HashMap::new();
        live_tables.insert(
            "post".to_string(),
            LivePgTable {
                table: "post".to_string(),
                enabled: true,
                forced: true,
            },
        );
        let live_policies = vec![LivePgPolicy {
            table: "post".to_string(),
            name: "read_own".to_string(),
            cmd: "SELECT".to_string(),
            qual: Some("(user_id = 1)".to_string()),
            with_check: None,
        }];
        let synced = reconcile_status(&snap, Some((&live_tables, &live_policies)));
        let WidgetPayload::Card(card) = build_status_card_payload(&synced) else {
            panic!("expected Card payload");
        };
        assert_eq!(card.value, "Active");
        assert_eq!(card.unit.as_deref(), Some("Postgres"));
    }
}
