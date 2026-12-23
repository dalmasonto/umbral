//! Small shared helpers for turning model metadata and rows into the labels,
//! keys and visibility decisions the JSON API reports.

use serde_json::{Map, Value};
use umbral::migrate::{Column, ModelMeta};
use umbral::orm::SqlType;

/// Upper-case the first letter of `word` and leave the rest as written, so a
/// token that is already in capitals (`USD`, `SKU`) stays in capitals.
fn capitalize(word: &str) -> String {
    let mut chars = word.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => String::new(),
    }
}

/// `"created_at"` becomes `"Created At"`: the default label for a column or a
/// model with no explicit one. A word already in capitals keeps them
/// (`"USD"` stays `"USD"`, not `"Usd"`).
pub(crate) fn humanize(name: &str) -> String {
    name.split(['_', ' '])
        .filter(|word| !word.is_empty())
        .map(capitalize)
        .collect::<Vec<_>>()
        .join(" ")
}

/// Plugin keys that are written some other way than "first letter capital":
/// acronyms and house spellings. An explicit table, not a guess from the
/// letters: nothing in a key says `oauth` is `OAuth` and `auth` is not `AUTH`.
const PLUGIN_TITLES: &[(&str, &str)] = &[
    ("api", "API"),
    ("cdn", "CDN"),
    ("csp", "CSP"),
    ("graphql", "GraphQL"),
    ("json", "JSON"),
    ("oauth", "OAuth"),
    ("openapi", "OpenAPI"),
    ("rest", "REST"),
    ("rls", "RLS"),
    ("sql", "SQL"),
    ("ui", "UI"),
];

/// How a plugin's name is written for a person: the title of its group in the
/// sidebar and of its row on the System plugins page, so the two cannot name
/// the same plugin differently.
///
/// A plugin has a key (`Plugin::name()`), not a title, so the title is the key
/// in title case (`"plugin_directory"` is `"Plugin Directory"`), with the
/// spellings in [`PLUGIN_TITLES`] for the keys that are acronyms (`"rest"` is
/// `"REST"`, `"oauth"` is `"OAuth"`). A plugin whose key is not in the table
/// and reads badly in title case is a row to add to it.
pub(crate) fn plugin_title(key: &str) -> String {
    key.split(['_', '-', ' '])
        .filter(|word| !word.is_empty())
        .map(|word| {
            PLUGIN_TITLES
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(word))
                .map_or_else(|| capitalize(word), |(_, title)| (*title).to_string())
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// A model's display name as words: `"OrderLine"` becomes `"Order Line"`,
/// `"order_line"` becomes `"Order Line"`. The display name defaults to the Rust
/// struct name, which is already singular, so this is how the API names ONE
/// record ("Add Order Line") without ever singularizing English.
pub(crate) fn display_words(display: &str) -> String {
    let mut spaced = String::with_capacity(display.len() + 4);
    let mut after_lower = false;
    for ch in display.chars() {
        if ch.is_uppercase() && after_lower {
            spaced.push(' ');
        }
        after_lower = ch.is_lowercase() || ch.is_ascii_digit();
        spaced.push(ch);
    }
    humanize(&spaced)
}

/// Words that name a thing and have no plural form in this sentence
/// ("Media files" is two words; a model named `Media` stays `Media`).
const UNCOUNTED: &[&str] = &[
    "data",
    "equipment",
    "feedback",
    "fish",
    "information",
    "media",
    "metadata",
    "sheep",
    "software",
    "staff",
];

/// Plurals that are not a suffix away.
const IRREGULAR: &[(&str, &str)] = &[
    ("child", "children"),
    ("foot", "feet"),
    ("goose", "geese"),
    ("leaf", "leaves"),
    ("man", "men"),
    ("mouse", "mice"),
    ("person", "people"),
    ("tooth", "teeth"),
    ("woman", "women"),
];

fn is_acronym(word: &str) -> bool {
    word.chars().count() >= 2
        && word
            .chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
}

/// The plural of one English word, in the case it was given. This is a table
/// and four suffix rules, not a grammar: a word it gets wrong is named in the
/// admin with `AdminModel::label(..)`.
fn pluralize(word: &str) -> String {
    if word.is_empty() {
        return String::new();
    }
    if is_acronym(word) {
        return format!("{word}s");
    }
    let lower = word.to_lowercase();
    if UNCOUNTED.contains(&lower.as_str()) {
        return word.to_string();
    }
    if let Some((_, plural)) = IRREGULAR.iter().find(|(singular, _)| *singular == lower) {
        return if word.chars().next().is_some_and(char::is_uppercase) {
            capitalize(plural)
        } else {
            (*plural).to_string()
        };
    }
    // Already plural ("Settings", "News"): `ss` and `us` end singulars
    // ("Address", "Status"), a bare `s` ends a plural.
    if lower.ends_with('s') && !lower.ends_with("ss") && !lower.ends_with("us") {
        return word.to_string();
    }
    if ["x", "ch", "sh", "ss", "us"]
        .iter()
        .any(|end| lower.ends_with(end))
    {
        return format!("{word}es");
    }
    if let Some(stem) = lower.strip_suffix('y')
        && stem.chars().last().is_some_and(|c| !"aeiou".contains(c))
    {
        return format!("{}ies", &word[..word.len() - 1]);
    }
    format!("{word}s")
}

/// What the sidebar and the page headings call a model nobody gave a label:
/// its display name as a plural in sentence case, so `CouponCategory` is
/// `"Coupon categories"` and `OrderSKU` is `"Order SKUs"`. The display name
/// defaults to the struct name, which is singular by convention; naming one
/// record ("Add Order Line") is [`display_words`]. A developer's own wording
/// is `AdminModel::label(..)`, which this never overrides.
pub(crate) fn model_label(display: &str) -> String {
    let words: Vec<String> = display_words(display)
        .split(' ')
        .map(str::to_string)
        .collect();
    let last = words.len().saturating_sub(1);
    words
        .into_iter()
        .enumerate()
        .map(|(i, word)| {
            let word = if i == 0 || is_acronym(&word) {
                word
            } else {
                word.to_lowercase()
            };
            if i == last { pluralize(&word) } else { word }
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
    use super::{display_words, humanize, model_label, plugin_title};

    #[test]
    fn humanize_title_cases_snake_case() {
        assert_eq!(humanize("title"), "Title");
        assert_eq!(humanize("created_at"), "Created At");
        assert_eq!(humanize("schema posts"), "Schema Posts");
        assert_eq!(humanize("__odd__name_"), "Odd Name");
        assert_eq!(humanize(""), "");
    }

    #[test]
    fn humanize_keeps_a_word_that_is_already_in_capitals() {
        assert_eq!(humanize("USD"), "USD");
        assert_eq!(humanize("sku_code"), "Sku Code");
        assert_eq!(humanize("SKU_code"), "SKU Code");
    }

    #[test]
    fn a_plugin_title_is_the_key_in_title_case_with_the_acronyms_spelled_out() {
        assert_eq!(plugin_title("ecommerce"), "Ecommerce");
        assert_eq!(plugin_title("auth"), "Auth");
        assert_eq!(plugin_title("app"), "App");
        assert_eq!(plugin_title("plugin_directory"), "Plugin Directory");
        assert_eq!(plugin_title("umbral-oauth"), "Umbral OAuth");
        for (key, title) in [
            ("rest", "REST"),
            ("rls", "RLS"),
            ("oauth", "OAuth"),
            ("openapi", "OpenAPI"),
            ("graphql", "GraphQL"),
            ("REST", "REST"),
        ] {
            assert_eq!(plugin_title(key), title, "{key}");
        }
        assert_eq!(plugin_title(""), "");
    }

    #[test]
    fn a_model_label_is_the_plural_of_its_display_name_in_sentence_case() {
        assert_eq!(model_label("CouponCategory"), "Coupon categories");
        assert_eq!(model_label("CouponProduct"), "Coupon products");
        assert_eq!(model_label("Post"), "Posts");
        assert_eq!(model_label("AuthUser"), "Auth users");
        assert_eq!(model_label("Address"), "Addresses");
        assert_eq!(model_label("Status"), "Statuses");
        assert_eq!(model_label("Box"), "Boxes");
        assert_eq!(model_label("Key"), "Keys");
        assert_eq!(model_label("Person"), "People");
        assert_eq!(model_label("OrderSKU"), "Order SKUs");
        assert_eq!(model_label("User preference"), "User preferences");
        // Already plural, or no plural at all.
        assert_eq!(model_label("Settings"), "Settings");
        assert_eq!(model_label("Media"), "Media");
        assert_eq!(model_label("AuditData"), "Audit data");
        assert_eq!(model_label(""), "");
    }

    #[test]
    fn display_words_splits_a_struct_name_into_words() {
        assert_eq!(display_words("OrderLine"), "Order Line");
        assert_eq!(display_words("MemberShip"), "Member Ship");
        assert_eq!(display_words("Post"), "Post");
        assert_eq!(display_words("order_line"), "Order Line");
        assert_eq!(display_words("Address2Line"), "Address2 Line");
        assert_eq!(display_words(""), "");
    }
}
