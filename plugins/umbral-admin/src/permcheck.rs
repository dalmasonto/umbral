//! Per-model permission checks for the admin handlers.
//!
//! Feature #75. Bridges `umbral-permissions::has_perm_for_superuser`
//! into the admin's handler + template surface so an editor without
//! `<plugin>.change_<model>` can't reach the edit form (via direct URL)
//! and never sees the Edit / Delete / Save buttons (via the template
//! ctx).
//!
//! **Graceful no-op when permissions aren't installed.** If
//! `PermissionsPlugin` is not registered with the framework, every
//! check returns `true` so the admin reverts to pre-#75 behaviour
//! (staff-only via `require_staff`). The opt-in is "install the
//! permissions plugin"; nothing in `AdminPlugin` needs flipping.
//!
//! Codename convention follows the permissions plugin's
//! `add_<model>` / `change_<model>` / `delete_<model>` / `view_<model>`
//! auto-creation, scoped by the plugin name that registered the model
//! (e.g. `"blog.change_post"`).

use serde::Serialize;
use umbral::web::{IntoResponse, Response, StatusCode};
use umbral_auth::AuthUser;

/// Reserved permission codename enforcing `user.is_superuser` unconditionally —
/// even when `PermissionsPlugin` is NOT installed (gaps7 #178). Use
/// [`crate::AdminView::superuser_only`] or [`crate::Widget::superuser_only`]
/// for security-sensitive views/widgets (like Postgres RLS policy inspection)
/// that must never be exposed to non-superuser staff.
pub const SUPERUSER_ONLY_PERMISSION: &str = "umbral.superuser_only";

/// CRUD actions the admin enforces. Matches the four standard
/// permissions `PermissionsPlugin::on_ready` auto-creates per model.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Action {
    View,
    Add,
    Change,
    Delete,
}

impl Action {
    fn codename_verb(self) -> &'static str {
        match self {
            Self::View => "view",
            Self::Add => "add",
            Self::Change => "change",
            Self::Delete => "delete",
        }
    }
}

/// Compute the codename string the permissions plugin keys against —
/// `"<plugin>.<verb>_<table>"`. Lives here so the templating layer and
/// the handler layer agree on the exact key.
pub(crate) fn codename(plugin: &str, table: &str, action: Action) -> String {
    format!("{plugin}.{verb}_{table}", verb = action.codename_verb())
}

/// Returns `true` when the permissions plugin is registered with the
/// framework. Read once per request from the in-memory plugin list, so
/// the cost is a single Vec scan with no I/O.
///
/// Returns `false` (not installed → allow) when the model registry
/// hasn't been initialised yet, which happens in unit tests that never
/// call `App::build()`.
pub(crate) fn permissions_installed() -> bool {
    if !umbral::migrate::is_initialised() {
        return false;
    }
    umbral::migrate::registered_plugins()
        .iter()
        .any(|p| p == "permissions")
}

/// Run one permission check for `(plugin, table, action)`. Returns
/// `true` when:
///   - permissions plugin isn't installed (no-op fallback);
///   - the user is a superuser;
///   - the user has the codename either directly or via a group.
pub(crate) async fn check(user: &AuthUser, plugin: &str, table: &str, action: Action) -> bool {
    if !permissions_installed() {
        return true;
    }
    let perm = codename(plugin, table, action);
    let user_id = user.id.to_string();
    // A DB-layer error here would be the permissions tables missing or
    // a transient pool issue. Either way the safe behaviour is "deny" —
    // refusing a 403 over leaking write access to an unprivileged user.
    umbral_permissions::has_perm_for_superuser(&user_id, user.is_superuser, &perm)
        .await
        .unwrap_or_else(|err| {
            tracing::warn!(
                user_id = user_id.as_str(),
                perm = perm.as_str(),
                error = %err,
                "permission check failed; denying by default"
            );
            false
        })
}

/// Handler-side guard. Returns a 403 [`Response`] when the user lacks
/// the required permission, otherwise `Ok(())` so the caller can `?`
/// the result on a single line.
pub(crate) async fn require(
    user: &AuthUser,
    plugin: &str,
    table: &str,
    action: Action,
) -> Result<(), Response> {
    if check(user, plugin, table, action).await {
        Ok(())
    } else {
        Err((StatusCode::FORBIDDEN, "umbral-admin: permission denied").into_response())
    }
}

/// Check an arbitrary permission codename directly (not the
/// `(plugin, table, action)` triple) — used by custom admin views, which
/// aren't model-bound.
///
/// [`SUPERUSER_ONLY_PERMISSION`] always enforces `user.is_superuser` regardless
/// of whether `PermissionsPlugin` is installed. For any other codename, returns
/// `true` when permissions aren't installed (staff-only baseline), the user is
/// a superuser, or the user holds the codename directly / via a group.
pub(crate) async fn has_codename(user: &AuthUser, codename: &str) -> bool {
    if codename == SUPERUSER_ONLY_PERMISSION {
        return user.is_superuser;
    }
    if !permissions_installed() {
        return true;
    }
    let user_id = user.id.to_string();
    umbral_permissions::has_perm_for_superuser(&user_id, user.is_superuser, codename)
        .await
        .unwrap_or_else(|err| {
            tracing::warn!(
                user_id = user_id.as_str(),
                perm = codename,
                error = %err,
                "codename permission check failed; denying by default"
            );
            false
        })
}

/// Handler-side guard for a raw codename. `Ok(())` when allowed, else a
/// 403 [`Response`]. Mirrors [`require`] for the model-bound path.
pub(crate) async fn require_codename(user: &AuthUser, codename: &str) -> Result<(), Response> {
    require_codename_msg(user, codename, "umbral-admin: permission denied").await
}

/// [`require_codename`] with a caller-supplied 403 body. The bulk-action
/// dispatcher reaches for this so its denial names the action explicitly
/// ("permission denied for this action") while still routing through the
/// one codename-check path (no-op when permissions absent, superuser-pass,
/// deny-on-DB-error) — the check must not fork per call site.
pub(crate) async fn require_codename_msg(
    user: &AuthUser,
    codename: &str,
    denied_msg: &'static str,
) -> Result<(), Response> {
    if has_codename(user, codename).await {
        Ok(())
    } else {
        Err((StatusCode::FORBIDDEN, denied_msg).into_response())
    }
}

/// The viewer's full permission codename set, loaded ONCE so a whole page of
/// per-model checks (the nav tree, a model list with row actions) is then
/// answered in memory instead of one query per model.
///
/// `None` means "every codename is allowed": `PermissionsPlugin` is not
/// installed (the staff-only baseline) or the viewer is a superuser. `Some`
/// is exactly the set the viewer holds. A lookup failure yields
/// `Some(empty)` — deny by default, never fail open.
pub(crate) async fn viewer_codenames(user: &AuthUser) -> Option<std::collections::HashSet<String>> {
    if !permissions_installed() || user.is_superuser {
        return None;
    }
    let user_id = user.id.to_string();
    match umbral_permissions::user_perms(&user_id).await {
        Ok(set) => Some(set),
        Err(err) => {
            tracing::warn!(
                user_id = user_id.as_str(),
                error = %err,
                "viewer codename set failed to load; denying by default"
            );
            Some(std::collections::HashSet::new())
        }
    }
}

/// Per-(user, model) permission bundle passed to templates. Serializes
/// as `{can_view, can_add, can_change, can_delete}` so template guards
/// stay declarative: `{% if perms.can_change %}…{% endif %}`.
#[derive(Debug, Clone, Copy, Serialize)]
pub(crate) struct AdminPerms {
    pub can_view: bool,
    pub can_add: bool,
    pub can_change: bool,
    pub can_delete: bool,
}

impl AdminPerms {
    /// Resolve all four flags from a pre-loaded codename set.
    ///
    /// Pure, no I/O — called by [`Self::load`] after the single
    /// `user_perms` query and tested directly in unit tests.
    fn from_codenames(
        codenames: &std::collections::HashSet<String>,
        plugin: &str,
        table: &str,
    ) -> Self {
        Self {
            can_view: codenames.contains(&codename(plugin, table, Action::View)),
            can_add: codenames.contains(&codename(plugin, table, Action::Add)),
            can_change: codenames.contains(&codename(plugin, table, Action::Change)),
            can_delete: codenames.contains(&codename(plugin, table, Action::Delete)),
        }
    }

    /// Probe all four standard actions for one (user, plugin, table)
    /// tuple. Loads the user's permission set once (one DB query) and
    /// resolves all flags in memory — no per-action queries.
    pub(crate) async fn load(user: &AuthUser, plugin: &str, table: &str) -> Self {
        if !permissions_installed() || user.is_superuser {
            return Self {
                can_view: true,
                can_add: true,
                can_change: true,
                can_delete: true,
            };
        }
        let user_id = user.id.to_string();
        let perms = match umbral_permissions::user_perms(&user_id).await {
            Ok(perms) => perms,
            Err(err) => {
                tracing::warn!(
                    user_id = user_id.as_str(),
                    error = %err,
                    "permission set load failed; denying admin model actions by default"
                );
                return Self {
                    can_view: false,
                    can_add: false,
                    can_change: false,
                    can_delete: false,
                };
            }
        };
        Self::from_codenames(&perms, plugin, table)
    }

    /// Resolve the four flags for one model from a [`viewer_codenames`] set
    /// already in memory. `None` (everything allowed) grants all four.
    pub(crate) fn for_viewer(
        codenames: Option<&std::collections::HashSet<String>>,
        plugin: &str,
        table: &str,
    ) -> Self {
        match codenames {
            None => Self {
                can_view: true,
                can_add: true,
                can_change: true,
                can_delete: true,
            },
            Some(set) => Self::from_codenames(set, plugin, table),
        }
    }

    /// [`Self::for_viewer`] for a model whose metadata is in hand: a model that opts
    /// out of creation through the admin (`#[umbral(admin_create = false)]`,
    /// gaps8 #91) never allows `add`, whatever the viewer holds. Every place that
    /// reports or enforces `add` goes through here, so the sidebar, the schema, the
    /// record document and the create endpoint cannot disagree.
    pub(crate) fn for_model(
        codenames: Option<&std::collections::HashSet<String>>,
        plugin: &str,
        meta: &umbral::migrate::ModelMeta,
    ) -> Self {
        let mut perms = Self::for_viewer(codenames, plugin, &meta.table);
        if !meta.admin_create {
            perms.can_add = false;
        }
        perms
    }
}

/// Whether the viewer may read the audit log: they hold `view` on the audit
/// trail (`app.view_umbral_audit`, the trail belongs to the implicit `app`
/// plugin), are a superuser, or `PermissionsPlugin` is not installed.
///
/// The one definition of that rule. `bootstrap.capabilities.audit_log` reports
/// it so a client draws the Audit log entry only for someone who can open it,
/// and the audit endpoint authorizes on it, so the two cannot disagree.
pub(crate) fn can_read_audit_log(codenames: Option<&std::collections::HashSet<String>>) -> bool {
    AdminPerms::for_viewer(
        codenames,
        umbral::migrate::APP_PLUGIN_NAME,
        umbral::orm::audit::AUDIT_TABLE,
    )
    .can_view
}

/// The tables the viewer may `view`, from a [`viewer_codenames`] set already in
/// memory. `None` means every table (no permissions plugin, or a superuser), the
/// same convention `viewer_codenames` and [`AdminPerms::for_viewer`] use.
///
/// The one definition of "which models may this viewer see into". The audit
/// endpoint scopes its rows by it, and so do the dashboard's audit widgets, so a
/// number on the dashboard can never count an event the audit screen would
/// refuse to list.
pub(crate) fn viewable_tables(
    codenames: Option<&std::collections::HashSet<String>>,
) -> Option<std::collections::HashSet<String>> {
    codenames.map(|held| {
        crate::discovery::discover_models()
            .into_iter()
            .filter(|(owner, meta)| AdminPerms::for_viewer(Some(held), owner, &meta.table).can_view)
            .map(|(_, meta)| meta.table)
            .collect()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn codename_follows_expected_shape() {
        assert_eq!(codename("blog", "post", Action::View), "blog.view_post");
        assert_eq!(codename("blog", "post", Action::Add), "blog.add_post");
        assert_eq!(codename("blog", "post", Action::Change), "blog.change_post");
        assert_eq!(codename("blog", "post", Action::Delete), "blog.delete_post");
    }

    #[test]
    fn codename_keeps_plugin_dot_table_separation() {
        // Plugin and table names can include underscores; the only
        // structural separators are the literal `.` and `_<table>`.
        assert_eq!(
            codename("user_mgmt", "auth_user", Action::Change),
            "user_mgmt.change_auth_user"
        );
    }

    // -----------------------------------------------------------------------
    // AdminPerms::from_codenames — pure flag resolution, no DB, no async.
    //
    // These tests confirm that the in-memory resolution layer (which is the
    // whole point of the one-query fix: load once, check in memory) maps
    // codenames to the correct boolean flags. The `load` function calls
    // `from_codenames` after the single `user_perms` query, so verifying
    // this function verifies the flag logic without any I/O.
    // -----------------------------------------------------------------------

    /// A user with only `view_<model>` in their codename set gets can_view=true
    /// and the other three flags false. Confirms per-flag granularity.
    #[test]
    fn from_codenames_view_only() {
        let codenames: HashSet<String> = ["blog.view_post".to_string()].into_iter().collect();
        let perms = AdminPerms::from_codenames(&codenames, "blog", "post");
        assert!(
            perms.can_view,
            "expected can_view=true with view_post codename"
        );
        assert!(!perms.can_add, "expected can_add=false without add_post");
        assert!(
            !perms.can_change,
            "expected can_change=false without change_post"
        );
        assert!(
            !perms.can_delete,
            "expected can_delete=false without delete_post"
        );
    }

    /// A user with change + delete but NOT view or add gets exactly those two.
    #[test]
    fn from_codenames_change_and_delete_subset() {
        let codenames: HashSet<String> = [
            "shop.change_product".to_string(),
            "shop.delete_product".to_string(),
        ]
        .into_iter()
        .collect();
        let perms = AdminPerms::from_codenames(&codenames, "shop", "product");
        assert!(!perms.can_view, "no view_product → can_view must be false");
        assert!(!perms.can_add, "no add_product → can_add must be false");
        assert!(
            perms.can_change,
            "change_product present → can_change must be true"
        );
        assert!(
            perms.can_delete,
            "delete_product present → can_delete must be true"
        );
    }

    /// A user with ALL four codenames gets all four flags true.
    #[test]
    fn from_codenames_full_set() {
        let codenames: HashSet<String> = [
            "blog.view_post".to_string(),
            "blog.add_post".to_string(),
            "blog.change_post".to_string(),
            "blog.delete_post".to_string(),
        ]
        .into_iter()
        .collect();
        let perms = AdminPerms::from_codenames(&codenames, "blog", "post");
        assert!(perms.can_view);
        assert!(perms.can_add);
        assert!(perms.can_change);
        assert!(perms.can_delete);
    }

    /// An empty codename set → all flags false.
    #[test]
    fn from_codenames_empty_set_denies_all() {
        let codenames: HashSet<String> = HashSet::new();
        let perms = AdminPerms::from_codenames(&codenames, "blog", "post");
        assert!(!perms.can_view);
        assert!(!perms.can_add);
        assert!(!perms.can_change);
        assert!(!perms.can_delete);
    }

    /// Codenames for a DIFFERENT model in the same plugin do NOT bleed into
    /// the checked model's flags. This guards against accidental prefix matches.
    #[test]
    fn from_codenames_does_not_bleed_across_models() {
        let codenames: HashSet<String> = [
            // `post` perms — should NOT affect `comment` flags
            "blog.view_post".to_string(),
            "blog.add_post".to_string(),
            "blog.change_post".to_string(),
            "blog.delete_post".to_string(),
        ]
        .into_iter()
        .collect();
        let perms = AdminPerms::from_codenames(&codenames, "blog", "comment");
        assert!(
            !perms.can_view,
            "post perm must not bleed into comment.can_view"
        );
        assert!(
            !perms.can_add,
            "post perm must not bleed into comment.can_add"
        );
        assert!(
            !perms.can_change,
            "post perm must not bleed into comment.can_change"
        );
        assert!(
            !perms.can_delete,
            "post perm must not bleed into comment.can_delete"
        );
    }

    /// Codenames from a different plugin don't grant access for the target plugin.
    #[test]
    fn from_codenames_does_not_bleed_across_plugins() {
        let codenames: HashSet<String> = [
            "other_plugin.view_post".to_string(),
            "other_plugin.add_post".to_string(),
        ]
        .into_iter()
        .collect();
        let perms = AdminPerms::from_codenames(&codenames, "blog", "post");
        assert!(
            !perms.can_view,
            "other plugin's perm must not grant blog.view_post"
        );
        assert!(
            !perms.can_add,
            "other plugin's perm must not grant blog.add_post"
        );
    }

    // has_codename / require_codename: when the permissions plugin is NOT
    // installed (the unit-test process), both must allow (staff-only baseline).
    #[tokio::test]
    async fn codename_checks_allow_when_permissions_absent() {
        use chrono::Utc;
        let user = umbral_auth::AuthUser {
            id: 1,
            username: "staff".to_string(),
            email: "staff@example.com".to_string(),
            password_hash: "!".to_string(),
            is_active: true,
            is_staff: true,
            is_superuser: false,
            date_joined: Utc::now(),
            last_login: None,
            email_verified_at: None,
        };
        assert!(
            super::has_codename(&user, "reports.view_sales").await,
            "absent permissions plugin → allow"
        );
        assert!(
            super::require_codename(&user, "reports.view_sales")
                .await
                .is_ok(),
            "require_codename Ok when allowed"
        );
    }

    // gaps7 #178: SUPERUSER_ONLY_PERMISSION must ALWAYS enforce `is_superuser`,
    // even when `PermissionsPlugin` is not installed.
    #[tokio::test]
    async fn superuser_only_permission_denies_non_superuser_even_without_permissions_plugin() {
        use chrono::Utc;
        let staff = umbral_auth::AuthUser {
            id: 2,
            username: "staff".to_string(),
            email: "staff@example.com".to_string(),
            password_hash: "!".to_string(),
            is_active: true,
            is_staff: true,
            is_superuser: false,
            date_joined: Utc::now(),
            last_login: None,
            email_verified_at: None,
        };
        let mut superuser = staff.clone();
        superuser.is_superuser = true;

        assert!(
            !super::has_codename(&staff, super::SUPERUSER_ONLY_PERMISSION).await,
            "non-superuser staff must be denied SUPERUSER_ONLY_PERMISSION"
        );
        assert!(
            super::require_codename(&staff, super::SUPERUSER_ONLY_PERMISSION)
                .await
                .is_err(),
            "require_codename must return 403 for non-superuser staff"
        );
        assert!(
            super::has_codename(&superuser, super::SUPERUSER_ONLY_PERMISSION).await,
            "superuser must be allowed SUPERUSER_ONLY_PERMISSION"
        );
    }
}

#[cfg(test)]
mod for_model_tests {
    use super::*;
    use std::collections::HashSet;

    fn meta(table: &str, admin_create: bool) -> umbral::migrate::ModelMeta {
        umbral::migrate::ModelMeta {
            table: table.to_string(),
            admin_create,
            ..umbral::migrate::ModelMeta::default()
        }
    }

    /// A viewer who holds everything still cannot `add` to a model that opted out of
    /// creation, and the other three actions are untouched.
    #[test]
    fn a_model_that_refuses_creation_never_allows_add() {
        let perms = AdminPerms::for_model(None, "app", &meta("owned", false));
        assert!(!perms.can_add, "the model refuses creation");
        assert!(perms.can_view && perms.can_change && perms.can_delete);
    }

    #[test]
    fn an_ordinary_model_keeps_the_viewers_own_permissions() {
        let perms = AdminPerms::for_model(None, "app", &meta("ordinary", true));
        assert!(perms.can_add && perms.can_view && perms.can_change && perms.can_delete);

        let mut held = HashSet::new();
        held.insert(codename("app", "ordinary", Action::View));
        let perms = AdminPerms::for_model(Some(&held), "app", &meta("ordinary", true));
        assert!(perms.can_view);
        assert!(!perms.can_add, "no add_ordinary held");
    }
}
