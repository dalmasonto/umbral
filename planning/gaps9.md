# gaps9 — deep security review (filed 2026-12-29)

Source: three parallel defensive source-code security audits of `main` (`1059980a`) covering:
1. Auth, 2FA (TOTP), OAuth, and Sessions (`umbral-auth`, `umbral-oauth`, `umbral-sessions`)
2. Core ORM, Audit, DB, TLS, Storage, and CLI (`umbral-core`, `umbral-macros`, `umbral-storage`, `umbral-cli`)
3. Web APIs and Security/RLS (`umbral-admin`, `umbral-rest`, `umbral-graphql`, `umbral-security`, `umbral-rls`)

Conventions (same as `gaps8.md`): `[ ]` = open. Numbers are stable identifiers; never renumber or reuse them. Append new entries at the end (`max + 1`). When closing, archive the full write-up to `planning/archive/gaps9-done.md` under the same number and leave a one-line `[x] … — archived` stub in place.

**Summary:** **42 open findings** — **2 CRITICAL**, **11 HIGH**, **19 MEDIUM**, **10 LOW**.

---

## CRITICAL (2)

1. [ ] **[CRITICAL] umbral-auth — complete TOTP 2FA bypass via HTML form login endpoint**
   - **Location:** `plugins/umbral-auth/src/form_routes.rs:203-244` (`do_login`)
   - **Mechanism & impact:** `do_login` verifies username/password via `crate::authenticate` and checks `verified_email_required()`, then immediately calls `crate::login_with_request` to issue an authenticated session cookie. It never checks `crate::totp_enabled()` or `crate::totp::is_totp_enabled_for_user(user.id)`. Any app enabling both `.with_totp()` and `.with_form_routes()` allows password-only sign-in to any 2FA-protected account.
   - **Fix:** Gate `do_login` on `crate::totp_enabled()` and `crate::totp::is_totp_enabled_for_user(user.id)`. When enabled, do not call `login_with_request`; issue a `PURPOSE_TOTP_LOGIN` challenge via `crate::totp::issue_totp_login_challenge(user.id)` and hand off to a form-based 2FA verification step.

2. [ ] **[CRITICAL] umbral-oauth — complete TOTP 2FA bypass via OAuth login callback**
   - **Location:** `plugins/umbral-oauth/src/routes.rs:330-360` (`oauth_callback`), `routes.rs:367-376` (`mint_login_token`), `plugins/umbral-oauth/src/policy.rs:119-140` (rule-3 verified-email auto-linking)
   - **Mechanism & impact:** On login (`flow.connect_user.is_none()`), `oauth_callback` resolves or auto-links the local `AuthUser` (including existing password+2FA accounts with a matching verified email) and directly calls `mint_login_token(user_id)` and `login_user_id(..., Some(user_id.to_string()))` without checking `umbral_auth::totp_enabled()` or `umbral_auth::totp::is_totp_enabled_for_user(user_id)`. A compromised OAuth identity bypasses the user's configured TOTP second factor and obtains both a bearer token (in SPA token mode) and an authenticated session cookie.
   - **Fix:** When `flow.connect_user.is_none()` and `umbral_auth::totp_enabled()`, check `umbral_auth::totp::is_totp_enabled_for_user(user_id).await`. If `true`, skip `mint_login_token` and `login_user_id`, issue a `PURPOSE_TOTP_LOGIN` challenge via `umbral_auth::totp::issue_totp_login_challenge(user_id)`, and redirect to the 2FA verification route (or reject sign-in if no redirect handoff is configured).

---

## HIGH (11)

3. [ ] **[HIGH] umbral-auth — unthrottled online brute force of TOTP and recovery codes**
   - **Location:** `plugins/umbral-auth/src/auth_routes.rs:985` (`login`), `auth_routes.rs:1358-1371` (`verify_reauth`), `auth_routes.rs:1443-1471` (`totp_confirm_h`), `auth_routes.rs:1473-1524` (`totp_verify_h`), `auth_routes.rs:1536-1590` (`totp_disable_h`, `totp_regenerate_recovery_h`)
   - **Mechanism & impact:** `login` calls `crate::login_throttle_clear(&ip, &body.username)` at line 985 *before* the 2FA branch at line 999, allowing repeated password logins to mint unlimited fresh `challenge_token`s (5 guesses each) while resetting the login throttle. `totp_verify_h`, `totp_confirm_h`, `totp_disable_h`, and `totp_regenerate_recovery_h` enforce no per-IP or per-user throttling on second-factor codes (`verify_reauth` only charges `password_attempts` for `body.password`, not `body.code`).
   - **Fix:** Only call `login_throttle_clear` after full authentication succeeds (inside `totp_verify_h` when 2FA is active). Add a shared per-user (and per-IP) failure budget across `complete_totp_login`, `confirm_totp_setup`, and the `code` branch of `verify_reauth`. Invalidate prior active `PURPOSE_TOTP_LOGIN` challenges for `user_id` when issuing a new one.

4. [ ] **[HIGH] umbral-auth — non-atomic TOCTOU races allow TOTP replay, recovery-code reuse, challenge replay, and attempt-cap bypass**
   - **Location:** `plugins/umbral-auth/src/totp.rs:471-518` (`begin_totp_setup`), `528-558` (`confirm_totp_setup_at`), `616-667` (`verify_user_second_factor_at`), `669-692` (`complete_totp_login`), `763-785` (`reset_totp`); `plugins/umbral-auth/src/challenge.rs:195-204` (`mark_used`), `273-336` (`verify_email`), `605-666` (`reset_password`)
   - **Mechanism & impact:** Reads and checks happen in memory before unconditional `UPDATE`s: concurrent requests can replay the same TOTP step, reuse the same single-use recovery code, exceed `MAX_TOTP_CHALLENGE_ATTEMPTS`, replay a valid `challenge_token` to mint multiple sessions/tokens, overwrite a just-enabled TOTP secret, or race `reset_totp` / `verify_email` / `reset_password`.
   - **Fix:** Use conditional atomic SQL `UPDATE`s asserting `rows_affected == 1` inside transactions for multi-step transitions:
     - TOTP step: `WHERE id = $id AND enabled = true AND (last_used_step IS NULL OR last_used_step < $step)`
     - Recovery code: `WHERE id = $id AND used_at IS NULL`
     - Challenge consume: `WHERE id = $id AND used_at IS NULL`
     - Attempt cap: reserve slot before verifying (`SET attempts = attempts + 1 WHERE id = $id AND used_at IS NULL AND attempts < $max`)
     - Setup/confirm: include `AND enabled = false` (and wrap `confirm_totp_setup_at` + `replace_recovery_codes` in one transaction).

5. [ ] **[HIGH] umbral-sessions — `RedisStore` user-session index TTL shrinkage and `CachedDbStore` revocation resurrection / staleness**
   - **Location:** `plugins/umbral-sessions/src/redis_store.rs:220-233`, `239-247`; `plugins/umbral-sessions/src/store.rs:348`, `445-474`; `plugins/umbral-sessions/src/lib.rs:1529`
   - **Mechanism & impact:** `RedisStore::save` unconditionally runs `EXPIRE umbral:user-sessions:<user_id> <ttl_secs>`, shortening the index TTL when a shorter-lived session is saved so longer-lived sessions silently survive revocation. In `CachedDbStore`, a cache-miss `load` can re-cache a concurrently revoked session (no invalidation epoch), and `session_layer` calls `DbStore::save` (unconditional `upsert`) on dirty sessions at response exit, resurrecting a concurrently revoked session. Default 300 s TTL also bounds cross-process revocation staleness.
   - **Fix:** In `RedisStore::save`, only *extend* `user_key` TTL (never shorten it) and `SREM` the token hash in `destroy`. In `CachedDbStore`, track an invalidation epoch checked before inserting in `load`, use `UPDATE ... WHERE id = ?` (not `upsert`) for non-fresh sessions in `session_layer`, and consider a shorter default TTL for multi-replica deployments.

6. [ ] **[HIGH] umbral-core (orm) — secret, `Masked<T>`, and `private` columns leak via `DynQuerySet::select_related_dyn` / `fetch_related_as_json_by_pk` (and REST `?include=`)**
   - **Location:** `crates/umbral-core/src/orm/dynamic.rs:2540`, `5349`; `crates/umbral-core/src/orm/queryset/hydration.rs:873`, `993`, `1011`; `plugins/umbral-rest/src/lib.rs:2003`, `2031`, `6750-6753`
   - **Mechanism & impact:** `hydrate_select_related_into` bypasses `DynQuerySet::may_serialize()` and calls `fetch_related_as_json_by_pk` (`SELECT *` / all columns, no `is_secret_column` or `col.private` filter). In `umbral-rest`, `?include=<fk>` (up to depth 3) calls `apply_overrides_depth`, which strips only explicit `.hide()` calls and `HARD_DENIED_FIELDS` (`["password_hash"]`), leaking `#[umbral(secret)]`, `Masked<T>` ciphertext, and `#[umbral(private)]` fields from related models.
   - **Fix:** Add a redacting dynamic relation loader (filtering both SELECT list and decoder by `!is_secret_column(col) && !col.private`), keeping unredacted `fetch_related_as_json_by_pk` strictly for typed `HydrateRelated` hydration. In `umbral-rest::apply_overrides_depth`, also strip `is_secret_column(col)` and unlocked `col.private` columns.

7. [ ] **[HIGH] umbral-core (db) — `apply_session_vars` sets unvalidated GUC names session-wide but skips `RESET` on reuse (persistent cross-tenant RLS/session-var leak)**
   - **Location:** `crates/umbral-core/src/db.rs:781` (`is_valid_guc_name`), `834-865` (`apply_session_vars`, specifically `:852`)
   - **Mechanism & impact:** `exec_batched_set_config` binds any GUC name PostgreSQL accepts (including multi-dot names like `app.ctx.tenant_id`), while `apply_session_vars` only runs `RESET {name}` when `is_valid_guc_name(&name)` passes (`split_once('.')` rejects names with multiple dots or hyphens). Such a GUC is set session-wide (`is_local = false`), tracked in `UMBRAL_GUC_NAMES`, and silently skipped from `RESET` on every subsequent pool reuse — sticking the prior tenant/user variable on the connection.
   - **Fix:** Validate every GUC name with `is_valid_guc_name` *before* calling `exec_batched_set_config` (returning `Err(sqlx::Error::Configuration(...))` on invalid names), and prefer resetting stale GUCs via parameterized `SELECT set_config(u.k, NULL, false) FROM unnest($1::text[]) AS u(k)`.

8. [ ] **[HIGH] umbral-core (db) — predictable temp file path, TOCTOU race, and default permissions for in-memory SQLite pools**
   - **Location:** `crates/umbral-core/src/db.rs:991-1010` (`sqlite_options`, specifically `:1001-1006`)
   - **Mechanism & impact:** `sqlite::memory:` / `mode=memory` creates `temp_dir().join(format!("umbral_mem_{}_{n}.sqlite", std::process::id()))`, removes any existing file, then opens it. On shared systems, the predictable path allows symlink/pre-creation races between `remove_file` and open, default umask can make the file world-readable (`0644`), and files are never cleaned up on drop/close.
   - **Fix:** Create a private `0700` directory with `tempfile::TempDir::new()` or create each file atomically with `tempfile::Builder::new().prefix("umbral_mem_").suffix(".sqlite").tempfile()` (`O_EXCL`, `0600`), retaining the handle for cleanup.

9. [ ] **[HIGH] umbral-rest — `?include=`, `?expand=`, and reverse-FK `EXISTS` filters bypass exposure, permission, and object-scope checks**
   - **Location:** `plugins/umbral-rest/src/lib.rs:6753-6848` (`fetch_rows_annotated`, `parse_include`), `6906-7015` (`apply_expand`); `plugins/umbral-rest/src/filtering.rs:301-358` (`parse_filters_extended`)
   - **Mechanism & impact:** `?include=<fk>`, `?expand=<rel>`, and reverse-FK `EXISTS` filters query target/child tables without checking `cfg.allow(target)`, `cfg.permission_for(target)`, or `object_scope` on the target table (and `apply_expand` has no row ceiling). Non-secret fields of `#[umbral(internal)]`, `.exclude(...)`d, `IsStaff`, or tenant-scoped tables leak or can be probed through any exposed parent model.
   - **Fix:** Validate every hop in `parse_include`, every target in `apply_expand`, and every child table in `reverse_groups` against `cfg.allow`, `cfg.permission_for`, and `cfg.object_scope_hook` (fail closed on `DenyAll`). Enforce a row ceiling on `apply_expand`.

10. [ ] **[HIGH] umbral-graphql — relation resolvers bypass the target model's `expose_if` access guard**
    - **Location:** `plugins/umbral-graphql/src/schema.rs:318-357` (forward FK), `369-443` (reverse FK / O2O), `450-516` (`.nested` aliases), `522-569` (M2M)
    - **Mechanism & impact:** Top-level resolvers enforce `crate::guard(&ctx, access, &meta)`, but relation field resolvers do not invoke `crate::guard(&ctx, target.access.as_ref(), &target.meta)` before querying `Loaders`. Any caller authorized to read a public model `A` can traverse `A -> B` and read a restricted model `B`.
    - **Fix:** Enforce `crate::guard(&ctx, target.access.as_ref(), &target.meta)?` (or soft-deny to `None`/empty list) in every forward-FK, reverse-FK, `.nested`, and M2M resolver before calling `Loaders`.

11. [ ] **[HIGH] umbral-admin — non-superuser staff with `change_auth_user` can reset a superuser's password (privilege escalation)**
    - **Location:** `plugins/umbral-admin/src/api/records.rs:240-258` (`update`), `plugins/umbral-admin/src/api/password.rs:196-226` (`set`)
    - **Mechanism & impact:** `records::update` restricts `privileged` columns (`is_staff`, `is_superuser`) to superusers, but `password::set` updates `pw_col` without checking whether the target account has `is_superuser = true`. Any non-superuser staff holding `auth.change_auth_user` can reset a superuser's password and log in as that superuser.
    - **Fix:** Read the target user's `is_superuser` flag before `update_server_column` in `password::set` (and in `records::update` / `records::delete` for `AuthUser`) and return `ApiError::Forbidden` if `target.is_superuser && !cx.user.is_superuser`.

12. [ ] **[HIGH] umbral-admin — `AdminModel::password_field(...)` bypassed in callers still using `is_hidden_column` / `is_queryable_col`**
    - **Location:** `plugins/umbral-admin/src/api/inline_rows.rs:110,429`; `labels.rs:232-265,318-339`; `list.rs:79,321`; `palette.rs:97,120`; `rows.rs:37-43,91,145` (also via `action_runner.rs:370,386`); `catalog.rs:165,272,315`; `schema_model.rs:132,136`; `records.rs:515`; `uploads.rs:383,437,768`
    - **Mechanism & impact:** If `password_field("<col>")` names a column lacking `#[umbral(secret)]`/`#[umbral(private)]` and not matching a hard-denied name, `inline_rows` still exposes and lets callers write it; `label_for_row`/`existing_labels`/`related_labels`/`palette::search` can emit it as a record label; `rows::is_queryable_col` allows `?filter_<pw_col>=...` and `?search=...` (blind extraction oracle); `catalog.rs` and `schema_model.rs` still describe it.
    - **Fix:** Thread `password_field: Option<&str>` through all listed callers (replacing `is_hidden_column` with `is_hidden_for`, restricting `select_cols`, and excluding `password_field` in `is_queryable_col` / `filterable` / `effective_search_fields_owned` / `list_queryset`). Also warn or fail at boot if a `password_field` column lacks `#[umbral(secret)]` / `#[umbral(noform)]`.

13. [ ] **[HIGH] umbral-graphql / umbral-rest / umbral-core — owner column mutable on `update` and missing child `owned_by` check on nested upserts**
    - **Location:** `plugins/umbral-graphql/src/mutation.rs:860-955` (`update<T>`), `592` (`GraphqlNestedGate::check_update`); `crates/umbral-core/src/orm/nested.rs:1104-1160` (`upsert_child`); `plugins/umbral-rest/src/lib.rs:6049-6184` (`update_impl`), `5330-5382` (`bulk_update`)
    - **Mechanism & impact:** GraphQL and REST enforce/inject `owner_field` on create, but neither strips or locks `owner_field` on update (allowing ownership reassignment). In `upsert_child`, updating an existing nested child checks only `anchor.fk_col == parent_pk`, not the child's own `owned_by` scope.
    - **Fix:** Strip or reject modifications to `owner_field` on updates in `update<T>`, `update_impl`, `bulk_update`, and `NestedWriteGate::strip_hidden` (on updates). Add a `scope_update` hook on `NestedWriteGate` and AND it into `upsert_child`.

---

## MEDIUM (19)

14. [ ] **[MEDIUM] umbral-oauth — non-atomic OAuth `state` consumption enables concurrent callback replay (and lacks short flow expiry)**
    - **Location:** `plugins/umbral-oauth/src/routes.rs:259-279`; `plugins/umbral-sessions/src/lib.rs:930-980`, `1529`
    - **Impact:** Under `session_layer`, `oauth_flow` is cleared only at middleware exit after `exchange_code` and `fetch_identity` complete, allowing concurrent callbacks with the same session cookie and `state` to race. `FlowState` also lacks a short TTL (lives for the full 14-day session).
    - **Fix:** Store OAuth flow state in a dedicated short-TTL record (5–10 min) consumed atomically via `DELETE ... WHERE state_hash = ? AND expires_at > now` before calling `exchange_code`. Verify `current_session_user_id(&headers) == flow.connect_user` on connect callbacks.

15. [ ] **[MEDIUM] umbral-auth — low entropy (40-bit) and unsalted SHA-256 storage for TOTP recovery codes**
    - **Location:** `plugins/umbral-auth/src/totp.rs:228-254` (`generate_recovery_codes`, `hash_recovery_code`)
    - **Impact:** 8-char Base32 codes (40 bits each) hashed with unsalted SHA-256 are feasible to crack offline on a DB leak and reveal duplicate codes across users.
    - **Fix:** Increase entropy to ≥80 bits (e.g., `XXXX-XXXX-XXXX-XXXX`) and hash with Argon2id or per-code salted/server-peppered HMAC-SHA256.

16. [ ] **[MEDIUM] umbral-auth — unvalidated `X-Forwarded-Proto` in reset links and unescaped HTML in 2FA reset email**
    - **Location:** `plugins/umbral-auth/src/auth_routes.rs:336-359` (`reset_url_base_with_path`), `1609` (`totp_forgot_h`); `plugins/umbral-auth/src/totp.rs:743-745` (`start_totp_reset`)
    - **Impact:** `X-Forwarded-Proto` is trusted verbatim when `app_url` is unset, and `start_totp_reset` interpolates `reset_url` and `user.username` directly into raw HTML. `totp_forgot_h` also hardcodes `"/auth/2fa/reset"` instead of honoring `RESET_PATH_OVERRIDE`.
    - **Fix:** Validate `X-Forwarded-Proto` strictly against `"http"`/`"https"` and only trust it when `trusted_proxy_hops > 0`. Render 2FA reset emails through an auto-escaping template or HTML-escape both values.

17. [ ] **[MEDIUM] umbral-sessions — `CookieStore` login rotation emits raw UUID cookie instead of AEAD blob; `login_user_id` clobbers other `Set-Cookie` headers**
    - **Location:** `plugins/umbral-sessions/src/lib.rs:1026,1057,1117,1529,1560,1586`; `plugins/umbral-sessions/src/cookie_store.rs:108` (`derive_key`)
    - **Impact:** `.insert(SET_COOKIE, ...)` clobbers sibling cookies (e.g., CSRF token cookie) and prevents `session_layer` from emitting the encrypted `CookieStore` blob on login. `derive_key` uses plain `SHA-256(secret)` without domain separation / HKDF.
    - **Fix:** Use `.append(SET_COOKIE, ...)`, defer emitting `Set-Cookie` to `session_layer` under `CookieStore`, and derive the AEAD key with HKDF + domain-separated info string.

18. [ ] **[MEDIUM] umbral-core — `post_delete:<table>` signal payloads from `RETURNING *` strip only `SIGNAL_SKIP_FIELDS`, not `is_secret_column`**
    - **Location:** `crates/umbral-core/src/orm/dynamic.rs:1484-1493`; `crates/umbral-core/src/orm/queryset/mod.rs:4652-4666`; `crates/umbral-core/src/orm/queryset/tx.rs:446-459`; `crates/umbral-macros/src/lib.rs:4020-4028`
    - **Impact:** Models with `#[umbral(secret)]`, `Masked<T>`, or `password_hash` lacking a duplicate `#[umbral(signal_skip)]` leak those values into `post_delete:<table>` signal subscribers (e.g., realtime broadcasts/webhooks).
    - **Fix:** Strip `is_secret_column(col)` in all three delete paths and automatically include `is_secret_column` fields when generating `SIGNAL_SKIP_FIELDS`.

19. [ ] **[MEDIUM] umbral-core (orm/dynamic) — `insert_form` / `update_form` (and `*_in_tx`) do not enforce `noform`, `noedit`, or `orm::cleaners` in core**
    - **Location:** `crates/umbral-core/src/orm/dynamic.rs:1855` (`build_update_form_query`), `2171` (`build_insert_form_query`)
    - **Impact:** Direct callers passing an incomplete `skip` slice can mass-assign `noform` or mutate `noedit` columns, and custom `orm::cleaners::apply` hooks are skipped on all form writes.
    - **Fix:** Enforce `col.noform` and `settle_noedit` inside core (with an explicit server-column override for server-hashed password creation) and call `orm::cleaners::apply`.

20. [ ] **[MEDIUM] umbral-storage — `FsStorage` lacks symlink-escape protection for direct storage operations**
    - **Location:** `plugins/umbral-storage/src/media.rs:242`, `512-655`
    - **Impact:** Only HTTP `ServeDir` goes through `SymlinkGuardService`; direct `FsStorage` read/write/stat/delete (proxy, thumbnails, `prune-media`) validates keys syntactically only and follows symlinks placed under the storage root.
    - **Fix:** Verify no existing path component is a symlink (`symlink_metadata`) and canonicalized target/parent `starts_with(&canonical_root)`; on Unix open leaf files with `O_NOFOLLOW`.

21. [ ] **[MEDIUM] umbral-storage — `signed_media_url` / `signed_request_ok` silently fall back to empty HMAC key `""`**
    - **Location:** `plugins/umbral-storage/src/media_gate.rs:38,76-86,107-125`
    - **Impact:** When settings are uninitialized or `secret_key` is empty, signed media URLs are verified against `HMAC-SHA256("", ...)`, making them trivially forgeable. `key_for_path` also falls back to `.unwrap_or(path)` if `mount_prefix` doesn't match.
    - **Fix:** Fail closed (`return false` / error) when `secret_key.trim().is_empty()`, and enforce a `/` boundary check in `key_for_path`.

22. [ ] **[MEDIUM] umbral-core / umbral-cli — `umbral audit scrub` has erasure-resurrection race, allows overwriting `_` sentinel keys, unbounded scan, silent malformed-JSON skip, and runs `on_ready` on `--dry-run`**
    - **Location:** `crates/umbral-core/src/orm/audit.rs:837,853`; `crates/umbral-cli/src/lib.rs:428,648`
    - **Impact:** Reading all rows into memory and updating by PK alone can overwrite a concurrent `erase_record_values` sentinel (`{"_erased":true}`) back with old PII; `--column _erased` corrupts sentinels; malformed JSON is skipped silently; `"audit"` is missing from `builtin_needs_ready`'s `false` arm so `--dry-run` triggers plugin `on_ready` hooks.
    - **Fix:** Keyset-paginate (`id > last_id LIMIT 500`), use CAS (`AND changes = <old_changes>` skipping `_erased`), reject `_`-prefixed keys, validate `table`/`column` against `registered_models()`, report unparseable rows in `ScrubReport`, and add `"audit"` to `builtin_needs_ready`'s `false` arm.

23. [ ] **[MEDIUM] umbral-core (db) — Postgres TLS mode is not enforced (silent plaintext downgrade when `sslmode` is omitted)**
    - **Location:** `crates/umbral-core/src/db.rs:815` (`pg_connect_options`); `crates/umbral-core/src/check.rs`
    - **Impact:** Although `tls-rustls-aws-lc-rs` is now enabled, `PgConnectOptions` defaults to `sslmode=prefer`, opportunistically downgrading non-TLS/MITM connections to cleartext without warning in `Environment::Prod`.
    - **Fix:** Add a `check.rs` warning/error in `Environment::Prod` for non-loopback Postgres hosts when `sslmode` is `Disable`/`Prefer`/`Allow`.

24. [ ] **[MEDIUM] umbral-graphql — `<models>Connection` allows `orderBy` and cursor keyset comparisons on un-unlocked `allow_private_if` columns**
    - **Location:** `plugins/umbral-graphql/src/connection.rs:108-140,289-294`; `plugins/umbral-graphql/src/schema.rs:86-88`
    - **Impact:** `ORDER BY <private_col>` and client-crafted cursor keyset comparisons still run when the caller does not hold the unlock, creating an ordering / binary-search oracle.
    - **Fix:** Check `unlocks.for_table(&e.meta.table)` before accepting a `col.private` sort column, returning the same generic error.

25. [ ] **[MEDIUM] umbral-graphql — `fetch_list_projected` and `connection.rs` leak raw database errors**
    - **Location:** `plugins/umbral-graphql/src/loader.rs:387-390`; `plugins/umbral-graphql/src/connection.rs:347`
    - **Impact:** Forwards `e.to_string()` directly to GraphQL clients, exposing backend schema/constraint details.
    - **Fix:** Log via `tracing::error!` and return `"database error"` with code `"database_error"`.

26. [ ] **[MEDIUM] umbral-graphql — complexity limit does not weight list/connection multipliers (`limit: 200`)**
    - **Location:** `plugins/umbral-graphql/src/schema.rs:209-210,706-711`
    - **Impact:** `limit_complexity(500)` weights list/connection fields as 1 regardless of `limit`/`first`, allowing shallow nested queries to fan out large in-memory row sets; no default HTTP body-size cap on the GraphQL router.
    - **Fix:** Add `.complexity(...)` multipliers factoring in `limit`/`first` and set a sensible default body limit on the GraphQL router.

27. [ ] **[MEDIUM] umbral-rest — `action_by_dispatch` queries the DB before permission and throttle checks**
    - **Location:** `plugins/umbral-rest/src/lib.rs:6480-6531`
    - **Impact:** If `Action::Custom(lookup_field)` is stricter than `Action::Retrieve`, probing values distinguishes existing (`401`/`403`) vs missing (`404`) records and triggers unthrottled DB queries on misses.
    - **Fix:** Run `cfg.gate` and `cfg.gate_throttle` before executing `fetch_rows`.

28. [ ] **[MEDIUM] umbral-rest / umbral-admin — CSV formula injection in `csv_cell` (and partial neutralization in `widgets.rs:csv_field`)**
    - **Location:** `plugins/umbral-rest/src/lib.rs:4793-4801`; `plugins/umbral-admin/src/widgets.rs:1349-1364`
    - **Impact:** `GET /api/<table>/?format=csv` emits leading `=`, `+`, `-`, `@`, `\t`, `\r` verbatim; `widgets.rs:csv_field` omits leading `\t`/`\r` and leading whitespace before trigger chars.
    - **Fix:** Prefix cells whose trimmed start matches `=`, `+`, `-`, `@`, `\t`, or `\r` with `'` in both helpers.

29. [ ] **[MEDIUM] umbral-rest — `build_predicate_for_table` calls `escape_like_literal` without `.escape('\\')`**
    - **Location:** `plugins/umbral-rest/src/filtering.rs:421-432`
    - **Impact:** On SQLite, `\%` and `\_` in reverse-FK `EXISTS` filters behave as literal backslash + wildcard instead of escaped literals.
    - **Fix:** Use `.like(sea_query::LikeExpr::new(pat).escape('\\'))` on lines 423, 427, and 431.

30. [ ] **[MEDIUM] umbral-security — single-`Cookie`-header parsing, loose `is_bearer_exempt`, and unbound CSRF tokens in `production_hardened()`**
    - **Location:** `plugins/umbral-security/src/lib.rs:306-318,584-594,861,1015`
    - **Impact:** `headers.get(COOKIE)` ignores additional `Cookie` headers (HTTP/2 allows multiple), `is_bearer_exempt` checks `contains_key(AUTHORIZATION)` rather than a `Bearer ` scheme, and `production_hardened()` leaves `session_bind_cookie: None`.
    - **Fix:** Iterate `headers.get_all(COOKIE)` via a shared helper, require an ASCII case-insensitive `Bearer ` scheme with non-empty token, and set `session_bind_cookie: Some(SESSION_COOKIE.to_string())` in `production_hardened()`.

31. [ ] **[MEDIUM] umbral-rls — `drop_undeclared_policies` omits `schemaname = current_schema()` and `tenants` mode only warns**
    - **Location:** `plugins/umbral-rls/src/lib.rs:297-307,372-415,497-500`
    - **Impact:** In multi-schema DBs, policy names from other schemas sharing a table name can cause unintended `DROP POLICY IF EXISTS` in `current_schema()`. With `umbral-tenants`, `on_ready` only warns even in `Environment::Prod`.
    - **Fix:** Add `AND schemaname = current_schema()` to the `pg_policies` query, schema-qualify DDL statements, and consider failing closed in `Environment::Prod` when `umbral-tenants` is active.

32. [ ] **[MEDIUM] umbral-auth — minor timing discrepancy on `/2fa/forgot` (and `/password-forgot`)**
    - **Location:** `plugins/umbral-auth/src/totp.rs:719-760`; `plugins/umbral-auth/src/challenge.rs:367-400`
    - **Impact:** Response bodies are identical (`202`), but inline DB insert + `active_mailer().send(...).await` only run when the account exists (and has 2FA enabled).
    - **Fix:** Offload mail dispatch to a background task queue (`umbral_tasks::auth_mailer()`).

---

## LOW (10)

33. [ ] **[LOW] umbral-auth — unredacted `Debug` (and `PlaintextToken::Display`) on secret-bearing structs**
    - **Location:** `plugins/umbral-auth/src/totp.rs:50,72,381`; `token.rs:78,152-158`; `challenge.rs:31`; `lib.rs:367-398`
    - **Fix:** Replace `#[derive(Debug)]` with manual `Debug` impls redacting secret/hash fields (matching `TokenSet` and `CookieStore`).

34. [ ] **[LOW] umbral-auth — non-constant-time hash comparison in `verify_email`**
    - **Location:** `plugins/umbral-auth/src/challenge.rs:293`
    - **Fix:** Use a shared constant-time `ct_eq` helper across `totp.rs`, `challenge.rs`, and `umbral-oauth`.

35. [ ] **[LOW] umbral-oauth — callback/provider/return-URL hardening gaps**
    - **Location:** `plugins/umbral-oauth/src/policy.rs:113-117`; `routes.rs:367-376`; `providers/google.rs:89-95,134-174`; `providers/github.rs:95-98,143-181`; `lib.rs:334-345`; `models.rs:59-64`
    - **Fix:** Filter `is_active = true` in `mint_login_token` and rule 2; drop raw serde error text from `parse_identity`/`parse_user` and call `.error_for_status()`; reject `next` URLs with embedded userinfo and warn on bare-origin allowlist entries; add `signal_skip` to `SocialAccount` token fields.

36. [ ] **[LOW] umbral-cli — `scaffold::random_dev_secret_key` uses non-CSPRNG `RandomState` and writes it to tracked `umbral.toml`**
    - **Location:** `crates/umbral-cli/src/scaffold.rs:350,1126`
    - **Fix:** Use an OS CSPRNG (32 random bytes), keep secrets only in gitignored `.env`, and consider a prod check rejecting scaffolded keys.

37. [ ] **[LOW] umbral-core (orm/dynamic) — `DynQuerySet::fetch_distinct_strings` bypasses `may_serialize()`**
    - **Location:** `crates/umbral-core/src/orm/dynamic.rs:1312`
    - **Fix:** Return `Ok(Vec::new())` when `!self.may_serialize(col_meta)`.

38. [ ] **[LOW] umbral-core / umbral-cli — destructive migration gate gaps (`RunSql` classification and bare migration IDs in `UMBRAL_ALLOW_DESTRUCTIVE_MIGRATIONS`)**
    - **Location:** `crates/umbral-core/src/migrate.rs:4125-4220,4229`; `crates/umbral-cli/src/lib.rs:1176`
    - **Fix:** Require `<plugin>/<migration>` (or `*`) in `is_env_preapproved` (drop bare `entry == migration` match) and require explicit review/opt-in for `Operation::RunSql` during `auto_migrate_on_serve`.

39. [ ] **[LOW] umbral-storage — `S3StorageBuilder::credentials` silently falls back to ambient AWS credentials on invalid explicit credentials**
    - **Location:** `plugins/umbral-storage/src/s3.rs:242-260`
    - **Fix:** Return `Err(...)` from `build()` when explicit credentials were supplied but failed construction.

40. [ ] **[LOW] umbral-admin / umbral-rls — parser and driver error strings echoed in responses**
    - **Location:** `plugins/umbral-admin/src/api/{session.rs:41-43,records.rs:1203-1205,action_runner.rs:230-232,list.rs:64,options.rs:230,dashboard.rs:394,uploads.rs:173}`, `error.rs:68`; `plugins/umbral-rls/src/status.rs:489-500`
    - **Fix:** Log details server-side and return static generic error messages to callers.

41. [ ] **[LOW] umbral-admin — `inline_rows::prepare` reads stored `noedit`/`nolink` values before verifying row ownership**
    - **Location:** `plugins/umbral-admin/src/api/inline_rows.rs:348-356`
    - **Fix:** Run `check_ownership` before `validate_rows` and skip validation for rows that fail ownership checks.

42. [ ] **[LOW] Defense-in-depth hardening across admin, rest, graphql, and security**
    - **Locations & fixes:**
      - `plugins/umbral-admin/src/api/uploads.rs:67-73,268-271,365-368`: remove `"image/svg+xml"` from default `IMAGE_TYPES` (opt-in) or sanitize SVG uploads.
      - `plugins/umbral-admin/src/api/dashboard.rs:514-525`: add `X-Content-Type-Options: nosniff` directly on dashboard CSV export.
      - `plugins/umbral-rest/src/lib.rs:3878-3885`: gate `X-Forwarded-Proto` in `request_origin` on `trusted_proxy_hops > 0`.
      - `plugins/umbral-graphql/src/lib.rs:885-907`: parse WebSocket `Origin` with `url::Url` (scheme + host + effective port) and reject missing `Origin` under cookie auth.
      - `plugins/umbral-admin/src/api/file_url.rs:80-82,152-155`: reject empty/whitespace `secret_key`.
      - `plugins/umbral-security/src/lib.rs:268`: consider omitting default `Server: umbral` header.

---

## Verified Clean in This Audit
- **`spa.rs` (`siteTitle` injection):** JSON-encoded then HTML-attribute-escaped into `<meta name="umbral-admin" content="...">`; parsed via `JSON.parse` and rendered as React JSX text.
- **`push_i64_ascii` (`i64::MIN`):** `wrapping_neg() as u64` produces `"-9223372036854775808"` with zero overflow/panic; `0` and `i64::MAX` verified.
- **`write_{sqlite,pg}_col_json`:** Only emits columns from `visible_select_cols()` (`may_serialize()`), falls back to `reveal_value` for masked/complex types, guards floats with `is_finite()`.
- **`from_{sqlite,pg}_row_indexed` column order:** Every call site projects `T::FIELDS` in exact declaration order; `.only()` is rejected; macro disables override on flattened bases, `#[sqlx(...)]` attrs, and skipped relation fields.
- **`umbral-graphql` `noedit` in nested upserts:** Core `DynQuerySet::update_json_in_tx` runs `settle_noedit` on every existing row update, refusing `noedit` changes.
- **`AssertSqlSafe` sites:** Scoped ORM/DB sites use `sea_query` bound parameters and validated column names (except Finding #7 GUC validation order).
- **CSPRNG & secret lengths:** TOTP secrets (160-bit), challenge/reset/bearer tokens (256-bit), PKCE verifiers (32 bytes, S256 only), and session tokens (UUID v4) all use OS CSPRNG.
- **Challenge purpose scoping:** `PURPOSE_TOTP_LOGIN`, `PURPOSE_TOTP_RESET`, `PURPOSE_PASSWORD_RESET`, and `PURPOSE_EMAIL_VERIFY` are strictly filtered on every lookup.
- **TOTP comparison:** `verify_totp` uses constant-time `ct_eq` across the full `±1` step window.
- **`S3Storage::checked_object_key` & `prune_media`:** Every S3 op calls `check_key`; `prune_media` keyset-paginates, verifies `NotFound` via `retrieve_stream`, and deletes with `ID AND KEY`.
- **`Settings` Debug redaction:** Masks `database_url`, `databases` userinfo, `secret_key`, and all `extra` values.
- **`umbral-rls` baseline:** Emits `ENABLE` + `FORCE ROW LEVEL SECURITY` in one transaction, fails closed on SQLite in Prod, escapes identifiers with `escape_ident`.
