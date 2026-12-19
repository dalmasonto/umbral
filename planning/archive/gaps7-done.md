# gaps7 — archived (done)

Entries archived from `planning/gaps7.md`.

## 2026-12-19

1. [x] **[CRITICAL] umbral-storage — media proxy passes unvalidated decoded keys to the backend (arbitrary file read)** — made `media_gate::key_for_path` return `Option<String>` and fail closed via `is_safe_key` (rejecting empty, leading `/`, `..` segments, `\`, NUL, and invalid UTF-8); both FS gate and non-FS proxy return `403` on `None`. Verified by `media_gate::tests::key_for_path_rejects_traversal_absolute_backslash_nul_and_bad_utf8`.

13. [x] **[HIGH] umbral-auth — throttle keys bypass username normalization (brute-force budget bypass)** — normalized usernames via `crate::normalize_username` in `login_key` and emails via `crate::normalize_email` in `email_action_key` (`plugins/umbral-auth/src/throttle.rs`). Verified by `throttle::tests::login_and_email_keys_normalize_case_and_whitespace` and `login_throttle_shares_budget_across_case_variants_and_sets_retry_after`.

21. [x] **[HIGH] umbral-rls — every INSERT policy renders invalid DDL** — updated `RlsPlugin::render_policy_sql` to branch by `Action`: `Insert` emits `WITH CHECK` only (reusing `using` if `with_check` is unset), `Select`/`Delete` emit `USING` only, `Update`/`All` keep both. Verified by `tests::render_policy_with_check_emits_with_check_clause`, `render_insert_policy_without_with_check_uses_using_as_check`, and `render_select_and_delete_policies_omit_with_check`. (Same root cause as `gaps8 #7`.)

45. [x] **[MEDIUM] umbral-core — SQLite duplicate-PK code `1555` missing from `classify_sql_error`** — added `"1555"` to the `"2067"` arm in `crates/umbral-core/src/orm/validation.rs`. Verified by `validation::tests::sqlite_primary_key_clash_maps_to_unique_violation`. (Same root cause as `gaps8 #4`.)
