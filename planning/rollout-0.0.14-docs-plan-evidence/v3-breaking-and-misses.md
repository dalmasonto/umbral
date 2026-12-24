# v3 audit: what changelog/0.0.14-rc.md MISSES (umbral-v0.0.13..HEAD, read-only, evidence = short-hash + file:line at HEAD 37fffbe9)

Structural miss first: the rc notes have no "Removed", "Deprecated" or "Upgrade notes" section (0.0.13.md has "## Removed"; the root CHANGELOG.md header promises patch bumps call breakage out under Changed/Deprecated/Removed). No commit in the range is marked `!`/BREAKING. No built-in plugin ships migrations (no `plugins/*/migrations`); every schema change below lands in the USER APP's `migrations/<plugin>/` via `makemigrations` (see examples/shop/migrations/{auth,tasks,...}).

## FALSE POSITIVES in the signature-churn grep (do NOT list as breaking)
- `umbral::db::transaction<F,T,E>`: signature identical; body moved into private `run_in_tx` (db.rs, bc6d08be-era refactor). Not breaking.
- `umbral_testing::boot`: unchanged signature; it now wraps new `boot_app` (returns `&'static App`), plus `booted()`, `booted_router()` (testing/src/lib.rs ~560-620). Additive.
- `pub use token::{..}` (auth), `pub use store::{..}` (sessions), `pub use schema::{AccessFn, Exposed}` (graphql), `codegen pub use`: all only EXTENDED (new names added), nothing removed.
- `run_worker(mut opts)` / `run_beat(mut opts)` -> `(opts)`: same public signature (tasks lib.rs, 761e75b8). Not breaking.
- `graphql::loader::fetch_list` -> `fetch_list_projected`: `mod loader` is private (graphql/src/lib.rs:59); only `DB_READS` is re-exported. Not public API.
- `ForeignKey/NullableForeignKeyCol::to`, `QuerySet::fetch`: see BREAKING (low), they ARE signature changes but source-compatible for normal calls.
- Repo-wide scan of removed `pub fn/struct/enum/trait/type/const` lines found no deleted public item other than the two above (script over the diff). Facade `crates/umbral/src/lib.rs` diff is additive only.

## BREAKING

### Runtime / upgrade-blocking
1. Existing migration files are now validated on READ (`read_migration_file`, migrate.rs:4205-4210; 55b57875 `InvalidIndexTarget`, 3808fe7a `InvalidFkOrder`). Both `migrate` AND `makemigrations` now hard-fail on a 0.0.13-era history if a file has `unique_together`/`indexes` naming a column its table lacks, or a `CreateTable`/`AddColumn` FK to a table created LATER in the same file. Who: apps with hand-edited or old-engine-generated migrations (0.0.4 FK-order era). Fix: edit the offending JSON. Notes list these only under Fixed.
2. `umbral serve` with `auto_migrate_on_serve()` now refuses to boot on any pending destructive op unless pre-approved, in EVERY environment (cli/src/lib.rs:1085, guard sits outside `if dev`; 58838650). In Dev it also deletes the migration files it just auto-wrote (cli lib.rs:1086-1096). Pre-approve with `"allow_destructive": true` in the migration JSON or env `UMBRAL_ALLOW_DESTRUCTIVE_MIGRATIONS=<plugin>/<id>[,..]|*` (migrate.rs `is_env_preapproved`). Notes say "Dev-mode" only: wrong, Prod `serve` is affected.
3. GraphQL WebSocket upgrade now returns 403 "cross-origin WebSocket rejected" whenever `Origin` host != `Host` header, no allow-list, no opt-out (graphql/src/lib.rs:897-918; 4d5b22da). Breaks a SPA on another origin using `graphql-ws`; CORS config does not help. Workaround: reverse-proxy WS onto the API host. Notes: "Origin checks on WS" listed as a Fix only.
4. Tenants: a tenant row whose `schema_name` is not a valid PG identifier (dash, leading digit, empty) used to route to public schema; now schema-mode fails closed to a sentinel and the middleware returns 500 "tenant resolution failed" (tenants/src/lib.rs:187, 664; 6e181827). Not in notes at all.
5. Storage cascade cleanup is ON BY DEFAULT for every model with a `file`/`image` widget column once media is configured (`auto_cleanup: true`, storage/src/lib.rs:683/707/726; auto-discovery from `registered_models_opt`; bc6d08be). A hard row delete now deletes the blob + thumbnail variants post-commit; two rows sharing one storage key lose the file when either is deleted. Opt-out `StoragePlugin::without_auto_cleanup()` (lib.rs:883), `cleanup_variants(&[..])` (lib.rs:894). Notes mention the feature, not the default or the opt-out. The signal also moved `pre_delete:<t>` -> `post_delete:<t>` (media.rs).
6. OAuth email-link rule: an existing local account is auto-linked by email only if its `email_verified_at IS NOT NULL` and `is_active` (oauth/src/policy.rs:127-141; e0931f22). An unverified local account no longer links and falls through to rule 4 (auto-create -> likely duplicate-email error, or "no account found" when `allow_auto_create(false)`). UNCONFIRMED exact failure mode of the fall-through. Inactive accounts get `OAuthError::Provider("this account is inactive")`.
7. Registration (`POST /register` + form signup) now enforces username `^[A-Za-z0-9_.-]{2,40}$` (`DEFAULT_USERNAME_PATTERN`, auth/src/lib.rs:142; 43992dd9). Usernames with `@`, spaces, unicode, or length 1/41+ are rejected on signup (existing users unaffected). Override: `AuthPlugin::username_pattern(..)` (lib.rs:924); invalid regex aborts boot in `on_ready`. Also error shape: duplicates now return distinct 409 `username_taken` / `email_taken` with new `field` key instead of generic `create_failed` (auth_routes.rs; account-enumeration trade-off, flag to the author).
8. `POST /change-password` now revokes all OTHER bearer tokens and sessions by default (`revoke_other_sessions_on_password_change: true`, auth lib.rs:620; challenge.rs `change_password_keeping`) and has a 5 failures/15 min budget -> 429 `too_many_attempts`. Opt-out `.revoke_other_sessions_on_password_change(false)`. Gap: `RedisStore` does not override `destroy_user_except` (sessions/src/redis_store.rs only has `destroy_user`, line 237); the default returns `RevocationUnsupported`, which `change_password_keeping` swallows silently (auth/src/challenge.rs:485) -> with Redis sessions other sessions are NOT revoked, no log. (code-confirmed, not run)

### Compile-time (Rust source)
9. `ReverseError::NonI64Pk` renamed `PkBindFailed` (orm/reverse_accessor.rs:69; 6002bba6). Anyone matching the variant. Notes: only as a "Changed" bullet.
10. New variants on public enums that are NOT `#[non_exhaustive]` (no `non_exhaustive` exists on any of them): `BuildError::DuplicateTableName` (app.rs:2463, bc6d08be); `MigrateError::{InvalidIndexTarget, InvalidDeclaredIndex, InvalidFkOrder}` (migrate.rs, 55b57875/1a73bcbe/3808fe7a); `Aggregate::CountWhere` (orm/aggregate.rs, fc6a95e2). Exhaustive `match` breaks.
11. New pub fields on structs users may build with a literal: `AuthToken.expires_at` (auth/src/token.rs:103, a70517f1); `TaskRow.{timeout_ms,backoff_base_ms,backoff_max_ms}` (tasks lib.rs:246-255, 1e3a2139); `PeriodicSpec.priority`/`PeriodicTask.priority` (tasks lib.rs:1959, 1977); `SecurityConfig.csrf_exempt_bearer` (security lib.rs:166, 9e0e0208; not `#[non_exhaustive]`); `WorkerOptions.{concurrency,parallelize}` (tasks lib.rs:892; has `Default`); `AdminBranding.user_avatar_field`; `ModelMeta.{audit_scope_field,audit_skip_fields,audit_redact_fields,choice_badges}`. Struct-literal construction without `..Default::default()` breaks.
12. `Manager::save` and `Manager::upsert` gained `T: HydrateRelated` bound (queryset/mod.rs:6184, 6771; b4ec78cf/a70517f1). `#[derive(Model)]` supplies it; hand-written `impl Model` types break.
13. (low) `QuerySet::fetch`/`Manager::fetch`: `async fn` -> `fn .. -> impl Future` + `#[track_caller]` (queryset/mod.rs, bc6d08be). `.fetch().await` unchanged; UFCS/fn-pointer use may not.
14. (low) `ForeignKeyCol::to` / `NullableForeignKeyCol::to` now `to<Target, R: RelatedTarget<T,Target>>` (orm/column.rs:2834, 2893; 86b9b457). Explicit turbofish `.to::<Target>(..)` no longer compiles; inference path unchanged.
15. `#[derive(Dto)]` + `#[serde(flatten)]` is now a compile error (macros/src/lib.rs:7573; 4d5b22da). `#[umbral(geometry|geography)]` on a non-Geometry field now a spanned compile error. Rust-keyword model names (`Match`, `Type`, ...) get a clear macro error (macros lib.rs:1606; 21a541ca); UNCONFIRMED whether they ever compiled before (likely not, `mod match`). `Choices` derive rejects unknown `tone` (valid: primary, success, warning, info, destructive, accent, muted).
16. `umbral::orm` re-exports `__bench_decode_row_json/__bench_fetch_raw/__bench_fetch_related_as_json/__fetch_typed_by_pk/__typed_prefetch_count` (orm/mod.rs:191, all `#[doc(hidden)]`): bench scaffolding leaked onto the stable facade. Not breaking, but not something to document; consider gating.

## UPGRADE-ACTION (0.0.13 app -> 0.0.14)
Run in every app: `umbral makemigrations && umbral migrate`, then review. Per plugin:
- auth (`AuthPlugin`): `auth_token` + nullable `expires_at` (token.rs:103). Existing rows get NULL = never expire; the 30-day default (`DEFAULT_TOKEN_TTL_DAYS`) applies only to newly minted tokens, so old tokens stay valid forever until revoked. New CLI `prune-tokens` (auth lib.rs:1187/1334) deletes expired/idle rows.
- audit (any app with an `#[umbral(audited)]` model): `umbral_audit` gains nullable `scope`, `source` + THREE new indexes `(table_name,row_pk)`, `(at)`, `(scope)` (orm/audit.rs:136-149; 86b9b457). Index builds are plain `CREATE INDEX` (no CONCURRENTLY anywhere in migrate.rs): a large audit table blocks writes on PG for the build. Notes call these "indexed" but give no upgrade step.
- tasks (`TasksPlugin`): `task_row` +`timeout_ms`,`backoff_base_ms`,`backoff_max_ms` (nullable); `periodic_task` +`priority` (nullable) (tasks lib.rs:246-255, 1959). The 0.0.14 worker/beat read/write these columns through the ORM, so run the migration BEFORE deploying the new worker (exact failure on missing column: UNCONFIRMED, would be a SQL error on claim). Commit 761e75b8's body says "No migration" and is stale after 1e3a2139. Also enable your `periodic_admin_model()` expectations: beat sync now DISABLES any enabled `periodic_task` row whose name is not registered in code (tasks lib.rs ~2072-2095, 58838650), including hand/admin-created rows.
- No schema change in sessions, oauth, permissions, admin, logs, storage (`media_file`), tenants (verified by diffing every `#[derive(Model)]` struct).
- Config/env: `UMBRAL_DB_LOG_STATEMENTS` (`off` default) now also governs Postgres; before, PG rode sqlx's default (statement logs at DEBUG via `RUST_LOG=sqlx=debug`). To get PG statement logs back set `UMBRAL_DB_LOG_STATEMENTS=debug` (db.rs:705, 844; 4f0969bd). `UMBRAL_TYPED_PREFETCH=0|false|off` forces the old JSON `select_related` path (hydration.rs:1003-1020; 5bcd2087) - new, not in notes.
- Cargo: `umbral-rls` gets default feature `admin` (rls/Cargo.toml:22) which pulls `umbral-admin` into the graph for every RLS user; use `default-features = false` for slim builds (81672c2e). Not in notes.
- Wire an `AuthMailer` or accept the boot warning (`auth.mailer_configured`, outside Dev/Test).
- Review `csrf_exempt_paths(...)`: empty/"/" prefixes are now dropped with a warn (CSRF stays ON app-wide), slash-less prefixes get `/` prepended (security lib.rs:593).
- Tenants: normalise `schema_name` to valid identifiers (see BREAKING 4).
- Test suites on `umbral-testing::TempPool`: it now sets WAL + `synchronous=NORMAL` + `foreign_keys(true)` (testing/src/lib.rs:78-85); tests that inserted FK-violating rows and passed before will now fail.
- Regenerate any `gen-client` TypeScript: generated Create/Update DTOs now omit secret/hard-denied/hidden columns; OpenAPI `required` no longer includes defaulted columns (openapi/src/lib.rs:586, a3073223); conditionally-visible private columns emit `col?: T`.

## BEHAVIOR-CHANGE (default changed / new failing check)
Boot-time checks, hard vs soft:
| check | severity / mechanism | what a 0.0.13 app must change | evidence |
|---|---|---|---|
| `BuildError::DuplicateTableName` | HARD, `build()` returns Err in any env | two different models on one table (e.g. own model on `auth_token`/`auth_user`/`session`/`media_file`/`umbral_audit`): `#[umbral(table="..")]`; identical re-registration is tolerated | app.rs:1357-1393, bc6d08be |
| `model.table.unique` | HARD (`Severity::Error` -> `SystemCheckFailed`) | same collision seen via the registry | check.rs:394, 238cca0c |
| `field.multichoice_values` | HARD (Error) | MultiChoice choice values containing `,` or leading/trailing space must be cleaned (they could not round-trip) | check.rs:907, f9a8651e |
| `auth.mailer_configured` | WARNING only, skipped in Dev/Test | wire `.mailer(..)` | auth lib.rs:1147-1159, 932c73e1 |
| RLS + `umbral-tenants` | log WARN in `RlsPlugin::on_ready` (not a SystemCheck); RLS only covers the boot schema/pool | apply policies per tenant yourself | rls lib.rs ~312, d51e48d5 |
| RLS on SQLite in Prod | HARD fail-closed, but NOT new (same at 0.0.13; only rustdoc was wrong) | n/a | rls lib.rs:325-340 |
| `csrf_exempt` prefix validation | WARN + ignore/rewrite, not an error | see Upgrade | security lib.rs:593 |
| `AuthPlugin::username_pattern` invalid regex | HARD, `on_ready` returns Err | fix regex | auth lib.rs ~1318 |
| invalid migration index/FK order | HARD at `migrate`/`makemigrations` | see BREAKING 1 | migrate.rs:4205 |

Runtime behavior (non-boot):
- `max_length` is now enforced pre-DB on every ORM write path (validation.rs:477 `validate_text_lengths`, counts Unicode chars after trim/lowercase; 3808fe7a). On SQLite (which never enforced VARCHAR(n)) writes that used to succeed now fail, in `create`/`save`/`upsert`/`update_values`, REST (400), admin. The notes frame it as a Postgres 500->400 fix.
- `Manager::upsert` now fires `pre_save`/`post_save` (always `created=false`), runs create-validation (choices/FK/M2M/max_length) and audits; `Manager::save` also validates on insert (queryset/mod.rs:6184-6200, 6771; b4ec78cf, a70517f1). Anything subscribed to `post_save:<table>` will now see upserts.
- Writes against `#[umbral(view=..)]` models via create/bulk_create/upsert/save now return `WriteError::ReadOnlyView` (queryset/mod.rs:1861, 6191+; a70517f1). Apps writing through auto-updatable PG views break.
- Session store failure: `session_layer` now returns HTTP 500 for the whole response when `store.save` fails (sessions/src/lib.rs:1531, 9e0e0208); notes say only "never sets a session cookie".
- Middleware order: the 404 fallback is installed BEFORE plugin `wrap_router` layers (core/app.rs "Phase 5.48", 6e181827 / gaps7 #157), so SecurityPlugin headers AND the CSRF guard now wrap 404s: a POST to an unknown path without a CSRF token now gets 403, not 404.
- `umbral-analytics` has new default exclude prefixes (`/healthz`, `/ready`, `/readyz`, `/favicon.ico`, `/static/`, `/admin/static/`, `/realtime/`, `/__umbral/`; analytics lib.rs:69, 6e181827) and broader path scrubbing (12+ hex chars -> `:token`); events previously captured on those paths stop.
- `umbral-health`: duplicate/reserved `HealthCheck::name()` get `#2`, `#3` suffixes in `/ready` JSON (health lib.rs:207, 6e181827).
- Admin changelist search/filter/sort silently ignore `secret`, `private`, `masked` and name-sensitive columns (`password*`, `salt`, `secret*`) (admin/src/rows.rs:36-60, 187); a model whose only search fields are such columns now returns an empty list. Admin login throttled (429 + Retry-After) on shared login buckets (admin/src/auth.rs:171); with `trusted_proxy_hops = 0` every caller shares the `"unknown"` IP bucket per username.
- GraphQL: DB errors now return opaque `"database error"` (graphql/src/loader.rs, e2f29144); connection ordering is `NULLS LAST` on both backends/directions (connection.rs, f9a8651e); cursors carry optional `v`; SSE POSTs now go through the CSRF content-type guard.
- REST: `?cursor=` is now a reserved query key (rest/src/filtering.rs:65), so a model column literally named `cursor` can no longer be filtered; bulk create/update with undeclared array keys -> 400 (lib.rs:5696; single create/update already rejected, 7ea7f8d0); list envelope may carry `"truncated": true` under `NoPagination` past 1000 rows (lib.rs:4687). REST default permission is UNCHANGED (still `ReadOnly`; permission.rs diff is doc-only).
- Email: `UMBRAL_EMAIL_BACKEND=console` is now honored in Prod (with warn) and SMTP transport is built once and cached for the process (email lib.rs, 6e181827), so changing SMTP settings needs a restart; API client has 10s connect/30s total timeouts.
- `umbral-realtime`: bearer via `Sec-WebSocket-Protocol: bearer.<tok>` and `?ticket=`; Redis channel prefixing is OPT-IN (`redis_channel_prefix`, realtime lib.rs:2331; default channel name unchanged, lib.rs:835).
- Hosts: trailing-dot FQDN (`example.com.`) now matches `allowed_hosts` (hosts.rs, e5d0e54c).
- Security headers collapsed into one layer: same values, but header-setting is now one `if_not_present` pass (security lib.rs, 053f5cd0).
- ORM: `update_values` now trims/lowercases, seals `Masked`, runs cleaners and maps unique violations; `save`-UPDATE refreshes `auto_now`/freezes `auto_now_add`; `M2M::fetch` filters soft-deleted children (all in notes under Fixed, but each is a data-behavior change for existing apps).
- DB pool: first connection now gets session GUCs via `after_connect` (db.rs ~718); `UMBRAL_GUC_NAMES` reset set is per-name, not `RESET ALL` (pre-existing).
- `.env` malformed lines now warn instead of being dropped silently (settings.rs, e5d0e54c).

## NEW-NOT-IN-NOTES (public surface the rc notes do not name)
Core / facade:
- `Settings::from_env_with_secrets(iter)` (settings.rs:714): inject Vault/AWS-SM/KMS secrets without env or disk.
- `umbral::random_token_hex(n)` (core lib.rs:73), `umbral::auth::request_memo::{scope,cookie_value,get/set_*_identity}`.
- `umbral::orm::{unbounded_fetch_warn_threshold, set_unbounded_fetch_warn_threshold, DEFAULT_UNBOUNDED_FETCH_WARN_THRESHOLD}` (the "configurable" knob; `0` disables).
- `umbral::orm::audit::{set_audit_scope_session_var, current_audit_scope, current_audit_source, ERASED_CHANGES_JSON}` plus `with_audit_scope/with_audit_source` (notes name these, but the module path `umbral::orm::audit` is new).
- `Aggregate::count_where`, `QuerySet/Manager::{group_count_by, group_count_where_by, join_model}` (what "grouped conditional counts" actually is), `QuerySetTx::update_values_and_emit`.
- `umbral::signals::{emit_post_save, emit_post_delete, emit_*_by_table, emit_post_delete_soft(_by_table)}` (soft-delete payload `soft_delete: true`).
- `umbral::migrate::{ALLOW_DESTRUCTIVE_ENV, classify_file_safety, plugin_order_opt}`, `MigrationFile.allow_destructive`, `ClassifiedOp.preapproved`; env value grammar `<plugin>/<id>`, bare `<id>`, comma list, `*`.
- `umbral::web::{route_timeout, RouterTimeoutExt, MethodRouterTimeoutExt, RouteTimeoutLayer}` (notes: "per-route request timeouts" without symbols); `App::router()` (clone).
- `umbral_casing::{pascal_case_ident, sanitize_pascal_ident, is_rust_keyword}` (inspectdb struct-name safety); `umbral_testing::booted_router()`.
- `#[derive(Choices)]` variant attrs `tone = ".."`, `icon = ".."`; `#[umbral(audit = "skip"|"redact")]`, `#[umbral(audited(scope = ".."))]`.
Auth / sessions / security:
- `AuthPlugin::{token_lifetime(idle,max_age), revoke_other_sessions_on_password_change, password_attempt_throttle, username_pattern, user_identity_cache(cfg)}`; `AuthToken::{create_for_with_ttl, prune_expired, prune_expired_for_user, revoke_other_for_user, is_expired_at}`; `umbral_auth::{validate_username, validate_email, set_username_pattern, client_ip, change_password_keeping, password_attempts, login_throttle_check_decision, resolve_session_identity, configured_token_ttl, set_token_idle_timeout}`; CLI `prune-tokens` (NOT in `RESERVED_PLUGIN_COMMAND_NAMES`, cli/scaffold.rs:101, although that list says to add every plugin command: a user `startcommand prune-tokens` would shadow it).
- `umbral_sessions::{revoke_user_sessions_except, SessionCacheConfig}`, `CachedDbStore::new(cfg)` (no builder method: enabled via `install_store`), `SessionStore::{destroy_user_except, purge_expired, invalidate}` (default methods, non-breaking).
Realtime / storage / oauth / tenants / email:
- `RealtimePlugin::{tickets, tickets_with_ttl, redis_channel_prefix}` (cfg `redis`), `Realtime::{mint_ticket, consume_ticket, tickets_enabled, to_identity, to_identities}`, route `POST {base}/ticket`.
- `StoragePlugin::{without_auto_cleanup, cleanup_variants}`; `OAuthPlugin::allow_auto_create`, `umbral_oauth::resolve_user_with_policy`; `TenantsPlugin::ensure_tenant_database` (tenants lib.rs:585, 3464002d).
REST / GraphQL / tasks / admin / RLS:
- `GraphqlPlugin::{nested, nested_one, lookup_by}`, `NestedConfig`; `CursorPagination::{new, with_max_limit}`; `RestError`, `ErrorRenderer`, `typed_restrict_expr`, `Annotation`/`AggregateOp` (sum/count/avg/min/max, `coalesce_zero`, `filter`); `ResourceConfig::lookup_by`; filter on annotations + reverse-FK `EXISTS` (`?rel__field=`).
- `TasksPlugin::periodic_with_priority`, `EnqueueOptions::{backoff_base, backoff_max}`, and per-task `timeout` is now ENFORCED (the 0.0.13 warning "not yet enforced" was removed, tasks lib.rs enqueue()).
- `AdminPlugin::{register_widgets, branding, user_avatar_field}`, `AdminBranding::{new, user_avatar_field}`, `SUPERUSER_ONLY_PERMISSION` (`"umbral.superuser_only"`), `admin_base_path()`, `Tone/BadgeSpec/BadgeMap`, vendor assets under `/static/admin/vendor/{htmx,lucide,apexcharts}.min.js`; `umbral_logs::{admin_widgets, logs_*, VIEW_REQUESTLOG_PERMISSION}`.
- `umbral_rls::{rls_status, current_snapshot, reconcile_status, inspect_postgres, RlsStatusReport, ...}` + `ADMIN_VIEW_PATH`, `admin_rls_url` (the `admin` cargo feature is default-on, see Upgrade).

## DROP-FROM-NOTES / INACCURATE-IN-NOTES
Internal-only (not reachable by a user, or repo plumbing):
- `CompiledResource` (rest lib.rs:4022 private struct), `QueryParseCache` (graphql schema.rs:718 private), `PgAnyBind` (hydration.rs:1249 `pub(crate)`), `AbortOnDrop` (tasks lib.rs:1357 private), `model_meta_ref_for_table` / `pk_meta_ref_for_table` (migrate.rs:186/156 `pub(crate)`). Describe the effect, not the type.
- `begin_pg_with_session_vars` is `pub` in core (db.rs:655) but NOT re-exported by `umbral::db` (facade list, crates/umbral/src/lib.rs:394-399): unreachable for apps. Either re-export it or drop the name.
- Harness detail: `harness/bench`, `harness/ablation`, `umbral-bench-prod`, cpuset/`k6 v2.3.0`/shuffled-pool methodology, "Examples & benchmarks" bullet for `harness/ablation/` (harness is excluded from the workspace, e30efe83, and unpublished). Keep at most the headline numbers, labelled "internal benchmark".
- "SHA-pinned GitHub Actions", "full workspace CI workflow", `deny.toml` / `.cargo/audit.toml` alignment: repo hygiene, not release-note material.
- "`ActionError::Internal` maps to `ApiError::Internal`", "caps unknown timezone warn set", "`Form` derive skip-list" are too granular for a user-facing page.
Inaccurate / overstated:
- "patched all RustSec advisories (cargo-audit green)": green is achieved with 8 IDs ignored in `.cargo/audit.toml`/`deny.toml` (rsa, quick-xml x2, bincode, yaml-rust, rkyv, curve25519-dalek RUSTSEC-2026-0620, libsqlite3-sys RUSTSEC-2026-0459, time) because blocked upstream or unreachable (3c7fcde4). Say "triaged", not "patched all".
- "lock-free GUC dirty tracking" / "lock-free `request_memo`": GUC names are `RwLock<Arc<[String]>>` (db.rs, read-mostly, zero-alloc) and request memo is a per-request `std::sync::Mutex` in a task-local (auth_contract.rs `MemoState`). Reword to "allocation-free read path".
- "Apalis 1.3": Cargo.toml says `apalis = "1"`, Cargo.lock resolves 1.5.0 (the 761e75b8 commit-time lock was 1.3.0).
- "Dev-mode `auto_migrate_on_serve` refuses ...": applies in every environment (see BREAKING 2).
- "namespaces the Redis backplane channel": only when `redis_channel_prefix()` is set.
- "Bearer token expiry ... 30-day default TTL": only newly minted tokens; existing tokens never expire.
- "Enforces `max_session_age` on every request": `max_session_age` is opt-in (`SessionsPlugin::max_session_age`, sessions lib.rs:317); unset = no enforcement, so no default change.
- "`SecurityPlugin::csrf_exempt_bearer` exempts ... cleanly": it is opt-in (default `false`) and only for requests with `Authorization` and NO session cookie (security lib.rs:166, `is_bearer_exempt`).
- "Hardens registration/password-reset flows" hides the user-visible 409 shape change and the new username regex (BREAKING 7).
- Highlights say "Apalis ... transactional beat fires" and "durable per-task overrides" without saying a migration is REQUIRED.
