# gaps9 — archived closed findings

Full write-ups for findings closed from `planning/gaps9.md`. Numbers are stable and match the stubs in `planning/gaps9.md`.

---

## Batch 1 — Core DB, ORM, Storage & CLI (`crates/umbral-core`, `crates/umbral-macros`, `crates/umbral-cli`, `plugins/umbral-storage`)

### 6. (core half) [HIGH] umbral-core (orm) — secret, `Masked<T>`, and `private` columns leak via `DynQuerySet::select_related_dyn` / `fetch_related_as_json_by_pk`
- **Core fix landed:** Added `fetch_related_as_json_by_pk_redacted` (`crates/umbral-core/src/orm/queryset/hydration.rs`) filtering SELECT list and decoder by `!is_secret_column(col) && !col.private`; wired into `hydrate_select_related_into` (`crates/umbral-core/src/orm/dynamic.rs`). Full closure pending REST `apply_overrides_depth` half.

### 7. [HIGH] umbral-core (db) — `apply_session_vars` sets unvalidated GUC names session-wide but skips `RESET` on reuse
- **Fix:** `crates/umbral-core/src/db.rs` validates every GUC name via `is_valid_guc_name` *before* calling `exec_batched_set_config` and resets stale GUCs via parameterized `SELECT set_config(u.k, NULL, false) FROM unnest($1::text[]) AS u(k)`.

### 8. [HIGH] umbral-core (db) — predictable temp file path, TOCTOU race, and default permissions for in-memory SQLite pools
- **Fix:** `crates/umbral-core/src/db.rs` replaces predictable `umbral_mem_{pid}_{n}.sqlite` with `create_private_mem_sqlite_file()` (random UUID dir with mode `0o700`, `db.sqlite` with mode `0o600`, cleaned up in `db::close()`).

### 18. [MEDIUM] umbral-core — `post_delete:<table>` signal payloads from `RETURNING *` strip only `SIGNAL_SKIP_FIELDS`, not `is_secret_column`
- **Fix:** Strips `is_secret_column` in all three `post_delete` paths (`crates/umbral-core/src/orm/dynamic.rs`, `queryset/mod.rs`, `queryset/tx.rs`) and auto-includes secret/`Masked`/`password_hash` fields in `SIGNAL_SKIP_FIELDS` (`crates/umbral-macros/src/lib.rs`).

### 20. [MEDIUM] umbral-storage — `FsStorage` lacks symlink-escape protection for direct storage operations
- **Fix:** `plugins/umbral-storage/src/media.rs` checks every existing path component with `symlink_metadata` (rejects symlinks) and verifies canonicalized containment against `canonical_root`.

### 21. [MEDIUM] umbral-storage — `signed_media_url` / `signed_request_ok` silently fall back to empty HMAC key `""`
- **Fix:** `plugins/umbral-storage/src/media_gate.rs` fails closed when `secret_key` is missing/empty and enforces `/` boundary in `key_for_path` (unit tests updated).

### 22. [MEDIUM] umbral-core / umbral-cli — `umbral audit scrub` erasure-resurrection race, `_` sentinel overwrite, unbounded scan, silent malformed-JSON skip, `on_ready` on `--dry-run`
- **Fix:** `crates/umbral-core/src/orm/audit.rs` rejects empty/`_`-prefixed keys, keyset-paginates `scrub_column_values` (`LIMIT 500`), uses CAS update skipping `{"_erased":true}`, and adds `invalid_json: u64` to `ScrubReport`. `crates/umbral-cli/src/lib.rs` adds `"audit"` to `builtin_needs_ready` `false` arm and prints a warning for invalid JSON.

### 23. [MEDIUM] umbral-core (db) — Postgres TLS mode is not enforced (silent plaintext downgrade)
- **Fix:** `crates/umbral-core/src/check.rs` adds `settings.postgres_sslmode` warning in `Environment::Prod` for non-loopback/non-unix Postgres hosts with `Disable`/`Prefer`/`Allow`.

### 37. [LOW] umbral-core (orm/dynamic) — `DynQuerySet::fetch_distinct_strings` bypasses `may_serialize()`
- **Fix:** `crates/umbral-core/src/orm/dynamic.rs` gates `fetch_distinct_strings` on `self.may_serialize(col_meta)`.

### 38. [LOW] umbral-core / umbral-cli — destructive migration gate gaps
- **Fix:** `crates/umbral-core/src/migrate.rs` drops bare `entry == migration` match in `is_env_preapproved` (requires `<plugin>/<migration>` or `*`).

### 39. [LOW] umbral-storage — `S3StorageBuilder::credentials` silently falls back to ambient AWS credentials
- **Fix:** `plugins/umbral-storage/src/s3.rs` stores `Option<Result<Credentials, String>>` so `build()` returns an error on invalid explicit credentials. (Note: verify with `--features s3`.)

---

## Batch 2 — Auth, OAuth & Sessions (`plugins/umbral-auth`, `plugins/umbral-oauth`, `plugins/umbral-sessions`)

### 1. [CRITICAL] umbral-auth — complete TOTP 2FA bypass via HTML form login endpoint
- **Fix:** `plugins/umbral-auth/src/form_routes.rs` (`do_login`) checks `crate::totp_enabled()` and `is_totp_enabled_for_user(user.id)`. When enabled, skips `login_throttle_clear` and `login_with_request`, issues a `PURPOSE_TOTP_LOGIN` challenge via `issue_totp_login_challenge`, flashes info, and redirects 303 to `/auth/2fa?challenge=...` (preserving safe `?redirect=`).

### 2. [CRITICAL] umbral-oauth — complete TOTP 2FA bypass via OAuth login callback
- **Fix:** `plugins/umbral-oauth/src/routes.rs` (`oauth_callback`) checks `umbral_auth::totp_enabled()` and `is_totp_enabled_for_user(user_id)` on login (`flow.connect_user.is_none()`). When enabled, skips `mint_login_token` and `login_user_id`, issues a `PURPOSE_TOTP_LOGIN` challenge, and redirects to `{return_to}#two_factor_required=true&challenge_token=...` (SPA token mode) or `/auth/2fa?challenge=...` (same-origin).

### 3. [HIGH] umbral-auth — unthrottled online brute force of TOTP and recovery codes
- **Fix:** Added `totp_attempts` failure-budget module in `plugins/umbral-auth/src/throttle.rs` (default 5 failures / 15 min, per user and per IP). Moved `login_throttle_clear` in `auth_routes.rs` (`login`) past verified-email and 2FA checks; clear in `totp_verify_h` after 2FA passes. Enforced shared `totp_attempts` budget across `totp_verify_h`, `totp_confirm_h`, `confirm_totp_setup_at`, `complete_totp_login`, and `verify_reauth` (`code` branch). Invalidated prior active `PURPOSE_TOTP_LOGIN` challenges when issuing a new one.

### 4. [HIGH] umbral-auth — non-atomic TOCTOU races allow TOTP replay, recovery-code reuse, challenge replay, and attempt-cap bypass
- **Fix:** Converted setup/skip/confirm/replay/recovery-code/challenge/reset updates in `plugins/umbral-auth/src/totp.rs` and `challenge.rs` to conditional atomic `UPDATE`s checking `affected == 1` (`enabled = false`, `last_used_step IS NULL OR last_used_step < step`, `used_at IS NULL`, `reserve_attempt(MAX_TOTP_CHALLENGE_ATTEMPTS)`). Wrapped `confirm_totp_setup_at`, `replace_recovery_codes`, `issue_totp_login_challenge`, and `reset_totp` in DB transactions.

### 5. [HIGH] umbral-sessions — `RedisStore` user-session index TTL shrinkage and `CachedDbStore` revocation resurrection / staleness
- **Fix:** `plugins/umbral-sessions/src/redis_store.rs` only extends `user_key` TTL in `save`, implements `update_existing` with `SET ... XX EX`, and `SREM`s the token hash in `destroy`. `store.rs` adds `SessionStore::update_existing` (conditional `UPDATE`, returning `Ok(None)` when absent) and tracks an invalidation `epoch` in `CachedDbStore`. `lib.rs` uses `store.update_existing` for non-fresh sessions in `session_layer`.

### 15. (entropy landed) [MEDIUM] umbral-auth — low entropy (40-bit) and unsalted SHA-256 storage for TOTP recovery codes
- **Landed:** `plugins/umbral-auth/src/totp.rs` increased recovery code entropy to 80 bits (16 Base32 chars formatted `XXXX-XXXX-XXXX-XXXX`). Unsalted SHA-256 (`digest_token`) remains as a follow-up if server-peppered HMAC/Argon2id is desired.

### 16. [MEDIUM] umbral-auth — unvalidated `X-Forwarded-Proto` in reset links and unescaped HTML in 2FA reset email
- **Fix:** `plugins/umbral-auth/src/auth_routes.rs` (`reset_url_base_with_path`) trusts `X-Forwarded-Proto` only when `settings.trusted_proxy_hops > 0` and validates strictly against `"http"`/`"https"`. `totp_forgot_h` honors `RESET_PATH_OVERRIDE`. `plugins/umbral-auth/src/totp.rs` adds `html_escape` and escapes `user.username` and `reset_url`.

### 34. [LOW] umbral-auth — non-constant-time hash comparison in `verify_email`
- **Fix:** Made `totp::ct_eq` `pub(crate)` and used it in `plugins/umbral-auth/src/challenge.rs` (`verify_email`).

---

## Batch 3 — Web APIs & RLS (`plugins/umbral-admin`, `plugins/umbral-rest`, `plugins/umbral-graphql`, `plugins/umbral-security`, `plugins/umbral-rls`)

### 6. (REST half — now FULLY CLOSED) [HIGH] umbral-core / umbral-rest — secret, `Masked<T>`, and `private` columns leak via `select_related_dyn` / `?include=`
- **REST fix landed:** `plugins/umbral-rest/src/lib.rs` adds `apply_overrides_with_meta_and_identity` / `apply_overrides_depth_inner` (existing `apply_overrides_depth` delegates with `identity: None` to fail closed) stripping `is_secret_column(col)` at all depths and unlocked `col.private` columns at `depth > 0`. Combined with Batch 1 core fix `fetch_related_as_json_by_pk_redacted`.

### 9. [HIGH] umbral-rest — `?include=`, `?expand=`, and reverse-FK `EXISTS` filters bypass exposure, permission, and object-scope checks
- **Fix:** `plugins/umbral-rest/src/lib.rs` validates every hop in `parse_include` and every target in `apply_expand` against `cfg.allow`, `cfg.permission_for`, and `cfg.object_scope_hook` (fail closed to `[]` on `DenyAll`), enforces `MAX_EXPAND_PER_PARENT = 100`, and passes `cfg.unlocked_private(...)`. `plugins/umbral-rest/src/filtering.rs` validates child tables via `check_child_access` and applies pre-resolved `object_scope_hook` outcomes (`1 = 0` on `DenyAll`).

### 10. [HIGH] umbral-graphql — relation resolvers bypass the target model's `expose_if` access guard
- **Fix:** `plugins/umbral-graphql/src/schema.rs` enforces `crate::guard(&ctx, target_access.as_ref(), &target_meta)?` in forward-FK, reverse-FK (1:1 and 1:N), `.nested` (single and list), and M2M resolvers before querying `Loaders`.

### 11. [HIGH] umbral-admin — non-superuser staff with `change_auth_user` can reset a superuser's password
- **Fix:** Added `ensure_can_modify_user` checking target `auth_user.is_superuser` when `!cx.user.is_superuser` (returning `ApiError::Forbidden`) in `plugins/umbral-admin/src/api/password.rs` (`set`) and `plugins/umbral-admin/src/api/records.rs` (`update`, `delete`).

### 12. [HIGH] umbral-admin — `AdminModel::password_field(...)` bypassed in callers using `is_hidden_column` / `is_queryable_col`
- **Fix:** Threaded `password_field: Option<&str>` via `is_hidden_for` / `label_for_row_for` / `is_queryable_col_for` / `describe_in_place_for` across `labels.rs`, `inline_rows.rs`, `list.rs`, `palette.rs`, `rows.rs`, `catalog.rs`, `schema_model.rs`, `records.rs`, and `uploads.rs`.

### 13. (API halves) [HIGH] umbral-graphql / umbral-rest — owner column mutable on `update`
- **Landed:** Stripped `owner_field` (and `<owner_field>_input` in GraphQL) on `update<T>` (`plugins/umbral-graphql/src/mutation.rs`), `update_impl`, and `bulk_update` (`plugins/umbral-rest/src/lib.rs`) unless caller has `is_staff || is_superuser`. Core `NestedWriteGate::scope_update` half in progress.

### 24. [MEDIUM] umbral-graphql — `<models>Connection` allows `orderBy` and cursor keyset comparisons on un-unlocked `allow_private_if` columns
- **Fix:** `plugins/umbral-graphql/src/connection.rs` checks `unlocks.for_table(&e.meta.table)` before allowing a `col.private` sort column, returning the same generic error.

### 25. [MEDIUM] umbral-graphql — `fetch_list_projected` and `connection.rs` leak raw database errors
- **Fix:** `plugins/umbral-graphql/src/loader.rs` and `connection.rs` log raw DB errors via `tracing::error!` and return `"database error"` with extension `code: "database_error"`.

### 27. [MEDIUM] umbral-rest — `action_by_dispatch` queries the DB before permission and throttle checks
- **Fix:** `plugins/umbral-rest/src/lib.rs` moves `cfg.gate` and `cfg.gate_throttle` for `Action::Custom(lookup_field)` before `fetch_rows`.

### 28. [MEDIUM] umbral-rest / umbral-admin — CSV formula injection in `csv_cell` and `csv_field`
- **Fix:** Prefixed cells starting with `\t`/`\r` or whose `trim_start()` starts with `=`, `+`, `-`, `@` with `'` in `plugins/umbral-rest/src/lib.rs` (`csv_cell`) and `plugins/umbral-admin/src/widgets.rs` (`csv_field`).

### 29. [MEDIUM] umbral-rest — `build_predicate_for_table` calls `escape_like_literal` without `.escape('\\')`
- **Fix:** `plugins/umbral-rest/src/filtering.rs` uses `.like(sea_query::LikeExpr::new(pat).escape('\\'))` for `contains`, `startswith`, and `icontains`.

### 30. [MEDIUM] umbral-security — single-`Cookie`-header parsing, loose `is_bearer_exempt`, and unbound CSRF tokens in `production_hardened()`
- **Fix:** `plugins/umbral-security/src/lib.rs` adds `find_cookie` iterating `headers.get_all(COOKIE)`, requires ASCII case-insensitive `Bearer ` scheme with non-empty token in `is_bearer_exempt`, and sets `session_bind_cookie: Some(SESSION_COOKIE.to_string())` in `production_hardened()`.

### 31. [MEDIUM] umbral-rls — `drop_undeclared_policies` omits `schemaname = current_schema()`
- **Fix:** `plugins/umbral-rls/src/lib.rs` adds `AND schemaname = current_schema()` to the `pg_policies` query in `drop_undeclared_policies`.

---

## Batch 4 — Core & CLI Wave 2 (`crates/umbral-core`, `crates/umbral-cli`)

### 13. (core half — now FULLY CLOSED) [HIGH] umbral-core — missing child `owned_by` check on nested upserts
- **Core fix landed:** `crates/umbral-core/src/orm/nested.rs` adds `NestedWriteGate::scope_update(&self, table: &str) -> Result<Option<sea_query::Condition>, Self::Error>` (default `Ok(None)`) and ANDs both `anchor.fk_col == anchor.pk_str` and `update_scope` into `upsert_child`'s ownership check `SELECT` and `UPDATE` WHERE clause. Combined with Batch 3 GraphQL/REST API halves.

### 19. [MEDIUM] umbral-core (orm/dynamic) — `insert_form` / `update_form` enforce `noform`, `noedit`, and `orm::cleaners`
- **Fix:** `crates/umbral-core/src/orm/dynamic.rs` adds `DynQuerySet::allow_server_columns(&[&str])`, enforces `col.noform` in `build_insert_form_query`/`build_update_form_query` unless authorized, calls `settle_form_noedit` in `update_form`/`update_form_in_tx`, and runs `orm::cleaners::apply` on form writes. (`plugins/umbral-admin/src/rows.rs` follow-up handed to Web APIs Wave 2.)

### 36. [LOW] umbral-cli — `scaffold::random_dev_secret_key` uses OS CSPRNG and keeps secret only in `.env`
- **Fix:** `crates/umbral-cli/src/scaffold.rs` replaces `RandomState` with `umbral_core::random_token_hex(32)` (OS CSPRNG) and removes `secret_key = ...` from generated `umbral.toml` (only in gitignored `.env`). Updated `crates/umbral-cli/tests/scaffold.rs`.

---

## Batch 5 — Auth, OAuth & Sessions Wave 2 (`plugins/umbral-auth`, `plugins/umbral-oauth`, `plugins/umbral-sessions`)

### 14. [MEDIUM] umbral-oauth — atomic short-TTL OAuth `state` consumption and `connect_user` check
- **Fix:** `plugins/umbral-oauth/src/routes.rs` adds `FLOW_TTL_SECS` (10 min) and `created_at` on `FlowState` enforced on callback, verifies `current_session_user_id(&headers) == flow.connect_user`, adds single-use `CONSUMED_FLOW_STATES` claim set, and consumes flow state via `umbral_sessions::take_data` (persisted immediately via `store.update_existing`) before `exchange_code`.

### 15. (FULLY CLOSED) [MEDIUM] umbral-auth — 80-bit entropy & peppered HMAC-SHA256 recovery code hashing
- **Fix:** Combined with Batch 2's 80-bit `XXXX-XXXX-XXXX-XXXX` codes, `plugins/umbral-auth/src/totp.rs` upgrades `hash_recovery_code` from unsalted SHA-256 to domain-separated RFC 2104 HMAC-SHA256 (`umbral:recovery-code:v1:{canonical}`) keyed with `settings.secret_key`.

### 17. [MEDIUM] umbral-sessions — `.append(SET_COOKIE)`, `CookieStore` rotation defer, and HKDF-SHA256
- **Fix:** `plugins/umbral-sessions/src/lib.rs` replaces `.insert(SET_COOKIE, ...)` with `.append(SET_COOKIE, ...)` and defers emitting `Set-Cookie` to `session_layer` under `CookieStore` (`SessionStore::is_stateless_cookie`). `plugins/umbral-sessions/src/cookie_store.rs` upgrades `derive_key` to RFC 5869 HKDF-SHA256 with domain-separated salt/info.

### 32. [MEDIUM] umbral-auth — non-blocking mail dispatch on `/2fa/forgot` and `/password-forgot`
- **Fix:** `plugins/umbral-auth/src/totp.rs` (`start_totp_reset`) and `challenge.rs` (`start_password_reset`) offload `active_mailer().send(mail)` via `tokio::spawn` (avoiding dependency cycle with `umbral-tasks`). Updated test polling loops in `password_reset.rs`, `totp_2fa.rs`, and `json_surface.rs`.

### 33. [LOW] umbral-auth — redacted manual `Debug` impls on secret-bearing structs
- **Fix:** Replaced `#[derive(Debug)]` with manual redacting `Debug` impls (`"***"`) on `AuthTotp`, `AuthRecoveryCode`, `TotpSetup`, `AuthToken`, `PlaintextToken`, `AuthChallenge`, and `AuthUser`.

### 35. [LOW] umbral-oauth — callback/provider/return-URL hardening
- **Fix:** Filtered `is_active = true` in `mint_login_token` and policy rule 2; dropped raw serde error text and added `.error_for_status()` in `providers/{google,github}.rs`; rejected userinfo in `next` URLs and warned on bare-origin allowlist entries in `lib.rs`; added `signal_skip` to `SocialAccount` token fields in `models.rs`.

---

## Batch 6 — Web APIs & RLS Wave 2 (`plugins/umbral-admin`, `plugins/umbral-rest`, `plugins/umbral-graphql`, `plugins/umbral-security`, `plugins/umbral-rls`)

### 26. [MEDIUM] umbral-graphql — complexity limit weights list/connection multipliers & default body limit
- **Fix:** `plugins/umbral-graphql/src/schema.rs` adds `ListComplexityGuard` `Extension` multiplying root list (`limit`) and Relay connection (`first`) fields by `effective_limit.clamp(1, MAX_LIMIT) * (child_complexity + 1)` using actual variables/defaults with fragment expansion and cycle protection. `plugins/umbral-graphql/src/lib.rs` adds `DefaultBodyLimit::max(1024 * 1024)` (1 MiB).

### 40. [LOW] umbral-admin / umbral-rls — scrub raw parser and driver error strings from responses
- **Fix:** Logged detailed errors server-side via `tracing::warn!`/`error!` and returned static generic messages across `plugins/umbral-admin/src/api/{session,records,action_runner,list,options,dashboard,uploads}.rs`, `error.rs`, and `plugins/umbral-rls/src/status.rs`.

### 41. [LOW] umbral-admin — `inline_rows::prepare` runs `check_ownership` before `validate_rows`
- **Fix:** `plugins/umbral-admin/src/api/inline_rows.rs` runs `check_ownership` first (returning `HashSet<usize>` of failed row indices) and skips `validate_rows` for rows that fail ownership checks.

### 42. [LOW] Defense-in-depth hardening cluster
- **Fix:**
  - `plugins/umbral-admin/src/api/uploads.rs`: removed `"image/svg+xml"` from default `IMAGE_TYPES`.
  - `plugins/umbral-admin/src/api/dashboard.rs`: added `X-Content-Type-Options: nosniff` on CSV export.
  - `plugins/umbral-rest/src/lib.rs`: gated `X-Forwarded-Proto` in `request_origin` on `trusted_proxy_hops > 0` with `"http"`/`"https"` validation.
  - `plugins/umbral-graphql/src/lib.rs`: parsed WS `Origin` with `axum::http::Uri` (scheme + host + effective port) and rejected missing `Origin` under cookie auth.
  - `plugins/umbral-admin/src/api/file_url.rs`: filtered empty/whitespace `secret_key` to `None` (fail closed).
  - `plugins/umbral-security/src/lib.rs`: defaulted `server_header` to `None` (updated `tests/integration.rs`).

### 19. (admin follow-up) `plugins/umbral-admin/src/rows.rs`
- Chained `.allow_server_columns(&[pw_col])` onto `DynQuerySet` in `create_row_in_tx` when `cfg.password_field` is `Some`.
