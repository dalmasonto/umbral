//! gaps8 #31: every table the deleted `DEFAULT_BLOCKED_TABLES` named is still
//! closed, now because its own model says so.
//!
//! `umbral-rest` used to keep a ten-entry name list of other plugins' tables
//! (`auth_user`, `session`, `umbral_migrations`, the `permissions_*` tables,
//! `task_row`, `admin_audit_log`). That list is gone, so a regression that dropped
//! `#[umbral(internal)]` from one of those models would silently re-open it. This
//! pins exactly the old list, against the real registry, so that cannot happen:
//! the eight tables that live in the plugins this crate can boot must be registered
//! AND internal, and `umbral_migrations` must not be a registered model at all
//! (REST routes only registered models, so it has nothing to serve). The tenth,
//! `admin_audit_log`, is pinned in `umbral-admin`'s own guard.

use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
use umbral_auth::{AuthPlugin, AuthUser};
use umbral_permissions::PermissionsPlugin;
use umbral_sessions::SessionsPlugin;
use umbral_tasks::TasksPlugin;

/// The old list, minus `umbral_migrations` (asserted absent below) and
/// `admin_audit_log` (pinned in the admin crate).
const OLD_LIST: &[&str] = &[
    "auth_user",
    "session",
    "permissions_permission",
    "permissions_contenttype",
    "permissions_group",
    "permissions_usergroup",
    "permissions_userpermission",
    "task_row",
];

#[tokio::test]
async fn every_table_the_old_block_list_named_is_registered_and_internal() {
    let settings = umbral::Settings::from_env().expect("figment defaults");
    let tmp = tempfile::tempdir().expect("tempdir");
    let pool = SqlitePoolOptions::new()
        .max_connections(5)
        .connect_with(
            SqliteConnectOptions::new()
                .busy_timeout(std::time::Duration::from_secs(5))
                .filename(tmp.path().join("old_block_list.sqlite"))
                .create_if_missing(true),
        )
        .await
        .expect("pool");

    umbral::App::builder()
        .settings(settings)
        .database("default", pool)
        .plugin(SessionsPlugin::default())
        .plugin(
            AuthPlugin::<AuthUser>::default()
                .disable_password_validation()
                .disable_throttle(),
        )
        .plugin(PermissionsPlugin)
        .plugin(TasksPlugin::default())
        .build()
        .expect("App::build");

    let registered: Vec<String> = umbral::migrate::registered_models()
        .into_iter()
        .map(|m| m.table)
        .collect();

    for table in OLD_LIST {
        assert!(
            registered.iter().any(|t| t == table),
            "`{table}` was on the old REST block list but is not a registered model in this app, \
             so the check below would prove nothing"
        );
        assert!(
            umbral::migrate::table_is_internal(table),
            "`{table}` was on the old REST block list and is no longer `#[umbral(internal)]`: \
             it is now served to anonymous readers by a default RestPlugin"
        );
    }

    assert!(
        !registered.iter().any(|t| t == "umbral_migrations"),
        "`umbral_migrations` became a registered model, so REST can route it; it needs \
         `#[umbral(internal)]` (it was on the old block list)"
    );
}
