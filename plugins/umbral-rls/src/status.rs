//! Read-only Row-Level Security status snapshot and `pg_policies` drift
//! reconciliation (gaps7 #178).
//!
//! [`RlsPlugin::on_ready`] records the declared tables, policies, and backend
//! posture into a process-wide snapshot. [`rls_status`] reads that snapshot
//! and, when running on Postgres, performs read-only queries against
//! `pg_class` and `pg_policies` to detect drift (missing policies, extra
//! undeclared policies, mismatched expressions, or missing `ENABLE`/`FORCE`
//! flags). On SQLite it returns a clear [`RlsBackendState::SkippedOnSqlite`]
//! report without issuing Postgres catalog queries.
//!
//! Strictly read-only: this module never emits DDL or modifies policies.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::{OnceLock, RwLock};

use serde::Serialize;

use crate::{Action, Policy};

/// Active backend state observed for RLS.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RlsBackendState {
    /// Postgres pool active; RLS policies are enforced by the database.
    ActivePostgres,
    /// SQLite pool active (non-Prod); RLS DDL was skipped and provides NO row isolation.
    SkippedOnSqlite,
    /// `RlsPlugin::on_ready` has not run in this process.
    NotInitialized,
}

impl RlsBackendState {
    pub fn label(self) -> &'static str {
        match self {
            Self::ActivePostgres => "Postgres (active)",
            Self::SkippedOnSqlite => "SQLite (skipped)",
            Self::NotInitialized => "Not registered",
        }
    }
}

/// Snapshot of declared RLS state recorded when [`crate::RlsPlugin::on_ready`] runs.
#[derive(Debug, Clone)]
pub struct RlsSnapshot {
    pub backend: RlsBackendState,
    pub tables: Vec<String>,
    pub policies: Vec<Policy>,
    pub tenants_warning: bool,
}

static SNAPSHOT: OnceLock<RwLock<Option<RlsSnapshot>>> = OnceLock::new();

fn snapshot_slot() -> &'static RwLock<Option<RlsSnapshot>> {
    SNAPSHOT.get_or_init(|| RwLock::new(None))
}

/// Record the active RLS snapshot (called by `RlsPlugin::on_ready`).
pub(crate) fn record_snapshot(snap: RlsSnapshot) {
    let mut guard = snapshot_slot().write().unwrap_or_else(|e| e.into_inner());
    *guard = Some(snap);
}

/// Read a clone of the last recorded RLS snapshot, if `RlsPlugin::on_ready` has run.
pub fn current_snapshot() -> Option<RlsSnapshot> {
    snapshot_slot()
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
}

/// Live `pg_class` RLS flags for one table in the current Postgres schema.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LivePgTable {
    pub table: String,
    pub enabled: bool,
    pub forced: bool,
}

/// Live `pg_policies` row for one table in the current Postgres schema.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LivePgPolicy {
    pub table: String,
    pub name: String,
    /// Postgres `pg_policies.cmd` (`SELECT`, `INSERT`, `UPDATE`, `DELETE`, `ALL`).
    pub cmd: String,
    /// Postgres `pg_policies.qual` (`USING` clause).
    pub qual: Option<String>,
    /// Postgres `pg_policies.with_check` (`WITH CHECK` clause).
    pub with_check: Option<String>,
}

/// Per-table status row surfaced by [`RlsStatusReport`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TableRlsStatus {
    pub table: String,
    pub declared_enabled: bool,
    pub live_enabled: Option<bool>,
    pub live_forced: Option<bool>,
    pub declared_policy_count: usize,
    pub live_policy_count: Option<usize>,
}

/// Synchronization status of a single policy relative to `pg_policies`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PolicySyncStatus {
    Synced,
    MissingInDb,
    MismatchedInDb,
    UndeclaredInDb,
    SkippedOnSqlite,
}

impl PolicySyncStatus {
    pub fn label(self) -> &'static str {
        match self {
            Self::Synced => "Synced",
            Self::MissingInDb => "Missing in DB",
            Self::MismatchedInDb => "Mismatched in DB",
            Self::UndeclaredInDb => "Undeclared in DB",
            Self::SkippedOnSqlite => "Skipped (SQLite)",
        }
    }
}

/// One row of the read-only policy matrix.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PolicyStatusRow {
    pub table: String,
    pub name: String,
    pub action: String,
    pub using_expr: Option<String>,
    pub with_check_expr: Option<String>,
    pub live_using_expr: Option<String>,
    pub live_with_check_expr: Option<String>,
    pub status: PolicySyncStatus,
}

/// Severity level for an [`RlsHealthFinding`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum HealthCheckSeverity {
    Ok,
    Warning,
    Error,
}

impl HealthCheckSeverity {
    pub fn label(self) -> &'static str {
        match self {
            Self::Ok => "OK",
            Self::Warning => "Warning",
            Self::Error => "Error",
        }
    }
}

/// One diagnostic / drift finding on the RLS health panel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RlsHealthFinding {
    pub severity: HealthCheckSeverity,
    pub code: &'static str,
    pub target: String,
    pub message: String,
}

/// Complete read-only RLS inspection report.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RlsStatusReport {
    pub backend: RlsBackendState,
    pub tables: Vec<TableRlsStatus>,
    pub policies: Vec<PolicyStatusRow>,
    pub findings: Vec<RlsHealthFinding>,
    pub guc_names: Vec<String>,
    pub tenants_warning: bool,
}

impl RlsStatusReport {
    pub fn declared_table_count(&self) -> usize {
        self.tables.len()
    }

    pub fn forced_table_count(&self) -> usize {
        self.tables
            .iter()
            .filter(|t| t.live_forced == Some(true))
            .count()
    }

    pub fn declared_policy_count(&self) -> usize {
        self.policies
            .iter()
            .filter(|p| p.status != PolicySyncStatus::UndeclaredInDb)
            .count()
    }

    pub fn live_policy_count(&self) -> Option<usize> {
        match self.backend {
            RlsBackendState::ActivePostgres => Some(
                self.policies
                    .iter()
                    .filter(|p| {
                        matches!(
                            p.status,
                            PolicySyncStatus::Synced
                                | PolicySyncStatus::MismatchedInDb
                                | PolicySyncStatus::UndeclaredInDb
                        )
                    })
                    .count(),
            ),
            RlsBackendState::SkippedOnSqlite | RlsBackendState::NotInitialized => None,
        }
    }

    /// Number of policy/table drift or error findings (excludes informational `Ok`).
    pub fn drift_count(&self) -> usize {
        self.findings
            .iter()
            .filter(|f| f.severity != HealthCheckSeverity::Ok)
            .count()
    }

    pub fn has_warnings(&self) -> bool {
        self.drift_count() > 0
    }
}

/// Extract sorted, deduplicated GUC parameter names referenced via
/// `current_setting('...')` across declared policies (e.g. `app.user_id`).
pub fn extract_guc_names(policies: &[Policy]) -> Vec<String> {
    let mut found = BTreeSet::new();
    for p in policies {
        collect_gucs(&p.using, &mut found);
        if let Some(wc) = &p.with_check {
            collect_gucs(wc, &mut found);
        }
    }
    found.into_iter().collect()
}

fn collect_gucs(expr: &str, out: &mut BTreeSet<String>) {
    let lower = expr.to_ascii_lowercase();
    let needle = "current_setting(";
    let mut offset = 0;
    while let Some(pos) = lower[offset..].find(needle) {
        let after = offset + pos + needle.len();
        let rest = expr[after..].trim_start();
        if let Some(after_quote) = rest.strip_prefix('\'') {
            if let Some(end) = after_quote.find('\'') {
                let guc = after_quote[..end].trim();
                if !guc.is_empty() {
                    out.insert(guc.to_string());
                }
            }
        }
        offset = after;
    }
}

/// Normalize a SQL expression for best-effort drift comparison against
/// Postgres's deparsed `pg_policies.{qual,with_check}` output (strips outer
/// balanced parentheses and collapses whitespace/case differences).
fn normalize_sql_expr(expr: &str) -> String {
    let mut s = expr.trim();
    loop {
        if let Some(inner) = s.strip_prefix('(').and_then(|t| t.strip_suffix(')')) {
            if parens_balanced(inner) {
                s = inner.trim();
                continue;
            }
        }
        break;
    }
    s.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_ascii_lowercase()
}

fn parens_balanced(s: &str) -> bool {
    let mut depth: i32 = 0;
    let mut in_quote = false;
    for ch in s.chars() {
        if ch == '\'' {
            in_quote = !in_quote;
            continue;
        }
        if in_quote {
            continue;
        }
        if ch == '(' {
            depth += 1;
        } else if ch == ')' {
            depth -= 1;
            if depth < 0 {
                return false;
            }
        }
    }
    depth == 0
}

fn declared_clauses(p: &Policy) -> (Option<String>, Option<String>) {
    match p.action {
        Action::Insert => {
            let check = p.with_check.clone().unwrap_or_else(|| p.using.clone());
            (None, Some(check))
        }
        Action::Select | Action::Delete => (Some(p.using.clone()), None),
        Action::Update | Action::All => (Some(p.using.clone()), p.with_check.clone()),
    }
}

fn exprs_match(declared: Option<&str>, live: Option<&str>) -> bool {
    match (declared, live) {
        (None, None) => true,
        (Some(a), Some(b)) => normalize_sql_expr(a) == normalize_sql_expr(b),
        _ => false,
    }
}

/// Pure reconciliation between declared RLS state and optional live Postgres
/// catalog data (`pg_class` + `pg_policies`).
///
/// Pass `live = None` for SQLite / uninitialized states, or `Some(...)` for
/// live Postgres inspection.
pub fn reconcile_status(
    snapshot: &RlsSnapshot,
    live: Option<(&HashMap<String, LivePgTable>, &[LivePgPolicy])>,
) -> RlsStatusReport {
    let guc_names = extract_guc_names(&snapshot.policies);
    let mut findings = Vec::new();

    if snapshot.tenants_warning {
        findings.push(RlsHealthFinding {
            severity: HealthCheckSeverity::Warning,
            code: "tenants_unscoped",
            target: "global".to_string(),
            message: "umbral-tenants is registered: RlsPlugin only applies policies to the boot \
                      pool's default schema, not tenant-specific schemas/databases."
                .to_string(),
        });
    }

    if snapshot.backend == RlsBackendState::SkippedOnSqlite {
        findings.push(RlsHealthFinding {
            severity: HealthCheckSeverity::Warning,
            code: "sqlite_skipped",
            target: "global".to_string(),
            message: format!(
                "SQLite backend active: Row-Level Security is Postgres-only and provides NO row \
                 isolation ({} table(s), {} policy/policies skipped).",
                snapshot.tables.len(),
                snapshot.policies.len()
            ),
        });
    }

    // Group live policies by (table, name).
    let live_policy_map: HashMap<(&str, &str), &LivePgPolicy> = live
        .map(|(_, policies)| {
            policies
                .iter()
                .map(|lp| ((lp.table.as_str(), lp.name.as_str()), lp))
                .collect()
        })
        .unwrap_or_default();

    let mut tables = Vec::with_capacity(snapshot.tables.len());
    for table in &snapshot.tables {
        let declared_policy_count = snapshot
            .policies
            .iter()
            .filter(|p| &p.table == table)
            .count();
        if declared_policy_count == 0 {
            findings.push(RlsHealthFinding {
                severity: HealthCheckSeverity::Warning,
                code: "table_zero_policies",
                target: table.clone(),
                message: format!(
                    "Table `{table}` has RLS enabled with 0 declared policies (default-deny for \
                     all non-bypass roles on Postgres)."
                ),
            });
        }

        let (live_enabled, live_forced, live_policy_count) = match live {
            Some((live_tables, live_policies)) => {
                let (en, fo) = live_tables
                    .get(table)
                    .map(|t| (t.enabled, t.forced))
                    .unwrap_or((false, false));
                if !en {
                    findings.push(RlsHealthFinding {
                        severity: HealthCheckSeverity::Error,
                        code: "enable_rls_missing",
                        target: table.clone(),
                        message: format!(
                            "Table `{table}` does not have ENABLE ROW LEVEL SECURITY set in pg_class."
                        ),
                    });
                }
                if !fo {
                    findings.push(RlsHealthFinding {
                        severity: HealthCheckSeverity::Error,
                        code: "force_rls_missing",
                        target: table.clone(),
                        message: format!(
                            "Table `{table}` does not have FORCE ROW LEVEL SECURITY set in pg_class \
                             (table owner is exempt)."
                        ),
                    });
                }
                let count = live_policies.iter().filter(|lp| &lp.table == table).count();
                (Some(en), Some(fo), Some(count))
            }
            None => (None, None, None),
        };

        tables.push(TableRlsStatus {
            table: table.clone(),
            declared_enabled: true,
            live_enabled,
            live_forced,
            declared_policy_count,
            live_policy_count,
        });
    }

    let mut seen_declared: HashSet<(&str, &str)> = HashSet::new();
    let mut policies = Vec::with_capacity(snapshot.policies.len());
    for p in &snapshot.policies {
        seen_declared.insert((p.table.as_str(), p.name.as_str()));
        let (decl_using, decl_check) = declared_clauses(p);
        let action_kw = p.action.sql_keyword().to_string();

        let (status, live_using, live_check) = match live {
            None => (PolicySyncStatus::SkippedOnSqlite, None, None),
            Some(_) => match live_policy_map.get(&(p.table.as_str(), p.name.as_str())) {
                None => {
                    findings.push(RlsHealthFinding {
                        severity: HealthCheckSeverity::Error,
                        code: "policy_missing",
                        target: format!("{}.{}", p.table, p.name),
                        message: format!(
                            "Declared policy `{}` on `{}` is missing from pg_policies.",
                            p.name, p.table
                        ),
                    });
                    (PolicySyncStatus::MissingInDb, None, None)
                }
                Some(lp) => {
                    let cmd_matches = lp.cmd.eq_ignore_ascii_case(&action_kw);
                    let using_matches = exprs_match(decl_using.as_deref(), lp.qual.as_deref());
                    let check_matches =
                        exprs_match(decl_check.as_deref(), lp.with_check.as_deref());
                    if cmd_matches && using_matches && check_matches {
                        (
                            PolicySyncStatus::Synced,
                            lp.qual.clone(),
                            lp.with_check.clone(),
                        )
                    } else {
                        findings.push(RlsHealthFinding {
                            severity: HealthCheckSeverity::Warning,
                            code: "policy_mismatched",
                            target: format!("{}.{}", p.table, p.name),
                            message: format!(
                                "Live policy `{}` on `{}` differs from declared definition \
                                 (live cmd={}, declared cmd={}).",
                                p.name, p.table, lp.cmd, action_kw
                            ),
                        });
                        (
                            PolicySyncStatus::MismatchedInDb,
                            lp.qual.clone(),
                            lp.with_check.clone(),
                        )
                    }
                }
            },
        };

        policies.push(PolicyStatusRow {
            table: p.table.clone(),
            name: p.name.clone(),
            action: action_kw,
            using_expr: decl_using,
            with_check_expr: decl_check,
            live_using_expr: live_using,
            live_with_check_expr: live_check,
            status,
        });
    }

    // Detect undeclared live policies present on managed tables.
    if let Some((_, live_policies)) = live {
        let managed_tables: HashSet<&str> = snapshot.tables.iter().map(String::as_str).collect();
        for lp in live_policies {
            if !managed_tables.contains(lp.table.as_str()) {
                continue;
            }
            if seen_declared.contains(&(lp.table.as_str(), lp.name.as_str())) {
                continue;
            }
            findings.push(RlsHealthFinding {
                severity: HealthCheckSeverity::Warning,
                code: "policy_undeclared",
                target: format!("{}.{}", lp.table, lp.name),
                message: format!(
                    "Undeclared live policy `{}` on `{}` exists in pg_policies (not declared in \
                     RlsPlugin; Postgres OR-combines permissive policies).",
                    lp.name, lp.table
                ),
            });
            policies.push(PolicyStatusRow {
                table: lp.table.clone(),
                name: lp.name.clone(),
                action: lp.cmd.clone(),
                using_expr: None,
                with_check_expr: None,
                live_using_expr: lp.qual.clone(),
                live_with_check_expr: lp.with_check.clone(),
                status: PolicySyncStatus::UndeclaredInDb,
            });
        }
    }

    if findings.is_empty() && snapshot.backend == RlsBackendState::ActivePostgres {
        findings.push(RlsHealthFinding {
            severity: HealthCheckSeverity::Ok,
            code: "all_synced",
            target: "global".to_string(),
            message: format!(
                "All {} managed table(s) have ENABLE + FORCE RLS and all {} declared \
                 policy/policies match pg_policies.",
                snapshot.tables.len(),
                snapshot.policies.len()
            ),
        });
    }

    RlsStatusReport {
        backend: snapshot.backend,
        tables,
        policies,
        findings,
        guc_names,
        tenants_warning: snapshot.tenants_warning,
    }
}

/// Inspect the current process's RLS status (read-only).
///
/// - If [`crate::RlsPlugin`] was never booted, returns a [`RlsBackendState::NotInitialized`]
///   report with a diagnostic finding.
/// - On SQLite, returns [`RlsBackendState::SkippedOnSqlite`] with the declared
///   tables/policies and a prominent SQLite no-op warning.
/// - On Postgres, queries `pg_class` and `pg_policies` (read-only) and reconciles
///   against the declared snapshot.
pub async fn rls_status() -> RlsStatusReport {
    let Some(snap) = current_snapshot() else {
        return RlsStatusReport {
            backend: RlsBackendState::NotInitialized,
            tables: Vec::new(),
            policies: Vec::new(),
            findings: vec![RlsHealthFinding {
                severity: HealthCheckSeverity::Warning,
                code: "not_initialized",
                target: "global".to_string(),
                message: "RlsPlugin has not been registered on App::builder().".to_string(),
            }],
            guc_names: Vec::new(),
            tenants_warning: false,
        };
    };

    if snap.backend != RlsBackendState::ActivePostgres {
        return reconcile_status(&snap, None);
    }

    match umbral::db::pool_dispatched() {
        umbral::db::DbPool::Postgres(pg_pool) => inspect_postgres(&snap, pg_pool).await,
        umbral::db::DbPool::Sqlite(_) => {
            let mut sqlite_snap = snap;
            sqlite_snap.backend = RlsBackendState::SkippedOnSqlite;
            reconcile_status(&sqlite_snap, None)
        }
    }
}

/// Read-only Postgres catalog inspection (`pg_class` + `pg_policies`) against
/// an explicit pool. Exposed for Postgres integration tests and diagnostics.
pub async fn inspect_postgres(snap: &RlsSnapshot, pg_pool: &sqlx::PgPool) -> RlsStatusReport {
    if snap.tables.is_empty() {
        let empty_tables = HashMap::new();
        return reconcile_status(snap, Some((&empty_tables, &[])));
    }

    let table_rows: Result<Vec<(String, bool, bool)>, sqlx::Error> = sqlx::query_as(
        "SELECT c.relname, c.relrowsecurity, c.relforcerowsecurity \
         FROM pg_class c \
         JOIN pg_namespace n ON n.oid = c.relnamespace \
         WHERE n.nspname = current_schema() \
           AND c.relkind IN ('r', 'p') \
           AND c.relname = ANY($1)",
    )
    .bind(&snap.tables)
    .fetch_all(pg_pool)
    .await;

    type PgPolicyRow = (String, String, String, Option<String>, Option<String>);
    let policy_rows: Result<Vec<PgPolicyRow>, sqlx::Error> = sqlx::query_as(
        "SELECT tablename, policyname, cmd, qual, with_check \
             FROM pg_policies \
             WHERE schemaname = current_schema() \
               AND tablename = ANY($1) \
             ORDER BY tablename, policyname",
    )
    .bind(&snap.tables)
    .fetch_all(pg_pool)
    .await;

    match (table_rows, policy_rows) {
        (Ok(t_rows), Ok(p_rows)) => {
            let live_tables: HashMap<String, LivePgTable> = t_rows
                .into_iter()
                .map(|(table, enabled, forced)| {
                    (
                        table.clone(),
                        LivePgTable {
                            table,
                            enabled,
                            forced,
                        },
                    )
                })
                .collect();
            let live_policies: Vec<LivePgPolicy> = p_rows
                .into_iter()
                .map(|(table, name, cmd, qual, with_check)| LivePgPolicy {
                    table,
                    name,
                    cmd,
                    qual,
                    with_check,
                })
                .collect();
            reconcile_status(snap, Some((&live_tables, &live_policies)))
        }
        (t_res, p_res) => {
            let err_msg = match (t_res.err(), p_res.err()) {
                (Some(e), _) | (_, Some(e)) => {
                    tracing::warn!(
                        plugin = "umbral-rls",
                        error = %e,
                        "umbral-rls: failed to inspect pg_class/pg_policies"
                    );
                    e.to_string()
                }
                (None, None) => unreachable!(),
            };
            let mut report = reconcile_status(snap, None);
            report.backend = RlsBackendState::ActivePostgres;
            report.findings.push(RlsHealthFinding {
                severity: HealthCheckSeverity::Error,
                code: "catalog_query_failed",
                target: "global".to_string(),
                message: format!("Failed to read pg_class/pg_policies: {err_msg}"),
            });
            report
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_policy(
        table: &str,
        name: &str,
        action: Action,
        using: &str,
        with_check: Option<&str>,
    ) -> Policy {
        Policy {
            table: table.to_string(),
            name: name.to_string(),
            action,
            using: using.to_string(),
            with_check: with_check.map(str::to_string),
        }
    }

    #[test]
    fn extract_guc_names_finds_and_deduplicates_current_setting_calls() {
        let policies = vec![
            sample_policy(
                "post",
                "read_own",
                Action::Select,
                "user_id = NULLIF(current_setting('app.user_id'), '')::int",
                None,
            ),
            sample_policy(
                "post",
                "write_tenant",
                Action::Insert,
                "true",
                Some(
                    "tenant_id = current_setting('app.tenant_id', true) \
                     AND user_id = current_setting('app.user_id')",
                ),
            ),
        ];
        assert_eq!(
            extract_guc_names(&policies),
            vec!["app.tenant_id".to_string(), "app.user_id".to_string()]
        );
    }

    #[test]
    fn reconcile_postgres_all_synced_reports_zero_drift() {
        let snap = RlsSnapshot {
            backend: RlsBackendState::ActivePostgres,
            tables: vec!["post".to_string()],
            policies: vec![
                sample_policy(
                    "post",
                    "read_own",
                    Action::Select,
                    "user_id = NULLIF(current_setting('app.user_id'), '')::int",
                    None,
                ),
                sample_policy(
                    "post",
                    "insert_own",
                    Action::Insert,
                    "user_id = NULLIF(current_setting('app.user_id'), '')::int",
                    None,
                ),
            ],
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
        let live_policies = vec![
            LivePgPolicy {
                table: "post".to_string(),
                name: "read_own".to_string(),
                cmd: "SELECT".to_string(),
                // Postgres wraps deparsed expressions in outer parens.
                qual: Some("(user_id = NULLIF(current_setting('app.user_id'), '')::int)".into()),
                with_check: None,
            },
            LivePgPolicy {
                table: "post".to_string(),
                name: "insert_own".to_string(),
                cmd: "INSERT".to_string(),
                qual: None,
                with_check: Some(
                    "(user_id = NULLIF(current_setting('app.user_id'), '')::int)".into(),
                ),
            },
        ];

        let report = reconcile_status(&snap, Some((&live_tables, &live_policies)));
        assert_eq!(report.backend, RlsBackendState::ActivePostgres);
        assert_eq!(report.declared_table_count(), 1);
        assert_eq!(report.forced_table_count(), 1);
        assert_eq!(report.declared_policy_count(), 2);
        assert_eq!(report.live_policy_count(), Some(2));
        assert_eq!(report.drift_count(), 0);
        assert!(
            report
                .policies
                .iter()
                .all(|p| p.status == PolicySyncStatus::Synced)
        );
        assert_eq!(report.findings.len(), 1);
        assert_eq!(report.findings[0].code, "all_synced");
        assert_eq!(report.findings[0].severity, HealthCheckSeverity::Ok);
    }

    #[test]
    fn reconcile_postgres_detects_missing_mismatched_undeclared_and_unforced() {
        let snap = RlsSnapshot {
            backend: RlsBackendState::ActivePostgres,
            tables: vec!["post".to_string(), "orphan".to_string()],
            policies: vec![
                sample_policy("post", "missing_pol", Action::Select, "user_id = 1", None),
                sample_policy("post", "drifted_pol", Action::Select, "user_id = 1", None),
            ],
            tenants_warning: true,
        };

        let mut live_tables = HashMap::new();
        live_tables.insert(
            "post".to_string(),
            LivePgTable {
                table: "post".to_string(),
                enabled: true,
                forced: false, // missing FORCE
            },
        );
        // `orphan` missing from pg_class (neither ENABLE nor FORCE) + 0 declared policies.
        let live_policies = vec![
            LivePgPolicy {
                table: "post".to_string(),
                name: "drifted_pol".to_string(),
                cmd: "SELECT".to_string(),
                qual: Some("true".to_string()), // drifted!
                with_check: None,
            },
            LivePgPolicy {
                table: "post".to_string(),
                name: "rogue_extra".to_string(),
                cmd: "ALL".to_string(),
                qual: Some("true".to_string()),
                with_check: None,
            },
        ];

        let report = reconcile_status(&snap, Some((&live_tables, &live_policies)));
        assert!(report.drift_count() >= 6);
        let codes: Vec<&str> = report.findings.iter().map(|f| f.code).collect();
        assert!(codes.contains(&"tenants_unscoped"));
        assert!(codes.contains(&"table_zero_policies"));
        assert!(codes.contains(&"force_rls_missing"));
        assert!(codes.contains(&"enable_rls_missing"));
        assert!(codes.contains(&"policy_missing"));
        assert!(codes.contains(&"policy_mismatched"));
        assert!(codes.contains(&"policy_undeclared"));

        let by_name: HashMap<&str, PolicySyncStatus> = report
            .policies
            .iter()
            .map(|p| (p.name.as_str(), p.status))
            .collect();
        assert_eq!(by_name["missing_pol"], PolicySyncStatus::MissingInDb);
        assert_eq!(by_name["drifted_pol"], PolicySyncStatus::MismatchedInDb);
        assert_eq!(by_name["rogue_extra"], PolicySyncStatus::UndeclaredInDb);
    }

    #[test]
    fn reconcile_sqlite_reports_skipped_state_and_warning() {
        let snap = RlsSnapshot {
            backend: RlsBackendState::SkippedOnSqlite,
            tables: vec!["post".to_string()],
            policies: vec![sample_policy(
                "post",
                "read_own",
                Action::Select,
                "user_id = 1",
                None,
            )],
            tenants_warning: false,
        };

        let report = reconcile_status(&snap, None);
        assert_eq!(report.backend, RlsBackendState::SkippedOnSqlite);
        assert_eq!(report.live_policy_count(), None);
        assert_eq!(report.policies[0].status, PolicySyncStatus::SkippedOnSqlite);
        assert!(report.findings.iter().any(|f| f.code == "sqlite_skipped"));
        assert!(report.has_warnings());
    }
}
