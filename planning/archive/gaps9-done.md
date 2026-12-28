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
