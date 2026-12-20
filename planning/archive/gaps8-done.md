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

## 2026-12-20

24. [x] **[FEATURE] umbral-core (orm/nested) / umbral-rest — idempotent nested & M2M object writes ("get-or-create by natural key") including inside `bulk_create`** — added opt-in `LookupSpec`, `LookupScope`, `LookupGate`, `has_object_relations`, `write_nested_tree_with_lookups`, `update_nested_tree_with_lookups`, `write_nested_tree_gated_with_budget`, and `NestedWriteGate::{lookup_keys, inject_owner, lookup_scope}` in `crates/umbral-core/src/orm/nested.rs` (derives `slug_from`, strips hidden fields, injects owner, scopes lookup SELECTs, guards inserts with `SAVEPOINT` retry on concurrent `UniqueViolation`, rejects secret/hard-denied/undeclared lookup keys, recursively resolves nested forward-FK objects, M2M ID/object arrays with deduplication, and reverse-FK child arrays). Added `validate_m2m_relations_in_tx` in `crates/umbral-core/src/orm/validation.rs` and M2M read-back hydration in `DynQuerySet::fetch_one_json_in_tx` (`crates/umbral-core/src/orm/dynamic.rs`). Exposed `ResourceConfig::lookup_by(&[&str])` in `plugins/umbral-rest/src/resource.rs` and wired `RestNestedGate` + `create`/`update_impl`/`bulk_create` (shared tx & batch-wide node budget) in `plugins/umbral-rest/src/lib.rs`. Verified by `nested_get_or_create` (6/6) plus all 11 existing `nested_*`, `bulk*`, and `m2m_writethrough` test suites (34/34 total).

3. [x] **[HIGH] umbral-cli (serve, Dev) — auto-migrate writes AND applies destructive migrations from whatever is on disk** — extracted `ensure_no_unsafe_pending(context)` in `crates/umbral-cli/src/lib.rs` (reusing `umbral::migrate::check_pending_safety()`) and gated `serve()` auto-migrate with it: refuses to boot when any pending destructive op (`DropTable`/`DropColumn`/`DropM2M`) is detected and removes any unsafe migration files `make()` just auto-wrote during that boot. (Verified by `umbral-cli` 60/60.)


5. [x] **[LOW] umbral-core (orm) — unbounded `Model::objects().fetch()` Dev-mode warning & callout (2026-12-20)** — added `#[track_caller]` to `QuerySet::fetch` and `Manager::fetch` (returning `impl Future` so caller file:line is captured cleanly on stable Rust), emitting a Dev-mode `tracing::warn!` when an unfiltered, un-limited `fetch()` exceeds `unbounded_fetch_warn_threshold()` (default `1000`, configurable via `set_unbounded_fetch_warn_threshold`), plus doc callouts for `Paginator`, `count()`/`aggregate()`, `try_for_each()`, and `ID.in_(ids)` hydration. Verified by `crates/umbral-core/tests/unbounded_fetch_and_table_collision.rs`.

21. [x] **[LOW] umbral-core (orm) — nullable `Option<SomeChoices>` support (2026-12-20)** — lifted the `Option<T>` rejection in `#[derive(Model)]` (`crates/umbral-macros/src/lib.rs`), unwrapping `option_inner_type` to emit `nullable = true`, `<Inner as ChoiceField>::VALUES`/`LABELS`, and `NullableStrCol<T>` (supporting `.is_null()` alongside `.eq()`). Verified round-trip, SQLite CHECK DDL, filtering, `DynQuerySet` validation, and `#[derive(Form)]` in `crates/umbral-core/tests/option_choices.rs`.

22. [x] **[LOW] umbral-auth — reserved table names & boot-time table collision check (2026-12-20)** — added `BuildError::DuplicateTableName` in `App::build()` (`crates/umbral-core/src/app.rs`) catching app/plugin table collisions (e.g. `auth_token`) at startup with `#[umbral(table = "...")]` guidance, and documented all built-in plugin reserved tables in `plugins/umbral-auth/src/token.rs` and `documentation/docs/v0.0.1/plugins/auth.mdx`. Verified by `crates/umbral-core/tests/unbounded_fetch_and_table_collision.rs`.

23. [x] **[LOW] umbral-cli (migrate) — destructive migration warning on `makemigrations` + ahead-of-time approval (2026-12-20)** — added `allow_destructive: bool` (omitted when false) to `MigrationFile`, `preapproved: bool` to `ClassifiedOp`, `UMBRAL_ALLOW_DESTRUCTIVE_MIGRATIONS` env var support, and `classify_file_safety()` (`crates/umbral-core/src/migrate.rs`); `makemigrations` now warns immediately when generating destructive ops, and `ensure_no_unsafe_pending` honors pre-approved migrations while still refusing unapproved drops. Verified by `crates/umbral-core/tests/unbounded_fetch_and_table_collision.rs` and `crates/umbral-cli/tests/migrate_destructive_gate.rs`.

26. [x] **[FEATURE] umbral-storage — automatic post-commit cascade-delete of attached files & thumbnail variants (2026-12-20)** — switched `umbral-storage` delete cleanup from `pre_delete` to post-commit `post_delete:<table>`, added `emit_post_delete_soft` tagging so soft-deletes leave blobs intact until hard-delete/purge, auto-discovered every registered model with `FileField`/`ImageField` columns in `StoragePlugin::on_ready` (deduplicated with explicit `.cleanup_on_delete::<M>()`, opt-out via `.without_auto_cleanup()`), and added automatic thumbnail/variant cleanup via `images::thumbnails(...)` and `.cleanup_variants(&[...])`. Verified by `plugins/umbral-storage/tests/cascade_delete.rs` (auto-cleanup on `delete_instance` & bulk `QuerySet::delete()`, soft-delete preservation + purge cleanup, rolled-back vs committed tx safety, and thumbnail variant removal).


16. [x] **[MEDIUM] umbral-core (orm) — ordering by a related model's column (2026-12-20)** — added `RelatedTarget<Owner, Target>` generalizing `ForeignKeyCol::to` and `NullableForeignKeyCol::to` to accept both `Predicate<Target>` and `OrderExpr<Target>` (including multi-hop chains like `a::B.to(b::C.to(c::NAME.asc()))` and nullable FKs), rendered in `QuerySet::build_query_for` as portable correlated scalar subqueries (never multiplying rows under `LIMIT`/`OFFSET` pagination or `filter_annotation` derived tables). Verified by `crates/umbral-core/tests/order_by_related.rs`.

18. [x] **[MEDIUM] umbral-core (orm) — multi-tenant `scope` column on `umbral_audit` (2026-12-20)** — added indexed nullable `scope` column to `umbral_audit`, `#[umbral(audited(scope = "<col>"))]` model attribute (`Model::AUDIT_SCOPE_FIELD`), task-local `with_audit_scope(...)`, session-var binding `set_audit_scope_session_var(...)`, and automatic `RouteContext::tenant()` fallback. Verified by `crates/umbral-core/tests/audit_scope_source_privacy.rs`.

19. [x] **[MEDIUM] umbral-core (orm) — per-field audit `skip`/`redact` & GDPR erasure helper (2026-12-20)** — added `#[umbral(audit = "skip" | "redact")]` (`Model::AUDIT_SKIP_FIELDS` / `AUDIT_REDACT_FIELDS`): `"skip"` omits the field from `changes` (suppressing no-op audit rows), `"redact"` records `"changed"` without values, and `umbral::orm::audit::erase_record_values` (+ `_in_tx`) scrubs historical `changes` to `{"_erased":true}` while preserving timeline metadata. Verified by `crates/umbral-core/tests/audit_scope_source_privacy.rs`.

20. [x] **[LOW] umbral-core (orm) — `source` origin column on `umbral_audit` (2026-12-20)** — added nullable `source` column to `umbral_audit` populated via `umbral::orm::audit::with_audit_source("web" | "api" | "job" | "cli" | ...)`. Verified by `crates/umbral-core/tests/audit_scope_source_privacy.rs`.
