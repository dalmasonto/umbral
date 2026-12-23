//! gaps8 #92: `admin_model_url` and `admin_view_url`, the one place that knows where things
//! live in the admin.
//!
//! A widget, a plugin or an email that links INTO the admin used to hand-build
//! `{admin_base_path()}/custom-views/...` or `<base>/<table>/`, shapes that belong to the template
//! admin. These two functions build the single-page admin's URLs and know where it is mounted, so
//! a link stays right when the admin moves to its base path. The exact strings for each mount
//! point are unit-tested inside the crate; this file pins the public contract a consumer relies
//! on: honours the base path, a record sits under its list, a view keeps its slashes, a key is
//! encoded, and the framework's own "View all" links are built from the same helper.

#![allow(dead_code)]

use serde::{Deserialize, Serialize};
use umbral_admin::{TablePayload, admin_base_path, admin_model_url, admin_view_url};

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "auorder")]
struct AuOrder {
    id: i64,
    name: String,
}

#[test]
fn a_models_list_is_under_the_base_path_on_the_models_screen() {
    let url = admin_model_url("auorder", None);

    assert!(url.starts_with(&admin_base_path()), "{url}");
    assert!(url.ends_with("/models/auorder"), "{url}");
}

#[test]
fn a_record_sits_directly_under_its_list() {
    let list = admin_model_url("auorder", None);
    let record = admin_model_url("auorder", Some("42"));

    assert_eq!(record, format!("{list}/42"));
}

#[test]
fn a_primary_key_is_encoded_so_it_cannot_change_the_path() {
    let record = admin_model_url("auorder", Some("a b/../c?d#e"));

    assert!(
        record.ends_with("/models/auorder/a%20b%2F..%2Fc%3Fd%23e"),
        "{record}"
    );
}

#[test]
fn a_custom_view_keeps_the_slashes_of_its_path() {
    let url = admin_view_url("security/rls");

    assert!(url.starts_with(&admin_base_path()), "{url}");
    assert!(url.ends_with("/views/security/rls"), "{url}");
}

#[test]
fn the_view_all_links_are_built_from_the_same_helper() {
    let link = TablePayload::new(Vec::new(), Vec::new())
        .view_all_for::<AuOrder>()
        .view_all_url;

    assert_eq!(link, Some(admin_model_url("auorder", None)));
}
