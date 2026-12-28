//! Postgres Row-Level Security plugin for umbral.
//!
//! Declares RLS policies once at `App::build()` time; the plugin's
//! `on_ready` hook applies them inside a single Postgres transaction by
//! running `ALTER TABLE ... ENABLE ROW LEVEL SECURITY` and
//! `ALTER TABLE ... FORCE ROW LEVEL SECURITY` on each managed table,
//! dropping any undeclared policies on those tables, and running
//! `DROP POLICY IF EXISTS ...; CREATE POLICY ...` for each registered
//! policy. Idempotent: re-running an App boot reconciles live policies
//! to match the builder cleanly.
//!
//! ## Usage
//!
//! ```ignore
//! use umbral::prelude::*;
//! use umbral_rls::{Action, RlsPlugin};
//!
//! let app = App::builder()
//!     .plugin(
//!         RlsPlugin::new()
//!             .enable_on("post")
//!             .policy("post", "user_can_read", Action::Select,
//!                 "user_id = current_setting('app.user_id')::int")
//!             .policy("post", "user_can_create", Action::Insert,
//!                 "user_id = current_setting('app.user_id')::int"),
//!     )
//!     .build()?;
//! ```
//!
//! ## Backend gating
//!
//! Postgres-only. Against SQLite, `on_ready` fails closed (returns an
//! error) under `Environment::Prod`, and logs a loud `tracing::warn!`
//! while skipping policy DDL in non-Prod environments.
//!
//! ## Multi-tenancy limitation
//!
//! `RlsPlugin::on_ready` currently applies policies only to the boot
//! pool's default schema. When paired with `umbral-tenants` (database-
//! per-tenant or schema-per-tenant), tenant databases/schemas are
//! **not** automatically covered by these policies; `on_ready` logs a
//! warning when it detects the `"tenants"` plugin is registered
//! (gaps7 #75). Apply policies per tenant explicitly if you rely on
//! Postgres RLS inside tenant databases or schemas.
//!
//! ## The sync-vs-async on_ready bridge
//!
//! `umbral::plugin::Plugin::on_ready` is a sync trait method, but
//! `sqlx::query(...).execute(pool)` is async. We bridge with
//! `umbral::plugin::block_on_ready_checked(...)`, the shared helper that works
//! under multi-thread runtimes and bare (no-runtime) callers. On a
//! current-thread runtime (the `#[tokio::test]` default) the DDL cannot
//! complete, because a Postgres pool is driven by the thread the bridge
//! blocks; the helper then replaces sqlx's bare `PoolTimedOut` with a clear
//! error: use `#[tokio::main]` or `#[tokio::test(flavor = "multi_thread")]`
//! (gaps8 #42).

use umbral::plugin::{AppContext, Plugin, PluginError, block_on_ready_checked};
use umbral::web::Router;

pub mod status;
pub use status::{
    HealthCheckSeverity, LivePgPolicy, LivePgTable, PolicyStatusRow, PolicySyncStatus,
    RlsBackendState, RlsHealthFinding, RlsSnapshot, RlsStatusReport, TableRlsStatus,
    current_snapshot, extract_guc_names, inspect_postgres, reconcile_status, rls_status,
};

#[cfg(feature = "admin")]
pub mod admin;
#[cfg(feature = "admin")]
pub use admin::{ADMIN_VIEW_PATH, admin_card_widget, admin_rls_url, admin_view, admin_widget};

/// One row-level security policy.
///
/// Carries the policy name, the operation it applies to, the SQL
/// expression that gates row visibility (`USING` clause), and an
/// optional `WITH CHECK` clause (for INSERT/UPDATE/ALL). For
/// `Action::Insert`, Postgres only permits `WITH CHECK`, so `using`
/// is reused as `WITH CHECK` when `with_check` is `None`. For
/// `Action::Select` and `Action::Delete`, `WITH CHECK` is omitted.
#[derive(Debug, Clone)]
pub struct Policy {
    /// The SQL table the policy attaches to. Must match a real table
    /// at the time `on_ready` runs.
    pub table: String,
    /// The policy name (Postgres `CREATE POLICY <name>` identifier).
    /// Must be unique per table.
    pub name: String,
    /// The action the policy gates.
    pub action: Action,
    /// The `USING` clause — a SQL expression evaluated per row.
    /// The row is visible to the operation when the expression
    /// returns true. Refer to columns by name; refer to session
    /// state via `current_setting('app.user_id')` etc.
    ///
    /// # SQL injection warning
    ///
    /// This string is interpolated **verbatim** into the
    /// `CREATE POLICY ... USING (...)` DDL — Postgres DDL has no
    /// placeholder syntax for policy bodies, so no parameter binding
    /// is possible. Treat it as developer-authored SQL only. Sourcing
    /// any part of this from user input (e.g. an admin UI that
    /// reflects request bodies into policy definitions) gives every
    /// user `EXECUTE` on the server. If you genuinely need
    /// user-driven row-filtering, reach for `WHERE` clauses in
    /// application code, not RLS policies.
    pub using: String,
    /// Optional `WITH CHECK` clause. Required for INSERT to constrain
    /// new rows; defaults to the `USING` clause on UPDATE if unset.
    ///
    /// # SQL injection warning
    ///
    /// Same caveat as [`Self::using`] — verbatim interpolation into
    /// DDL, no parameter binding. Developer-authored SQL only.
    pub with_check: Option<String>,
}

/// The SQL operation a policy gates.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// `SELECT` queries — read access.
    Select,
    /// `INSERT` — write access for new rows.
    Insert,
    /// `UPDATE` — write access for existing rows.
    Update,
    /// `DELETE` — row removal.
    Delete,
    /// Apply to every operation. Renders as `FOR ALL` in
    /// `CREATE POLICY`.
    All,
}

impl Action {
    /// The `FOR <action>` clause fragment for `CREATE POLICY`.
    fn sql_keyword(&self) -> &'static str {
        match self {
            Action::Select => "SELECT",
            Action::Insert => "INSERT",
            Action::Update => "UPDATE",
            Action::Delete => "DELETE",
            Action::All => "ALL",
        }
    }
}

/// The plugin itself. Built with [`Self::new`] and configured via
/// [`Self::enable_on`] + [`Self::policy`] builder chain, then handed
/// to `App::builder().plugin(...)`.
///
/// ## Setting the policy variable (the GUC) — REQUIRED
///
/// The plugin emits `FORCE ROW LEVEL SECURITY` at boot so policies apply to the
/// app's own DB role (audit_2 C2/R1). A policy that reads a session variable
/// like `current_setting('app.user_id')::int` needs that variable SET on the
/// connection each request uses — otherwise every RLS-enabled query errors.
///
/// The variable lives on the `RouteContext` that the Postgres pool reads in its
/// acquire hook: the pool runs `set_config(name, value, false)` per entry and
/// resets it on the next acquire, so a value never leaks to another request's
/// connection (audit_2 C2/R2).
///
/// Fill it with `AuthPlugin::with_db_session_var` (gaps3 #45). It resolves the
/// user from the **authenticated session** — never a client-supplied header —
/// and sets the variable on every request, to the empty string when nobody is
/// logged in. Hence the `NULLIF`: `current_setting` on a GUC that was never set
/// raises `unrecognized configuration parameter`, so an always-set-possibly-empty
/// variable is what keeps anonymous requests a clean empty result rather than a
/// 500.
///
/// ```ignore
/// App::builder()
///     .plugin(SessionsPlugin::default())
///     .plugin(AuthPlugin::<AuthUser>::default().with_db_session_var("app.user_id"))
///     .plugin(RlsPlugin::new().policy("post", "own", Action::All,
///         "author_id = NULLIF(current_setting('app.user_id'), '')"))
/// ```
///
/// Do NOT enable RLS on `auth_user` / `session`: the layer reads them to learn
/// who the caller is, before any variable has been set.
///
/// `AppBuilder::route_context` can also set session variables, but its resolver
/// is synchronous (`Fn(&Request) -> RouteContext`) — enough for a tenant key
/// parsed from the host header, not enough to look a session up in the database.
///
/// ## "Group X can read but not write"
///
/// One `SELECT` policy, and a write policy that requires membership. Nobody
/// outside `editors` can write, no matter what the application code does:
///
/// ```ignore
/// RlsPlugin::new()
///     .policy("post", "read_signed_in", Action::Select,
///         "NULLIF(current_setting('app.user_id'), '') IS NOT NULL")
///     .policy_with_check("post", "write_editors_only", Action::Insert,
///         "true",
///         "EXISTS (SELECT 1 FROM permissions_usergroup ug \
///                  JOIN permissions_group g ON g.id = ug.group_id \
///                  WHERE g.name = 'editors' \
///                    AND ug.user_id = NULLIF(current_setting('app.user_id'), ''))")
/// ```
#[derive(Debug, Clone, Default)]
pub struct RlsPlugin {
    /// Tables that should have `ENABLE ROW LEVEL SECURITY` applied.
    /// Order is preserved for deterministic DDL output.
    tables: Vec<String>,
    /// All declared policies. Walked in declaration order at
    /// on_ready time.
    policies: Vec<Policy>,
}

impl RlsPlugin {
    /// Create an empty RlsPlugin. Chain [`Self::enable_on`] /
    /// [`Self::policy`] to populate.
    pub fn new() -> Self {
        Self::default()
    }

    /// Enable row-level security on a table. A subsequent
    /// `ALTER TABLE <table> ENABLE ROW LEVEL SECURITY` runs at
    /// `on_ready` time. Adding the same table twice is harmless
    /// — Postgres's ENABLE is idempotent.
    pub fn enable_on(mut self, table: impl Into<String>) -> Self {
        self.tables.push(table.into());
        self
    }

    /// Add a policy to the plugin. The plugin auto-enables RLS on
    /// the policy's table — users can skip the [`Self::enable_on`]
    /// call when every interesting table is already covered by at
    /// least one policy.
    ///
    /// # SQL injection warning
    ///
    /// `using` is **verbatim SQL** interpolated into a Postgres
    /// `CREATE POLICY` statement. There is no parameter binding —
    /// DDL doesn't support it. Pass developer-authored SQL only;
    /// never source any part of this from user input. See [`Policy::using`]
    /// for the full rationale.
    pub fn policy(
        mut self,
        table: impl Into<String>,
        name: impl Into<String>,
        action: Action,
        using: impl Into<String>,
    ) -> Self {
        let table = table.into();
        if !self.tables.iter().any(|t| t == &table) {
            self.tables.push(table.clone());
        }
        self.policies.push(Policy {
            table,
            name: name.into(),
            action,
            using: using.into(),
            with_check: None,
        });
        self
    }

    /// Add a policy with an explicit `WITH CHECK` clause. Useful
    /// when INSERT or UPDATE rules differ from the read predicate
    /// — e.g. users can read all rows but only insert ones owned
    /// by themselves.
    ///
    /// # SQL injection warning
    ///
    /// Both `using` and `with_check` are **verbatim SQL** strings
    /// interpolated into the `CREATE POLICY` DDL with no parameter
    /// binding. Developer-authored SQL only; see [`Policy::using`]
    /// for the full rationale.
    pub fn policy_with_check(
        mut self,
        table: impl Into<String>,
        name: impl Into<String>,
        action: Action,
        using: impl Into<String>,
        with_check: impl Into<String>,
    ) -> Self {
        let table = table.into();
        if !self.tables.iter().any(|t| t == &table) {
            self.tables.push(table.clone());
        }
        self.policies.push(Policy {
            table,
            name: name.into(),
            action,
            using: using.into(),
            with_check: Some(with_check.into()),
        });
        self
    }

    /// Borrow the registered tables. Exposed for tests; user code
    /// rarely needs to introspect the plugin.
    pub fn tables(&self) -> &[String] {
        &self.tables
    }

    /// Borrow the registered policies.
    pub fn policies(&self) -> &[Policy] {
        &self.policies
    }
}

impl Plugin for RlsPlugin {
    fn name(&self) -> &'static str {
        "umbral-rls"
    }

    fn title(&self) -> String {
        "Row-level security".to_string()
    }

    fn routes(&self) -> Router {
        Router::new()
    }

    fn on_ready(&self, _ctx: &AppContext) -> Result<(), PluginError> {
        let has_tenants = umbral::migrate::plugin_order_opt()
            .is_some_and(|plugins| plugins.iter().any(|p| p == "tenants"));
        if has_tenants {
            tracing::warn!(
                plugin = "umbral-rls",
                "umbral-tenants is registered alongside umbral-rls, but RlsPlugin::on_ready \
                 only applies RLS policies to the boot pool's default schema. Tenant-specific \
                 schemas and databases are NOT automatically covered — apply RLS policies per \
                 tenant explicitly until per-tenant policy application lands (gaps7 #75)."
            );
        }
        let pool = umbral::db::pool_dispatched();
        match pool {
            umbral::db::DbPool::Sqlite(_) => {
                // RLS is Postgres-only: SQLite provides NO row isolation, so a
                // SQLite backend with RlsPlugin registered is a security
                // misconfiguration — the operator believes rows are isolated
                // when they aren't. Fail CLOSED in Prod (audit_2 C2/R3, H18);
                // loud-warn in Dev so a SQLite dev setup still boots.
                let is_prod = umbral::settings::get_opt()
                    .map(|s| matches!(s.environment, umbral::Environment::Prod))
                    .unwrap_or(false);
                if is_prod {
                    return Err(Box::<dyn std::error::Error + Send + Sync>::from(
                        "umbral-rls: Row-Level Security is Postgres-only, but the active \
                         backend is SQLite — it provides NO row isolation. Refusing to boot in \
                         Environment::Prod with a false isolation guarantee. Use Postgres, or \
                         remove RlsPlugin.",
                    ) as PluginError);
                }
                tracing::warn!(
                    plugin = "umbral-rls",
                    "Row-Level Security is Postgres-only; the SQLite backend provides NO row \
                     isolation — skipping {} table(s) and {} policy/policies. This is a HARD \
                     ERROR under Environment::Prod.",
                    self.tables.len(),
                    self.policies.len()
                );
                status::record_snapshot(status::RlsSnapshot {
                    backend: status::RlsBackendState::SkippedOnSqlite,
                    tables: self.tables.clone(),
                    policies: self.policies.clone(),
                    tenants_warning: has_tenants,
                });
                Ok(())
            }
            umbral::db::DbPool::Postgres(pg_pool) => {
                // on_ready is sync; sqlx is async. The shared bridge runs the DDL on a
                // multi-thread runtime (or a runtime-less caller). On a CURRENT-thread runtime the
                // Postgres pool is driven by the thread the bridge blocks, so the DDL times out; the
                // checked form turns that bare `PoolTimedOut` into a clear error (gaps8 #42).
                block_on_ready_checked(self.apply_policies(pg_pool))?;
                status::record_snapshot(status::RlsSnapshot {
                    backend: status::RlsBackendState::ActivePostgres,
                    tables: self.tables.clone(),
                    policies: self.policies.clone(),
                    tenants_warning: has_tenants,
                });
                Ok(())
            }
        }
    }
}

impl RlsPlugin {
    /// Render the DDL for one policy. Public for testability — given
    /// a `Policy`, returns the `(drop_sql, create_sql)` pair that
    /// `on_ready` would execute.
    ///
    /// `DROP POLICY IF EXISTS` is the idempotency hatch: re-running
    /// the boot applies the latest definition without duplicate-name
    /// errors. `CREATE POLICY` is the new policy. Both statements
    /// run inside the same async iteration in `apply_policies`.
    pub fn render_policy_sql(&self, p: &Policy) -> (String, String) {
        let drop_sql = format!(
            "DROP POLICY IF EXISTS \"{}\" ON \"{}\"",
            escape_ident(&p.name),
            escape_ident(&p.table)
        );
        let create_sql = match p.action {
            // Postgres rejects USING on FOR INSERT policies — only WITH CHECK
            // is allowed. When `with_check` is unset, reuse `p.using`.
            Action::Insert => {
                let check = p.with_check.as_deref().unwrap_or(&p.using);
                format!(
                    "CREATE POLICY \"{}\" ON \"{}\" FOR INSERT WITH CHECK ({check})",
                    escape_ident(&p.name),
                    escape_ident(&p.table),
                )
            }
            // Postgres rejects WITH CHECK on FOR SELECT / FOR DELETE policies.
            Action::Select | Action::Delete => format!(
                "CREATE POLICY \"{}\" ON \"{}\" FOR {} USING ({})",
                escape_ident(&p.name),
                escape_ident(&p.table),
                p.action.sql_keyword(),
                p.using
            ),
            Action::Update | Action::All => {
                let mut sql = format!(
                    "CREATE POLICY \"{}\" ON \"{}\" FOR {} USING ({})",
                    escape_ident(&p.name),
                    escape_ident(&p.table),
                    p.action.sql_keyword(),
                    p.using
                );
                if let Some(check) = &p.with_check {
                    sql.push_str(&format!(" WITH CHECK ({check})"));
                }
                sql
            }
        };
        (drop_sql, create_sql)
    }

    /// Render the `ALTER TABLE ... ENABLE ROW LEVEL SECURITY`
    /// statement for one table.
    pub fn render_enable_sql(&self, table: &str) -> String {
        format!(
            "ALTER TABLE \"{}\" ENABLE ROW LEVEL SECURITY",
            escape_ident(table)
        )
    }

    /// Render the `ALTER TABLE ... FORCE ROW LEVEL SECURITY` statement for one
    /// table. FORCE makes the policies apply to the table **owner** as well —
    /// without it, the single-`DATABASE_URL` app (which connects as the owner)
    /// is exempt and RLS enforces nothing (audit_2 C2/R1).
    pub fn render_force_sql(&self, table: &str) -> String {
        format!(
            "ALTER TABLE \"{}\" FORCE ROW LEVEL SECURITY",
            escape_ident(table)
        )
    }

    /// Apply this plugin's ENABLE/FORCE, the drop-undeclared reconcile, and the
    /// declared policies to an explicit Postgres pool — the same work `on_ready`
    /// performs. Exposed (like the `render_*` helpers) so a test or an
    /// out-of-`on_ready` caller can drive the full application against a known
    /// pool.
    pub async fn apply_to(&self, pool: &sqlx::PgPool) -> Result<(), sqlx::Error> {
        self.apply_policies(pool).await
    }

    /// Apply every ENABLE, FORCE, undeclared-policy drop, and declared policy
    /// to the given Postgres pool inside one transaction. Async because sqlx
    /// execution is async; called from `on_ready` via
    /// [`umbral::plugin::block_on_ready`].
    async fn apply_policies(&self, pool: &sqlx::PgPool) -> Result<(), sqlx::Error> {
        // gaps7 #74 / RLS-2: Postgres DDL is transactional — wrap ENABLE/FORCE,
        // undeclared-policy drops, and DROP/CREATE in one transaction so a
        // failed policy never leaves the live DB partially mutated.
        let mut tx = pool.begin().await?;
        for table in &self.tables {
            let enable = self.render_enable_sql(table);
            tracing::info!(plugin = "umbral-rls", sql = %enable, "enabling RLS");
            sqlx::query(sqlx::AssertSqlSafe(enable))
                .execute(&mut *tx)
                .await?;
            // FORCE subjects the table OWNER to the policies too (audit_2 C2/R1).
            // umbral's single-`DATABASE_URL` app connects as the owner, whom
            // Postgres exempts from non-forced RLS — so ENABLE alone silently
            // enforces nothing on the common deployment.
            let force = self.render_force_sql(table);
            tracing::info!(plugin = "umbral-rls", sql = %force, "forcing RLS on owner");
            sqlx::query(sqlx::AssertSqlSafe(force))
                .execute(&mut *tx)
                .await?;
        }
        // Reconcile — DROP any policy on an RLS-managed table that is no longer
        // declared in the builder (audit_2 R5).
        self.drop_undeclared_policies(&mut tx).await?;
        // Then apply each declared policy. DROP IF EXISTS + CREATE is the
        // idempotent shape — Postgres has no CREATE OR REPLACE for policies.
        for policy in &self.policies {
            let (drop_sql, create_sql) = self.render_policy_sql(policy);
            tracing::info!(
                plugin = "umbral-rls",
                sql = %drop_sql,
                "dropping policy if exists"
            );
            sqlx::query(sqlx::AssertSqlSafe(drop_sql))
                .execute(&mut *tx)
                .await?;
            tracing::info!(
                plugin = "umbral-rls",
                sql = %create_sql,
                "creating policy"
            );
            sqlx::query(sqlx::AssertSqlSafe(create_sql))
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await?;
        Ok(())
    }

    /// Drop every policy on an RLS-managed table that the builder no longer
    /// declares (audit_2 R5). Runs inside `apply_policies`'s transaction so
    /// drops and recreations commit atomically.
    async fn drop_undeclared_policies(
        &self,
        tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    ) -> Result<(), sqlx::Error> {
        for table in &self.tables {
            let declared: std::collections::HashSet<&str> = self
                .policies
                .iter()
                .filter(|p| &p.table == table)
                .map(|p| p.name.as_str())
                .collect();
            let existing: Vec<String> = sqlx::query_scalar(
                "SELECT policyname FROM pg_policies WHERE tablename = $1 AND schemaname = current_schema()",
            )
            .bind(table)
            .fetch_all(&mut **tx)
            .await?;
            for name in existing {
                if declared.contains(name.as_str()) {
                    continue;
                }
                let drop_sql = format!(
                    "DROP POLICY IF EXISTS \"{}\" ON \"{}\"",
                    escape_ident(&name),
                    escape_ident(table)
                );
                tracing::info!(
                    plugin = "umbral-rls",
                    sql = %drop_sql,
                    "dropping undeclared RLS policy (removed from the builder)"
                );
                sqlx::query(sqlx::AssertSqlSafe(drop_sql))
                    .execute(&mut **tx)
                    .await?;
            }
        }
        Ok(())
    }
}

/// Postgres double-quote escaping for SQL identifiers. Doubles any
/// embedded `"` so a hostile name doesn't break out of the quoted
/// form. Used for table and policy names; the `using` / `with_check`
/// clauses are passed through verbatim (they're SQL expressions the
/// user wrote and is responsible for).
fn escape_ident(s: &str) -> String {
    s.replace('"', "\"\"")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enable_on_appends_table_in_order() {
        let p = RlsPlugin::new().enable_on("post").enable_on("comment");
        assert_eq!(p.tables(), &["post", "comment"]);
    }

    #[test]
    fn policy_auto_enables_table() {
        let p = RlsPlugin::new().policy("post", "read_own", Action::Select, "user_id = 1");
        assert_eq!(p.tables(), &["post"]);
        assert_eq!(p.policies().len(), 1);
        assert_eq!(p.policies()[0].name, "read_own");
    }

    // audit_2 C2/R1: ENABLE alone leaves the table OWNER exempt (the
    // single-DATABASE_URL app connects as owner), so RLS enforces nothing.
    // FORCE is the fix — it must be emitted alongside ENABLE.
    #[test]
    fn force_row_level_security_is_rendered_and_escaped() {
        let p = RlsPlugin::new().enable_on("post");
        assert_eq!(
            p.render_enable_sql("post"),
            "ALTER TABLE \"post\" ENABLE ROW LEVEL SECURITY"
        );
        assert_eq!(
            p.render_force_sql("post"),
            "ALTER TABLE \"post\" FORCE ROW LEVEL SECURITY"
        );
        // A hostile identifier is double-quote-escaped, not interpolated raw.
        assert_eq!(
            p.render_force_sql("a\"b"),
            "ALTER TABLE \"a\"\"b\" FORCE ROW LEVEL SECURITY"
        );
    }

    #[test]
    fn policy_does_not_duplicate_enable() {
        let p = RlsPlugin::new().enable_on("post").policy(
            "post",
            "read_own",
            Action::Select,
            "user_id = 1",
        );
        assert_eq!(p.tables().len(), 1, "post should not be duplicated");
    }

    #[test]
    fn render_enable_sql_quotes_identifier() {
        let p = RlsPlugin::new();
        let sql = p.render_enable_sql("post");
        assert_eq!(sql, "ALTER TABLE \"post\" ENABLE ROW LEVEL SECURITY");
    }

    #[test]
    fn render_policy_sql_emits_drop_then_create() {
        let plugin = RlsPlugin::new();
        let policy = Policy {
            table: "post".to_string(),
            name: "read_own".to_string(),
            action: Action::Select,
            using: "user_id = current_setting('app.user_id')::int".to_string(),
            with_check: None,
        };
        let (drop_sql, create_sql) = plugin.render_policy_sql(&policy);
        assert_eq!(drop_sql, "DROP POLICY IF EXISTS \"read_own\" ON \"post\"");
        assert!(
            create_sql.starts_with("CREATE POLICY \"read_own\" ON \"post\" FOR SELECT USING (")
        );
        assert!(create_sql.contains("user_id = current_setting('app.user_id')::int"));
        assert!(!create_sql.contains("WITH CHECK"));
    }

    #[test]
    fn render_policy_with_check_emits_with_check_clause() {
        let plugin = RlsPlugin::new().policy_with_check(
            "post",
            "owner_only_insert",
            Action::Insert,
            "user_id = current_setting('app.user_id')::int",
            "user_id = current_setting('app.user_id')::int AND status <> 'banned'",
        );
        let (_, create_sql) = plugin.render_policy_sql(&plugin.policies()[0]);
        assert!(create_sql.contains("FOR INSERT WITH CHECK ("));
        assert!(!create_sql.contains("USING ("));
        assert!(create_sql.contains("status <> 'banned'"));
    }

    #[test]
    fn render_insert_policy_without_with_check_uses_using_as_check() {
        let plugin = RlsPlugin::new().policy(
            "post",
            "owner_insert",
            Action::Insert,
            "user_id = current_setting('app.user_id')::int",
        );
        let (_, create_sql) = plugin.render_policy_sql(&plugin.policies()[0]);
        assert_eq!(
            create_sql,
            "CREATE POLICY \"owner_insert\" ON \"post\" FOR INSERT WITH CHECK (user_id = current_setting('app.user_id')::int)"
        );
    }

    #[test]
    fn render_select_and_delete_policies_omit_with_check() {
        let plugin = RlsPlugin::new()
            .policy_with_check("post", "sel", Action::Select, "true", "false")
            .policy_with_check("post", "del", Action::Delete, "true", "false");
        let (_, sel_sql) = plugin.render_policy_sql(&plugin.policies()[0]);
        let (_, del_sql) = plugin.render_policy_sql(&plugin.policies()[1]);
        assert!(!sel_sql.contains("WITH CHECK"));
        assert!(!del_sql.contains("WITH CHECK"));
    }

    #[test]
    fn action_sql_keywords_round_trip() {
        assert_eq!(Action::Select.sql_keyword(), "SELECT");
        assert_eq!(Action::Insert.sql_keyword(), "INSERT");
        assert_eq!(Action::Update.sql_keyword(), "UPDATE");
        assert_eq!(Action::Delete.sql_keyword(), "DELETE");
        assert_eq!(Action::All.sql_keyword(), "ALL");
    }

    #[test]
    fn escape_ident_doubles_inner_quotes() {
        assert_eq!(escape_ident("plain"), "plain");
        assert_eq!(escape_ident("with\"quote"), "with\"\"quote");
    }
}
