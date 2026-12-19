# gaps8 — archived (done)

Entries archived from `planning/gaps8.md`.

## 2026-12-19

4. [x] **[MEDIUM] umbral-core (orm) — SQLite PRIMARY KEY clashes (extended code `1555`) are not mapped to `WriteError::UniqueViolation`** — added `"1555"` to the `"2067"` arm in `crates/umbral-core/src/orm/validation.rs`. Verified by `validation::tests::sqlite_primary_key_clash_maps_to_unique_violation`. (Dup of `gaps7 #45`.)

6. [x] **[HIGH] umbral-core (db) — session variables are not set on a new database connection's first query** — extracted `apply_session_vars(conn)` in `crates/umbral-core/src/db.rs` and wired it into both `after_connect` (fresh connections) and `before_acquire` (reused connections), updating `SESSION_VARS_IN_USE` and `UMBRAL_GUC_NAMES` on both paths.

7. [x] **[MEDIUM] umbral-rls — insert-only RLS policies produce SQL that Postgres refuses** — fixed `RlsPlugin::render_policy_sql` so `Action::Insert` emits `WITH CHECK` only (falling back to `using`), and `Select`/`Delete` omit `WITH CHECK`. Verified by `umbral-rls` unit tests. (Dup of `gaps7 #21`.)

8. [x] **[HIGH] umbral-core (orm) — `update_values` writes `Masked<T>` fields as plain text** — `build_update_for` now seals `Masked` columns via `ambient_seal` when `seal_masked = true` (enabled on both tx and non-tx `update_values`); `update_or_create` uses `update_values_inner(..., false)` to avoid double-sealing values already sealed by `Masked::serialize`.

10. [x] **[LOW] umbral-core (orm) — unique violation in `update_values` inside a transaction is not reported as `UniqueViolation`** — mapped SQL errors through `validation::classify_sql_error` in both `QuerySetTx::update_values` and `QuerySet::update_values_inner` (atomic and non-atomic, SQLite and Postgres).

11. [x] **[MEDIUM] umbral-core (orm) — `count()` keeps `ORDER BY`, which Postgres refuses** — added `rebuilt.clear_order_by()` in both `QuerySet::count` and `QuerySetTx::count`.

14. [x] **[HIGH] umbral-admin — admin sign-in has no rate limit (and `/api/auth/login` 429 omits `Retry-After`)** — exposed `umbral_auth::client_ip` and `login_throttle_check_decision`, enforced the throttle + clear-on-success in `umbral-admin` `login_post`, and emitted RFC 9110 `Retry-After` on throttled `429` responses in both `/api/auth/login` and `/admin/login`.

9. [x] **[MEDIUM] umbral-core (orm) — `Aggregate::sum` on integer columns fails to decode on Postgres** — updated `backend_pg::decode_agg` to decode widened Postgres integer `SUM`/`AVG` types (`i64` / `Decimal`). (Dup of `gaps7 #2`.)

12. [x] **[HIGH] umbral-oauth — OAuth sign-in always creates a new account, with no way to turn it off** — added `OAuthPlugin::allow_auto_create(bool)` (default `true`) and `policy::resolve_user_with_policy(..., allow_auto_create)` threaded through `routes.rs`; also fixed `refresh_tokens` to stop double-sealing `Masked` tokens after `gaps8 #8`.

13. [x] **[MEDIUM] umbral-security — CSRF exemption is by path only, not by how the request is authenticated** — added `SecurityConfig::csrf_exempt_bearer` (default `false`) and `SecurityPlugin::csrf_exempt_bearer(bool)` skipping CSRF only when `Authorization` is present and no session cookie is sent. Verified by `tests::bearer_exempt_skips_only_auth_header_without_session_cookie`.

17. [x] **[MEDIUM] umbral-core (orm) — audit table has no index on `(table_name, row_pk)` (or `at`)** — added `indexes: vec![vec!["table_name", "row_pk"], vec!["at"]]` to `audit_meta()` in `crates/umbral-core/src/orm/audit.rs`.
