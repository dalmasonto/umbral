//! `GET <admin base>/api/models/{table}/schema` — what a client needs to render
//! a model's changelist and its create/edit form, derived from the model's
//! metadata and the developer's `AdminModel` configuration.
//!
//! It advertises exactly the columns a row can contain (secret and private
//! columns are never listed), and it computes the editability flags from the
//! same rules the write path enforces (`rows::readonly_set`, the form's
//! exclusions, `validate_form`'s required rule) so the form the client draws
//! and the server's verdict on a submit cannot drift apart.

use axum::extract::{Path, State};
use serde_json::{Map, Value, json};
use umbral::migrate::{Column, M2MRelation};
use umbral::orm::SqlType;
use umbral::web::{HeaderMap, Json};

use super::error::ApiError;
use super::{actions, inline_rows, labels, model, password, uploads};
use crate::AdminState;
use crate::discovery::pk_column;
use crate::permcheck::Action as Perm;
use crate::rows::{WriteMode, effective_search_fields_owned, is_queryable_col, readonly_set};
use crate::view::{editor_kind, sql_type_name};

/// Changelist page size when the `AdminModel` does not set one.
const DEFAULT_PER_PAGE: usize = 25;

pub(crate) async fn schema(
    State(state): State<AdminState>,
    headers: HeaderMap,
    Path(table): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let cx = model::resolve(&headers, &table, Perm::View).await?;
    let meta = &cx.meta;
    let cfg = state.config_for(&table);

    let pk = pk_column(meta).ok_or_else(|| {
        tracing::error!(table = %table, "umbral-admin: api schema: model has no primary key");
        ApiError::Internal
    })?;

    let readonly = readonly_set(meta, cfg, WriteMode::Update);
    let readonly_on_create = readonly_set(meta, cfg, WriteMode::Create);
    let searchable = effective_search_fields_owned(cfg, meta);
    let filters = model::filter_fields(meta, cfg);
    let password_field = cfg.and_then(|c| c.password_field.as_deref());

    // The password column itself is never described; in its place the model
    // lists one write-only `password` field, so a client knows the record takes a
    // password and a create can require it (see `password`).
    let mut fields: Vec<Value> = meta
        .fields
        .iter()
        .filter_map(|c| {
            if password_field == Some(c.name.as_str()) {
                return Some(password::field_json(c));
            }
            if labels::is_hidden_column(c) {
                return None;
            }
            let mut field = field_json(
                c,
                &readonly,
                &readonly_on_create,
                &searchable,
                &filters,
                password_field,
            );
            // A file or image field also says what it accepts (`max_size` in
            // bytes, `accept` as MIME types or families, `[]` for any), so a
            // form can tell the person before anything is sent. Every other
            // field carries neither key.
            if uploads::is_file_column(c)
                && let Some(object) = field.as_object_mut()
            {
                let rules = uploads::rules_for(cfg, c);
                object.insert("max_size".to_string(), json!(rules.max_size));
                object.insert("accept".to_string(), json!(rules.accept));
            }
            Some(field)
        })
        .collect();
    fields.extend(
        meta.m2m_relations
            .iter()
            .map(|rel| m2m_field_json(rel, &filters)),
    );

    let label = state.registry.label_for(meta);
    let icon = state
        .registry
        .get(&table)
        .and_then(|reg| reg.icon.clone())
        .unwrap_or_else(|| meta.icon.clone());

    let column_widths: Map<String, Value> = cfg
        .map(|c| {
            c.get_column_widths()
                .iter()
                .map(|(col, width)| (col.clone(), Value::String(width.clone())))
                .collect()
        })
        .unwrap_or_default();

    // The same descriptors the record document carries, minus the rows: what a
    // create form needs before any record exists.
    let inlines = inline_rows::describe(&state, &cx);

    let resolved_actions = crate::config::resolve_actions(cfg, &table);
    let catalog = actions::catalog(&cx.user, &cx.perms, &resolved_actions, false).await;

    Ok(Json(json!({
        "table": meta.table,
        "plugin": cx.plugin,
        "label": label,
        "label_singular": state.registry.label_singular_for(meta),
        "icon": icon,
        "pk": pk.name,
        "soft_delete": meta.soft_delete,
        // Whether the model is `#[umbral(audited)]`: only then does the audit log hold
        // entries for it, so a client offers "Open in audit log" for it and no other.
        "audited": meta.audited,
        // Whether a search can find anything: a model with no searchable column
        // refuses a `search`, so a client leaves the search box out.
        "searchable": !crate::rows::effective_search_fields_owned(cfg, meta).is_empty(),
        "password_field": password_field,
        "perms": {
            "view": cx.perms.can_view,
            "add": cx.perms.can_add,
            "change": cx.perms.can_change,
            "delete": cx.perms.can_delete,
        },
        "fields": fields,
        "list": {
            "display": model::display_columns(meta, cfg),
            "filters": filters,
            "search_fields": searchable,
            "ordering": cfg.map(|c| c.ordering.clone()).unwrap_or_default(),
            "per_page": cfg.map(|c| c.get_list_per_page()).unwrap_or(DEFAULT_PER_PAGE),
            "inline_edit": cfg.map(|c| c.inline_edit_fields.clone()).unwrap_or_default(),
            "column_widths": column_widths,
        },
        "inlines": inlines,
        "actions": catalog.descriptors,
        "badges": crate::config::build_field_badges_json(meta, cfg),
    })))
}

/// One column as the client sees it.
///
/// `readonly` is whether the column is read-only on a record that EXISTS, and
/// `readonly_on_create` whether it is read-only on the form that creates one. They
/// differ for `#[umbral(noedit)]`: a value supplied once, when the record is made.
/// `required` is the create form's: a client validating a NEW record needs to know
/// that a NOT NULL `noedit` column must be filled in.
pub(super) fn field_json(
    col: &Column,
    readonly: &[String],
    readonly_on_create: &[String],
    searchable: &[String],
    filters: &[String],
    password_field: Option<&str>,
) -> Value {
    let kind = editor_kind(col);
    let is_readonly = col.primary_key || col.noedit || readonly.iter().any(|n| n == &col.name);
    let is_readonly_on_create =
        col.primary_key || readonly_on_create.iter().any(|n| n == &col.name);
    // The form's own exclusions (view::form_fields_in): the key, noform
    // columns, framework-stamped timestamps, and the password column (which
    // has its own confirm flow).
    let in_form = !col.primary_key
        && !col.noform
        && !col.auto_now
        && !col.auto_now_add
        && password_field != Some(col.name.as_str());
    // validate_form's required rule: not nullable, no default, and not an
    // input whose "empty" is itself a value (an unchecked box). A file field IS
    // required when its column is: the file arrives in the same request (a
    // multipart write), and a create refuses a record without one.
    let required = in_form
        && !is_readonly_on_create
        && !col.nullable
        && col.default.is_empty()
        && kind != "bool";
    let choices: Vec<Value> = col
        .choices
        .iter()
        .enumerate()
        .map(|(i, value)| {
            // A choice the model gave no label (a hand-built or introspected
            // model) is its stored value in sentence case: `pending_review` is
            // "Pending review", and a value already in capitals (`USD`) stays as
            // written. An explicit label above is never touched.
            let label = col
                .choice_labels
                .get(i)
                .filter(|label| !label.is_empty())
                .cloned()
                .unwrap_or_else(|| labels::sentence_case(value));
            json!({ "value": value, "label": label })
        })
        .collect();
    let relation = if matches!(col.ty, SqlType::ForeignKey) {
        let table = col
            .fk_target
            .clone()
            .unwrap_or_else(|| col.name.trim_end_matches("_id").to_string());
        json!({ "kind": if col.unique { "o2o" } else { "fk" }, "table": table })
    } else {
        Value::Null
    };
    json!({
        "name": col.name,
        "label": labels::sentence_case(&col.name),
        "type": sql_type_name(col.ty),
        "kind": kind,
        "widget": col.widget,
        // A file or image field takes an `https://` link as well as an upload unless
        // the model says `#[umbral(nolink)]`; no other field takes one.
        "takes_link": uploads::is_file_column(col) && !col.nolink,
        "nullable": col.nullable,
        "readonly": is_readonly,
        "readonly_on_create": is_readonly_on_create,
        "in_form": in_form,
        "required": required,
        "max_length": if col.max_length > 0 { json!(col.max_length) } else { Value::Null },
        "help": col.help,
        "default": if col.default.is_empty() { Value::Null } else { json!(col.default) },
        "choices": choices,
        "multi": col.is_multichoice,
        "relation": relation,
        "primary_key": col.primary_key,
        "unique": col.unique,
        "sortable": is_queryable_col(col),
        "searchable": searchable.contains(&col.name),
        "filterable": filters.contains(&col.name),
    })
}

/// A many-to-many relation presented as a form field: it is not a column, but
/// the client edits it like one (an async multi-select against the target).
fn m2m_field_json(rel: &M2MRelation, filters: &[String]) -> Value {
    json!({
        "name": rel.field_name,
        "label": labels::sentence_case(&rel.field_name),
        "type": "m2m",
        "kind": "m2m",
        "widget": null,
        "takes_link": false,
        "nullable": true,
        "readonly": false,
        "readonly_on_create": false,
        "in_form": true,
        "required": false,
        "max_length": null,
        "help": "",
        "default": null,
        "choices": [],
        "multi": true,
        "relation": { "kind": "m2m", "table": rel.target_table },
        "primary_key": false,
        "unique": false,
        "sortable": false,
        "searchable": false,
        "filterable": filters.contains(&rel.field_name),
    })
}

#[cfg(test)]
mod tests {
    use super::field_json;
    use umbral::migrate::{Column, ModelMeta};

    #[derive(Debug, Clone, Copy, PartialEq, Eq, umbral::orm::Choices)]
    #[allow(dead_code)]
    enum Stage {
        #[umbral(value = "in_progress")]
        InProgress,
        #[umbral(value = "done", label = "All done!")]
        Done,
    }

    #[derive(Debug, Clone, sqlx::FromRow, umbral::orm::Model)]
    #[umbral(table = "label_probe")]
    #[allow(dead_code)]
    struct LabelProbe {
        id: i64,
        compare_at_price: String,
        external_id: String,
        sku: String,
        #[umbral(choices)]
        stage: Stage,
    }

    fn column(meta: &ModelMeta, name: &str) -> Column {
        meta.fields
            .iter()
            .find(|c| c.name == name)
            .unwrap_or_else(|| panic!("no `{name}` column"))
            .clone()
    }

    fn label_of(col: &Column) -> String {
        field_json(col, &[], &[], &[], &[], None)["label"]
            .as_str()
            .expect("a label")
            .to_string()
    }

    fn choice_labels(col: &Column) -> Vec<(String, String)> {
        field_json(col, &[], &[], &[], &[], None)["choices"]
            .as_array()
            .expect("choices")
            .iter()
            .map(|c| {
                (
                    c["value"].as_str().expect("value").to_string(),
                    c["label"].as_str().expect("label").to_string(),
                )
            })
            .collect()
    }

    #[test]
    fn a_field_label_is_its_column_in_sentence_case_with_acronyms_kept() {
        let meta = ModelMeta::for_::<LabelProbe>();

        assert_eq!(label_of(&column(&meta, "id")), "ID");
        assert_eq!(label_of(&column(&meta, "sku")), "SKU");
        assert_eq!(
            label_of(&column(&meta, "compare_at_price")),
            "Compare at price"
        );
        assert_eq!(label_of(&column(&meta, "external_id")), "External ID");
    }

    #[test]
    fn a_choice_label_the_model_wrote_is_never_touched() {
        let meta = ModelMeta::for_::<LabelProbe>();

        let labels = choice_labels(&column(&meta, "stage"));

        // `InProgress` is the derive's own label for a variant with none; `All
        // done!` is the developer's. Neither goes through sentence case.
        assert_eq!(
            labels,
            vec![
                ("in_progress".to_string(), "InProgress".to_string()),
                ("done".to_string(), "All done!".to_string()),
            ]
        );
    }

    #[test]
    fn a_choice_with_no_label_reads_in_sentence_case() {
        let meta = ModelMeta::for_::<LabelProbe>();
        let mut stage = column(&meta, "stage");
        // A hand-built or introspected model gives its choices no labels.
        stage.choice_labels.clear();

        let labels = choice_labels(&stage);

        assert_eq!(
            labels,
            vec![
                ("in_progress".to_string(), "In progress".to_string()),
                ("done".to_string(), "Done".to_string()),
            ]
        );
    }
}
