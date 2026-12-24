//! The hardcoded `Post` model.
//!
//! M1 ships exactly one model so the QuerySet machinery has something
//! concrete to query against. Per CLAUDE.md M1: "QuerySet builder → SQL
//! for one hard-coded model (no macros)." The model is intentionally
//! tiny: an autoincrement primary key, two text columns, and a nullable
//! datetime column. That covers the basic field-type repertoire (i64,
//! String, Option<DateTime<Utc>>) the column module needs to demonstrate.
//!
//! At M2 the `Model` trait gets extracted from this concrete shape; at M3
//! the trait impl gets generated from a `#[derive(Model)]` on the struct.
//! The struct itself is the eventual target both abstractions converge on.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

/// A blog post. The M1 hardcoded model.
///
/// The struct derives `sqlx::FromRow` so a sea-query SELECT can be
/// executed via `sqlx::query_as::<_, Post>(...)` and rows come back
/// already typed. This is the M1 stand-in for the M3 derive macro that
/// will eventually generate the same impl.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, sqlx::FromRow)]
pub struct Post {
    pub id: i64,
    pub title: String,
    pub body: String,
    pub published_at: Option<DateTime<Utc>>,
}

impl Post {
    /// Entry point for queries: `Post::objects().filter(...).fetch().await`.
    ///
    /// Returns a `Manager<Post>` which in turn produces `QuerySet<Post>`s
    /// via its chainable methods. See `docs/specs/03-orm-querysets.md`.
    pub fn objects() -> crate::orm::Manager<Post> {
        crate::orm::Manager::new()
    }
}

/// The hand-written `Model` impl. M3 will generate this exact impl from
/// `#[derive(Model)]` on the struct above.
///
/// `Post::TABLE` and `Post::FIELDS` are reached via the trait (not as
/// inherent consts); call sites use `<Post as Model>::TABLE` or just
/// `Post::TABLE` when the trait is in scope.
impl crate::orm::Model for Post {
    type PrimaryKey = i64;

    const NAME: &'static str = "Post";

    const TABLE: &'static str = "post";

    const FIELDS: &'static [crate::orm::FieldSpec] = &[
        crate::orm::FieldSpec {
            name: "id",
            ty: crate::orm::SqlType::BigInt,
            primary_key: true,
            nullable: false,
            supported_backends: &[],
            fk_target: None,
            noform: false,
            privileged: false,
            private: false,
            secret: false,
            db_constraint: true,
            noedit: false,
            nolink: false,
            auto_user_add: false,
            auto_user: false,
            is_string_repr: false,
            max_length: 0,
            choices: &[],
            choice_labels: &[],
            default: "",
            is_multichoice: false,
            unique: false,
            on_delete: crate::orm::FkAction::NoAction,
            on_update: crate::orm::FkAction::NoAction,
            index: false,
            auto_now_add: false,
            auto_uuid: false,
            auto_now: false,
            trim: false,
            lowercase: false,
            case_insensitive: false,
            help: "",
            example: "",
            widget: None,
            min: None,
            max: None,
            text_format: ::core::option::Option::None,
            slug_from: ::core::option::Option::None,
        },
        crate::orm::FieldSpec {
            name: "title",
            ty: crate::orm::SqlType::Text,
            primary_key: false,
            nullable: false,
            supported_backends: &[],
            fk_target: None,
            noform: false,
            privileged: false,
            private: false,
            secret: false,
            db_constraint: true,
            noedit: false,
            nolink: false,
            auto_user_add: false,
            auto_user: false,
            is_string_repr: false,
            max_length: 0,
            choices: &[],
            choice_labels: &[],
            default: "",
            is_multichoice: false,
            unique: false,
            on_delete: crate::orm::FkAction::NoAction,
            on_update: crate::orm::FkAction::NoAction,
            index: false,
            auto_now_add: false,
            auto_uuid: false,
            auto_now: false,
            trim: false,
            lowercase: false,
            case_insensitive: false,
            help: "",
            example: "",
            widget: None,
            min: None,
            max: None,
            text_format: ::core::option::Option::None,
            slug_from: ::core::option::Option::None,
        },
        crate::orm::FieldSpec {
            name: "body",
            ty: crate::orm::SqlType::Text,
            primary_key: false,
            nullable: false,
            supported_backends: &[],
            fk_target: None,
            noform: false,
            privileged: false,
            private: false,
            secret: false,
            db_constraint: true,
            noedit: false,
            nolink: false,
            auto_user_add: false,
            auto_user: false,
            is_string_repr: false,
            max_length: 0,
            choices: &[],
            choice_labels: &[],
            default: "",
            is_multichoice: false,
            unique: false,
            on_delete: crate::orm::FkAction::NoAction,
            on_update: crate::orm::FkAction::NoAction,
            index: false,
            auto_now_add: false,
            auto_uuid: false,
            auto_now: false,
            trim: false,
            lowercase: false,
            case_insensitive: false,
            help: "",
            example: "",
            widget: None,
            min: None,
            max: None,
            text_format: ::core::option::Option::None,
            slug_from: ::core::option::Option::None,
        },
        crate::orm::FieldSpec {
            name: "published_at",
            ty: crate::orm::SqlType::Timestamptz,
            primary_key: false,
            nullable: true,
            supported_backends: &[],
            fk_target: None,
            noform: false,
            privileged: false,
            private: false,
            secret: false,
            db_constraint: true,
            noedit: false,
            nolink: false,
            auto_user_add: false,
            auto_user: false,
            is_string_repr: false,
            max_length: 0,
            choices: &[],
            choice_labels: &[],
            default: "",
            is_multichoice: false,
            unique: false,
            on_delete: crate::orm::FkAction::NoAction,
            on_update: crate::orm::FkAction::NoAction,
            index: false,
            auto_now_add: false,
            auto_uuid: false,
            auto_now: false,
            trim: false,
            lowercase: false,
            case_insensitive: false,
            help: "",
            example: "",
            widget: None,
            min: None,
            max: None,
            text_format: ::core::option::Option::None,
            slug_from: ::core::option::Option::None,
        },
    ];

    fn primary_key(&self) -> i64 {
        self.id
    }
}

/// `Post` has no FK fields, so `HydrateRelated` is a no-op.
impl crate::orm::HydrateRelated for Post {
    fn fk_id_for(&self, _field_name: &str) -> Option<serde_json::Value> {
        None
    }
    fn hydrate_fk(&mut self, _field_name: &str, _row: &serde_json::Value) {}
}

/// The sibling column module.
///
/// Each column constant here is the typed handle used in `filter` /
/// `order_by` predicates: `post::ID.eq(2)`, `post::PUBLISHED_AT.is_not_null()`,
/// etc. M3 will generate this module from the `#[derive(Model)]` on the
/// struct above.
///
/// The double-`post` path (`umbral_core::orm::post::post::ID`) reads oddly
/// but matches the spec's `<model>.rs` file + sibling `mod <model>` of
/// column constants convention. clippy's `module_inception` lint is
/// silenced because the pattern is intentional.
#[allow(clippy::module_inception)]
pub mod post {
    use super::Post;
    use crate::orm::column::{IntCol, NullableDateTimeCol, StrCol};

    pub const ID: IntCol<Post> = IntCol::new("id");
    pub const TITLE: StrCol<Post> = StrCol::new("title");
    pub const BODY: StrCol<Post> = StrCol::new("body");
    pub const PUBLISHED_AT: NullableDateTimeCol<Post> = NullableDateTimeCol::new("published_at");
}

#[cfg(test)]
mod tests {
    use crate::orm::Model;

    use super::Post;

    /// `Post` is the one hand-written `impl Model` in the crate and it names no
    /// icon, so it reads what the TRAIT defaults to. The derive sets its own
    /// default (pinned in umbral-macros' display_icon tests); this pins the
    /// other half, the one a hand-written model gets: a table, not a database,
    /// because a model is a table of rows.
    #[test]
    fn a_hand_written_model_that_names_no_icon_gets_the_table_icon() {
        assert_eq!(<Post as Model>::ICON, "table");
    }
}
