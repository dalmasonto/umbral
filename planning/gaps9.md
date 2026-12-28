# gaps9 — deep security review (filed 2026-12-29)

Source: three parallel defensive source-code security audits of `main` (`1059980a`) covering:
1. Auth, 2FA (TOTP), OAuth, and Sessions (`umbral-auth`, `umbral-oauth`, `umbral-sessions`)
2. Core ORM, Audit, DB, TLS, Storage, and CLI (`umbral-core`, `umbral-macros`, `umbral-storage`, `umbral-cli`)
3. Web APIs and Security/RLS (`umbral-admin`, `umbral-rest`, `umbral-graphql`, `umbral-security`, `umbral-rls`)

Conventions (same as `gaps8.md`): `[ ]` = open. Numbers are stable identifiers; never renumber or reuse them. Append new entries at the end (`max + 1`). When closing, archive the full write-up to `planning/archive/gaps9-done.md` under the same number and leave a one-line `[x] … — archived` stub in place.

**Summary:** **0 open findings** — **42 of 42 closed and archived** in `planning/archive/gaps9-done.md` (2 CRITICAL, 11 HIGH, 19 MEDIUM, 10 LOW).

---

## CRITICAL (2)

1. [x] [CRITICAL] umbral-auth — gate HTML form login `do_login` on TOTP 2FA challenge — archived

2. [x] [CRITICAL] umbral-oauth — gate `oauth_callback` on TOTP 2FA challenge — archived

---

## HIGH (11)

3. [x] [HIGH] umbral-auth — add `totp_attempts` throttle, defer `login_throttle_clear`, invalidate prior challenges — archived

4. [x] [HIGH] umbral-auth — atomic conditional UPDATEs & transactions for TOTP, recovery codes, and challenges — archived

5. [x] [HIGH] umbral-sessions — `RedisStore` TTL extend + `SREM`, `CachedDbStore` epoch, `update_existing` in `session_layer` — archived

6. [x] [HIGH] umbral-core / umbral-rest — redact secret, `Masked<T>`, and `private` columns in `select_related_dyn` & REST `?include=` — archived

7. [x] [HIGH] umbral-core (db) — `apply_session_vars` GUC validation before `set_config` & parameterized reset — archived

8. [x] [HIGH] umbral-core (db) — private `0700`/`0600` temp file with cleanup for in-memory SQLite pools — archived

9. [x] [HIGH] umbral-rest — enforce `allow`, `permission_for`, `object_scope_hook` on `?include=`, `?expand=`, and reverse-FK `EXISTS` — archived

10. [x] [HIGH] umbral-graphql — enforce target model `expose_if` guard in all relation resolvers — archived

11. [x] [HIGH] umbral-admin — `ensure_can_modify_user` blocks non-superuser staff from modifying/resetting superusers — archived

12. [x] [HIGH] umbral-admin — thread `password_field` via `is_hidden_for`/`is_queryable_col_for` across admin callers — archived

13. [x] [HIGH] umbral-graphql / umbral-rest / umbral-core — lock `owner_field` on update & add `NestedWriteGate::scope_update` in `upsert_child` — archived

---

## MEDIUM (19)

14. [x] [MEDIUM] umbral-oauth — 10-min flow TTL, atomic `take_data` + claim consume, `connect_user` check — archived

15. [x] [MEDIUM] umbral-auth — 80-bit `XXXX-XXXX-XXXX-XXXX` recovery codes + peppered HMAC-SHA256 — archived

16. [x] [MEDIUM] umbral-auth — validate `X-Forwarded-Proto`, honor `RESET_PATH_OVERRIDE`, HTML-escape 2FA reset email — archived

17. [x] [MEDIUM] umbral-sessions — `.append(SET_COOKIE)`, `CookieStore` defer, HKDF-SHA256 `derive_key` — archived

18. [x] [MEDIUM] umbral-core — strip `is_secret_column` in `post_delete` paths and auto-include in `SIGNAL_SKIP_FIELDS` — archived

19. [x] [MEDIUM] umbral-core (orm/dynamic) — enforce `noform`, `settle_noedit`, `orm::cleaners::apply` in `insert_form`/`update_form` — archived

20. [x] [MEDIUM] umbral-storage — `FsStorage` symlink-escape protection and canonical containment — archived

21. [x] [MEDIUM] umbral-storage — `media_gate` fail closed on empty `secret_key` and enforce `/` boundary — archived

22. [x] [MEDIUM] umbral-core / umbral-cli — `audit scrub` pagination, CAS, sentinel guard, `invalid_json`, `builtin_needs_ready` — archived

23. [x] [MEDIUM] umbral-core (db) — `check.rs` warning for insecure Postgres `sslmode` in `Prod` — archived

24. [x] [MEDIUM] umbral-graphql — check `unlocks.for_table` before allowing `orderBy` on `col.private` — archived

25. [x] [MEDIUM] umbral-graphql — sanitize raw DB errors in `fetch_list_projected` and `connection.rs` — archived

26. [x] [MEDIUM] umbral-graphql — `ListComplexityGuard` list/connection multipliers & 1 MiB `DefaultBodyLimit` — archived

27. [x] [MEDIUM] umbral-rest — run `gate` and `gate_throttle` before `fetch_rows` in `action_by_dispatch` — archived

28. [x] [MEDIUM] umbral-rest / umbral-admin — prefix leading formula triggers (incl. `	`/`
`/whitespace) with `'` in CSV helpers — archived

29. [x] [MEDIUM] umbral-rest — add `.escape('\')` on `LIKE` in `build_predicate_for_table` — archived

30. [x] [MEDIUM] umbral-security — iterate `get_all(COOKIE)`, strict `Bearer ` scheme, `session_bind_cookie` in `production_hardened()` — archived

31. [x] [MEDIUM] umbral-rls — scope `drop_undeclared_policies` to `schemaname = current_schema()` — archived

32. [x] [MEDIUM] umbral-auth — offload `/2fa/forgot` and `/password-forgot` mail dispatch via `tokio::spawn` — archived

---

## LOW (10)

33. [x] [LOW] umbral-auth — manual redacting `Debug` impls on secret-bearing structs — archived

34. [x] [LOW] umbral-auth — constant-time `ct_eq` in `verify_email` — archived

35. [x] [LOW] umbral-oauth — `is_active` checks, `.error_for_status()`, drop raw serde errors, reject userinfo in `next`, `signal_skip` — archived

36. [x] [LOW] umbral-cli — OS CSPRNG `random_token_hex(32)` for scaffold secret key, keep only in `.env` — archived

37. [x] [LOW] umbral-core (orm/dynamic) — gate `fetch_distinct_strings` on `may_serialize` — archived

38. [x] [LOW] umbral-core / umbral-cli — require `<plugin>/<migration>` in `is_env_preapproved` — archived

39. [x] [LOW] umbral-storage — `S3StorageBuilder::credentials` fails on invalid explicit credentials — archived

40. [x] [LOW] umbral-admin / umbral-rls — scrub raw parser/driver error strings to static messages — archived

41. [x] [LOW] umbral-admin — run `check_ownership` before `validate_rows` in `inline_rows::prepare` — archived

42. [x] [LOW] defense-in-depth cluster (SVG opt-in, CSV `nosniff`, `request_origin` `X-Forwarded-Proto`, WS `Origin`, `file_url` empty key, omit default `Server` header) — archived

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
