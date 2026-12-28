//! `umbral-oauth`: OAuth / social authentication for umbral.
//! Social login and account connection.
//!
//! Layered on `umbral-auth`: it adds a `SocialAccount` table that links
//! external identities (Google, GitHub, …) to an `AuthUser` **without
//! replacing the username** — a social account is an extension row, and
//! a user can link several. The same flow does double duty:
//!
//! - **Social login** — "Sign in with Google" resolves (or creates) an
//!   `AuthUser` and establishes a session.
//! - **Account connection** — a logged-in user attaches a provider
//!   (e.g. "Connect GitHub") to their existing account, which is how the
//!   app later gets API access (Drive, repos, …) on their behalf.
//!
//! Provider tokens are stored in [`umbral::orm::Masked`] columns, so a DB
//! dump never leaks a live token.
//!
//! ## Wiring
//!
//! ```rust,ignore
//! use umbral_oauth::OAuthPlugin;
//! use umbral_oauth::providers::{GoogleProvider, GitHubProvider};
//!
//! App::builder()
//!     .plugin(AuthPlugin::<AuthUser>::default())
//!     .plugin(
//!         OAuthPlugin::new("https://example.com")
//!             .provider(GoogleProvider::from_env())   // login + connect
//!             .provider(GitHubProvider::from_env())   // connect
//!             .login_redirect("/dashboard"),
//!     )
//! ```

mod http;
pub mod models;
pub mod pkce;
pub mod policy;
pub mod provider;
pub mod providers;
mod routes;

use std::sync::{Arc, OnceLock};

use umbral::migrate::ModelMeta;
use umbral::plugin::{ApiEndpoint, AppContext, Plugin, PluginError};
use umbral::web::Router;

pub use models::SocialAccount;
pub use provider::{Identity, OAuthError, OAuthProvider, TokenSet};

/// The provider keys that were registered on the `OAuthPlugin`, published
/// at boot so the UI can show a button only for a *configured* provider
/// (a `from_env()` provider with no credentials is never registered, so
/// it never appears here). Read it with [`available_providers`].
static REGISTERED_PROVIDERS: OnceLock<Vec<&'static str>> = OnceLock::new();

/// The provider keys available for login/connect (e.g. `["google"]`).
/// Empty until the `OAuthPlugin` has booted. Use this to render only the
/// social buttons that will actually work.
pub fn available_providers() -> Vec<&'static str> {
    REGISTERED_PROVIDERS.get().cloned().unwrap_or_default()
}

/// The OAuth plugin. Holds the registered providers plus where to send
/// the browser back to. Build it with [`OAuthPlugin::new`] + the chained
/// setters, then register a provider per social login you support.
#[derive(Clone)]
pub struct OAuthPlugin {
    /// Public base URL of this app (scheme + host[:port]), used to build
    /// each provider's `redirect_uri` as `{base}/oauth/{key}/callback`.
    redirect_base: String,
    /// Where to send the browser after a successful login / connect.
    login_redirect: String,
    /// The registered providers, keyed by `provider.key()`.
    providers: Vec<Arc<dyn OAuthProvider>>,
    /// Allowlisted prefixes for the SPA `?next=` return URL. A login
    /// started with `?next=<url>` is honored only when `<url>` begins
    /// with one of these; the callback then returns a bearer token in
    /// the URL fragment instead of establishing a cookie session. Empty
    /// (the default) disables token mode entirely — `?next=` is ignored
    /// and the flow keeps its server-rendered session behavior.
    allowed_returns: Vec<String>,
    /// Whether an unknown social identity automatically creates a new
    /// `AuthUser` row (rule 4). Defaults to `true` for backwards compatibility;
    /// invite-only / closed apps set `.allow_auto_create(false)` (gaps8 #12 / B1).
    allow_auto_create: bool,
}

/// The relative paths for one provider's flow endpoints. Single source
/// of truth shared by the `/oauth/providers` discovery endpoint and
/// [`OAuthPlugin::api_endpoints`] so the two can never drift.
pub(crate) struct ProviderLinks {
    pub key: &'static str,
    pub label: &'static str,
    pub login: String,
    pub connect: String,
    pub callback: String,
}

impl OAuthPlugin {
    /// New plugin. `redirect_base` is this app's public origin
    /// (e.g. `"https://example.com"` or `"http://localhost:8000"`) — the
    /// per-provider callback URL is `{redirect_base}/oauth/{key}/callback`
    /// and must match what's registered in the provider's console.
    pub fn new(redirect_base: impl Into<String>) -> Self {
        Self {
            redirect_base: redirect_base.into(),
            login_redirect: "/".to_string(),
            providers: Vec::new(),
            allowed_returns: Vec::new(),
            allow_auto_create: true,
        }
    }

    /// Control whether unknown social identities may auto-create a new
    /// `AuthUser` row (rule 4). Defaults to `true`; set to `false` for
    /// invite-only or closed apps (linking existing accounts still works).
    pub fn allow_auto_create(mut self, allow: bool) -> Self {
        self.allow_auto_create = allow;
        self
    }

    /// Register a social provider (Google, GitHub, or any custom
    /// [`OAuthProvider`] implementation).
    ///
    /// If a provider with the same [`OAuthProvider::key`] is already
    /// registered, it is replaced in place (with a warning log) so apps can
    /// override a built-in provider without silently shadowing it.
    pub fn provider(self, provider: impl OAuthProvider + 'static) -> Self {
        self.provider_dyn(Arc::new(provider))
    }

    /// Register a dynamically constructed or shared [`OAuthProvider`].
    ///
    /// Useful when providers are loaded from a registry or factory returning
    /// `Arc<dyn OAuthProvider>`. Replaces any existing provider with the same
    /// [`OAuthProvider::key`].
    pub fn provider_dyn(mut self, provider: Arc<dyn OAuthProvider>) -> Self {
        let key = provider.key();
        if let Some(pos) = self.providers.iter().position(|p| p.key() == key) {
            tracing::warn!(
                provider = key,
                "oauth: replacing already-registered provider `{key}`"
            );
            self.providers[pos] = provider;
        } else {
            self.providers.push(provider);
        }
        self
    }

    /// Register a provider that may not be configured (gaps4 #46): `None`
    /// chains through unchanged. This is what makes env-driven provider
    /// setup a straight builder chain instead of a `{ let mut plugin = …;
    /// if let Some(p) = … }` block expression inside `.plugin(...)`:
    ///
    /// ```ignore
    /// OAuthPlugin::new(base)
    ///     .provider_opt(google)   // Option<GoogleProvider> from settings
    ///     .provider_opt(github)
    /// ```
    pub fn provider_opt(self, provider: Option<impl OAuthProvider + 'static>) -> Self {
        match provider {
            Some(p) => self.provider(p),
            None => self,
        }
    }

    /// Construct from [`Settings`] using the conventional keys (gaps4 #46)
    /// — the exact plumbing every consumer hand-rolled before:
    ///
    /// | key | meaning |
    /// |---|---|
    /// | `oauth_redirect_base` | the app's public origin (callback URLs are built on it) |
    /// | `oauth_google_client_id` / `oauth_google_client_secret` | enable [`GoogleProvider`] when BOTH set |
    /// | `oauth_github_client_id` / `oauth_github_client_secret` | enable [`GitHubProvider`] when BOTH set |
    ///
    /// Settings' `extra` map is fed by `UMBRAL_`-prefixed env vars, so in
    /// practice this reads `UMBRAL_OAUTH_REDIRECT_BASE`,
    /// `UMBRAL_OAUTH_GOOGLE_CLIENT_ID`, … A missing `oauth_redirect_base`
    /// falls back to `http://localhost:8000` with a warning — fine for dev;
    /// in prod the provider console rejects the mismatched callback URL
    /// loudly. A provider with only one of its two keys set is skipped with
    /// a warning (half a credential is a typo, not a choice).
    ///
    /// Chain the usual builders after it for anything else:
    ///
    /// ```ignore
    /// OAuthPlugin::from_settings(&settings).login_redirect("/dashboard")
    /// ```
    ///
    /// [`Settings`]: umbral::Settings
    /// [`GoogleProvider`]: crate::providers::GoogleProvider
    /// [`GitHubProvider`]: crate::providers::GitHubProvider
    pub fn from_settings(settings: &umbral::Settings) -> Self {
        let base = match settings.extra_str("oauth_redirect_base") {
            Some(b) => b.to_string(),
            None => {
                tracing::warn!(
                    "umbral-oauth: `oauth_redirect_base` is not set \
                     (UMBRAL_OAUTH_REDIRECT_BASE); falling back to \
                     http://localhost:8000 — provider callbacks will only \
                     work locally"
                );
                "http://localhost:8000".to_string()
            }
        };
        let pair = |id_key: &str, secret_key: &str| -> Option<(String, String)> {
            match (settings.extra_str(id_key), settings.extra_str(secret_key)) {
                (Some(id), Some(secret)) => Some((id.to_string(), secret.to_string())),
                (None, None) => None,
                _ => {
                    tracing::warn!(
                        "umbral-oauth: only one of `{id_key}` / `{secret_key}` is set — \
                         skipping the provider (half a credential is a typo, not a choice)"
                    );
                    None
                }
            }
        };
        let mut plugin = Self::new(base)
            .provider_opt(
                pair("oauth_google_client_id", "oauth_google_client_secret")
                    .map(|(id, s)| crate::providers::GoogleProvider::new(id, s)),
            )
            .provider_opt(
                pair("oauth_github_client_id", "oauth_github_client_secret")
                    .map(|(id, s)| crate::providers::GitHubProvider::new(id, s)),
            );
        // gaps4 #93: the SPA return-URL allowlist is env-driven like every
        // other deploy knob (redirect base, client id/secret), so moving the
        // SPA origin dev→prod is a config change, not a recompile. Reads
        // `oauth_allow_return` (i.e. `UMBRAL_OAUTH_ALLOW_RETURN`), a
        // comma-separated list of allowed return-URL prefixes. Any prefixes
        // added later via the builder [`allow_return`](Self::allow_return) are
        // appended, not replaced.
        if let Some(csv) = settings.extra_str("oauth_allow_return") {
            for prefix in csv.split(',').map(str::trim).filter(|s| !s.is_empty()) {
                plugin = plugin.allow_return(prefix);
            }
        }
        plugin
    }

    /// The keys of the registered providers, in registration order —
    /// `["google", "github"]`. Diagnostics surface: what
    /// [`Self::from_settings`] actually wired, which templates can use to
    /// render only the configured login buttons.
    pub fn provider_keys(&self) -> Vec<&'static str> {
        self.providers.iter().map(|p| p.key()).collect()
    }

    /// Where to redirect after a successful login / connect. Defaults to
    /// `"/"`.
    pub fn login_redirect(mut self, path: impl Into<String>) -> Self {
        self.login_redirect = path.into();
        self
    }

    /// Allow a SPA return URL (prefix) for token-mode login. Call once
    /// per trusted callback URL your single-page app serves. A login
    /// started as `GET /oauth/{provider}/login?next=<url>` is honored
    /// only when `<url>` starts with one of these prefixes; the OAuth
    /// callback then redirects to `<url>#token=<bearer>&token_type=Bearer`
    /// instead of setting a session cookie, so a separate-origin SPA can
    /// pick the token out of the fragment and call the REST API with
    /// `Authorization: Bearer`.
    ///
    /// This allowlist is the open-redirect / token-theft defense: a
    /// `next` that matches nothing is rejected with `400`, so an attacker
    /// can't point the flow at `https://evil.example` and harvest a
    /// freshly minted token. With no allowlist set, `?next=` is ignored.
    pub fn allow_return(mut self, url_prefix: impl Into<String>) -> Self {
        let prefix = url_prefix.into();
        if let Ok(parsed) = url::Url::parse(&prefix)
            && parsed.path().trim_end_matches('/').is_empty()
        {
            tracing::warn!(
                origin = %prefix,
                "oauth: allow_return entry is a bare origin with no path prefix — \
                 every path on that origin will be accepted as a token-mode redirect target"
            );
        }
        self.allowed_returns.push(prefix);
        self
    }

    /// The configured SPA return-URL allowlist prefixes, in the order they
    /// were added (env-driven ones from [`from_settings`](Self::from_settings)
    /// first, then any builder [`allow_return`](Self::allow_return) calls). A
    /// diagnostic surface — a non-empty list means token mode is enabled.
    pub fn allowed_returns(&self) -> &[String] {
        &self.allowed_returns
    }

    /// Whether `next` is a permitted SPA return URL (prefix match
    /// against the [`allow_return`](Self::allow_return) allowlist).
    pub(crate) fn is_allowed_return(&self, next: &str) -> bool {
        self.allowed_returns
            .iter()
            .any(|p| allowed_return_matches(p, next))
    }

    /// The flow-endpoint paths for every registered provider. The one
    /// source of truth behind both discovery surfaces.
    pub(crate) fn provider_links(&self) -> Vec<ProviderLinks> {
        self.providers
            .iter()
            .map(|p| {
                let key = p.key();
                ProviderLinks {
                    key,
                    label: p.label(),
                    login: format!("/oauth/{key}/login"),
                    connect: format!("/oauth/{key}/connect"),
                    callback: format!("/oauth/{key}/callback"),
                }
            })
            .collect()
    }

    /// Absolute form of a relative flow path, joined onto `redirect_base`
    /// (the app's authoritative public origin). Used by the discovery
    /// endpoint's `url` fields.
    pub(crate) fn absolute(&self, path: &str) -> String {
        format!("{}{}", self.redirect_base.trim_end_matches('/'), path)
    }

    /// The callback URL for a provider key.
    pub(crate) fn redirect_uri(&self, provider_key: &str) -> String {
        format!(
            "{}/oauth/{}/callback",
            self.redirect_base.trim_end_matches('/'),
            provider_key
        )
    }

    /// Look up a registered provider by key.
    pub(crate) fn lookup(&self, key: &str) -> Option<&Arc<dyn OAuthProvider>> {
        self.providers.iter().find(|p| p.key() == key)
    }
}

fn allowed_return_matches(allowed: &str, next: &str) -> bool {
    let (Ok(allowed), Ok(next)) = (url::Url::parse(allowed), url::Url::parse(next)) else {
        return false;
    };
    // Reject embedded userinfo (e.g. `https://allowed.example@evil.example/`).
    if !next.username().is_empty() || next.password().is_some() {
        return false;
    }
    if allowed.scheme() != next.scheme()
        || allowed.host_str() != next.host_str()
        || allowed.port_or_known_default() != next.port_or_known_default()
    {
        return false;
    }
    let allowed_path = allowed.path().trim_end_matches('/');
    next.path() == allowed_path || next.path().starts_with(&format!("{allowed_path}/"))
}

impl Plugin for OAuthPlugin {
    fn name(&self) -> &'static str {
        "oauth"
    }

    fn title(&self) -> String {
        "OAuth".to_string()
    }

    /// Depends on `auth` and `sessions`.
    ///
    /// `auth`: the `SocialAccount.user` FK targets `auth_user`, so the auth
    /// plugin's migration must run first.
    ///
    /// `sessions` (gaps4 #8): the OAuth callback routes require the
    /// `SessionToken` extension that only the sessions middleware injects
    /// (routes.rs). Without it, sign-in compiles fine and then fails at
    /// runtime — the worst time to discover a missing plugin. Declaring the
    /// dependency turns it into a clear `App::build()` error instead: the
    /// framework already rejects a `dependencies()` entry that names no
    /// registered plugin.
    fn dependencies(&self) -> &'static [&'static str] {
        &["auth", "sessions"]
    }

    fn models(&self) -> Vec<ModelMeta> {
        vec![ModelMeta::for_::<SocialAccount>()]
    }

    fn routes(&self) -> Router {
        routes::router(self.clone())
    }

    /// Advertise each provider's `login` and `connect` entry points for
    /// service discovery (a REST API root, etc.). The `callback` is
    /// omitted here — it's the provider's redirect target, not a
    /// client-callable action — but `GET /oauth/providers` still lists
    /// it for setup convenience.
    fn api_endpoints(&self) -> Vec<ApiEndpoint> {
        let mut out = Vec::new();
        for link in self.provider_links() {
            out.push(ApiEndpoint {
                group: "oauth".to_string(),
                name: format!("{}.login", link.key),
                method: "GET".to_string(),
                path: link.login,
                label: format!("Sign in with {}", link.label),
            });
            out.push(ApiEndpoint {
                group: "oauth".to_string(),
                name: format!("{}.connect", link.key),
                method: "GET".to_string(),
                path: link.connect,
                label: format!("Connect {}", link.label),
            });
        }
        out
    }

    /// Publish the registered provider keys so the UI can show a button
    /// only for a configured provider (see [`available_providers`]).
    fn on_ready(&self, _ctx: &AppContext) -> Result<(), PluginError> {
        let keys: Vec<&'static str> = self.providers.iter().map(|p| p.key()).collect();
        if keys.is_empty() {
            tracing::warn!(
                "oauth: no providers registered — check that UMBRAL_OAUTH_<PROVIDER>_CLIENT_ID \
                 and _CLIENT_SECRET are set (in the environment or a .env in the launch \
                 directory). The social sign-in buttons stay hidden until at least one is set."
            );
        } else {
            tracing::info!("oauth: registered providers: {keys:?}");

            // gaps4 #93 trap 1: the OAuth callback seals the provider's access/
            // refresh tokens into a `Masked<T>` column on `SocialAccount` — for
            // most apps the FIRST masked write they ever do. With no mask
            // keyring set that write fails with `MaskError::NoKeyring`, which
            // the callback surfaces as a generic 500 with nothing pointing at
            // the cause. A provider is registered, so social login is live;
            // warn loudly at boot instead of at the first user's sign-in.
            if !umbral::orm::mask_keyring_configured() {
                tracing::warn!(
                    "oauth: providers are registered but no mask keyring is configured \
                     (UMBRAL_MASK_PUBLIC_KEY). The OAuth callback seals provider tokens into \
                     a Masked column, so social login will 500 on the callback until a keyring \
                     is set. Run `umbral maskkeygen` and set UMBRAL_MASK_PUBLIC_KEY \
                     (+ UMBRAL_MASK_PRIVATE_KEY to read the tokens back)."
                );
            }

            // gaps4 #93 trap 2/3: in token mode (an allowlist is set, so a
            // separate-origin SPA is expected), the callback only mints a
            // bearer token when the login was started with an allowlisted
            // `?next=`. Make the split visible at boot: a login WITHOUT `?next`
            // just establishes a same-origin session and returns no token, so
            // an SPA that links straight to `/oauth/{p}/login` gets bounced
            // back empty. Documented at gaps4 #93; the SPA handoff recipe lives
            // in the auth/oauth docs.
            if !self.allowed_returns.is_empty() {
                tracing::info!(
                    "oauth: token mode enabled ({} allowed return prefix(es)). A separate-origin \
                     SPA must start login as `GET /oauth/{{provider}}/login?next=<allowlisted-url>` \
                     — the callback then appends `#token=<bearer>` to that URL. A login with no \
                     `?next` only sets a same-origin session cookie and returns NO token.",
                    self.allowed_returns.len()
                );
            }
        }
        let _ = REGISTERED_PROVIDERS.set(keys);
        Ok(())
    }
}
