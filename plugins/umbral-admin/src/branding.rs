//! Admin chrome the developer can rebrand at plugin-build time —
//! site title, site description, and brand color.
//!
//! Stored on `AdminPlugin` during construction (chainable builders),
//! sealed into the global [`BRANDING`] cell at `Plugin::routes()`
//! time, and exposed to every template as the globals `site_title`,
//! `site_description`, and `brand_color`. The wrapper template
//! injects a `<style>` overriding `--primary` when a brand color is
//! set so the entire theme tints accordingly.

use std::collections::HashMap;
use std::sync::OnceLock;

#[derive(Debug, Clone)]
pub struct AdminBranding {
    pub site_title: String,
    pub site_description: String,
    pub brand_color: String,
    /// Gap 107: admin base path (default `/admin`). Surfaced to
    /// templates as the `admin_base` Jinja global so cross-page
    /// links and HTMX targets resolve under whatever prefix
    /// `AdminPlugin::at()` configured.
    pub base_path: String,
    /// gaps2 #33 — whether the "restore last changelist" feature is
    /// active. When `true` (default), `/admin/` redirects the user to
    /// the last-visited changelist URL stored in
    /// `admin_user_pref.preferences.last_path`, and the "Home" breadcrumb
    /// link carries `?dashboard=1` so the dashboard is reachable in one
    /// click. When `false`, the index always renders the dashboard and
    /// the changelist handler stops writing `last_path` (no dead data).
    pub restore_last_path: bool,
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
            restore_last_path: true,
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

/// Sanitize a stored avatar URL/key before rendering into `<img src="...">`
/// (gaps8 #29). Allows `https://`, `http://`, or relative `/...` URLs (and
/// resolves bare media keys through the ambient storage backend if present);
/// rejects `javascript:`, `data:`, and control characters.
pub fn sanitize_avatar_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.chars().any(|c| c.is_control()) {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("javascript:")
        || lower.starts_with("data:")
        || lower.starts_with("vbscript:")
    {
        return None;
    }
    if lower.starts_with("https://") || lower.starts_with("http://") || trimmed.starts_with('/') {
        return Some(trimmed.to_string());
    }
    // Treat a bare storage key (e.g. "avatars/alice.png") as a media URL if
    // a storage backend is installed.
    if let Some(storage) = umbral::storage::storage_opt() {
        let resolved = storage.url(trimmed);
        if resolved.starts_with("https://")
            || resolved.starts_with("http://")
            || resolved.starts_with('/')
        {
            return Some(resolved);
        }
    }
    None
}

/// Batch-resolve user avatar URLs from the configured
/// [`AdminBranding::user_avatar_field`] `(table, column)` for a slice of
/// stringified PKs (gaps8 #29). Runs at most ONE `WHERE pk IN (...)` query per
/// call (zero N+1) and returns `user_pk -> safe_url`.
pub async fn resolve_user_avatars(user_ids: &[String]) -> HashMap<String, String> {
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
            && let Some(safe) = sanitize_avatar_url(raw)
        {
            out.insert(pk_str, safe);
        }
    }
    out
}

/// Build the template context object `{ url, monogram, tint }` for one user
/// avatar (gaps8 #29).
pub async fn resolve_operator_avatar(user_id: &str, display_name: &str) -> serde_json::Value {
    let ids = vec![user_id.to_string()];
    let resolved = resolve_user_avatars(&ids).await;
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
