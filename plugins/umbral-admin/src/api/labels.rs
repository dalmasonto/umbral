//! Small shared helpers for turning model metadata and rows into the labels,
//! keys and visibility decisions the JSON API reports.

use serde_json::{Map, Value};
use umbral::migrate::{Column, ModelMeta};
use umbral::orm::SqlType;

/// `"created_at"` becomes `"Created At"`: the default label for a column or a
/// model with no explicit one.
pub(crate) fn humanize(name: &str) -> String {
    name.split(['_', ' '])
        .filter(|word| !word.is_empty())
        .map(|word| {
            let mut chars = word.chars();
            match chars.next() {
                Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// True for a column the API must never describe or return: secrets, the
/// hard-denied names (`password_hash`, …) and `#[umbral(private)]` columns.
///
/// This is the same decision `DynQuerySet` makes before it will serialize a
/// column (`may_serialize`), kept in one place so the schema never advertises a
/// column that a row cannot contain, and a row never carries one the schema
/// hides.
pub(crate) fn is_hidden_column(col: &Column) -> bool {
    umbral::orm::is_secret_column(col) || col.private
}

/// A JSON value as a string key (`7` and `"7"` both become `"7"`), or `None`
/// for `null`. Primary keys come back as numbers or strings depending on the
/// model, and the ORM's `IN (...)` filters take strings.
pub(crate) fn value_key(value: &Value) -> Option<String> {
    match value {
        Value::Null => None,
        Value::String(s) => Some(s.clone()),
        other => Some(other.to_string()),
    }
}

/// The human label for one row of `model`: the model's own `#[umbral(str)]`
/// template if it declared one, else its `#[umbral(string)]` column, else its
/// first visible non-key text column. `None` when none of those yield a value,
/// in which case the client falls back to showing the key.
pub(crate) fn label_for_row(model: &ModelMeta, row: &Map<String, Value>) -> Option<String> {
    if let Some(rendered) = model.render_str(row) {
        return Some(rendered);
    }
    let col = model
        .fields
        .iter()
        .find(|c| c.is_string_repr && !c.primary_key && !is_hidden_column(c))
        .or_else(|| {
            model
                .fields
                .iter()
                .find(|c| !c.primary_key && matches!(c.ty, SqlType::Text) && !is_hidden_column(c))
        })?;
    match row.get(&col.name)? {
        Value::String(s) => Some(s.clone()),
        Value::Null => None,
        other => Some(other.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::humanize;

    #[test]
    fn humanize_title_cases_snake_case() {
        assert_eq!(humanize("title"), "Title");
        assert_eq!(humanize("created_at"), "Created At");
        assert_eq!(humanize("schema posts"), "Schema Posts");
        assert_eq!(humanize("__odd__name_"), "Odd Name");
        assert_eq!(humanize(""), "");
    }
}
