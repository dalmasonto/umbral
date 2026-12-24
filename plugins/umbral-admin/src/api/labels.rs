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

/// Words a label writes in capitals wherever they appear, whatever case the
/// column name had: a column `external_id` is "External ID", `ip_address` is
/// "IP address". An explicit table, like [`PLUGIN_TITLES`], because nothing in the
/// letters says `id` is an acronym and `bid` is not. A word that is already in
/// capitals in the name (`USD`) is kept without being listed.
const LABEL_ACRONYMS: &[&str] = &[
    "api", "cdn", "css", "csv", "gps", "html", "id", "ip", "json", "otp", "pdf", "sku", "sms",
    "sql", "ssl", "tls", "uri", "url", "uuid", "vat", "xml",
];

/// A column name or a stored choice value as a label: `"compare_at_price"` is
/// "Compare at price", `"external_id"` is "External ID", `"pending_review"` is
/// "Pending review". Sentence case, built the way [`model_label`] builds a model's
/// title: the first word is capitalised, the rest are lower case, and an acronym
/// (a word in [`LABEL_ACRONYMS`], or one already written in capitals) keeps its
/// capitals. This is the one function for a field's label and for a choice that
/// has no label of its own, so the two cannot drift apart; an explicit label a
/// developer wrote is never run through it.
pub(crate) fn sentence_case(name: &str) -> String {
    name.split(['_', ' '])
        .filter(|word| !word.is_empty())
        .enumerate()
        .map(|(i, word)| {
            if LABEL_ACRONYMS
                .iter()
                .any(|acronym| acronym.eq_ignore_ascii_case(word))
            {
                word.to_ascii_uppercase()
            } else if is_acronym(word) {
                word.to_string()
            } else if i == 0 {
                capitalize(word)
            } else {
                word.to_lowercase()
            }
        })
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

fn is_acronym(word: &str) -> bool {
    word.chars().count() >= 2
        && word
            .chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
}

/// The plural of one English word, in the case it was given. English inflection
/// is not something to hand-roll: this is the one place the `pluralizer` crate
/// (a port of the `pluralize` library's rules and its irregular and uncountable
/// tables) is called, so swapping it for another is a change to this function
/// and nothing else. An acronym is the one thing the rules do not know how to
/// write (`SKU` is `SKUs`, not `SKUS`).
pub(crate) fn plural(word: &str) -> String {
    if word.is_empty() {
        return String::new();
    }
    if is_acronym(word) {
        return format!("{word}s");
    }
    pluralizer::pluralize(word, 2, false)
}

/// The singular of one English word, in the case it was given ("Users" is "User"). Like
/// [`plural`], the one place the `pluralizer` crate is asked for it; an acronym's plural
/// is the one thing its rules do not know ("SKUs" is "SKU").
pub(crate) fn singular(word: &str) -> String {
    if word.is_empty() {
        return String::new();
    }
    if let Some(stem) = word.strip_suffix('s')
        && is_acronym(stem)
    {
        return stem.to_string();
    }
    pluralizer::pluralize(word, 1, false)
}

/// A plural label made singular: its last word ("Request logs" is "Request log",
/// "Order SKUs" is "Order SKU"). For a model whose developer declared the plural and
/// left the singular to us.
pub(crate) fn singularize_label(label: &str) -> String {
    match label.rsplit_once(' ') {
        Some((head, last)) => format!("{head} {}", singular(last)),
        None => singular(label),
    }
}

/// What the sidebar and the page headings call a model nobody gave a label:
/// its display name as a plural in sentence case, so `CouponCategory` is
/// `"Coupon categories"` and `OrderSKU` is `"Order SKUs"`. The display name
/// defaults to the struct name, which is singular by convention; naming one
/// record ("Add Order Line") is [`display_words`]. A developer's own wording
/// is `AdminModel::label(..)`, which this never overrides.
pub(crate) fn model_label(display: &str) -> String {
    let mut words = sentence_words(display);
    if let Some(last) = words.last_mut() {
        *last = plural(last);
    }
    words.join(" ")
}

/// ONE record of a model, in sentence case: `OrderLine` is `"Order line"`, `OrderSKU` is
/// `"Order SKU"`, `Brand` is `"Brand"`. The plural is [`model_label`]; this is what a
/// sentence about a single record names ("Deleted the order line.").
pub(crate) fn model_label_singular(display: &str) -> String {
    sentence_words(display).join(" ")
}

/// The words of a display name in sentence case: the first word as written, the rest in
/// lower case unless they are acronyms.
fn sentence_words(display: &str) -> Vec<String> {
    display_words(display)
        .split(' ')
        .enumerate()
        .map(|(i, word)| {
            if i == 0 || is_acronym(word) {
                word.to_string()
            } else {
                word.to_lowercase()
            }
        })
        .collect()
}

/// A label as it reads inside a sentence ("Deleted the brand."): the first letter in lower
/// case, unless it starts an acronym, which a capital SECOND letter says ("API tokens",
/// "OAuth clients", "USD amounts"). The same rule as the single-page admin's `inProse`
/// (`ui/src/lib/text.ts`), so a sentence the server writes names a model the way the
/// dialog beside it does.
pub(crate) fn in_prose(label: &str) -> String {
    let mut chars = label.chars();
    let Some(first) = chars.next() else {
        return String::new();
    };
    if chars.next().is_some_and(char::is_uppercase) {
        return label.to_string();
    }
    first.to_lowercase().chain(label.chars().skip(1)).collect()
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
    use super::{
        display_words, humanize, in_prose, model_label, model_label_singular, plugin_title,
        sentence_case, singularize_label,
    };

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
    fn a_field_label_is_sentence_case() {
        assert_eq!(sentence_case("title"), "Title");
        assert_eq!(sentence_case("created_at"), "Created at");
        assert_eq!(sentence_case("compare_at_price"), "Compare at price");
        assert_eq!(sentence_case("is_staff"), "Is staff");
        assert_eq!(sentence_case("last_login"), "Last login");
        assert_eq!(sentence_case("__odd__name_"), "Odd name");
        assert_eq!(sentence_case(""), "");
    }

    #[test]
    fn a_field_label_keeps_its_acronyms_in_capitals() {
        assert_eq!(sentence_case("id"), "ID");
        assert_eq!(sentence_case("sku"), "SKU");
        assert_eq!(sentence_case("external_id"), "External ID");
        assert_eq!(sentence_case("user_id"), "User ID");
        assert_eq!(sentence_case("ip_address"), "IP address");
        assert_eq!(sentence_case("avatar_url"), "Avatar URL");
        assert_eq!(sentence_case("public_uuid"), "Public UUID");
        assert_eq!(sentence_case("api_key"), "API key");
        // Only a whole word is an acronym: `bid` and `video` are not `ID`.
        assert_eq!(sentence_case("bid"), "Bid");
        assert_eq!(sentence_case("video_id_count"), "Video ID count");
        // A word already in capitals is kept, listed or not.
        assert_eq!(sentence_case("USD"), "USD");
        assert_eq!(sentence_case("price_USD"), "Price USD");
    }

    #[test]
    fn a_choice_with_no_label_reads_in_sentence_case() {
        assert_eq!(sentence_case("pending_review"), "Pending review");
        assert_eq!(sentence_case("in_progress"), "In progress");
        assert_eq!(sentence_case("USD"), "USD");
        assert_eq!(sentence_case("KES"), "KES");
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
        assert_eq!(model_label("Shelf"), "Shelves");
        assert_eq!(model_label("CtShelf"), "Ct shelves");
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

    #[test]
    fn a_plural_label_is_made_singular_by_its_last_word() {
        assert_eq!(singularize_label("Users"), "User");
        assert_eq!(singularize_label("Request logs"), "Request log");
        assert_eq!(singularize_label("Order SKUs"), "Order SKU");
        assert_eq!(singularize_label("Categories"), "Category");
        assert_eq!(singularize_label("People"), "Person");
        // Already singular, or no singular at all.
        assert_eq!(singularize_label("Settings"), "Setting");
        assert_eq!(singularize_label("Media"), "Media");
        assert_eq!(singularize_label(""), "");
    }

    #[test]
    fn one_record_of_a_model_is_named_in_sentence_case() {
        assert_eq!(model_label_singular("Brand"), "Brand");
        assert_eq!(model_label_singular("OrderLine"), "Order line");
        assert_eq!(model_label_singular("OrderSKU"), "Order SKU");
        assert_eq!(model_label_singular("order_line"), "Order line");
        assert_eq!(model_label_singular(""), "");
    }

    #[test]
    fn a_label_reads_in_prose_with_its_acronyms_kept() {
        assert_eq!(in_prose("Brand"), "brand");
        assert_eq!(in_prose("Order items"), "order items");
        // A capital second letter says the first belongs to an acronym.
        assert_eq!(in_prose("API tokens"), "API tokens");
        assert_eq!(in_prose("OAuth clients"), "OAuth clients");
        assert_eq!(in_prose("USD"), "USD");
        assert_eq!(in_prose("A"), "a");
        assert_eq!(in_prose(""), "");
    }
}
