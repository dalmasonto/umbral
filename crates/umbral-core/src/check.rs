//! The boot-time system check framework.
//!
//! The `App::builder().build()` lifecycle runs the built-in catalogue
//! ([`framework_checks`]) plus every plugin's `Plugin::system_checks()`
//! as phase 4. Built-in checks validate settings, host/secret safety,
//! backend/URL agreement, model table uniqueness, soft-delete cascades,
//! auto-user nullability, choices/multichoice values, and plugin hygiene.

use crate::backend::DatabaseBackend;
use crate::settings::{Environment, Settings, redact_url_userinfo};

/// The insecure dev default for `Settings.secret_key`. Kept in sync with
/// `crate::settings::default_secret_key()`; that function returns an owned
/// `String`, so duplicating the literal here lets the check compare without
/// allocating.
const INSECURE_DEV_SECRET_KEY: &str = "umbral-insecure-dev-key-change-me";

/// Minimum acceptable `secret_key` length in `Environment::Prod`. A short key
/// forges sessions / CSRF tokens / signed values just as the dev default does
/// (audit_2 core-app-config #2 / H15). 32 chars ~= 192 bits at base64ish density.
const MIN_SECRET_KEY_LEN: usize = 32;

/// The hard-error message when `secret_key` is unacceptable for `Environment::Prod`
/// — the insecure dev default OR too short to be a real signing key — else `None`.
/// Pure + testable (the `settings_required` check just renders this into a finding).
fn prod_secret_key_error(env: &Environment, secret_key: &str) -> Option<String> {
    if !matches!(env, Environment::Prod) {
        return None;
    }
    if secret_key == INSECURE_DEV_SECRET_KEY {
        return Some(
            "Settings.secret_key is still set to the insecure dev default in \
             Environment::Prod. This is a hard production risk."
                .to_string(),
        );
    }
    let len = secret_key.trim().len();
    if len < MIN_SECRET_KEY_LEN {
        return Some(format!(
            "Settings.secret_key is too short ({len} chars) in Environment::Prod; use at least \
             {MIN_SECRET_KEY_LEN} random characters. A weak key lets an attacker forge sessions, \
             CSRF tokens, and signed values just like the dev default does."
        ));
    }
    None
}

/// The default `allowed_hosts` list emitted by
/// `crate::settings::default_allowed_hosts()`. Mirrored here so the
/// `settings.allowed_hosts` check can detect "still the dev default"
/// without allocating.
const DEFAULT_ALLOWED_HOSTS: &[&str] = &["localhost", "127.0.0.1"];

/// One named system check.
///
/// Built-in checks live in `framework_checks()`; plugin checks return
/// from `Plugin::system_checks()` (M7). Each check is an owned closure
/// that takes the [`CheckContext`] and produces zero or more
/// [`SystemCheckFinding`]s.
///
/// `run` is a boxed closure rather than a bare `fn` pointer so a plugin
/// can snapshot its own configured state (owned clones of its resource /
/// policy list) into the closure it returns from
/// [`crate::plugin::Plugin::system_checks`]. A bare `fn` can read only
/// the ambient [`CheckContext`], which is why the one existing
/// cross-plugin check (`plugin.security_missing`) can look only at plugin
/// *names*. The built-in checks are still plain functions — they just get
/// wrapped in `Box::new(...)` at construction — so nothing about them
/// changes.
pub struct SystemCheck {
    /// Stable identifier, dot-delimited. Used in error reports and so
    /// users can grep for failures: `field.backend`, `settings.required`,
    /// etc.
    pub id: &'static str,
    /// The check closure. Invoked once per `run_all`; may capture owned
    /// plugin state.
    #[allow(clippy::type_complexity)]
    pub run: Box<dyn Fn(&CheckContext<'_>) -> Vec<SystemCheckFinding> + Send + Sync>,
}

/// Context available to a system check at boot.
///
/// Holds references to everything a check might consult: the active
/// backend, the validated settings. The model list (M5) and plugin
/// registry (M7) get added when they exist.
pub struct CheckContext<'a> {
    /// The active database backend.
    pub backend: &'a dyn DatabaseBackend,
    /// The runtime settings, post-load, pre-publish.
    pub settings: &'a Settings,
    /// `true` when at least one registered plugin reports
    /// [`crate::plugin::Plugin::provides_storage`]. The
    /// `field.storage_backend` check reads this to decide whether a
    /// model with a `FileField` / `ImageField` has a backend to resolve
    /// uploads through.
    ///
    /// This is the *capability flag* of the plugin list, not the ambient
    /// `crate::storage::storage_opt()` — storage is registered in
    /// `on_ready`, which runs *after* this check, so the ambient backend
    /// isn't published yet at check time. `App::build` populates this
    /// from the sorted plugin list before running the checks. Tests that
    /// build a `CheckContext` by hand (without a plugin walk) set `true`
    /// to keep the storage check inert.
    pub provides_storage: bool,
    /// The names of every registered plugin, in topological order, as
    /// returned by [`crate::plugin::Plugin::name`]. Populated by
    /// `App::build` before running phase 4 checks. Tests that build a
    /// `CheckContext` by hand should supply an empty slice (`&[]`) to
    /// make plugin-aware checks that need a specific set of names inert,
    /// or supply the names they want to exercise directly.
    pub registered_plugin_names: &'a [&'a str],
    /// Strict object-level-authorization mode (spec
    /// `2026-08-10-idor-object-level-authorization-design`). When `true`,
    /// the `security.object_scope` checks contributed by REST / GraphQL /
    /// storage escalate from [`Severity::Warning`] to [`Severity::Error`]
    /// — an unscoped write surface then blocks boot instead of merely
    /// logging. Populated by `App::build` from
    /// [`crate::settings::Settings::strict_object_scope`] (env
    /// `UMBRAL_STRICT_OBJECT_SCOPE`, default `false`). Tests that build a
    /// `CheckContext` by hand default this to `false`.
    pub strict_object_scope: bool,
}

/// One issue surfaced by a system check.
#[derive(Debug)]
pub struct SystemCheckFinding {
    /// The id of the check that produced this finding. Matches the
    /// owning [`SystemCheck::id`].
    pub check_id: &'static str,
    /// Whether this is an error (blocks boot) or just a warning (logged
    /// and proceeds).
    pub severity: Severity,
    /// The thing that's broken: which model, which field, which plugin,
    /// which route, or just "the settings."
    pub location: CheckLocation,
    /// A user-facing one-line message.
    pub message: String,
    /// Optional follow-up: what the user should change to fix it.
    pub hint: Option<String>,
}

/// Severity of a system-check finding.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    /// Block boot. `AppBuilder::build()` returns
    /// `BuildError::SystemCheckFailed`.
    Error,
    /// Log via `tracing::warn!`, continue booting.
    Warning,
}

/// Where in the framework a finding originates. The variants grow as
/// the registries do.
#[derive(Debug, Clone)]
pub enum CheckLocation {
    /// A field on a model. M5/M7 work.
    Field {
        plugin: &'static str,
        model: &'static str,
        field: &'static str,
    },
    /// A model. M5/M7 work.
    Model {
        plugin: &'static str,
        model: &'static str,
    },
    /// A plugin's own metadata. M7 work.
    Plugin { plugin: &'static str },
    /// A registered route. M7 work.
    Route { path: String },
    /// The settings as a whole.
    Settings,
}

/// Return the framework's built-in system checks (model, field, backend,
/// settings, and plugin hygiene checks).
pub fn framework_checks() -> Vec<SystemCheck> {
    vec![
        SystemCheck {
            id: "model.table.unique",
            run: Box::new(unique_model_tables),
        },
        SystemCheck {
            id: "model.soft_delete_cascade",
            run: Box::new(soft_delete_cascade_targets),
        },
        SystemCheck {
            id: "model.auto_user",
            run: Box::new(auto_user_columns_nullable),
        },
        SystemCheck {
            id: "model.materialized_view",
            run: Box::new(materialized_view_backend),
        },
        SystemCheck {
            id: "settings.required",
            run: Box::new(settings_required),
        },
        SystemCheck {
            id: "settings.allowed_hosts",
            run: Box::new(settings_allowed_hosts),
        },
        SystemCheck {
            id: "settings.allowed_hosts_wildcard",
            run: Box::new(settings_allowed_hosts_wildcard),
        },
        SystemCheck {
            id: "settings.sqlite_in_prod",
            run: Box::new(settings_sqlite_in_prod),
        },
        SystemCheck {
            id: "settings.postgres_sslmode",
            run: Box::new(settings_postgres_sslmode),
        },
        SystemCheck {
            id: "settings.host_validation",
            run: Box::new(settings_host_validation),
        },
        SystemCheck {
            id: "settings.log_level",
            run: Box::new(settings_log_level),
        },
        SystemCheck {
            id: "backend.url_scheme.matches_active_backend",
            run: Box::new(backend_url_scheme_matches_active_backend),
        },
        SystemCheck {
            id: "field.backend",
            run: Box::new(field_backend),
        },
        SystemCheck {
            id: "field.storage_backend",
            run: Box::new(field_storage_backend),
        },
        SystemCheck {
            id: "field.choices_default",
            run: Box::new(field_choices_default),
        },
        SystemCheck {
            id: "field.multichoice_values",
            run: Box::new(field_multichoice_values),
        },
        SystemCheck {
            id: "field.case_insensitive.sqlite_ascii",
            run: Box::new(field_case_insensitive_sqlite_ascii),
        },
        SystemCheck {
            id: "plugin.security_missing",
            run: Box::new(plugin_security_missing),
        },
    ]
}

/// Verify that `secret_key` is not the insecure dev default. Two
/// layers:
///
/// 1. **Hard error in `Environment::Prod`** — the original check.
///    Blocks boot when the operator self-identifies as production.
/// 2. **Warning when the bind address looks public** — defense in
///    depth for the operator who forgot to set
///    `UMBRAL_ENVIRONMENT=Prod`. If `bind_addr` isn't `127.0.0.1` or
///    `localhost`, the process is likely serving real network
///    traffic, and the insecure dev key is dangerous regardless of
///    the declared environment.
///
/// The boot-blocking error is intentionally reserved for explicit
/// production declarations — surprising people with a build failure
/// because they bound to `0.0.0.0` in a homelab test would be worse
/// than the warning. The warning is the visible nudge.
fn settings_required(ctx: &CheckContext<'_>) -> Vec<SystemCheckFinding> {
    let mut findings = Vec::new();
    let insecure = ctx.settings.secret_key == INSECURE_DEV_SECRET_KEY;
    if let Some(message) =
        prod_secret_key_error(&ctx.settings.environment, &ctx.settings.secret_key)
    {
        findings.push(SystemCheckFinding {
            check_id: "settings.required",
            severity: Severity::Error,
            location: CheckLocation::Settings,
            message,
            hint: Some("set a long, random UMBRAL_SECRET_KEY (>= 32 chars) in your production env, or change `secret_key` in umbral.toml.".to_string()),
        });
        return findings;
    }
    // The default for Environment is Dev, so an operator who never
    // sets UMBRAL_ENVIRONMENT slips past the strict check above. Add a
    // bind-address heuristic: if we're binding to something other than
    // loopback, treat it as likely-public and warn.
    if insecure && !is_loopback_bind(&ctx.settings.bind_addr) {
        findings.push(SystemCheckFinding {
            check_id: "settings.required",
            severity: Severity::Warning,
            location: CheckLocation::Settings,
            message: format!(
                "Settings.secret_key is the insecure dev default, but bind_addr `{}` doesn't look like loopback. Set UMBRAL_ENVIRONMENT=Prod if this is a production deployment so the boot-check fails loudly instead of just warning.",
                ctx.settings.bind_addr,
            ),
            hint: Some("set UMBRAL_SECRET_KEY, or restrict bind_addr to 127.0.0.1 for local dev.".to_string()),
        });
    }
    findings
}

/// Warn when the server binds a non-loopback address but Host-header
/// validation isn't enforced. `App::build` only mounts the
/// `allowed_hosts` guard under [`Environment::Prod`] (see
/// `app.rs`); a deployment that binds `0.0.0.0` while still flagged
/// `Dev` therefore accepts *any* `Host` header — the classic vector
/// for cache-poisoning and poisoned password-reset links.
///
/// The Prod path already enforces, so this only fires outside Prod,
/// and only on a non-loopback bind (a local `127.0.0.1` dev server is
/// not reachable with a forged Host from the network). It's a warning,
/// not a boot-blocking error, for the same reason the insecure-key
/// non-loopback case is: surprising a homelab test with a hard failure
/// would be worse than the nudge.
fn settings_host_validation(ctx: &CheckContext<'_>) -> Vec<SystemCheckFinding> {
    if !host_validation_unenforced(&ctx.settings.environment, &ctx.settings.bind_addr) {
        return Vec::new();
    }
    vec![SystemCheckFinding {
        check_id: "settings.host_validation",
        severity: Severity::Warning,
        location: CheckLocation::Settings,
        message: format!(
            "bind_addr `{}` is not loopback, but Host-header validation is only enforced in Environment::Prod. This deployment accepts any Host header (cache-poisoning / poisoned-reset-link risk).",
            ctx.settings.bind_addr,
        ),
        hint: Some(
            "set UMBRAL_ENVIRONMENT=Prod (enforces allowed_hosts), or bind 127.0.0.1 for local dev."
                .to_string(),
        ),
    }]
}

/// Pure predicate behind [`settings_host_validation`]: Host validation
/// is unenforced when we're *not* in Prod yet bound to a non-loopback
/// address. Split out so it's testable without constructing a full
/// [`CheckContext`] (which needs a live backend).
fn host_validation_unenforced(environment: &Environment, bind_addr: &str) -> bool {
    !matches!(environment, Environment::Prod) && !is_loopback_bind(bind_addr)
}

/// True when `bind_addr` parses as the loopback interface — i.e.
/// `127.0.0.1`, `::1`, or `localhost`. Anything else is treated as
/// likely public-facing for the secret_key defence-in-depth check.
fn is_loopback_bind(bind_addr: &str) -> bool {
    use std::net::{IpAddr, SocketAddr};
    // Prefer real address parsing so IPv6 classifies correctly. `rsplit(':')`
    // alone mangles a bare `::1` into host `::` (each colon is a candidate
    // separator), misclassifying loopback as public (audit_2 findings #16). A
    // full `SocketAddr` parse handles `[::1]:8000` / `127.0.0.1:8000`; a bare
    // `IpAddr` parse handles `::1` / `127.0.0.1` with no port.
    if let Ok(sa) = bind_addr.parse::<SocketAddr>() {
        return sa.ip().is_loopback();
    }
    if let Ok(ip) = bind_addr.parse::<IpAddr>() {
        return ip.is_loopback();
    }
    // Fall back to host-string inspection for `host:port` / `localhost` forms
    // that aren't parseable IPs.
    let host = bind_addr
        .rsplit_once(':')
        .map(|(host, _)| host)
        .unwrap_or(bind_addr)
        .trim_start_matches('[')
        .trim_end_matches(']');
    host == "127.0.0.1" || host == "::1" || host == "localhost" || host.is_empty()
}

/// Warn when `allowed_hosts` is still the dev default in
/// `Environment::Prod`. A real prod app almost never serves only
/// loopback; logging this gives the operator a nudge while letting the
/// build proceed.
fn settings_allowed_hosts(ctx: &CheckContext<'_>) -> Vec<SystemCheckFinding> {
    let mut findings = Vec::new();
    if matches!(ctx.settings.environment, Environment::Prod)
        && ctx.settings.allowed_hosts.len() == DEFAULT_ALLOWED_HOSTS.len()
        && ctx
            .settings
            .allowed_hosts
            .iter()
            .zip(DEFAULT_ALLOWED_HOSTS.iter())
            .all(|(a, b)| a == b)
    {
        findings.push(SystemCheckFinding {
            check_id: "settings.allowed_hosts",
            severity: Severity::Warning,
            location: CheckLocation::Settings,
            message: "Settings.allowed_hosts is still the dev default [\"localhost\", \"127.0.0.1\"] in Environment::Prod. A real production deployment almost certainly serves a public hostname.".to_string(),
            hint: Some("set UMBRAL_ALLOWED_HOSTS or `allowed_hosts` in umbral.toml to the hostnames this app actually serves.".to_string()),
        });
    }
    findings
}

/// Every registered model must claim a unique SQL table name (gaps7 #54 / CORE-25).
fn unique_model_tables(_ctx: &CheckContext<'_>) -> Vec<SystemCheckFinding> {
    let Some(models) = crate::migrate::registered_models_opt() else {
        return Vec::new();
    };
    let mut seen: std::collections::HashMap<&str, &str> = std::collections::HashMap::new();
    let mut out = Vec::new();
    for m in &models {
        if let Some(prev) = seen.insert(m.table.as_str(), m.name.as_str())
            && prev != m.name.as_str()
        {
            out.push(SystemCheckFinding {
                    check_id: "model.table.unique",
                    severity: Severity::Error,
                    location: CheckLocation::Settings,
                    message: format!(
                        "models `{prev}` and `{}` both claim table `{}` — registry lookups would collide",
                        m.name, m.table
                    ),
                    hint: Some(format!(
                        "give `{}` a distinct `#[umbral(table = \"...\")]` name",
                        m.name
                    )),
                });
        }
    }
    out
}

/// An `auto_user` / `auto_user_add` column must be nullable (gaps3 #55).
///
/// Not every write has a user. A background job, a CLI command, a migration and
/// an anonymous request all genuinely have no caller, and the framework stamps
/// NULL rather than inventing an author. If the column is NOT NULL, that write
/// dies on a constraint violation at runtime — so say it at boot instead.
fn auto_user_columns_nullable(_ctx: &CheckContext<'_>) -> Vec<SystemCheckFinding> {
    let Some(models) = crate::migrate::registered_models_opt() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for m in &models {
        for col in &m.fields {
            if (col.auto_user || col.auto_user_add) && !col.nullable {
                out.push(SystemCheckFinding {
                    check_id: "model.auto_user",
                    severity: Severity::Error,
                    location: CheckLocation::Settings,
                    message: format!(
                        "`{}.{}` is `#[umbral(auto_user)]` but NOT NULL. Writes without an \
                         authenticated caller — a background task, a CLI command, a data \
                         migration, an anonymous request — have no user to stamp, so the \
                         framework writes NULL there rather than inventing an author. Against a \
                         NOT NULL column that write fails at runtime.",
                        m.table, col.name,
                    ),
                    hint: Some(format!(
                        "make it nullable: `{}: Option<ForeignKey<AuthUser>>`.",
                        col.name
                    )),
                });
            }
        }
    }
    out
}

/// A `soft_delete` parent must not have an `on_delete = "cascade"` child that
/// cannot itself be soft-deleted (gaps3 #53).
///
/// `on_delete = "cascade"` promises *"when the parent goes, the child goes"*. If
/// the parent's going is a soft delete (an `UPDATE`), the database never
/// cascades — and if the child has no `deleted_at`, the cascade cannot follow
/// either. We refuse to hard-delete the child (that would make a reversible
/// operation irreversible, which is the one thing soft delete promises it is
/// not), so the child would be silently left behind pointing at a deleted
/// parent. An error at boot beats orphans in production.
fn soft_delete_cascade_targets(_ctx: &CheckContext<'_>) -> Vec<SystemCheckFinding> {
    crate::orm::soft_delete_cascade::check_cascade_targets()
        .into_iter()
        .map(|message| SystemCheckFinding {
            check_id: "model.soft_delete_cascade",
            severity: Severity::Error,
            location: CheckLocation::Settings,
            message,
            hint: Some(
                "mark the child `#[umbral(soft_delete)]` so the cascade can follow it, or change \
                 the FK to `on_delete = \"set_null\"` / `\"restrict\"` if the child is meant to \
                 outlive its parent."
                    .to_string(),
            ),
        })
        .collect()
}

/// Warn when `allowed_hosts` contains the `"*"` wildcard in
/// `Environment::Prod` (audit_2 core-app-config #13). A wildcard makes the
/// Prod-only Host-header guard accept *any* Host, silently defeating the very
/// control it enforces — the cache-poisoning / poisoned-reset-link vector the
/// guard exists to close. It's a Warning (some apps front the app with a proxy
/// that already pins Host), but an explicit, deliberate downgrade should be
/// visible in the boot log.
fn settings_allowed_hosts_wildcard(ctx: &CheckContext<'_>) -> Vec<SystemCheckFinding> {
    if !allowed_hosts_has_wildcard(&ctx.settings.environment, &ctx.settings.allowed_hosts) {
        return Vec::new();
    }
    vec![SystemCheckFinding {
        check_id: "settings.allowed_hosts_wildcard",
        severity: Severity::Warning,
        location: CheckLocation::Settings,
        message: "Settings.allowed_hosts contains the \"*\" wildcard in Environment::Prod — the \
             Host-header guard accepts ANY Host, defeating host validation (cache-poisoning / \
             poisoned-reset-link risk)."
            .to_string(),
        hint: Some(
            "list the exact hostnames this app serves in UMBRAL_ALLOWED_HOSTS instead of \"*\"."
                .to_string(),
        ),
    }]
}

/// Pure predicate behind [`settings_allowed_hosts_wildcard`]: a `"*"` entry
/// while in Prod. Split out so it's testable without a live backend.
fn allowed_hosts_has_wildcard(environment: &Environment, allowed_hosts: &[String]) -> bool {
    matches!(environment, Environment::Prod) && allowed_hosts.iter().any(|h| h.trim() == "*")
}

/// Warn when the app runs on SQLite in `Environment::Prod` (audit_2
/// core-app-config #13). SQLite is the framework's test/local-dev backend
/// (Postgres-first per the design principles); a production deployment on
/// SQLite gets a single-writer lock, no network concurrency, and no
/// replica/pooling story. It's a Warning, not an error — small single-node
/// apps legitimately ship on SQLite — but it should be a conscious choice, not
/// a forgotten `sqlite::memory:` default.
fn settings_sqlite_in_prod(ctx: &CheckContext<'_>) -> Vec<SystemCheckFinding> {
    if !is_sqlite_in_prod(&ctx.settings.environment, &ctx.settings.database_url) {
        return Vec::new();
    }
    vec![SystemCheckFinding {
        check_id: "settings.sqlite_in_prod",
        severity: Severity::Warning,
        location: CheckLocation::Settings,
        message: format!(
            "database_url `{}` is SQLite in Environment::Prod. SQLite is the dev/test backend \
             (single writer, no network concurrency); production traffic wants Postgres.",
            redact_url_userinfo(&ctx.settings.database_url),
        ),
        hint: Some(
            "set UMBRAL_DATABASE_URL to a `postgres://...` URL for production, or keep SQLite \
             deliberately for a small single-node deployment."
                .to_string(),
        ),
    }]
}

/// Pure predicate behind [`settings_sqlite_in_prod`]: a `sqlite`-scheme URL
/// (including the `sqlite::memory:` default) while in Prod. Split out so it's
/// testable without a live backend.
fn is_sqlite_in_prod(environment: &Environment, database_url: &str) -> bool {
    matches!(environment, Environment::Prod)
        && database_url
            .split_once(':')
            .map(|(scheme, _)| scheme.eq_ignore_ascii_case("sqlite"))
            .unwrap_or(false)
}

/// Warn in `Environment::Prod` when a Postgres `database_url` points at a
/// non-loopback host with a weak `sslmode` (`disable`, `prefer`, or `allow`)
/// (gaps9 #23). `prefer` (sqlx's default) and `allow` permit plaintext fallback;
/// `disable` skips TLS outright.
fn settings_postgres_sslmode(ctx: &CheckContext<'_>) -> Vec<SystemCheckFinding> {
    let Some(message) = pg_ssl_mode_warning(&ctx.settings.environment, &ctx.settings.database_url)
    else {
        return Vec::new();
    };
    vec![SystemCheckFinding {
        check_id: "settings.postgres_sslmode",
        severity: Severity::Warning,
        location: CheckLocation::Settings,
        message,
        hint: Some(
            "add `?sslmode=require` (or `verify-ca` / `verify-full`) to UMBRAL_DATABASE_URL for \
             non-loopback production Postgres connections."
                .to_string(),
        ),
    }]
}

/// Pure predicate behind [`settings_postgres_sslmode`]. Split out so it's
/// testable without a live backend.
fn pg_ssl_mode_warning(environment: &Environment, database_url: &str) -> Option<String> {
    use std::str::FromStr;

    if !matches!(environment, Environment::Prod) {
        return None;
    }
    let scheme = database_url.split_once(':')?.0;
    if !matches!(
        scheme.to_ascii_lowercase().as_str(),
        "postgres" | "postgresql"
    ) {
        return None;
    }
    let opts = sqlx::postgres::PgConnectOptions::from_str(database_url).ok()?;
    let host = opts.get_host();
    if host.starts_with('/') || is_loopback_bind(host) {
        return None;
    }
    let mode = opts.get_ssl_mode();
    if matches!(
        mode,
        sqlx::postgres::PgSslMode::Disable
            | sqlx::postgres::PgSslMode::Prefer
            | sqlx::postgres::PgSslMode::Allow
    ) {
        return Some(format!(
            "database_url `{}` connects to non-loopback Postgres host `{host}` with \
             sslmode={mode:?} in Environment::Prod. Connections may use plaintext or fall back \
             from TLS.",
            redact_url_userinfo(database_url),
        ));
    }
    None
}

/// Warn when `log_level` is `debug` or `trace` in `Environment::Prod`.
/// Verbose logging in production leaks internals into stdout and
/// usually means a debug session was left on by accident.
fn settings_log_level(ctx: &CheckContext<'_>) -> Vec<SystemCheckFinding> {
    let mut findings = Vec::new();
    let level = ctx.settings.log_level.to_ascii_lowercase();
    if matches!(ctx.settings.environment, Environment::Prod)
        && (level == "debug" || level == "trace")
    {
        findings.push(SystemCheckFinding {
            check_id: "settings.log_level",
            severity: Severity::Warning,
            location: CheckLocation::Settings,
            message: format!(
                "Settings.log_level is \"{}\" in Environment::Prod. Verbose logging in production leaks internals and adds noise.",
                ctx.settings.log_level
            ),
            hint: Some("set UMBRAL_LOG_LEVEL to \"info\", \"warn\", or \"error\" for production deployments.".to_string()),
        });
    }
    findings
}

/// Defensive invariant: the URL scheme in `database_url` should match
/// the active backend's `name()`. Phase 2 picks the backend from the
/// URL, so the two agree by construction today; this check exists so a
/// future codepath that sets the backend manually can't silently drift.
fn backend_url_scheme_matches_active_backend(ctx: &CheckContext<'_>) -> Vec<SystemCheckFinding> {
    let mut findings = Vec::new();
    let scheme = ctx
        .settings
        .database_url
        .split_once(':')
        .map(|(s, _)| s)
        .unwrap_or("");
    let expected_backend = match scheme {
        "postgres" | "postgresql" => Some("postgres"),
        "sqlite" => Some("sqlite"),
        _ => None,
    };
    if let Some(expected) = expected_backend {
        let active = ctx.backend.name();
        if expected != active {
            findings.push(SystemCheckFinding {
                check_id: "backend.url_scheme.matches_active_backend",
                severity: Severity::Error,
                location: CheckLocation::Settings,
                message: format!(
                    "Settings.database_url scheme \"{scheme}\" implies backend \"{expected}\", but the active backend is \"{active}\"."
                ),
                hint: Some("the URL and the active backend must agree; fix `database_url` in umbral.toml or whichever codepath overrode the backend.".to_string()),
            });
        }
    }
    findings
}

/// Walk every registered model and fail at boot when a field's type
/// is incompatible with the active backend.
///
/// Phase 4.1 ships exactly one gated type: `SqlType::Array(_)`, which
/// only works on Postgres. The check matches on the `Column::ty`
/// stored in the migrate registry directly, rather than walking back
/// to `Model::FIELDS` for the `supported_backends` slice (the latter
/// isn't carried on `migrate::Column`). When the next Postgres-only
/// `SqlType` variant lands (HStore, FullTextSearch, etc.), it gets
/// added to the `is_postgres_only` match below.
///
/// **Error**, not Warning: a field rendered against the wrong backend
/// produces incorrect DDL or a runtime panic deep inside `bind_value`.
/// Boot-time failure with a clear message is the right behaviour.
fn field_backend(ctx: &CheckContext<'_>) -> Vec<SystemCheckFinding> {
    let mut findings = Vec::new();
    let active = ctx.backend.name();
    if active == "postgres" {
        // No Postgres-only type is rejected on Postgres; the SQLite
        // side does the rejecting. Early return keeps the registry
        // walk out of the hot path on Postgres boots.
        return findings;
    }
    // Low-level tests that drive `run_all` without booting an App
    // never publish the model registry; the check would panic on
    // `registered_plugins()`. Skip silently — there are no models to
    // walk anyway.
    if !crate::migrate::is_initialised() {
        return findings;
    }

    for plugin in crate::migrate::registered_plugins() {
        for model in crate::migrate::models_for_plugin(&plugin) {
            for field in &model.fields {
                // IMP-5: per-field backend gate via
                // `#[umbral(backend = "postgres")]`. When the slice
                // is non-empty and the active backend isn't listed,
                // reject at boot with a clear message. The
                // hardcoded `is_postgres_only` branch below remains
                // for types the framework knows about; the
                // declared-list path covers user-facing attribute
                // shape.
                if !field.supported_backends.is_empty()
                    && !field.supported_backends.iter().any(|b| b == active)
                {
                    findings.push(SystemCheckFinding {
                        check_id: "field.backend",
                        severity: Severity::Error,
                        location: CheckLocation::Settings,
                        message: format!(
                            "Field `{plugin}::{}::{}` declares `#[umbral(backend = ...)]` \
                             as {:?}, but the active backend is `{active}`.",
                            model.name, field.name, field.supported_backends,
                        ),
                        hint: Some(format!(
                            "switch UMBRAL_DATABASE_URL to a backend matching one of \
                             {:?}, or drop the `backend` attribute and pick a portable \
                             field type.",
                            field.supported_backends,
                        )),
                    });
                    continue;
                }
                if is_postgres_only(field.ty) {
                    findings.push(SystemCheckFinding {
                        check_id: "field.backend",
                        severity: Severity::Error,
                        location: CheckLocation::Settings,
                        message: format!(
                            "Field `{plugin}::{}::{}` has type {:?} which is Postgres-only, but the active backend is `{active}`.",
                            model.name, field.name, field.ty,
                        ),
                        hint: Some(
                            "switch UMBRAL_DATABASE_URL to a `postgres://...` URL, \
                             or change the field to a portable type — \
                             `serde_json::Value` (SqlType::Json) is the closest \
                             portable analogue to an array."
                                .to_string(),
                        ),
                    });
                }
            }
        }
    }
    findings
}

/// features #73 — fail at boot when a `#[umbral(materialized_view = "...")]` model
/// is running against a backend that has no materialized views (i.e. SQLite).
///
/// **Error**, not Warning, and specifically NOT "render it as a plain view on
/// SQLite". A plain view recomputes its SELECT on every read; a materialized one
/// computes once and serves stored rows. Silently swapping them gives you a
/// dev/test backend whose results are always correct and whose *performance
/// contract is the opposite* of production's — which is precisely the bug you
/// reached for a materialized view to avoid, now invisible until it is under load.
/// The design principles call this out by name: never let the SQLite branch quietly
/// diverge.
fn materialized_view_backend(ctx: &CheckContext<'_>) -> Vec<SystemCheckFinding> {
    let mut findings = Vec::new();
    if ctx.backend.name() == "postgres" {
        return findings;
    }
    if !crate::migrate::is_initialised() {
        return findings;
    }
    let active = ctx.backend.name();
    for plugin in crate::migrate::registered_plugins() {
        for model in crate::migrate::models_for_plugin(&plugin) {
            if !model.materialized {
                continue;
            }
            findings.push(SystemCheckFinding {
                check_id: "model.materialized_view",
                severity: Severity::Error,
                location: CheckLocation::Settings,
                message: format!(
                    "Model `{plugin}::{}` declares `#[umbral(materialized_view = ...)]`, \
                     but the active backend is `{active}`, which has no materialized views.",
                    model.name,
                ),
                hint: Some(
                    "switch UMBRAL_DATABASE_URL to a `postgres://...` URL, or change the \
                     attribute to `#[umbral(view = ...)]` — a plain view is portable. Note \
                     that a plain view recomputes on every read, which is the cost a \
                     materialized view exists to avoid: make that trade deliberately, do \
                     not let the backend make it for you."
                        .to_string(),
                ),
            });
        }
    }
    findings
}

/// Fail at boot when a model declares a `FileField` / `ImageField`
/// (detected by the column's `widget` being `"file"` or `"image"`) but
/// no registered plugin provides a [`Storage`](crate::storage::Storage)
/// backend.
///
/// **Why the capability flag, not the ambient `storage_opt()`:** a
/// `Storage` backend is registered in `Plugin::on_ready`, which runs
/// *after* the system-check phase (see `App::build`'s phase ordering).
/// So at check time `crate::storage::storage_opt()` is still `None` even
/// when `StoragePlugin` is wired and *will* register a backend a moment
/// later. Checking the ambient here would false-positive on every app
/// that uses media. Instead we read `ctx.provides_storage`, which
/// `App::build` computes from the sorted plugin list's
/// `Plugin::provides_storage()` flags — the *declared capability*, which
/// is knowable at check time.
///
/// **Error**, not Warning: a file/image field with no backend means
/// `FileField::url` silently falls back to the raw key, producing broken
/// `<img src>` / download links in production. Failing the build with a
/// clear fix is the right behaviour.
fn field_storage_backend(ctx: &CheckContext<'_>) -> Vec<SystemCheckFinding> {
    let mut findings = Vec::new();
    // A backend is (or will be) registered — nothing to check.
    if ctx.provides_storage {
        return findings;
    }
    // Low-level tests that drive `run_all` without booting an App never
    // publish the model registry; skip silently (there are no models to
    // walk anyway, same guard as `field_backend`).
    if !crate::migrate::is_initialised() {
        return findings;
    }
    for plugin in crate::migrate::registered_plugins() {
        for model in crate::migrate::models_for_plugin(&plugin) {
            for field in &model.fields {
                let is_file_field = matches!(field.widget.as_deref(), Some("file") | Some("image"));
                if !is_file_field {
                    continue;
                }
                // Leak the owned strings into the finding's
                // &'static-typed location. The walk runs once at boot, so
                // the small leak is acceptable and matches the
                // location-string contract (Field carries &'static str).
                findings.push(SystemCheckFinding {
                    check_id: "field.storage_backend",
                    severity: Severity::Error,
                    location: CheckLocation::Field {
                        plugin: Box::leak(plugin.clone().into_boxed_str()),
                        model: Box::leak(model.name.clone().into_boxed_str()),
                        field: Box::leak(field.name.clone().into_boxed_str()),
                    },
                    message: format!(
                        "Model `{plugin}::{}` field `{}` declares a file/image field, \
                         but no Storage backend is registered.",
                        model.name, field.name,
                    ),
                    hint: Some(
                        "add `StoragePlugin` to your app (it registers a filesystem Storage \
                         backend), or call `umbral::storage::set_storage(...)` before \
                         `App::build()` to wire a custom backend."
                            .to_string(),
                    ),
                });
            }
        }
    }
    findings
}

/// Walk every registered model and fail at boot when a `choices`
/// column's declared default isn't one of the column's choices.
///
/// **Why this exists (gaps2 #32):** a choices field's default lands
/// verbatim in DDL (`migrate.rs`'s `def.default(col.default.clone())`),
/// so writing `#[umbral(default = "PostStatus::Draft")]` — the Rust enum
/// *path* instead of the stored DB literal `"draft"` — ships a broken
/// schema. Postgres rejects the row at insert via the `CHECK (col IN
/// (...))` constraint; SQLite stores the undecodable text and errors on
/// the next `SELECT` when the `ChoiceField` decoder can't map it back.
/// Per the "backend mismatches caught at boot" principle, this surfaces
/// the mistake at build time with a clear message instead of in prod.
///
/// The check works off `Column.choices`, which already holds the DB
/// values (`FieldSpec::choices`), so `choices` *is* the allowed set —
/// no need to reach for `ChoiceField::VALUES`. When the bad default
/// contains `::` (the tell-tale of a pasted Rust enum path), we lower
/// the part after the last `::` and, if that matches a real choice,
/// emit a did-you-mean for the stored literal.
///
/// **Error**, not Warning: the DDL is wrong and the table is unusable.
/// gaps3 #35 — warn when `#[umbral(case_insensitive)]` is used on SQLite.
///
/// SQLite's `COLLATE NOCASE` folds only ASCII `A–Z`, so a case-insensitive
/// UNIQUE / lookup won't treat, say, `Å` and `å` (or Turkish `İ`/`i`) as equal.
/// Postgres `citext` folds per the database collation, so the check is a no-op
/// there. A warning (not an error): the column still works for the ASCII names
/// that are the overwhelming case; the developer just needs to know the limit.
fn field_case_insensitive_sqlite_ascii(ctx: &CheckContext<'_>) -> Vec<SystemCheckFinding> {
    let mut findings = Vec::new();
    if ctx.backend.name() != "sqlite" {
        return findings;
    }
    if !crate::migrate::is_initialised() {
        return findings;
    }
    for plugin in crate::migrate::registered_plugins() {
        for model in crate::migrate::models_for_plugin(&plugin) {
            for field in &model.fields {
                if !field.case_insensitive {
                    continue;
                }
                findings.push(SystemCheckFinding {
                    check_id: "field.case_insensitive.sqlite_ascii",
                    severity: Severity::Warning,
                    location: CheckLocation::Settings,
                    message: format!(
                        "Field `{plugin}::{}::{}` is `#[umbral(case_insensitive)]`, but the active \
                         backend is SQLite, whose `COLLATE NOCASE` folds ASCII A–Z only — \
                         non-ASCII letters are compared case-sensitively.",
                        model.name, field.name,
                    ),
                    hint: Some(
                        "Fine for ASCII usernames/emails/slugs. If you need Unicode-correct \
                         case-folding, use Postgres (citext folds per the DB collation), or \
                         normalize with `#[umbral(lowercase)]` (Rust's to_lowercase is \
                         Unicode-aware) when preserving the original casing isn't required."
                            .to_string(),
                    ),
                });
            }
        }
    }
    findings
}

/// Reject `is_multichoice` choice values containing commas or surrounding
/// whitespace (gaps7 #96): CSV storage has no escaping, so such values cannot
/// round-trip.
fn field_multichoice_values(_ctx: &CheckContext<'_>) -> Vec<SystemCheckFinding> {
    let mut findings = Vec::new();
    if !crate::migrate::is_initialised() {
        return findings;
    }
    for plugin in crate::migrate::registered_plugins() {
        for model in crate::migrate::models_for_plugin(&plugin) {
            for field in &model.fields {
                if !field.is_multichoice {
                    continue;
                }
                for choice in &field.choices {
                    if choice.contains(',') || choice.trim() != choice {
                        findings.push(SystemCheckFinding {
                            check_id: "field.multichoice_values",
                            severity: Severity::Error,
                            location: CheckLocation::Field {
                                plugin: Box::leak(plugin.clone().into_boxed_str()),
                                model: Box::leak(model.name.clone().into_boxed_str()),
                                field: Box::leak(field.name.clone().into_boxed_str()),
                            },
                            message: format!(
                                "MultiChoice field `{}.{}` contains choice value `{choice:?}` \
                                 with a comma or leading/trailing whitespace — CSV storage has \
                                 no escaping and cannot round-trip it.",
                                model.name, field.name,
                            ),
                            hint: Some(
                                "remove commas and surrounding whitespace from the stored choice value."
                                    .to_string(),
                            ),
                        });
                    }
                }
            }
        }
    }
    findings
}

fn field_choices_default(_ctx: &CheckContext<'_>) -> Vec<SystemCheckFinding> {
    let mut findings = Vec::new();
    // Low-level tests that drive `run_all` without booting an App never
    // publish the model registry; skip silently (same guard as the
    // other model-walking checks).
    if !crate::migrate::is_initialised() {
        return findings;
    }
    for plugin in crate::migrate::registered_plugins() {
        for model in crate::migrate::models_for_plugin(&plugin) {
            for field in &model.fields {
                // Only choices columns with an explicit default can be
                // wrong this way: a non-choices column has no allowed
                // set to violate, and an empty default emits no DDL
                // `DEFAULT` at all.
                if field.choices.is_empty()
                    || field.default.is_empty()
                    || field.choices.contains(&field.default)
                {
                    continue;
                }
                let hint = if field.default.contains("::") {
                    // `Foo::Bar` → `bar`; choices are typically declared
                    // with `rename_all = "lowercase"`, so lower the tail
                    // before checking for a match.
                    let suggested = field
                        .default
                        .rsplit("::")
                        .next()
                        .unwrap_or(&field.default)
                        .to_lowercase();
                    if field.choices.contains(&suggested) {
                        format!(
                            "Did you mean the DB literal `{suggested}`? Choices defaults are \
                             the stored value (e.g. `\"draft\"`), not the Rust enum path \
                             (`\"PostStatus::Draft\"`)."
                        )
                    } else {
                        format!(
                            "Set the default to one of the stored values: [{}].",
                            field.choices.join(", "),
                        )
                    }
                } else {
                    format!(
                        "Set the default to one of the stored values: [{}].",
                        field.choices.join(", "),
                    )
                };
                // Leak the owned strings into the finding's
                // &'static-typed location — the walk runs once at boot,
                // matching the storage check's pattern.
                findings.push(SystemCheckFinding {
                    check_id: "field.choices_default",
                    severity: Severity::Error,
                    location: CheckLocation::Field {
                        plugin: Box::leak(plugin.clone().into_boxed_str()),
                        model: Box::leak(model.name.clone().into_boxed_str()),
                        field: Box::leak(field.name.clone().into_boxed_str()),
                    },
                    message: format!(
                        "Model `{plugin}::{}` field `{}` has default `{}` which is not one \
                         of its choices: [{}].",
                        model.name,
                        field.name,
                        field.default,
                        field.choices.join(", "),
                    ),
                    hint: Some(hint),
                });
            }
        }
    }
    findings
}

/// Warn when `AuthPlugin` or `SessionsPlugin` is registered but
/// `SecurityPlugin` is NOT.
///
/// An app that handles authenticated or session traffic with no
/// `SecurityPlugin` has **no CSRF protection and no hardening headers**
/// (CSP, Strict-Transport-Security, X-Frame-Options, etc.) — an
/// easy-to-miss footgun. The check is a **Warning** (boot continues)
/// because some apps legitimately handle CSRF through other means (a
/// reverse-proxy header, a separate middleware, or a custom plugin).
///
/// Gaps2 #25 (scaffold-independent half): the scaffold half that auto-
/// mounts `SecurityPlugin` in `umbral startproject` is deferred until the
/// #8 scaffold lands.
fn plugin_security_missing(ctx: &CheckContext<'_>) -> Vec<SystemCheckFinding> {
    let names = ctx.registered_plugin_names;
    let has_auth = names.contains(&"auth");
    let has_sessions = names.contains(&"sessions");
    if !(has_auth || has_sessions) {
        // Neither auth nor sessions — nothing to warn about.
        return Vec::new();
    }
    if names.contains(&"security") {
        // SecurityPlugin is present — all good.
        return Vec::new();
    }
    let who = match (has_auth, has_sessions) {
        (true, true) => "AuthPlugin and SessionsPlugin are",
        (true, false) => "AuthPlugin is",
        (false, true) => "SessionsPlugin is",
        (false, false) => unreachable!(),
    };
    vec![SystemCheckFinding {
        check_id: "plugin.security_missing",
        severity: Severity::Warning,
        location: CheckLocation::Settings,
        message: format!(
            "{who} mounted without SecurityPlugin — requests have no CSRF \
             protection or security headers (CSP, HSTS, X-Frame-Options, …). \
             Add `.plugin(SecurityPlugin::new())` to your App builder, or \
             handle CSRF / headers through another mechanism.",
        ),
        hint: Some(
            "add `.plugin(umbral_security::SecurityPlugin::new())` to your \
             `App::builder()` call."
                .to_string(),
        ),
    }]
}

/// True for `SqlType` variants that only work on Postgres. Phase 4.1
/// added `Array(_)`; Phase 4.4 adds `Inet`, `Cidr`, `MacAddr`. Future
/// Postgres-only types (HStore, FullTextSearch) get added to this
/// match.
pub(crate) fn is_postgres_only(ty: crate::orm::SqlType) -> bool {
    use crate::orm::SqlType;
    matches!(
        ty,
        SqlType::Array(_)
            | SqlType::Inet
            | SqlType::Cidr
            | SqlType::MacAddr
            // gaps2 #70: text-backed Postgres types (XML / LTREE /
            // BIT VARYING) have no SQLite equivalent; the boot check
            // rejects them on SQLite the same way as the network types.
            | SqlType::Xml
            | SqlType::Ltree
            | SqlType::Bit
            | SqlType::FullText
            // BUG-10: sqlx's `rust_decimal` Encode/Decode is
            // Postgres-only. SQLite has no native NUMERIC type;
            // any model with a Decimal column fails the boot
            // check the same way Array does.
            | SqlType::Decimal
            | SqlType::DecimalN(_)
            // BigDecimal is Postgres-only for the same reason — no
            // arbitrary-precision numeric codec on SQLite.
            | SqlType::BigDecimal
            // PostGIS spatial types — SQLite has no geometry/geography.
            | SqlType::Geometry(_)
            | SqlType::Geography(_)
    )
}

/// Run every check in `checks` against `ctx`, accumulate findings, and
/// partition into errors vs warnings. Used by `AppBuilder::build()`
/// phase 4 and by tests.
///
/// Returns the full findings list; callers decide what to do with the
/// Error-severity entries (the builder turns them into
/// `BuildError::SystemCheckFailed`).
pub fn run_all(ctx: &CheckContext<'_>, checks: &[SystemCheck]) -> Vec<SystemCheckFinding> {
    let mut findings = Vec::new();
    for check in checks {
        findings.extend((check.run)(ctx));
    }
    findings
}

#[cfg(test)]
mod tests {
    use super::{
        allowed_hosts_has_wildcard, host_validation_unenforced, is_loopback_bind,
        is_sqlite_in_prod, prod_secret_key_error,
    };
    use crate::settings::Environment;

    #[test]
    fn prod_rejects_weak_and_default_secret_keys() {
        // The insecure dev default is rejected in Prod (existing behaviour).
        assert!(
            prod_secret_key_error(&Environment::Prod, "umbral-insecure-dev-key-change-me")
                .is_some()
        );
        // A short non-default key is ALSO rejected in Prod (audit_2 H15).
        assert!(
            prod_secret_key_error(&Environment::Prod, "x").is_some(),
            "a trivially short secret_key must be rejected in Prod"
        );
        // A long random key passes.
        assert!(
            prod_secret_key_error(&Environment::Prod, "0123456789abcdef0123456789abcdef0123")
                .is_none()
        );
        // Outside Prod, nothing is enforced here (dev convenience).
        assert!(prod_secret_key_error(&Environment::Dev, "x").is_none());
    }

    #[test]
    fn loopback_binds_are_recognised() {
        assert!(is_loopback_bind("127.0.0.1:8000"));
        assert!(is_loopback_bind("localhost:3000"));
        assert!(is_loopback_bind("[::1]:8080"));
        assert!(is_loopback_bind(":8000")); // host omitted → local
        // audit_2 findings #16: a bare unbracketed IPv6 loopback used to be
        // mangled by `rsplit(':')` into host `::` and misread as public.
        assert!(is_loopback_bind("::1"));
        assert!(is_loopback_bind("127.0.0.1"));
        assert!(!is_loopback_bind("0.0.0.0:8000"));
        assert!(!is_loopback_bind("192.168.1.10:8000"));
        assert!(!is_loopback_bind("[2001:db8::1]:8000"));
    }

    #[test]
    fn host_validation_warns_only_off_prod_and_non_loopback() {
        // Non-loopback + not Prod → unenforced (warn).
        assert!(host_validation_unenforced(
            &Environment::Dev,
            "0.0.0.0:8000"
        ));
        // Prod enforces regardless of bind.
        assert!(!host_validation_unenforced(
            &Environment::Prod,
            "0.0.0.0:8000"
        ));
        // Loopback bind is not network-reachable with a forged Host.
        assert!(!host_validation_unenforced(
            &Environment::Dev,
            "127.0.0.1:8000"
        ));
    }

    #[test]
    fn wildcard_allowed_hosts_flagged_only_in_prod() {
        let with_star = vec!["example.com".to_string(), "*".to_string()];
        let no_star = vec!["example.com".to_string()];
        // Prod + "*" → flagged.
        assert!(allowed_hosts_has_wildcard(&Environment::Prod, &with_star));
        // A padded wildcard still trips it.
        assert!(allowed_hosts_has_wildcard(
            &Environment::Prod,
            &[" * ".to_string()]
        ));
        // No wildcard → clean.
        assert!(!allowed_hosts_has_wildcard(&Environment::Prod, &no_star));
        // Outside Prod the guard isn't enforced anyway → no warning.
        assert!(!allowed_hosts_has_wildcard(&Environment::Dev, &with_star));
    }

    #[test]
    fn sqlite_in_prod_flagged() {
        assert!(is_sqlite_in_prod(&Environment::Prod, "sqlite::memory:"));
        assert!(is_sqlite_in_prod(&Environment::Prod, "sqlite://app.db"));
        // Postgres in Prod is the happy path.
        assert!(!is_sqlite_in_prod(
            &Environment::Prod,
            "postgres://host/app"
        ));
        // SQLite outside Prod is expected (tests / local dev).
        assert!(!is_sqlite_in_prod(&Environment::Dev, "sqlite::memory:"));
    }

    /// gaps7 #116: pin `check::is_postgres_only` in exact agreement with
    /// `SqliteBackend::map_type`'s panic arms across EVERY `SqlType` variant.
    #[test]
    fn is_postgres_only_agrees_with_sqlite_backend_map_type() {
        use super::is_postgres_only;
        use crate::backend::{DatabaseBackend, SqliteBackend};
        use crate::orm::{ArrayElement, DecimalSpec, GeometryKind, GeometrySpec, SqlType};

        let samples: &[SqlType] = &[
            SqlType::ForeignKey,
            SqlType::SmallInt,
            SqlType::Integer,
            SqlType::BigInt,
            SqlType::Real,
            SqlType::Double,
            SqlType::Boolean,
            SqlType::Text,
            SqlType::Date,
            SqlType::Time,
            SqlType::Timestamptz,
            SqlType::Timestamp,
            SqlType::Uuid,
            SqlType::Json,
            SqlType::Array(ArrayElement::Text),
            SqlType::Inet,
            SqlType::Cidr,
            SqlType::MacAddr,
            SqlType::Xml,
            SqlType::Ltree,
            SqlType::Bit,
            SqlType::FullText,
            SqlType::Bytes,
            SqlType::Decimal,
            SqlType::BigDecimal,
            SqlType::DecimalN(DecimalSpec {
                precision: 10,
                scale: 2,
            }),
            SqlType::Geometry(GeometrySpec {
                kind: GeometryKind::Point,
                srid: 4326,
            }),
            SqlType::Geography(GeometrySpec {
                kind: GeometryKind::Point,
                srid: 4326,
            }),
        ];

        for &ty in samples {
            // Exhaustive match forces compile failure if a new SqlType variant
            // is ever added without updating `samples`.
            match ty {
                SqlType::ForeignKey
                | SqlType::SmallInt
                | SqlType::Integer
                | SqlType::BigInt
                | SqlType::Real
                | SqlType::Double
                | SqlType::Boolean
                | SqlType::Text
                | SqlType::Date
                | SqlType::Time
                | SqlType::Timestamptz
                | SqlType::Timestamp
                | SqlType::Uuid
                | SqlType::Json
                | SqlType::Array(_)
                | SqlType::Inet
                | SqlType::Cidr
                | SqlType::MacAddr
                | SqlType::Xml
                | SqlType::Ltree
                | SqlType::Bit
                | SqlType::FullText
                | SqlType::Bytes
                | SqlType::Decimal
                | SqlType::BigDecimal
                | SqlType::DecimalN(_)
                | SqlType::Geometry(_)
                | SqlType::Geography(_) => {}
            }
            let sqlite_panics = std::panic::catch_unwind(|| SqliteBackend.map_type(ty)).is_err();
            assert_eq!(
                is_postgres_only(ty),
                sqlite_panics,
                "is_postgres_only({ty:?}) disagrees with SqliteBackend::map_type panic behavior"
            );
        }
    }
}
