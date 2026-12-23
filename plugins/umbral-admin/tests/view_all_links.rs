//! gaps8 #92: the framework's own "View all →" links point at the admin that exists.
//!
//! `TablePayload::view_all_for::<M>()` and `FeedPayload::view_all_for::<M>()` resolve a model's
//! list URL for a dashboard widget, and the single-page admin renders that string as a plain
//! link. They used to emit the template admin's shape, `<base>/<table>/`, which leaves the
//! single-page admin for a page that is being removed. They now emit the single-page admin's
//! models screen, `<base>[/app]/models/<table>`.
//!
//! The assertions are about the SHAPE (under the base path, ending in `/models/<table>`, no
//! trailing slash), not the literal `/app` segment: that segment disappears when the admin moves
//! to its base path, and a link test is not the place to find out. `admin_urls.rs` covers the
//! helper the links are built from.

#![allow(dead_code)]

use serde::{Deserialize, Serialize};
use umbral_admin::{FeedPayload, TablePayload, admin_base_path};

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "valinkorder")]
struct VaLinkOrder {
    id: i64,
    name: String,
}

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "valinkaccount")]
struct VaLinkAccount {
    id: i64,
    name: String,
}

fn assert_models_screen(url: &str, table: &str) {
    let base = admin_base_path();
    assert!(
        url.starts_with(&base),
        "`{url}` must sit under the admin base path `{base}`"
    );
    assert!(
        url.ends_with(&format!("/models/{table}")),
        "`{url}` must be the single-page admin's models screen for `{table}`, \
         not the template admin's `{base}/{table}/`"
    );
}

#[test]
fn a_table_widgets_view_all_link_is_the_models_screen_of_the_model() {
    let payload = TablePayload::new(Vec::new(), Vec::new()).view_all_for::<VaLinkOrder>();

    let url = payload.view_all_url.expect("view_all_for sets a link");
    assert_models_screen(&url, "valinkorder");
}

#[test]
fn a_feed_widgets_view_all_link_is_the_models_screen_of_the_model() {
    let payload = FeedPayload::new(Vec::new()).view_all_for::<VaLinkAccount>();

    let url = payload.view_all_url.expect("view_all_for sets a link");
    assert_models_screen(&url, "valinkaccount");
}

#[test]
fn an_explicit_view_all_url_is_still_taken_as_given() {
    let payload = TablePayload::new(Vec::new(), Vec::new()).view_all_url("/somewhere/else");

    assert_eq!(payload.view_all_url.as_deref(), Some("/somewhere/else"));
}
