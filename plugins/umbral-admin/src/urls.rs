//! Where things live in the admin, as URLs a widget, a plugin or an email can link to.
//!
//! The single-page admin keeps a model's list at `<base>[/app]/models/<table>`, one record at
//! `.../models/<table>/<id>` and a custom view at `.../views/<path>`. The `/app` segment is
//! [`crate::spa::SPA_PREFIX`] and goes away when the admin moves to its base path, so a link built
//! here is right before and after that move and one written by hand is not. The framework's own
//! "View all" links (`TablePayload::view_all_for`, `FeedPayload::view_all_for`) come from here.

use crate::util::urlencoding_simple;

/// The admin URL of a model's list, or of one record when `id` is given.
///
/// Honours the configured base path (`AdminPlugin::base_path`). `table` is the model's table
/// name (`Model::TABLE`); `id` is the record's primary key as text, and is percent-encoded.
///
/// ```rust,ignore
/// let list = umbral_admin::admin_model_url("order", None);
/// let one = umbral_admin::admin_model_url("order", Some("42"));
/// ```
pub fn admin_model_url(table: &str, id: Option<&str>) -> String {
    model_url_in(
        &crate::branding::current().base_path,
        crate::spa::SPA_PREFIX,
        table,
        id,
    )
}

/// The admin URL of a custom view registered with `AdminPlugin::view`, from the view's path
/// (`"security/rls"`). Honours the configured base path.
pub fn admin_view_url(path: &str) -> String {
    view_url_in(
        &crate::branding::current().base_path,
        crate::spa::SPA_PREFIX,
        path,
    )
}

/// The admin URL of one of its own system screens: `"audit"`, `"plugins"`,
/// `"databases"`, `"schema"` or `"views"`. Honours the configured base path.
pub fn admin_system_url(page: &str) -> String {
    system_url_in(
        &crate::branding::current().base_path,
        crate::spa::SPA_PREFIX,
        page,
    )
}

fn system_url_in(base: &str, prefix: &str, page: &str) -> String {
    format!("{base}{prefix}/system/{}", urlencoding_simple(page))
}

fn model_url_in(base: &str, prefix: &str, table: &str, id: Option<&str>) -> String {
    let mut url = format!("{base}{prefix}/models/{}", urlencoding_simple(table));
    if let Some(id) = id {
        url.push('/');
        url.push_str(&urlencoding_simple(id));
    }
    url
}

fn view_url_in(base: &str, prefix: &str, path: &str) -> String {
    // A view path has slashes of its own (`security/rls`): encode each segment, keep the slashes.
    let segments: Vec<String> = path
        .split('/')
        .filter(|segment| !segment.is_empty())
        .map(urlencoding_simple)
        .collect();
    format!("{base}{prefix}/views/{}", segments.join("/"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_model_list_and_a_record_sit_under_the_spa_prefix() {
        assert_eq!(
            model_url_in("/admin", "/app", "order", None),
            "/admin/app/models/order"
        );
        assert_eq!(
            model_url_in("/admin", "/app", "order", Some("42")),
            "/admin/app/models/order/42"
        );
    }

    #[test]
    fn the_prefix_is_the_only_thing_that_changes_when_the_admin_moves_to_its_base() {
        assert_eq!(
            model_url_in("/admin", "", "order", Some("42")),
            "/admin/models/order/42"
        );
        assert_eq!(model_url_in("", "", "order", None), "/models/order");
        assert_eq!(
            view_url_in("/admin", "", "security/rls"),
            "/admin/views/security/rls"
        );
    }

    #[test]
    fn a_system_screen_sits_under_system_and_follows_the_prefix() {
        assert_eq!(
            system_url_in("/admin", "/app", "audit"),
            "/admin/app/system/audit"
        );
        assert_eq!(
            system_url_in("/admin", "", "databases"),
            "/admin/system/databases"
        );
    }

    #[test]
    fn a_primary_key_is_percent_encoded_not_trusted() {
        assert_eq!(
            model_url_in("/admin", "/app", "tag", Some("a b/c?d")),
            "/admin/app/models/tag/a%20b%2Fc%3Fd"
        );
    }

    #[test]
    fn a_view_path_keeps_its_slashes_and_encodes_each_segment() {
        assert_eq!(
            view_url_in("/admin", "/app", "security/rls"),
            "/admin/app/views/security/rls"
        );
        assert_eq!(
            view_url_in("/admin", "/app", "/reports/q 1/"),
            "/admin/app/views/reports/q%201"
        );
    }
}
