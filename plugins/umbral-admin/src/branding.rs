//! Admin chrome the developer can rebrand at plugin-build time —
//! site title, site description, and brand color.
//!
//! Stored on `AdminPlugin` during construction (chainable builders),
//! sealed into the global [`BRANDING`] cell at `Plugin::routes()`
//! time, and exposed to the single-page admin through `GET <base>/api/bootstrap`.

use std::collections::HashMap;
use std::sync::OnceLock;

#[derive(Debug, Clone)]
pub struct AdminBranding {
    pub site_title: String,
    pub site_description: String,
    pub brand_color: String,
    /// Gap 107: admin base path (default `/admin`). Every URL the admin
    /// emits (API routes, `login_url`, the single-page admin's `<base>`)
    /// derives from it, so they resolve under whatever prefix
    /// `AdminPlugin::at()` configured.
    pub base_path: String,
    /// gaps3 #67 — the version string in the sidebar and on the login page.
    pub version_label: Option<String>,
    /// gaps8 #29 — declarative `(table, column)` binding pointing at where
    /// user avatar URLs/keys live (e.g. `("accounts", "avatar_url")` or
    /// `("auth_user", "avatar")`). When configured, `umbral-admin` resolves
    /// avatars in batch and renders them (with deterministic token-tinted
    /// monogram fallbacks) in the sidebar footer, topbar, FK user cells,
    /// audit actor column, `RequestLog` user column, and `⌘K` results.
    pub user_avatar_field: Option<(String, String)>,
}

impl AdminBranding {
    /// Start a new [`AdminBranding`] with the given site title and defaults
    /// for all other fields.
    pub fn new(site_title: impl Into<String>) -> Self {
        Self {
            site_title: site_title.into(),
            ..Self::default()
        }
    }

    /// Bind user avatar resolution to `(table, column)` (gaps8 #29).
    ///
    /// ```ignore
    /// AdminBranding::new("Umbral Admin")
    ///     .user_avatar_field("accounts", "avatar_url")
    /// ```
    pub fn user_avatar_field(
        mut self,
        table: impl Into<String>,
        column: impl Into<String>,
    ) -> Self {
        self.user_avatar_field = Some((table.into(), column.into()));
        self
    }
}

/// umbral's own version — the crate version of `umbral-admin`, which tracks the
/// workspace. Not a literal, so it cannot go stale.
pub fn umbral_version_label() -> String {
    format!("umbral v{}", env!("CARGO_PKG_VERSION"))
}

impl Default for AdminBranding {
    fn default() -> Self {
        Self {
            site_title: "umbral admin".to_string(),
            site_description: String::new(),
            brand_color: String::new(),
            base_path: "/admin".to_string(),
            version_label: Some(umbral_version_label()),
            user_avatar_field: None,
        }
    }
}

/// Compute a 1- or 2-character uppercase monogram fallback from a username or
/// display name (gaps8 #29): `"Dalmas Onto"` → `"DO"`, `"alice"` → `"AL"`.
pub fn avatar_monogram(display: &str) -> String {
    let trimmed = display.trim();
    if trimmed.is_empty() {
        return "?".to_string();
    }
    let words: Vec<&str> = trimmed
        .split(|c: char| c.is_whitespace() || c == '_' || c == '-' || c == '.')
        .filter(|w| !w.is_empty())
        .collect();
    if words.len() >= 2 {
        let a = words[0].chars().next().unwrap_or('?');
        let b = words[1].chars().next().unwrap_or('?');
        format!("{a}{b}").to_uppercase()
    } else {
        let mut chars = trimmed.chars();
        let a = chars.next().unwrap_or('?');
        match chars.next() {
            Some(b) => format!("{a}{b}").to_uppercase(),
            None => a.to_string().to_uppercase(),
        }
    }
}

/// Deterministic theme-token tint CSS classes for monogram avatar fallbacks
/// (gaps8 #29). Uses semantic palette classes rather than hardcoded hex so
/// contrast stays accessible across light & dark themes.
pub fn avatar_tint_class(seed: &str) -> &'static str {
    const TINTS: &[&str] = &[
        "bg-primary-container/20 text-primary border border-primary/25",
        "bg-emerald-500/15 text-emerald-700 dark:text-emerald-300 border border-emerald-500/25",
        "bg-sky-500/15 text-sky-700 dark:text-sky-300 border border-sky-500/25",
        "bg-amber-500/15 text-amber-800 dark:text-amber-300 border border-amber-500/25",
        "bg-violet-500/15 text-violet-700 dark:text-violet-300 border border-violet-500/25",
        "bg-rose-500/15 text-rose-700 dark:text-rose-300 border border-rose-500/25",
    ];
    let hash = seed.bytes().fold(2166136261u32, |acc, b| {
        acc.wrapping_mul(16777619) ^ (b as u32)
    });
    TINTS[(hash as usize) % TINTS.len()]
}

/// The stored avatar value as a URL the admin may put in `<img src>`, when it is
/// already one: a path on this origin (`/media/a.png`). Everything else is
/// `None`, and the person's initials are shown instead.
///
/// gaps8 #113: an absolute URL (`https://cdn.example/a.png`) is refused. The
/// admin's policy is `img-src 'self'`, so the browser would block it anyway,
/// and fetching it on the server for the browser would be a request to an
/// address someone typed. A protocol-relative `//host/x` is another origin too;
/// `javascript:`, `data:` and the like never pass. A stored *key* is not a URL:
/// [`avatar_url_for`] turns it into one for a viewer.
pub fn sanitize_avatar_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.chars().any(|c| c.is_control()) {
        return None;
    }
    let same_origin_path =
        trimmed.starts_with('/') && !trimmed.starts_with("//") && !trimmed.contains('\\');
    same_origin_path.then(|| trimmed.to_string())
}

/// `true` when `s` begins with an RFC 3986 scheme: a letter, then letters,
/// digits, `+`, `-` or `.`, then `:`.
fn has_url_scheme(s: &str) -> bool {
    let Some((scheme, _)) = s.split_once(':') else {
        return false;
    };
    let mut chars = scheme.chars();
    chars.next().is_some_and(|c| c.is_ascii_alphabetic())
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
}

/// The URL `viewer` loads the stored avatar `raw` from (gaps8 #113): a
/// same-origin path as it is, and a storage key (an `ImageField` value) through
/// the admin's file route, signed for `viewer` (gaps8 #112), so a CDN or S3
/// backend's picture loads under the strict policy too. `None` for anything else.
pub(crate) fn avatar_url_for(raw: &str, viewer: i64) -> Option<String> {
    if let Some(path) = sanitize_avatar_url(raw) {
        return Some(path);
    }
    let key = raw.trim();
    // A value that starts with a URL scheme (`javascript:`, `data:`, `mailto:`)
    // is a link someone typed, never a stored picture, even though it passes the
    // key rules (no leading `/`, no `..`). A minted key is `<uuid>-<name>`.
    if has_url_scheme(key) || !crate::api::file_url::is_plain_key(key) {
        return None;
    }
    let storage = umbral::storage::storage_opt()?;
    Some(crate::api::file_url::browser_url(
        key,
        &storage.url(key),
        viewer,
    ))
}

/// Batch-resolve user avatar URLs from the configured
/// [`AdminBranding::user_avatar_field`] `(table, column)` for a slice of
/// stringified PKs (gaps8 #29), as `viewer` may load them (gaps8 #113: a stored
/// key is served through the admin's file route, signed for the viewer). Runs at
/// most ONE `WHERE pk IN (...)` query per call (zero N+1) and returns
/// `user_pk -> url`; a user whose value is no usable picture is left out.
pub async fn resolve_user_avatars(user_ids: &[String], viewer: i64) -> HashMap<String, String> {
    let Some((table, column)) = current().user_avatar_field else {
        return HashMap::new();
    };
    if user_ids.is_empty() {
        return HashMap::new();
    }
    let Some(meta) = umbral::migrate::model_meta_for_table(&table) else {
        return HashMap::new();
    };
    let Some(pk) = meta.pk_column() else {
        return HashMap::new();
    };
    if !meta.fields.iter().any(|c| c.name == column) {
        return HashMap::new();
    }
    let rows = umbral::orm::DynQuerySet::for_meta(&meta)
        .filter_in_strings(&pk.name, user_ids)
        .fetch_as_json()
        .await
        .unwrap_or_default();
    let mut out = HashMap::new();
    for row in rows {
        let Some(pk_val) = row.get(&pk.name) else {
            continue;
        };
        let pk_str = match pk_val {
            serde_json::Value::String(s) => s.clone(),
            other => other.to_string(),
        };
        if let Some(raw) = row.get(&column).and_then(|v| v.as_str())
            && let Some(safe) = avatar_url_for(raw, viewer)
        {
            out.insert(pk_str, safe);
        }
    }
    out
}

/// Build the context object `{ url, monogram, tint }` for one user
/// avatar (gaps8 #29).
pub async fn resolve_operator_avatar(
    user_id: &str,
    display_name: &str,
    viewer: i64,
) -> serde_json::Value {
    let ids = vec![user_id.to_string()];
    let resolved = resolve_user_avatars(&ids, viewer).await;
    let url = resolved.get(user_id).cloned();
    serde_json::json!({
        "url": url,
        "monogram": avatar_monogram(display_name),
        "tint": avatar_tint_class(display_name),
    })
}

/// Per-process branding. Sealed once at `Plugin::routes()` time;
/// subsequent attempts to set it are silent no-ops, matching
/// `App::build`'s "build once" expectation.
pub(crate) static BRANDING: OnceLock<AdminBranding> = OnceLock::new();

/// Read the active branding. Falls back to defaults if `routes()`
/// hasn't sealed the value (test harnesses, ad-hoc renders).
pub(crate) fn current() -> AdminBranding {
    BRANDING.get().cloned().unwrap_or_default()
}
