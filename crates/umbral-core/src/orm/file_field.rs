//! `FileField` / `ImageField` — TEXT-backed handles to a file stored in
//! the ambient [`Storage`](crate::storage::Storage) backend.
//!
//! ## What this is
//!
//! A `FileField` is a thin newtype around a `String` that holds the
//! storage *key* — the opaque identifier a [`Storage`] backend returns
//! from `store` (e.g. `"ab12-photo.jpg"`) — or, instead, an absolute
//! `https://` *link* to a file the application does not store
//! ([`FileField::is_link`]). The column is plain `TEXT`; the value
//! persisted is exactly what was given. The framework value-add over
//! a bare `String` is [`FileField::url`]: it resolves a key to a
//! public URL through the ambient storage backend (and returns a link
//! unchanged), so a template can render
//! `<img src="{{ post.cover.url }}">` without the model author
//! threading a `Storage` handle through.
//!
//! ## Links are stored as given and never fetched
//!
//! A link is a location, not a file the framework holds. Nothing downloads
//! it, resizes it or copies it into storage, so there is no server-side
//! request to guard; the cost is that the application cannot vouch for what
//! the link serves. A value shaped like a URL is checked as a link and
//! refused unless it is `https://` with a host and no `user:password@`
//! (`javascript:`, `data:`, `http:` and every other scheme are refused).
//! Code that assumes every value is a storage key must skip a link (see
//! [`FileField::is_link`]).
//!
//! `ImageField` is a [`FileField`] in everything but its *default
//! widget*. The storage layer treats them identically; the only
//! difference is the `#[derive(Model)]` macro tags an `ImageField`
//! column with `widget = Some("image")` (vs `Some("file")` for a
//! `FileField`), which a later wave's admin uses to render an image
//! preview instead of a plain file input. `ImageField` shares all of
//! `FileField`'s behaviour by wrapping it (`ImageField(FileField)`) and
//! deref-ing to it; the sqlx + serde impls are generated once by an
//! internal macro and applied to both, so there is no duplicated
//! encode/decode logic.
//!
//! ## Serialisation
//!
//! Both serialise *as the bare key string* (not as a `{ "key": ... }`
//! object), so REST / JSON round-trips the key transparently — a `cover`
//! field comes back as `"ab12-photo.jpg"`, the same shape a plain
//! `String` column would have. Deserialisation reads a string straight
//! into the key. The resolved URL is a *render-time* concern
//! ([`FileField::url`]), never persisted or serialised.
//!
//! ## Storage resolution is non-fatal
//!
//! [`FileField::url`] resolves through [`crate::storage::storage_opt`],
//! which returns `None` when no backend is registered. In that case
//! `url()` falls back to the raw key rather than panicking, so a
//! template render never blows up just because the media plugin wasn't
//! wired. The boot system check (`field.storage_backend`) is the loud
//! guard: a model that declares a file/image field but registers no
//! `Storage` backend fails `App::build()`, so the silent-fallback path
//! is only ever hit in tests / transitional states.

use serde::{Deserialize, Serialize};

/// Reject a deserialised storage key that isn't a well-formed relative
/// slug. Defense-in-depth (gaps / IDOR hardening): the storage layer
/// already blocks path traversal at the filesystem boundary, but a
/// client that controls the serialised form of a `FileField` / `ImageField`
/// (a REST write, a deserialised admin payload) could otherwise point a
/// record's key at an absolute path or a `..`-traversal string. A legit
/// storage key is a relative slug the backend minted (e.g.
/// `"ab12-photo.jpg"` or `"posts/ab12-photo.jpg"`); it never begins with
/// `/`, never carries a `..` segment, never contains backslashes or
/// control characters, and never starts or ends with whitespace. The empty key is the "no file attached" state and
/// is allowed. This is NOT an ownership / cross-tenant check — that stays
/// app-level (`media_access`); this only rejects structurally malformed
/// keys.
pub(crate) fn validate_storage_key(key: &str) -> Result<(), &'static str> {
    if key.is_empty() {
        // Empty = no file attached (the `Default`). Nothing to police.
        return Ok(());
    }
    if key.starts_with('/') {
        return Err("storage key must be relative (must not start with `/`)");
    }
    if key.contains('\\') {
        return Err("storage key must not contain backslashes");
    }
    if key.chars().any(|c| c.is_control()) {
        return Err("storage key must not contain control characters");
    }
    // A leading or trailing space is not part of any name a backend mints, and a browser
    // strips leading whitespace from an `href`, so `" javascript:alert(1)"` would be a
    // script link that no scheme list ever saw. Whitespace inside a name is fine.
    if key.trim() != key {
        return Err("storage key must not start or end with whitespace");
    }
    // Reject a `..` path segment anywhere in the key. Splitting on `/`
    // (backslashes are already rejected above) catches `../x`, `x/..`,
    // `x/../y`, and a bare `..`, while leaving an in-name double dot such
    // as `photo..jpg` — which is not a traversal — untouched.
    if key.split('/').any(|segment| segment == "..") {
        return Err("storage key must not contain a `..` path segment");
    }
    Ok(())
}

/// The longest link a column takes. Browsers and proxies agree on roughly
/// this bound, and it keeps one pasted value from filling a row.
pub(crate) const MAX_LINK_LEN: usize = 2048;

/// Schemes a browser runs or renders inline. A value that starts with one of
/// these is never a storage key, so it is refused as a link even though it has
/// no `//` after the colon (`javascript:alert(1)`, `data:text/html,...`).
const OPAQUE_SCHEMES: &[&str] = &["javascript", "vbscript", "data", "blob", "file", "about"];

/// `value` as a browser looks at it when it is put in an `href` or an `src`: leading
/// control characters and spaces are dropped, and every tab and newline is removed
/// wherever it is (the WHATWG URL parser's first two steps). `" javascript:x"` and
/// `"java\tscript:x"` are both the script link `"javascript:x"` to it, whatever bytes
/// are stored.
fn as_a_browser_reads_it(value: &str) -> String {
    value
        .trim_start_matches(|c: char| c <= ' ')
        .chars()
        .filter(|c| !matches!(c, '\t' | '\n' | '\r'))
        .collect()
}

/// `true` when `value` is shaped like a URL rather than a storage key: a scheme
/// (RFC 3986 grammar) followed by `//`, or one of [`OPAQUE_SCHEMES`].
///
/// This is deliberately narrower than "has a `scheme:` prefix". A minted key is
/// `<uuid>-<filename>` and a filename may hold a colon (`...-report:v2.pdf`), so
/// a bare `token:` prefix does not make a value a link; only a scheme that a
/// browser would treat as a location does. Everything else is a key, validated
/// exactly as before by [`validate_storage_key`].
pub(crate) fn is_link_shaped(value: &str) -> bool {
    let Some((scheme, rest)) = value.split_once(':') else {
        return false;
    };
    let mut chars = scheme.chars();
    let grammar = chars.next().is_some_and(|c| c.is_ascii_alphabetic())
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'));
    grammar
        && (rest.starts_with("//")
            || OPAQUE_SCHEMES
                .iter()
                .any(|opaque| opaque.eq_ignore_ascii_case(scheme)))
}

/// Check that `link` is an absolute `https://` link a record may hold, and
/// return it parsed (the `url` crate's WHATWG parser decides what a valid host,
/// port and path are; this function only adds the rules about what a *stored*
/// link must never carry).
///
/// The rules, applied to the raw string because the raw string is what is stored
/// and later handed to a browser (the parser silently drops tabs and newlines and
/// turns `\` into `/`, so it cannot be the only judge):
/// - `https` only: `http:`, `ftp:`, `file:`, `javascript:`, `data:` and every
///   other scheme are refused;
/// - a host, and no `user:password@` (userinfo is how a link hides where it goes);
/// - no whitespace, control characters or backslashes;
/// - at most [`MAX_LINK_LEN`] bytes.
fn parse_link(link: &str) -> Result<url::Url, &'static str> {
    if link.len() > MAX_LINK_LEN {
        return Err("The link must be at most 2048 characters long.");
    }
    if link.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err("The link must not contain spaces or control characters.");
    }
    if link.contains('\\') {
        return Err("The link must not contain a backslash.");
    }
    // `https://` exactly (the parser would also accept `https:/x` and `https:///x`,
    // which a person never means as a link to paste).
    let Some(rest) = link
        .get(..8)
        .filter(|prefix| prefix.eq_ignore_ascii_case("https://"))
        .map(|_| &link[8..])
    else {
        // A scheme other than https (`http://`, `ftp://`) and a value with no scheme
        // at all (`javascript:`, `example.com`) get the same sentence: what a link
        // must start with.
        return Err("The link must start with https://");
    };
    if rest.is_empty() || rest.starts_with(['/', '?', '#', ':', '@']) {
        return Err("This is not a link.");
    }
    let parsed = url::Url::parse(link).map_err(|_| "This is not a link.")?;
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("The link must not contain a user name or password.");
    }
    if parsed.host_str().is_none_or(str::is_empty) {
        return Err("This is not a link.");
    }
    Ok(parsed)
}

/// Why `value` is refused as a link, when it is shaped like one: `None` for a key,
/// an empty value and a valid link. For the write paths that already know a column
/// holds a file and only need to know whether a link it was given is acceptable.
pub(crate) fn link_refusal(value: &str) -> Option<&'static str> {
    if is_link_shaped(value) {
        parse_link(value).err()
    } else {
        None
    }
}

/// Validate a value a file or image column holds: empty, a storage key
/// ([`validate_storage_key`], unchanged), or an absolute `https://` link
/// ([`parse_link`]). A value shaped like a URL is checked as a link and never
/// falls through to the key rules, so `http://x` and `javascript:alert(1)` are
/// refused instead of being stored as odd-looking keys.
pub(crate) fn validate_file_value(value: &str) -> Result<(), &'static str> {
    if value.is_empty() {
        return Ok(());
    }
    if is_link_shaped(value) {
        return parse_link(value).map(|_| ());
    }
    validate_storage_key(value)
}

/// A TEXT-backed handle to a file in the ambient
/// [`Storage`](crate::storage::Storage) backend, or to a file elsewhere on the
/// web.
///
/// The inner `String` is either the storage *key* or an absolute `https://`
/// *link* (see [`FileField::is_link`]). Construct one from a value with
/// [`FileField::from`] (`String` or `&str`), read it with [`FileField::key`],
/// and resolve the public URL with [`FileField::url`]. See the module docs for
/// the serialisation + storage-resolution contract.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct FileField(String);

impl FileField {
    /// Borrow the stored value: the storage key, or the link when
    /// [`is_link`](Self::is_link) is true. This is exactly what the column
    /// persists.
    pub fn key(&self) -> &str {
        &self.0
    }

    /// `true` when the value is an absolute `https://` link to a file the
    /// application does not store, rather than a key into the storage backend.
    ///
    /// Code that treats every value as a storage key (deleting or replacing the
    /// stored file, serving it through the media proxy, signing its URL) must
    /// skip a link: there is nothing in storage to act on. A value that is
    /// shaped like a URL but fails the link rules (`http://...`, a stray
    /// `javascript:` written by raw SQL) is not a link: it is never returned as
    /// a URL.
    pub fn is_link(&self) -> bool {
        is_link_shaped(&self.0) && parse_link(&self.0).is_ok()
    }

    /// `true` when `value` is shaped like a link: a URL scheme followed by `//`, or one
    /// of the schemes a browser runs (`javascript:`, `data:`). Whether it is an
    /// acceptable link is [`link_problem`](Self::link_problem). A key (even one with a
    /// colon in its filename), an empty string and anything else is not link-shaped.
    ///
    /// For code that receives a bare string and must tell "a link someone typed" from
    /// "a storage key" before it builds a `FileField`.
    pub fn looks_like_link(value: &str) -> bool {
        is_link_shaped(value)
    }

    /// Why `value` is refused as a link, in the sentence a person is shown, or `None`
    /// when it is not link-shaped ([`looks_like_link`](Self::looks_like_link)) or is a
    /// valid `https://` link. The same sentences a write refuses with, so a form that
    /// checks a pasted link and the server that receives it agree.
    pub fn link_problem(value: &str) -> Option<&'static str> {
        link_refusal(value)
    }

    /// Why `value` is not something a file or image column may hold, or `None` when it
    /// is empty, a storage key or a valid `https://` link. It is the rule a write is
    /// held to, as one function, so a value that is refused when written is exactly a
    /// value this reports.
    ///
    /// For reading rows that were written before the rule existed (a plain `String`
    /// column converted to a file field, raw SQL, an import). Reading such a value never
    /// fails: it decodes as it was stored. This is how code that shows it tells it from
    /// a usable one, so it can show the value as it is and offer to replace or clear it,
    /// instead of treating it as a key (and asking storage about it) or hiding it. The
    /// sentence is for a log, not for a person.
    pub fn value_problem(value: &str) -> Option<&'static str> {
        validate_file_value(value).err()
    }

    /// `true` when the stored value is empty, a storage key or a valid `https://` link
    /// ([`value_problem`](Self::value_problem) is `None`).
    pub fn is_valid(&self) -> bool {
        validate_file_value(&self.0).is_ok()
    }

    /// The host of a link (`"cdn.example.com"`, without the port), for a UI that
    /// shows where a file lives without fetching it. It is the parser's
    /// normalised form: lower case, and an internationalised name in its ASCII
    /// (`xn--`) form, which is also the form that exposes a look-alike domain.
    /// `None` for a key or an empty field.
    pub fn link_host(&self) -> Option<String> {
        if !is_link_shaped(&self.0) {
            return None;
        }
        parse_link(&self.0)
            .ok()
            .and_then(|parsed| parsed.host_str().map(str::to_string))
    }

    /// Resolve the public URL for this file.
    ///
    /// A link is returned unchanged: it already is the URL, and nothing in
    /// storage is asked about it. For a key, when a backend is registered (the
    /// production posture — the boot system check enforces it for any model with
    /// a file/image field), this returns `storage.url(key)`. When none is
    /// registered, it falls back to the raw key so a template render never
    /// panics. A value shaped like a URL that fails the link rules, or that a
    /// browser would read as one (a leading space, a tab inside the scheme), gives an empty
    /// string. See the module docs.
    pub fn url(&self) -> String {
        if self.is_link() {
            return self.0.clone();
        }
        // A value shaped like a URL that is not a valid link (a legacy `javascript:` or
        // `http://` string) is never returned as a URL, with or without a backend: asking
        // storage about it would build `/media/javascript:...`, and with no backend the
        // raw value would come back verbatim to be put in an `href`. It is judged the
        // way a browser will judge it, so a value stored with a leading space or a tab
        // inside the scheme (which no write allows now, but an older one did) is caught.
        // A value with no `:` cannot be link-shaped, however it is read, so the common case
        // (a plain key on a REST list) skips the normalising copy.
        if self.0.contains(':') && is_link_shaped(&as_a_browser_reads_it(&self.0)) {
            return String::new();
        }
        crate::storage::storage_opt()
            .map(|s| s.url(self.key()))
            .unwrap_or_else(|| self.0.clone())
    }

    /// `true` when no file is attached (the key is empty). The default
    /// `FileField` is empty.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl From<String> for FileField {
    fn from(key: String) -> Self {
        FileField(key)
    }
}

impl From<&str> for FileField {
    fn from(key: &str) -> Self {
        FileField(key.to_string())
    }
}

impl AsRef<str> for FileField {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for FileField {
    /// Renders the storage key (not the resolved URL) — matches the
    /// serialised form and what a bare `String` column would print. Use
    /// [`FileField::url`] when you need the public URL.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// A [`FileField`] that defaults to the `image` widget.
///
/// Behaviourally identical to `FileField` at the storage / serde / sqlx
/// layer — it derefs to the inner `FileField`, so `cover.key()`,
/// `cover.url()`, and `cover.is_empty()` all work. The only difference
/// is the default widget the `#[derive(Model)]` macro assigns
/// (`"image"` vs `"file"`), which a later wave's admin uses to render a
/// preview. See the module docs.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct ImageField(FileField);

impl std::ops::Deref for ImageField {
    type Target = FileField;
    fn deref(&self) -> &FileField {
        &self.0
    }
}

impl From<String> for ImageField {
    fn from(key: String) -> Self {
        ImageField(FileField::from(key))
    }
}

impl From<&str> for ImageField {
    fn from(key: &str) -> Self {
        ImageField(FileField::from(key))
    }
}

impl AsRef<str> for ImageField {
    fn as_ref(&self) -> &str {
        self.0.as_ref()
    }
}

impl std::fmt::Display for ImageField {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(&self.0, f)
    }
}

// =========================================================================
// serde + sqlx: both types are TEXT-backed string newtypes.
//
// The two share one set of impls via the `impl_string_newtype!` macro
// below so there's a single source of truth for "serialise as the bare
// key; encode/decode as TEXT on both backends." `ImageField` wraps
// `FileField` rather than `String`, but the macro's `$inner` accessor
// (`.key()` / construction `From<String>`) papers over that — the wire
// shape is identical.
// =========================================================================

/// Generate the serde + sqlx impls for a TEXT-backed string newtype.
///
/// `$ty` is the wrapper; it must impl `From<String>` (to build from a
/// decoded key) and expose its key via `.key()` (to encode / serialise).
/// Applied to both `FileField` and `ImageField` so the encode/decode and
/// serialise logic lives in exactly one place.
macro_rules! impl_string_newtype {
    ($ty:ty) => {
        impl Serialize for $ty {
            /// Serialise as the bare key string so REST / JSON round-trip
            /// the key transparently (same shape as a `String` column).
            fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
                s.serialize_str(self.key())
            }
        }

        impl<'de> Deserialize<'de> for $ty {
            /// Read a JSON string into the stored value, whatever it is.
            ///
            /// `Deserialize` is how a row the ORM read comes back as its own model (the
            /// JSON hydration of a related row, a signal payload, a fixture), so it reads
            /// what the database holds and never judges it: a column that was a plain
            /// string before it became a file field holds `/static/x.png` and
            /// `http://...`, and those must not make a row unreadable. The rules for a
            /// value that is being WRITTEN (a structurally malformed key: absolute path,
            /// `..` traversal, backslash, control character; a value shaped like a URL
            /// that is not a well-formed `https://` link) run where a value enters, in
            /// [`FileField::value_problem`] (gaps8 #116): the ORM's `create`, `save` and
            /// `update_json`, and the REST and admin input that reach them.
            fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
                Ok(<$ty>::from(String::deserialize(d)?))
            }
        }

        impl sqlx::Type<sqlx::Sqlite> for $ty {
            fn type_info() -> sqlx::sqlite::SqliteTypeInfo {
                <String as sqlx::Type<sqlx::Sqlite>>::type_info()
            }
            fn compatible(ty: &sqlx::sqlite::SqliteTypeInfo) -> bool {
                <String as sqlx::Type<sqlx::Sqlite>>::compatible(ty)
            }
        }

        impl sqlx::Type<sqlx::Postgres> for $ty {
            fn type_info() -> sqlx::postgres::PgTypeInfo {
                <String as sqlx::Type<sqlx::Postgres>>::type_info()
            }
            fn compatible(ty: &sqlx::postgres::PgTypeInfo) -> bool {
                <String as sqlx::Type<sqlx::Postgres>>::compatible(ty)
            }
        }

        impl<'r> sqlx::Decode<'r, sqlx::Sqlite> for $ty {
            fn decode(
                value: sqlx::sqlite::SqliteValueRef<'r>,
            ) -> Result<Self, Box<dyn std::error::Error + Send + Sync>> {
                let s = <String as sqlx::Decode<sqlx::Sqlite>>::decode(value)?;
                Ok(<$ty>::from(s))
            }
        }

        impl<'r> sqlx::Decode<'r, sqlx::Postgres> for $ty {
            fn decode(
                value: sqlx::postgres::PgValueRef<'r>,
            ) -> Result<Self, Box<dyn std::error::Error + Send + Sync>> {
                let s = <String as sqlx::Decode<sqlx::Postgres>>::decode(value)?;
                Ok(<$ty>::from(s))
            }
        }

        impl<'q> sqlx::Encode<'q, sqlx::Sqlite> for $ty {
            fn encode_by_ref(
                &self,
                buf: &mut <sqlx::Sqlite as sqlx::Database>::ArgumentBuffer<'q>,
            ) -> Result<sqlx::encode::IsNull, Box<dyn std::error::Error + Send + Sync>> {
                <String as sqlx::Encode<'q, sqlx::Sqlite>>::encode_by_ref(
                    &self.key().to_string(),
                    buf,
                )
            }
        }

        impl<'q> sqlx::Encode<'q, sqlx::Postgres> for $ty {
            fn encode_by_ref(
                &self,
                buf: &mut <sqlx::Postgres as sqlx::Database>::ArgumentBuffer<'q>,
            ) -> Result<sqlx::encode::IsNull, Box<dyn std::error::Error + Send + Sync>> {
                <String as sqlx::Encode<'q, sqlx::Postgres>>::encode_by_ref(
                    &self.key().to_string(),
                    buf,
                )
            }
        }
    };
}

impl_string_newtype!(FileField);
impl_string_newtype!(ImageField);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normal_relative_keys_deserialize() {
        for key in ["ab12-photo.jpg", "posts/ab12-photo.jpg", "photo..jpg", ""] {
            let json = serde_json::to_string(key).unwrap();
            let f: FileField = serde_json::from_str(&json)
                .unwrap_or_else(|e| panic!("key {key:?} should deserialize: {e}"));
            assert_eq!(f.key(), key);
            // ImageField shares the impl.
            let i: ImageField = serde_json::from_str(&json)
                .unwrap_or_else(|e| panic!("key {key:?} should deserialize: {e}"));
            assert_eq!(i.key(), key);
        }
    }

    #[test]
    fn malicious_keys_are_refused_when_written() {
        let bad = [
            "/etc/passwd",        // absolute path
            "../secret.jpg",      // parent traversal
            "posts/../../secret", // embedded traversal
            "..",                 // bare parent
            "a\\b.jpg",           // backslash (Windows-style separator)
            "a\nb.jpg",           // control char
        ];
        for key in bad {
            assert!(
                FileField::value_problem(key).is_some(),
                "a write accepted malicious key {key:?}"
            );
            assert!(
                !ImageField::from(key).is_valid(),
                "an image field holds malicious key {key:?} as valid"
            );
        }
    }

    /// gaps8 #116: reading is not judging. A row the ORM read comes back through its own
    /// model's `Deserialize` (the JSON hydration of a related row), and a column that was
    /// a plain string before it became a file field holds values the write rules refuse.
    #[test]
    fn deserialize_reads_whatever_is_stored_and_the_write_rules_are_elsewhere() {
        for stored in [
            "/static/x.png",
            "http://example.com/a.png",
            "../secret.jpg",
            "uploads\\x.png",
            "a\nb.jpg",
            "javascript:alert(1)",
            "https://u:pw@example.com/a.png",
        ] {
            let json = serde_json::to_string(stored).unwrap();
            let f: FileField = serde_json::from_str(&json)
                .unwrap_or_else(|e| panic!("{stored:?} must be readable: {e}"));
            assert_eq!(f.key(), stored);
            assert!(!f.is_valid(), "{stored:?} is still reported invalid");
            let i: ImageField = serde_json::from_str(&json)
                .unwrap_or_else(|e| panic!("{stored:?} must be readable: {e}"));
            assert_eq!(i.key(), stored);
            assert!(
                FileField::value_problem(stored).is_some(),
                "{stored:?} is still refused when written"
            );
        }
    }
    /// `value` as a write sees it: refused with the write rule's sentence, or taken.
    fn parse(value: &str) -> Result<FileField, &'static str> {
        match FileField::value_problem(value) {
            Some(problem) => Err(problem),
            None => Ok(FileField::from(value)),
        }
    }

    #[test]
    fn https_links_are_accepted_and_are_links() {
        for link in [
            "https://example.com/a.png",
            "https://cdn.example.com:8443/x/y.jpg?v=1#frag",
            "HTTPS://Example.COM/a.png",
            "https://[2001:db8::1]/a.png",
            "https://example.com",
            "https://example.com/a%20b.png",
            "https://bücher.example/cover.png",
        ] {
            let f = parse(link).unwrap_or_else(|e| panic!("{link:?} should be accepted: {e}"));
            assert!(f.is_link(), "{link:?} should be a link");
            assert_eq!(f.url(), link, "a link is its own url, untouched");
            assert_eq!(f.key(), link);
        }
    }

    #[test]
    fn link_host_is_the_normalised_host_without_the_port() {
        assert_eq!(
            parse("https://cdn.example.com:8443/x.jpg")
                .unwrap()
                .link_host()
                .as_deref(),
            Some("cdn.example.com")
        );
        assert_eq!(
            parse("HTTPS://Example.COM/a")
                .unwrap()
                .link_host()
                .as_deref(),
            Some("example.com"),
            "the host is lower-cased"
        );
        assert_eq!(
            parse("https://[2001:db8::1]/a.png")
                .unwrap()
                .link_host()
                .as_deref(),
            Some("[2001:db8::1]")
        );
        // An internationalised name shows in its ASCII form, which is also what
        // exposes a look-alike domain.
        assert_eq!(
            parse("https://bücher.example/c.png")
                .unwrap()
                .link_host()
                .as_deref(),
            Some("xn--bcher-kva.example")
        );
        assert_eq!(FileField::from("ab12-photo.jpg").link_host(), None);
        assert_eq!(FileField::default().link_host(), None);
    }

    #[test]
    fn a_key_is_not_a_link() {
        for key in ["ab12-photo.jpg", "posts/ab12-photo.jpg", ""] {
            let f = FileField::from(key);
            assert!(!f.is_link(), "{key:?} is a key");
        }
    }

    #[test]
    fn other_schemes_and_malformed_links_are_refused() {
        let bad = [
            "http://example.com/a.png",          // not https
            "HTTP://example.com/a.png",          // not https, any case
            "ftp://example.com/a.png",           // other scheme
            "file:///etc/passwd",                // local file
            "javascript:alert(1)",               // runs script
            "JavaScript:alert(1)",               // any case
            "data:text/html,<script>x</script>", // inline document
            "vbscript:msgbox(1)",                // legacy script scheme
            "blob:https://example.com/uuid",     // browser-local object
            "about:blank",
            "https://user@example.com/a.png", // userinfo hides the host
            "https://user:pw@example.com/a.png", // userinfo with a password
            "https://example.com@evil.test/a.png", // the classic disguise
            "https://",                       // no host
            "https:///a.png",                 // no host
            "https://:8443/a.png",            // no host
            "https://exa mple.com/a.png",     // whitespace
            "https://example.com/a b.png",    // whitespace in the path
            "https://example.com/a\tb",       // a tab smuggled in
            "https://example.com\\@evil.test/", // a backslash a browser reads as `/`
            "https://example.com:99999/a.png", // port out of range
            "https://example.com:port/a.png", // port not numeric
            "https://exa\u{0}mple.com/",      // control character
        ];
        for link in bad {
            assert!(parse(link).is_err(), "{link:?} should be refused as a link");
        }
        let long = format!("https://example.com/{}", "a".repeat(MAX_LINK_LEN));
        assert!(parse(&long).is_err(), "a link over the cap is refused");
        let at_cap = format!(
            "https://example.com/{}",
            "a".repeat(MAX_LINK_LEN - "https://example.com/".len())
        );
        assert!(parse(&at_cap).is_ok(), "a link exactly at the cap is taken");
    }

    #[test]
    fn a_refused_link_says_why_in_the_words_the_form_uses() {
        // The admin's form checks the same sentences before it sends (Designer's
        // File links page), so the server's own answer and the instant check agree.
        let reason = |value: &str| {
            validate_file_value(value)
                .expect_err("this value must be refused")
                .to_string()
        };
        assert_eq!(
            reason("http://example.com/a"),
            "The link must start with https://"
        );
        assert_eq!(
            reason("javascript:alert(1)"),
            "The link must start with https://"
        );
        assert_eq!(
            reason("ftp://example.com/a"),
            "The link must start with https://"
        );
        assert_eq!(
            reason("https://u@example.com/a"),
            "The link must not contain a user name or password."
        );
        assert_eq!(
            reason("https://u:pw@example.com/a"),
            "The link must not contain a user name or password."
        );
        assert_eq!(reason("https:///a"), "This is not a link.");
        assert_eq!(reason("https://"), "This is not a link.");
        assert_eq!(
            reason("https://example.com/a b"),
            "The link must not contain spaces or control characters."
        );
        assert_eq!(
            reason("https://example.com\\@evil.test/"),
            "The link must not contain a backslash."
        );
    }

    #[test]
    fn a_colon_in_a_minted_key_does_not_make_it_a_link() {
        // `<uuid>-<filename>` with a colon in the filename: the prefix before the
        // colon is a valid scheme *spelling* but not a URL, so it stays a key.
        for key in [
            "a1b2c3d4-e29b-41d4-a716-446655440000-report:v2.pdf",
            "report:v2.pdf",
            "posts/notes: draft.txt",
        ] {
            let f = parse(key).unwrap_or_else(|e| panic!("{key:?} is still a key: {e}"));
            assert!(!f.is_link());
            assert_eq!(f.key(), key);
        }
    }

    #[test]
    fn image_fields_take_links_too() {
        let img: ImageField =
            serde_json::from_str("\"https://example.com/logo.png\"").expect("image link");
        assert!(img.is_link());
        assert_eq!(img.url(), "https://example.com/logo.png");
        assert!(!ImageField::from("http://example.com/logo.png").is_valid());
    }

    #[test]
    fn a_link_serialises_as_the_bare_string() {
        let f = parse("https://example.com/a.png").unwrap();
        assert_eq!(
            serde_json::to_string(&f).unwrap(),
            "\"https://example.com/a.png\""
        );
    }

    #[test]
    fn a_link_shaped_value_that_fails_the_rules_is_never_a_url() {
        // Written straight to the column (raw SQL, an old row): it is not a link,
        // so `url()` never hands it to a template as an `src`.
        let f = FileField::from("javascript:alert(1)");
        assert!(!f.is_link());
        assert_eq!(f.link_host(), None);
        assert!(!FileField::from("http://example.com/a.png").is_link());
    }
    #[test]
    fn a_bare_string_can_be_told_a_link_from_a_key_before_a_field_is_built() {
        for link in [
            "https://example.com/a.png",
            "http://example.com/a.png",
            "javascript:x",
        ] {
            assert!(FileField::looks_like_link(link), "{link}");
        }
        for not_a_link in [
            "",
            "uploads/a.png",
            "a1b2-report:v2.pdf",
            "example.com/a.png",
        ] {
            assert!(!FileField::looks_like_link(not_a_link), "{not_a_link}");
            assert_eq!(FileField::link_problem(not_a_link), None, "{not_a_link}");
        }
        assert_eq!(FileField::link_problem("https://example.com/a.png"), None);
        assert_eq!(
            FileField::link_problem("http://example.com/a.png"),
            Some("The link must start with https://")
        );
        assert_eq!(
            FileField::link_problem("https://u@example.com/a.png"),
            Some("The link must not contain a user name or password.")
        );
    }

    /// What a plain-string column holds before it becomes a file field: a path under
    /// `/static`, an `http://` address, a Windows path. None of them is a key or a link,
    /// and all of them are readable (the field decodes whatever is stored); the rule is
    /// how a reader tells them from a usable value.
    #[test]
    fn a_value_written_before_the_rule_is_told_from_a_usable_one() {
        for usable in [
            "",
            "uploads/a1b2-photo.jpg",
            "photo..jpg",
            "a1b2-report:v2.pdf",
            "https://cdn.example.com/a.png",
        ] {
            assert_eq!(FileField::value_problem(usable), None, "{usable:?}");
            assert!(FileField::from(usable).is_valid(), "{usable:?}");
            assert!(ImageField::from(usable).is_valid(), "{usable:?}");
        }
        for unusable in [
            "/static/x.png",
            "../x.png",
            "uploads/../../x.png",
            "C:\\photos\\x.png",
            "uploads\\x.png",
            "a\nb.png",
            "http://example.com/a.png",
            "https://user:secret@example.com/a.png",
            "https://example.com/a b.png",
            "javascript:alert(1)",
        ] {
            assert!(
                FileField::value_problem(unusable).is_some(),
                "{unusable:?} must be reported"
            );
            assert!(!FileField::from(unusable).is_valid(), "{unusable:?}");
            assert!(!ImageField::from(unusable).is_valid(), "{unusable:?}");
        }
    }

    #[test]
    fn a_key_with_leading_or_trailing_whitespace_is_refused() {
        for key in [
            " javascript:alert(1)", // a browser strips the space and runs the script
            " https://example.com/a.png",
            "a.png ",
            " a.png",
            "posts/a.png\u{00a0}",
            "\u{3000}a.png",
        ] {
            assert!(
                FileField::value_problem(key).is_some(),
                "{key:?} must be refused"
            );
            assert!(!FileField::from(key).is_valid(), "{key:?}");
        }
        // Whitespace inside a name is a name.
        for key in ["my photo.png", "posts/my photo.png", "a  b.png"] {
            assert_eq!(FileField::value_problem(key), None, "{key:?}");
        }
    }

    #[test]
    fn the_url_of_a_value_shaped_like_a_url_but_not_a_valid_link_is_empty() {
        // No backend is registered in this binary, which is the case where the raw value
        // used to come back verbatim.
        for stored in [
            "javascript:alert(1)",
            "http://example.com/a.png",
            "https://u:pw@example.com/a.png",
            "data:text/html,<script>x</script>",
            "https://example.com/a b.png",
        ] {
            assert_eq!(FileField::from(stored).url(), "", "{stored:?}");
            assert_eq!(ImageField::from(stored).url(), "", "{stored:?}");
        }
        // A link is its own URL; a key is returned as it is with no backend.
        assert_eq!(
            FileField::from("https://example.com/a.png").url(),
            "https://example.com/a.png"
        );
        assert_eq!(FileField::from("posts/a.png").url(), "posts/a.png");
        assert_eq!(FileField::default().url(), "");
    }

    /// A browser reads an `href` the way it reads a location bar: it drops leading control
    /// characters and spaces and every tab and newline, then looks at the scheme. A value
    /// written before the key rule (or by raw SQL) can start with one of those, so the
    /// scheme check has to look at what the browser will look at, not at the stored bytes.
    #[test]
    fn the_url_of_a_value_a_browser_would_read_as_a_link_is_empty() {
        for stored in [
            " javascript:alert(1)",
            "\u{1}javascript:alert(1)",
            "\n\tjavascript:alert(1)",
            "java\tscript:alert(1)",
            "javascript\n:alert(1)",
            "  http://example.com/a.png",
            "ht\ttp://example.com/a.png",
            " https://example.com/a.png",
        ] {
            assert_eq!(FileField::from(stored).url(), "", "{stored:?}");
            assert_eq!(ImageField::from(stored).url(), "", "{stored:?}");
        }
        // A name with a space or a colon inside it is still a key.
        for key in ["posts/my photo.png", "a1b2-report:v2.pdf", "posts/a.png"] {
            assert_eq!(FileField::from(key).url(), key, "{key:?}");
        }
    }
}
