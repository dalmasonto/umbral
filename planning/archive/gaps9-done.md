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
