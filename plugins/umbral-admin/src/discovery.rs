//! Runtime model discovery — walks the framework's plugin registry to
//! produce a `(plugin_name, ModelMeta)` list every handler can iterate
//! without re-implementing the framework's discovery logic.
//!
//! Cheap enough to call per request (it's an in-memory walk, no I/O).
//! Callers that need stable iteration order between calls should
//! collect into a sorted `Vec`.

use umbral::migrate::{Column, ModelMeta};

/// Every registered model, paired with the plugin that owns it.
pub(crate) fn discover_models() -> Vec<(String, ModelMeta)> {
    let mut out: Vec<(String, ModelMeta)> = Vec::new();
    for plugin in umbral::migrate::registered_plugins() {
        for model in umbral::migrate::models_for_plugin(&plugin) {
            out.push((plugin.clone(), model));
        }
    }
    out
}

/// The audit trails: tables the admin and the framework RECORD INTO.
///
/// Core's `umbral_audit` holds every write to an `#[umbral(audited)]` model with
/// the changed values; the admin's own `admin_audit_log` holds who did what in
/// the admin. If the generic admin served them like any other model, staff could
/// edit or delete the evidence, and the generic list would show whatever older
/// releases recorded in plaintext. So the generic admin treats them as not a
/// model at all (see [`find_model`]); they are read only through their own
/// read-only screens.
pub(crate) const TRAIL_TABLES: [&str; 2] = [
    umbral::orm::audit::AUDIT_TABLE,
    <crate::models::AdminAuditLog as umbral::orm::Model>::TABLE,
];

/// Whether `table` is one of the [`TRAIL_TABLES`]. The one name for the rule,
/// so every place that must agree on it asks the same question.
pub(crate) fn is_trail_table(table: &str) -> bool {
    TRAIL_TABLES.contains(&table)
}

/// The admin's own state: tables it keeps so that what a person chose in the admin
/// follows their account (theme, density, hidden columns, the dashboard layout).
///
/// Their screen is the theme, sidebar and View controls, not a list of rows: shown
/// as a model, `admin_user_pref` is a "User preferences" entry whose list has a
/// bare `User ID 1` and raw JSON, and a way to hand-edit what the controls already
/// write. So the generic admin treats them as not a model either, by the same rule
/// as the audit trails ([`is_unserved_table`]). They are written only through the
/// typed helpers in `models.rs` and `GET`/`PATCH /api/prefs`.
pub(crate) const OWN_STATE_TABLES: [&str; 1] =
    [<crate::models::AdminUserPref as umbral::orm::Model>::TABLE];

/// The framework's own records of what it stores: tables the admin SHOWS and does not let anyone
/// change or delete.
///
/// `media_file` is the ledger of every file the storage plugin holds: its key, the filename the
/// client sent, its size, its status and the user who uploaded it. A row is how the file access
/// gate learns who owns a file, and the file and its row go together (deleting the record that
/// holds a file removes both), so a row edited or deleted by hand breaks the tie between the two:
/// a `key` or an `owner` changed in the admin publishes or hides a file, a deleted row leaves the
/// blob behind. Staff read it (to see what is stored, and who put it there); nothing writes it
/// but the storage plugin. The same shape as `#[umbral(admin_create = false)]`, which already
/// stops a row being made here; this stops it being changed or removed. A permission cannot do it,
/// because a superuser holds every one.
///
/// Named by table, as the admin names every table it cannot depend on a plugin for
/// (`find_model("media_file")` in the upload cleanup does the same).
pub(crate) const READ_ONLY_TABLES: [&str; 1] = ["media_file"];

/// Whether `table` is one of the [`READ_ONLY_TABLES`].
pub(crate) fn is_read_only_table(table: &str) -> bool {
    READ_ONLY_TABLES.contains(&table)
}

/// Whether `table` is one of the [`OWN_STATE_TABLES`].
pub(crate) fn is_own_state_table(table: &str) -> bool {
    OWN_STATE_TABLES.contains(&table)
}

/// Whether the generic admin refuses `table` as a model: an audit trail
/// ([`TRAIL_TABLES`]) or the admin's own state ([`OWN_STATE_TABLES`]). The one
/// question the sidebar, the command palette, the Schema picker and every
/// per-model route ask, so they cannot disagree about which tables are models.
pub(crate) fn is_unserved_table(table: &str) -> bool {
    is_trail_table(table) || is_own_state_table(table)
}

/// The models the generic admin lists and offers: every discovered model except
/// the audit trails and the admin's own state. For anything that ENUMERATES models
/// for a person to pick from (the sidebar, the command palette). Use
/// [`discover_models`] only where those tables must still appear as what they
/// are, such as a schema graph.
pub(crate) fn browsable_models() -> Vec<(String, ModelMeta)> {
    discover_models()
        .into_iter()
        .filter(|(_, m)| !is_unserved_table(&m.table))
        .collect()
}

/// Look up one model by SQL table name. Returns `None` for unknown tables and
/// for the tables the admin does not serve as models ([`is_unserved_table`]):
/// callers map that to a 404, so such a table is indistinguishable from one that
/// does not exist, for every per-model route in the JSON API.
pub(crate) fn find_model(table: &str) -> Option<(String, ModelMeta)> {
    if is_unserved_table(table) {
        return None;
    }
    discover_models()
        .into_iter()
        .find(|(_, m)| m.table == table)
}

/// Primary-key column descriptor for a model. Every umbral model has a
/// PK by `Model` trait contract, so this is `Option` only because the
/// signature can't express "always Some" without a panic-or-bug branch.
pub(crate) fn pk_column(model: &ModelMeta) -> Option<&Column> {
    model.fields.iter().find(|c| c.primary_key)
}

/// Default list-display when the admin model carries no explicit
/// `list_display`.
///
/// Two-state behaviour:
///
/// 1. If at least one field is tagged `#[umbral(string)]`, render
///    `[<tagged field>, <other short fields>]` — the string
///    representation plus any column compact enough to fit in a table
///    cell. "Short" excludes unbounded `Text` (no `max_length`),
///    `Json`, `Array`, and `FullText` because those tend to be
///    long-form content that blows out the row. The PK isn't
///    rendered as a separate column because every row in the admin
///    is clickable into the sheet, so the id is already reachable.
/// 2. Otherwise show every column. The `string` attribute is the
///    sole opt-in for the compact form; without it the changelist
///    stays at the legacy "show all fields" default, so adding the
///    derive doesn't silently rewrite existing changelists.
pub(crate) fn default_list_display(model: &ModelMeta) -> Vec<String> {
    // gaps4 #95: a model can declare its list_display once (via per-field
    // `#[umbral(list_display)]`), so the admin auto-derives it with no
    // per-model wiring in the app. An explicit `AdminModel::new(..)
    // .list_display(..)` still wins (this fallback only runs when the admin
    // config left list_display empty).
    if !model.list_display.is_empty() {
        return model.list_display.clone();
    }
    let str_field_idx = model
        .fields
        .iter()
        .position(|c| c.is_string_repr && !c.primary_key);
    let Some(idx) = str_field_idx else {
        // No opt-in — show every column. Matches pre-#46 behaviour so
        // existing changelists are unchanged.
        return model.fields.iter().map(|c| c.name.clone()).collect();
    };
    let str_name = model.fields[idx].name.clone();
    let mut out = vec![str_name.clone()];
    // Append every other non-PK, non-long field in declaration order
    // so the change feels like "tag the label column, the rest still
    // shows" rather than "tag the label column, everything else
    // disappears."
    for col in &model.fields {
        if col.primary_key {
            continue;
        }
        if col.name == str_name {
            continue;
        }
        if is_long_display_type(col) {
            continue;
        }
        out.push(col.name.clone());
    }
    out
}

/// A column is "long" for changelist purposes when its rendered value
/// is likely to span more than one screen-width of cell. Unbounded
/// `Text` (no `max_length` cap) is the canonical case; `Json`,
/// `Array`, and `FullText` are the same idea. Bounded `Text` is
/// short — that's the whole point of `max_length`.
///
/// A file or image column is an unbounded `Text` column that holds one storage
/// key, so it is short whatever its SQL type says: leaving it out would hide
/// the very column a list of uploads exists to show.
fn is_long_display_type(col: &Column) -> bool {
    use umbral::orm::SqlType;
    match col.ty {
        SqlType::Text => {
            col.max_length == 0 && !matches!(crate::view::input_kind(col), "file" | "image")
        }
        SqlType::Json | SqlType::Array(_) | SqlType::FullText => true,
        _ => false,
    }
}

#[cfg(test)]
mod trail_table_tests {
    use super::{
        OWN_STATE_TABLES, TRAIL_TABLES, is_own_state_table, is_trail_table, is_unserved_table,
    };

    #[test]
    fn both_trails_are_trail_tables_and_ordinary_tables_are_not() {
        assert!(is_trail_table("umbral_audit"));
        assert!(is_trail_table("admin_audit_log"));
        assert!(!is_trail_table("auth_user"));
        assert!(!is_trail_table("umbral_audit_log"));
        assert!(!is_trail_table(""));
    }

    #[test]
    fn the_admins_own_trail_is_the_table_its_model_writes_to() {
        // Derived from the model, so the literal below is what pins it: if the
        // model were renamed, the rule would silently stop covering it.
        assert_eq!(TRAIL_TABLES[1], "admin_audit_log");
    }

    #[test]
    fn the_admins_own_state_is_the_table_the_preferences_model_writes_to() {
        // Same reason as the trail above: the literal is what pins the rule.
        assert_eq!(OWN_STATE_TABLES, ["admin_user_pref"]);
    }

    #[test]
    fn one_question_covers_the_trails_and_the_admins_own_state_and_nothing_else() {
        for table in ["umbral_audit", "admin_audit_log", "admin_user_pref"] {
            assert!(
                is_unserved_table(table),
                "{table} is not a model the admin serves"
            );
        }
        // Each list still answers for its own kind: the preferences are not a trail,
        // so the audit log's checks (`target_of`, the registry's warning) do not claim them.
        assert!(!is_trail_table("admin_user_pref"));
        assert!(!is_own_state_table("admin_audit_log"));
        for table in ["auth_user", "umbral_audit_log", "admin_user_prefs", ""] {
            assert!(!is_unserved_table(table), "{table:?} is an ordinary table");
        }
    }
}

#[cfg(test)]
mod default_list_tests {
    use super::default_list_display;
    use serde::{Deserialize, Serialize};
    use umbral::migrate::ModelMeta;
    use umbral::orm::{FileField, ImageField};

    #[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
    #[umbral(table = "dl_upload")]
    #[allow(dead_code)]
    struct DlUpload {
        id: i64,
        #[umbral(string)]
        name: String,
        /// Unbounded text: prose, so it stays out of the default list.
        notes: String,
        avatar: Option<ImageField>,
        cv: Option<FileField>,
    }

    /// A file or image column is an unbounded `Text` column holding one storage
    /// key. It is a short value, so the default list shows it, while prose
    /// (an unbounded `String`) is still left out.
    #[test]
    fn a_file_or_image_column_is_in_the_default_list_and_unbounded_text_is_not() {
        let meta = ModelMeta::for_::<DlUpload>();
        assert_eq!(default_list_display(&meta), vec!["name", "avatar", "cv"]);
    }
}
