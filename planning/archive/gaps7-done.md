# gaps7 — archived (done)

Entries archived from `planning/gaps7.md`.

## 2026-12-19

1. [x] **[CRITICAL] umbral-storage — media proxy passes unvalidated decoded keys to the backend (arbitrary file read)** — made `media_gate::key_for_path` return `Option<String>` and fail closed via `is_safe_key` (rejecting empty, leading `/`, `..` segments, `\`, NUL, and invalid UTF-8); both FS gate and non-FS proxy return `403` on `None`. Verified by `media_gate::tests::key_for_path_rejects_traversal_absolute_backslash_nul_and_bad_utf8`.

13. [x] **[HIGH] umbral-auth — throttle keys bypass username normalization (brute-force budget bypass)** — normalized usernames via `crate::normalize_username` in `login_key` and emails via `crate::normalize_email` in `email_action_key` (`plugins/umbral-auth/src/throttle.rs`). Verified by `throttle::tests::login_and_email_keys_normalize_case_and_whitespace` and `login_throttle_shares_budget_across_case_variants_and_sets_retry_after`.

21. [x] **[HIGH] umbral-rls — every INSERT policy renders invalid DDL** — updated `RlsPlugin::render_policy_sql` to branch by `Action`: `Insert` emits `WITH CHECK` only (reusing `using` if `with_check` is unset), `Select`/`Delete` emit `USING` only, `Update`/`All` keep both. Verified by `tests::render_policy_with_check_emits_with_check_clause`, `render_insert_policy_without_with_check_uses_using_as_check`, and `render_select_and_delete_policies_omit_with_check`. (Same root cause as `gaps8 #7`.)

45. [x] **[MEDIUM] umbral-core — SQLite duplicate-PK code `1555` missing from `classify_sql_error`** — added `"1555"` to the `"2067"` arm in `crates/umbral-core/src/orm/validation.rs`. Verified by `validation::tests::sqlite_primary_key_clash_maps_to_unique_violation`. (Same root cause as `gaps8 #4`.)

2. [x] **[HIGH] umbral-core — Postgres SUM/AVG decoding assumes the declared column type; PG widens integer aggregates** — updated `backend_pg::decode_agg` to decode widened types (`SUM(int2|int4)` → `i64`, `SUM(int8)` → `Decimal`→`i64`/string, `AVG(int*)` → `Decimal`→`f64`) and fixed the stale doc comment. (Same root cause as `gaps8 #9`.)

12. [x] **[HIGH] umbral-auth — change/reset password hash synchronously on async workers** — swapped `hash_password(...)` to `hash_password_async(...).await` in both `change_password` and `reset_password` (`plugins/umbral-auth/src/challenge.rs`).

22. [x] **[HIGH] umbral-sessions — `max_session_age` is not enforced on the request path** — enforced `max_session_age()` in `session_layer` right after `store.load` (destroys over-age record and falls through to fresh anonymous session).

23. [x] **[HIGH] umbral-sessions — failed session save returns success plus a cookie** — `session_layer` now logs error and returns `500 INTERNAL_SERVER_ERROR` immediately when `store.save` fails on a dirty session.

26. [x] **[HIGH] umbral-tasks — `task_timeout` never cancels the handler** — already superseded by the migration to `apalis::layers::TimeoutLayer` inside `ParallelizeLayer`, which wraps and drops `task_handler` inside the spawned task on timeout.

27. [x] **[HIGH] umbral-tasks — `periodic_admin_model()` lost its feature gate** — added `#[cfg(feature = "admin")]` on `periodic_admin_model()`. Verified with `cargo check -p umbral-tasks --no-default-features`.

14. [x] **[HIGH] umbral-graphql — CSRF guard misses the WS/SSE transports** — moved `route_layer(csrf_content_type_guard)` after WS/SSE route registration (covering SSE POSTs) and added an `Origin`-vs-`Host` check rejecting cross-origin WS upgrades with `403`.

15. [x] **[HIGH] umbral-graphql — `RowLoader` keeps the flat batch limit (`fetch_where_in`)** — dropped `.limit(crate::MAX_LIMIT)` from `fetch_where_in` (`plugins/umbral-graphql/src/loader.rs`) so batches above `MAX_LIMIT` distinct PKs never silently truncate.

16. [x] **[HIGH] umbral-macros — `#[derive(Dto)]` silently ignores `#[serde(flatten)]`** — updated `dto_field_serde` to return `Result<..., syn::Error>` and emit a hard compile error on `#[serde(flatten)]`.

17. [x] **[HIGH] umbral-realtime — aborted WS upgrades leak registrations until the cap is exhausted** — attached `ws.on_failed_upgrade(...)` in `plugins/umbral-realtime/src/ws.rs` reusing `deregister_with_presence` + `crate::dispatch_presence`.

18. [x] **[HIGH] umbral-rest — `.action_by` GET bypasses object-scope** — `action_by_dispatch` now authenticates and applies `object_scope(..., &Action::Retrieve)` before `fetch_rows`.

19. [x] **[HIGH] umbral-rest — nested child UPDATE never enforces the child's Update permission** — implemented `NestedWriteGate::check_update` on `RestNestedGate` mirroring `check_create` with `&Action::Update`.

20. [x] **[HIGH] umbral-rest — `.action_by`'s `resolved_row` is the raw fetch (output strips bypassed)** — `action_by_dispatch` now fetches with `unlocked_private`/`revealed_cols` and runs `cfg.apply_overrides` before constructing `ctx.resolved_row`.

25. [x] **[HIGH] umbral-storage — `.accept(...)` + `save_deferred()` fails every deferred upload** — implemented `put` and `put_stream` on `TypeLimitedStorage` (`plugins/umbral-storage/src/media.rs`) so type checks run and forward to `self.inner`.

4. [x] **[HIGH] umbral-core — soft-delete cascade silently skips self-referential trees** — stopped pre-seeding `seen` with `parent.table`, allowed self-ref hops guarded by `updated > 0` + `MAX_CASCADE_DEPTH`, and removed non-self tables from `seen` on unwind (`crates/umbral-core/src/orm/soft_delete_cascade.rs`).

5. [x] **[HIGH] umbral-core — FileField storage-key guard never runs on the dynamic write path** — added `write::validate_file_field_json` and called it alongside all four `seal_masked_json` seams in `crates/umbral-core/src/orm/dynamic.rs`.

6. [x] **[HIGH] umbral-core — `transferdata` resume is dead on a Postgres target** — decoded `done` (`INTEGER`/`INT4`) as `i32` on Postgres (widening to `i64`) in `crates/umbral-core/src/transfer.rs::read_state`.

7. [x] **[HIGH] umbral-core — flipping `db_constraint` is invisible to the migration diff** — added `prev_col.db_constraint != curr_col.db_constraint` (and `!= new.db_constraint`) to both the `AlterColumn` trigger list and `fk_changed` in `crates/umbral-core/src/migrate.rs`.

8. [x] **[HIGH] umbral-admin — inline formset writes apply no mass-assignment skip-set** — made `rows::readonly_set` `pub(crate)` and initialized inline child `skip` from it plus `inline.readonly_fields` in `plugins/umbral-admin/src/inlines.rs`.

11. [x] **[HIGH] umbral-admin — create-with-password computes the hash and drops it from the INSERT** — retained `pw_col` on `skip` inside `insert_row_in_tx` only (never `update_row_in_tx`) in `plugins/umbral-admin/src/rows.rs`.

24. [x] **[HIGH] umbral-storage — `.accept(...)` + `store_stream` buffers the whole body before any check** — added bounded `SNIFF_WINDOW` (8 KiB) `sniff_and_chain` helper used by both `TypeLimitedStorage::store_stream` and `put_stream` (`plugins/umbral-storage/src/media.rs`), rejecting disallowed uploads before reading the rest of the body and chaining the prefix straight into `self.inner`.

3. [x] **[HIGH] umbral-core — `save()`/`upsert()` return rows with unseeded M2M handles (silent no-op writes)** — bounded `upsert` and `save` on `HydrateRelated`, seeded `row.set_m2m_parent_ids()`, moved pending M2M via `instance.take_pending_m2m_into(&mut row)`, and called `row.write_pending_m2m().await` across `upsert`, `save` (INSERT), and `save` (UPDATE) (`crates/umbral-core/src/orm/queryset/mod.rs`).

9. [x] **[HIGH] umbral-admin — changelist search is a blind oracle over hidden columns** — added `is_queryable_col` (blocking `secret`, `private`, `masked`, and `is_sensitive_column` names) in `plugins/umbral-admin/src/rows.rs` and applied it across `effective_search_fields_owned`, `apply_active_filters`, and `fetch_rows_paged` sorting.

10. [x] **[HIGH] umbral-admin — change-password endpoint always fails (documented feature dead)** — added `DynQuerySet::update_server_column` in `crates/umbral-core/src/orm/dynamic.rs` (sharing `update_one_unchecked` with `update_one`, documented for server-produced values only) and switched `change_password_handler` (`plugins/umbral-admin/src/handlers/sheet.rs`) to it.

28. [x] **[HIGH] umbral-testing — `boot()` silently discards later callers' configure closures** — stored the built `umbral::App` in `BOOTED_APP`, added `booted()` and `boot_app(...) -> &'static umbral::App`, and warned on stderr when `boot()`/`boot_app()` is called after initialization (`crates/umbral-testing/src/lib.rs`).

29. [x] **[HIGH] repo — no CI job runs the workspace tests (or fmt/clippy/feature matrix)** — added `.github/workflows/ci.yml` running `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`, and `cargo check -p umbral-tasks --no-default-features`.

30. [x] **[MEDIUM] umbral-admin — built-in bulk "Delete selected" hard-deletes gated only by Change permission** — escalated `delete_selected` alongside `delete_permanently` to require `Action::Delete` in both dispatchers in `plugins/umbral-admin/src/handlers/actions.rs`.

31. [x] **[MEDIUM] umbral-admin — form writes accept arbitrary FileField/ImageField keys** — closed by `gaps7 #5`: `write::validate_file_field_json` now runs on all dynamic/form write seams in `crates/umbral-core/src/orm/dynamic.rs`.

33. [x] **[MEDIUM] umbral-cache — `get_or_compute_tagged` performs the unguarded store its own docs warn about** — captured `self.bust_log.current()` before `compute()` and re-checked `busted_since` before and after `set_tagged` (deleting on race) in `plugins/umbral-cache/src/lib.rs`.

67. [x] **[MEDIUM] umbral-oauth — rule 3 auto-links a trusted provider's verified email to an unverified existing account** — gated rule 3 linking on `user.email_verified_at.is_some()` in `plugins/umbral-oauth/src/policy.rs`; updated `verified_email_links_to_existing_user`.

68. [x] **[MEDIUM] umbral-oauth — the OAuth callback skips the `is_active` check** — rejected `!user.is_active` in both rule 1 (already linked) and rule 3 (verified-email link) inside `plugins/umbral-oauth/src/policy.rs`.

74. [x] **[MEDIUM] umbral-rls — policies are applied DROP-then-CREATE in autocommit** — wrapped `ENABLE`/`FORCE`, `drop_undeclared_policies`, and `DROP`/`CREATE POLICY` in one Postgres transaction in `plugins/umbral-rls/src/lib.rs`.

76. [x] **[MEDIUM] umbral-security — unvalidated CSRF-exempt prefixes can silently disable CSRF app-wide** — `CsrfState::from_config` now skips empty/`/`/`//` prefixes with a warning and prepends missing leading `/` (`plugins/umbral-security/src/lib.rs`).

42. [x] **[MEDIUM] umbral-core — every typed create/save-INSERT serializes the row twice for audit arguments** — gated all four `audit::record` sites in `create()` and `save()` on `if T::AUDITED`, serializing `row` and building `ModelMeta::for_::<T>()` once (`crates/umbral-core/src/orm/queryset/mod.rs`).

48. [x] **[MEDIUM] umbral-core — `M2M::fetch` returns soft-deleted children while `query()` hides them** — added `if T::SOFT_DELETE { q.and_where(c.deleted_at IS NULL); }` in `M2M::fetch` (`crates/umbral-core/src/orm/m2m.rs`).

49. [x] **[MEDIUM] umbral-core — materialized recompute collapses DB errors into "row gone" (`.unwrap_or_default()`)** — matched the `Result` in `crates/umbral-core/src/orm/materialized.rs` and logged `tracing::warn!` with table, pk, and error before skipping.

56. [x] **[MEDIUM] umbral-core — `db::close()` never closes runtime tenant pools** — collected and closed all `DYNAMIC_POOLS` entries after `POOLS` in `crates/umbral-core/src/db.rs::close()`.

60. [x] **[MEDIUM] umbral-email — API sends build a fresh default `reqwest::Client` per send with no timeout** — introduced shared `OnceLock<reqwest::Client>` (`api_http_client`) with 10s connect / 30s request timeouts in `plugins/umbral-email/src/lib.rs`. Verified with `cargo check -p umbral-email --features api`.

64. [x] **[MEDIUM] umbral-graphql — raw ORM/sqlx error text reaches GraphQL clients** — logged driver error details server-side via `tracing::error!` and returned generic `"database error"` in `RowLoader` / `ChildLoader` (`plugins/umbral-graphql/src/loader.rs`).

73. [x] **[MEDIUM] umbral-rest — custom-action DB errors surface as 400 "malformed request"** — mapped `ActionError::Internal(m)` directly to `ApiError::Internal(m)` in both custom-action dispatchers (`plugins/umbral-rest/src/lib.rs`).

80. [x] **[MEDIUM] umbral-tasks — a closed shutdown channel turns worker/beat sleeps into a hot DB-poll loop** — changed both `run_with_ctx` watch closures in `plugins/umbral-tasks/src/lib.rs` to call `ctx.stop()` when `rx.changed().await.is_err() || *rx.borrow()`.

36. [x] **[MEDIUM] umbral-core — typegen module doc misdescribes the wire (column-keyed, not serde-shaped)** — corrected `crates/umbral-core/src/typegen.rs` module doc to explain it is column-keyed from `ModelMeta` (matching `#[sqlx(rename)]` on `umbral-rest`).

37. [x] **[MEDIUM] umbral-core — heterogeneous `bulk_create` silently drops values/PKs** — added per-row column-set assertion against row 0 in `build_insert_many_for` (`crates/umbral-core/src/orm/queryset/write_helpers.rs`), returning `WriteError::Validator` naming the row index and column.

57. [x] **[MEDIUM] umbral-core — timezone warn-once set is unbounded** — capped `WARNED` at `MAX_WARNED_TZ` (64) in `crates/umbral-core/src/timezone.rs::should_warn_unknown_tz`.

61. [x] **[MEDIUM] umbral-email — backend selection reads only `Settings::from_env()` and discards the error** — preferred `umbral::settings::get_opt().cloned()` with a logged `from_env()` fallback in `plugins/umbral-email/src/lib.rs`.

72. [x] **[MEDIUM] umbral-rest — bulk create/update silently drop declared nested child arrays** — called `reject_undeclared_nested(&model, &body)` per item inside both `bulk_create` and `bulk_update` (`plugins/umbral-rest/src/lib.rs`).

77. [x] **[MEDIUM] umbral-sessions — in-request `Messages::add` drops all but the last message** — read the `CURRENT_SESSION` request-scoped record first in `Messages::read` (`plugins/umbral-sessions/src/lib.rs`) before hitting `read_session`.

79. [x] **[MEDIUM] umbral-storage — `media_invalidate_on` maps decode failure to zero tags with no log** — logged `tracing::warn!` with table name and error when `serde_json::from_value` fails in `plugins/umbral-storage/src/lib.rs`.

## 2026-12-20

46. [x] **[MEDIUM] umbral-core — PG constraint-name parsing splits at the first underscore** — updated `parse_pg_column_from_constraint` in `crates/umbral-core/src/orm/validation.rs` to match the longest suffix key present in `body` (e.g. `blog_post_slug_key` → `slug`, `blog_post_author_id_fkey` → `author_id`), falling back to first-underscore split when absent. Verified by `pg_constraint_parser_handles_multi_word_tables`.

83. [x] **[MEDIUM] umbral-tasks — removing a `.periodic()` spec never disables its row** — `sync_periodic_specs` in `plugins/umbral-tasks/src/lib.rs` now disables (`enabled = false`) and logs any enabled `PeriodicTask` row whose `name` is absent from `specs`.

86. [x] **[MEDIUM] umbral-testing — `TempPool` skips production SQLite PRAGMAs** — enabled `journal_mode(Wal)`, `synchronous(Normal)`, `busy_timeout(5s)`, and `foreign_keys(true)` in `TempPool::with_max_connections` (`crates/umbral-testing/src/lib.rs`). Verified by `umbral-testing` suites (14/14).

87. [x] **[MEDIUM] umbral-livereload — `inject_client` ignores `Content-Encoding`** — bailed out of HTML script injection in `plugins/umbral-livereload/src/lib.rs` when `Content-Encoding` is present.

88. [x] **[MEDIUM] umbral-livereload — `bustCss()` strips existing query strings** — updated `bustCss()` in `plugins/umbral-livereload/src/lib.rs` to preserve query parameters via `URL.searchParams.set("v", ...)` (with fallback preserving `?`/`&`).

89. [x] **[MEDIUM] umbral-analytics — `scrub_path` misses common secret shapes** — added `percent_decode_segment` in `plugins/umbral-analytics/src/lib.rs`, matched pure hex tokens ≥12 and mixed alnum tokens ≥16. Verified by `scrub_path_replaces_identifying_segments`.

44. [x] **[MEDIUM] umbral-core — the two FK-existence validators disagree on soft-delete scope** — added `.with_deleted()` to `check_fk_row_exists` (`crates/umbral-core/src/orm/validation.rs`) so ambient and in-tx FK checks agree (default: row exists, matching DB FK semantics).

84. [x] **[MEDIUM] umbral-tenants — `register_tenant_database` cannot be re-run** — switched `register_tenant_database` to idempotent get-or-create on `tenant::SCHEMA_NAME` before always calling `register_tenant_pool`, and added `ensure_tenant_database` boot helper (`plugins/umbral-tenants/src/lib.rs`).

85. [x] **[MEDIUM] umbral-testing — `boot()` drops the App and offers no accessor** — added `App::router(&self) -> Router` (`crates/umbral-core/src/app.rs`) and `umbral_testing::booted_router() -> Option<Router>` (`crates/umbral-testing/src/lib.rs`) so `boot(...)` composes with `TestClient`.

90. [x] **[MEDIUM] repo — `deny.toml` is run by nothing and disagrees with `.cargo/audit.toml`** — mirrored the 6 triaged `RUSTSEC-*` ignores from `.cargo/audit.toml` into `deny.toml` and documented `.cargo/audit.toml` as the canonical CI gate.

93. [x] **[LOW] umbral-core — `forms_runtime::validate_fk_exists` reports DB failures as "no matching record"** — matched the `.count().await` `Result`, logged `tracing::error!`, and pushed a non-field error (`""`) matching `validate_multi_fk_exists` (`crates/umbral-core/src/orm/forms_runtime.rs`).

97. [x] **[LOW] umbral-core — `reset_sequence` swallows its own failure** — propagated `sqlx::query(&sql).execute(p).await?` in `crates/umbral-core/src/transfer.rs`.

98. [x] **[LOW] umbral-core — backup restore: SQLite binder truncates ints with `as` where PG uses checked conversions** — replaced `as i32` with checked `i16::try_from` / `i32::try_from` arms in `crates/umbral-core/src/backup.rs` matching Postgres.

*(Also fixed the `clippy::nonminimal_bool` lint in `crates/umbral-core/src/orm/queryset/write_helpers.rs`.)*

54. [x] **[MEDIUM] umbral-core — duplicate model `TABLE` names are accepted silently at boot** — added `model.table.unique` (`unique_model_tables`) system check to `framework_checks()` in `crates/umbral-core/src/check.rs`.

58. [x] **[MEDIUM] umbral-core — `ensure_dependency` misses the dotted workspace spelling** — matched `{name}.` and `{name}=` prefixes in addition to `{name} =` in `crates/umbral-core/src/codegen.rs`, with unit test `ensure_dependency_recognises_dotted_workspace_and_compact_forms`.

59. [x] **[MEDIUM] umbral-core — a typo'd flag under a matched plugin command reports "unknown command"** — checked `owned.get(1)` against known command entries in `CommandSet::dispatch` (`crates/umbral-core/src/cli.rs`) so `UnknownArgument` returns clap's diagnostic when the subcommand matched.

63. [x] **[MEDIUM] umbral-graphql — create mutations never apply the owner scope** — applied `owner_scope` in the `create` mutation (`plugins/umbral-graphql/src/mutation.rs`): refuses anonymous callers (`code: "unauthenticated"`) on owner-scoped models and injects the authenticated caller's typed PK into the owner column.

65. [x] **[MEDIUM] umbral-macros — Form derive's `fields()` skip list is a stale copy lacking `privileged`/`auto_uuid`** — extracted shared `should_skip_for_form` in `crates/umbral-macros/src/lib.rs` and used it in both `expand_form` and its generated `fields()` list.

71. [x] **[MEDIUM] umbral-realtime — Redis backplane publishes on a fixed unprefixed channel and trusts every inbound envelope** — added `RealtimePlugin::redis_channel_prefix(...)` and `RedisBroker::start_with_prefix` (`plugins/umbral-realtime/src/lib.rs`) to namespace the pub/sub channel as `umbral:realtime:events:<prefix>`.

94. [x] **[LOW] umbral-core — `public_fields`/`serializable_fields` ignore the `is_secret_column` deny** — switched both methods in `crates/umbral-core/src/orm/exposure.rs` to filter via `crate::orm::secrets::is_secret_column(c)`.

34. [x] **[MEDIUM] umbral-casing — `pascal_case_from_table` can emit non-identifiers; inspectdb emits them as struct names** — added `is_rust_keyword`, `sanitize_pascal_ident`, and `pascal_case_ident` in `crates/umbral-casing/src/lib.rs` (prefixes `Model` for empty, digit-leading, and Rust keyword/special names) and wired `sanitize_pascal_ident` into `inspect.rs`.

51. [x] **[MEDIUM] umbral-core — inspectdb's struct-name collision fallback is a no-op** — added a deterministic second collision pass in `resolve_struct_names` (`crates/umbral-core/src/inspect.rs`) appending numeric suffixes (`2`, `3`, …) when two distinct tables still share a struct name after reverting.

52. [x] **[MEDIUM] umbral-core — inspectdb emits struct names unvalidated and the table attribute unescaped** — sanitized all resolved struct names via `sanitize_pascal_ident` and escaped `#[umbral(table = {:?})]` using `Debug` formatting in `crates/umbral-core/src/inspect.rs`.

66. [x] **[MEDIUM] umbral-macros — String→Ident construction lacks keyword/raw-ident handling** — added `RUST_KEYWORDS`, `is_rust_keyword`, `strip_raw_ident`, and `reject_reserved_model_name` in `crates/umbral-macros/src/lib.rs`: rejects model names whose struct or snake_case module name collides with any Rust strict/reserved/special keyword (`self`, `Self`, `super`, `crate`, `match`, `type`, `mod`, …) with a compile error (per owner note), and strips `r#` before building derived field/accessor identifiers so `r#type` fields never panic `format_ident!`.

91. [x] **[LOW] umbral-core — `save()`'s doc claims `create` does NOT fire per-row `post_save`** — updated `Manager::save` docstring in `crates/umbral-core/src/orm/queryset/mod.rs` to list only genuine bulk paths.

99. [x] **[LOW] umbral-core — backup module doc says `SELECT *`; code selects an explicit column list** — reworded `crates/umbral-core/src/backup.rs` module doc to `SELECT <explicit columns> FROM <table>`.

100. [x] **[LOW] umbral-core — >64 KiB error bodies are silently swapped for an empty string** — added `read_error_body_truncated` (`into_data_stream` up to 64 KiB with `tracing::warn!` on read error) in `crates/umbral-core/src/errors.rs` and wired it into both 500 and general error-page middlewares.

50. [x] **[MEDIUM] umbral-core — FK→i64 keeps the FK constraint on Postgres** — emitted `ALTER TABLE <table> DROP CONSTRAINT IF EXISTS "<table>_<col>_fkey"` before `ALTER COLUMN TYPE` when `prev_col.ty` is `ForeignKey` and `new.ty` is not (`crates/umbral-core/src/migrate.rs`).

101. [x] **[LOW] umbral-core — `StreamingResponse` panics on an invalid caller-supplied `content_type`** — validated `HeaderValue::from_str` for both `Content-Type` and `Content-Disposition` in `StreamingResponse::into_response` (`crates/umbral-core/src/web/streaming.rs`), logging and returning 500 instead of panicking.

105. [x] **[LOW] umbral-core — a trailing-dot (FQDN) `Host` header fails the prod host guard** — stripped one trailing `.` in both `hostname_of` and `match_host` (`crates/umbral-core/src/hosts.rs`).

106. [x] **[LOW] umbral-core — `Field::select` with `nullable = false` marks required but installs zero validators** — pushed `Box::new(Required)` when `!nullable` in `Field::select` (`crates/umbral-core/src/forms.rs`).

112. [x] **[LOW] umbral-core — `merge_dotenv` silently drops malformed `.env` lines + runtime secret injection** — logged `tracing::warn!` with 1-based line number on malformed `.env` entries and added `Settings::from_env_with_secrets` (accepts `UMBRAL_`-prefixed or dotted keys from AWS Secrets Manager / Vault / KMS without disk `.env` or `set_var`, verified by `from_env_with_secrets_injects_and_redacts_runtime_values`) in `crates/umbral-core/src/settings.rs`.

113. [x] **[LOW] umbral-core — `Settings`' manual redacting `Debug` omits `trusted_proxy_hops`** — added `.field("trusted_proxy_hops", &self.trusted_proxy_hops)` to `Debug for Settings` (`crates/umbral-core/src/settings.rs`), asserted by `from_env_with_secrets_injects_and_redacts_runtime_values`.

114. [x] **[LOW] umbral-core — `prompt::ask_target` panics (underflow) on input "0"** — replaced `plugins.get(n - 2)` with `n.checked_sub(2).and_then(|idx| plugins.get(idx))` in `crates/umbral-core/src/codegen.rs`.

53. [x] **[MEDIUM] umbral-core — a newly added pk-flagged column is routed to `AddColumn`** — `diff_columns` in `crates/umbral-core/src/migrate.rs` now refuses newly added `col.primary_key` columns with `MigrateError::UnsafeAlter` (requiring a manual table-recreation migration) and updates the `render_operation` doc comment to match; pinned with `diff_columns_refuses_adding_primary_key_column`.
69. [x] **[MEDIUM] umbral-openapi — generated row interfaces make conditionally-visible private columns required** — added `typegen::typescript_for_with_optional` in `crates/umbral-core/src/typegen.rs` (re-exported from `crates/umbral/src/lib.rs`) and wired `plugins/umbral-openapi/src/client_gen.rs` to pass `umbral_rest::is_conditionally_visible` so conditionally-visible private columns emit `name?: T`; pinned with `typescript_for_with_optional_marks_matching_fields_optional`.
70. [x] **[MEDIUM] umbral-openapi — `in_create`/`in_update` consult no write-denial policy** — exported `umbral_rest::is_write_denied` in `plugins/umbral-rest/src/lib.rs` (checks `HARD_DENIED_FIELDS`, `is_secret_column`, and explicit `hide(...)` list, leaving `private` writable) and filtered both `in_create` and `in_update` in `plugins/umbral-openapi/src/client_gen.rs` with `is_secret_column` + `is_write_denied`; updated `gen_client_command` test and added `create_and_update_dtos_omit_secret_and_hard_denied_columns`.
75. [x] **[MEDIUM] umbral-rls — policies only cover the boot pool's schema (tenants pairing undelivered)** — added non-panicking `migrate::plugin_order_opt` in `crates/umbral-core/src/migrate.rs` (re-exported from `crates/umbral/src/lib.rs`), updated `RlsPlugin::on_ready` in `plugins/umbral-rls/src/lib.rs` to emit a loud `tracing::warn!` when `"tenants"` is registered alongside `umbral-rls`, and updated the module docs for both multi-tenancy and SQLite `Environment::Prod` fail-closed behavior.
108. [x] **[LOW] umbral-core — `plugin.rs` module doc says "M7 subset"; `on_ready` doc routes via a method that doesn't exist** — updated module doc and `on_ready` doc in `crates/umbral-core/src/plugin.rs` to describe the shipped `Plugin` contract (pointing at `planning/gaps6.md` #8) and replaced fictional `ctx.runtime()` guidance with `tokio::spawn` / `block_on_ready`.
110. [x] **[LOW] umbral-core — rustdoc block collision in `check.rs`** — moved the `settings_allowed_hosts_wildcard` and `auto_user_columns_nullable` rustdoc blocks in `crates/umbral-core/src/check.rs` directly above their respective functions while keeping `unique_model_tables` documented above its own function.
115. [x] **[LOW] umbral-core — dynamic-pool registry poison policy is asymmetric** — replaced `.read().ok()` and `.write().expect(...)` on `DYNAMIC_POOLS` in `crates/umbral-core/src/db.rs` with `.unwrap_or_else(|e| e.into_inner())` across reads and writes for consistent poison recovery.

35. [x] **[MEDIUM] umbral-cli — scaffold's `members = ["plugins/*"]` glob poisons the workspace** — `scaffold_project` now emits `members = []` instead of `members = ["plugins/*"]`, `scaffold_plugin` appends `"plugins/<name>"` via `register_workspace_member`, and `ScaffoldError::AlreadyExists` guidance was reworded (`crates/umbral-cli/src/scaffold.rs`, `crates/umbral-cli/tests/scaffold.rs`).
38. [x] **[MEDIUM] umbral-core — audited writes via `save`-UPDATE / `delete_instance` / `upsert` record no audit; zero-row `delete_instance` fires delete signals** — wired `audit::record` into `Manager::save` (UPDATE), `Manager::upsert` (pre-image snapshot → CREATE vs UPDATE), and `Manager::delete_instance` (gated on `affected > 0` alongside `emit_post_delete`) in `crates/umbral-core/src/orm/queryset/mod.rs`.
55. [x] **[MEDIUM] umbral-core — commit→fire-signals transaction protocol hand-copied in four runners** — extracted one generic `run_in_tx` helper in `crates/umbral-core/src/db.rs` owning take-pending-signals / commit / fire / rollback-drop, shared by `transaction`, `transaction_on`, `transaction_sqlite`, and `transaction_pg`.
62. [x] **[MEDIUM] umbral-graphql — NULL sort values become empty-string cursors** — added `DynQuerySet::order_nulls_last` (`NullOrdering::Last` on both SQLite and Postgres) in `crates/umbral-core/src/orm/dynamic.rs` and made `Cursor.v` `Option<String>` with NULL-aware `keyset` predicates in `plugins/umbral-graphql/src/connection.rs` (`cursor_preserves_null_distinct_from_empty_string`).
82. [x] **[MEDIUM] umbral-tasks — a beat fire can be lost between claim and enqueue** — wrapped `PeriodicTask` optimistic claim UPDATE and `TaskRow::objects().on_tx(tx).create(...)` inside a single `umbral::db::transaction` in `fire_due_periodic` (`plugins/umbral-tasks/src/lib.rs`).
96. [x] **[LOW] umbral-core — `MultiChoice` CSV storage has no escaping** — registered built-in system check `field.multichoice_values` in `crates/umbral-core/src/check.rs` rejecting `is_multichoice` choice values containing `,` or leading/trailing whitespace.

41. [x] **[MEDIUM] umbral-core — `QuerySetTx` reads silently ignore relation builders** — added `guard_unsupported_builders` in `crates/umbral-core/src/orm/queryset/tx.rs` refusing `select_related`, `prefetch_related`, `join_related`, `.only()`, and poisoned annotations on `QuerySetTx::{fetch, first, get}` instead of silently dropping them.
43. [x] **[MEDIUM] umbral-core — `Search::across` reads through the default pool, bypassing `DatabaseRouter`** — added `SearchSources::routed_branches` in `crates/umbral-core/src/orm/search.rs` resolving each searched model's read pool through `DatabaseRouter`, grouping same-pool branches into one `UNION ALL` and merging multi-pool results by descending `rank`.
78. [x] **[MEDIUM] umbral-sessions — `create_session`/login fallback bypass the installed store** — routed both `create_session` and the out-of-request `login_user_id` fallback through `active_store().save(&raw_token, &record)` via `create_session_with_data` in `plugins/umbral-sessions/src/lib.rs`, and pinned zero-DB-row `CookieStore` coverage in `plugins/umbral-sessions/tests/cookie_store.rs`.
81. [x] **[MEDIUM] umbral-tasks — nothing renews a running task's lease while the docs describe lease-based reclaim** — added `lease_renew_every` heartbeat renewal (`AbortOnDrop` background task updating `TaskRow.started_at` while `status = RUNNING` every `visibility_timeout / 3`) in `plugins/umbral-tasks/src/lib.rs`, pinned with `plugins/umbral-tasks/tests/lease_renewal.rs`.
176. [x] **[MEDIUM] umbral-core (migrate) — `unique_together`/index declarations naming nonexistent columns are accepted and mint a corrupt constant-key unique index** — verified already implemented (`MigrateError::InvalidDeclaredIndex` / `MigrateError::InvalidIndexTarget` in `crates/umbral-core/src/migrate.rs`) and passing `crates/umbral-core/tests/migrate_index_column_validation.rs`.
177. [x] **[MEDIUM] examples/shop — `umbra.toml` is dead config (pre-rename filename)** — renamed `examples/shop/umbra.toml` to `examples/shop/umbral.toml`.

32. [x] **[MEDIUM] umbral-auth — bearer tokens carry no expiry and accumulate per login** — added nullable `expires_at` to `AuthToken`, `DEFAULT_TOKEN_TTL_DAYS` (30d), `AuthPlugin::token_ttl(Option<Duration>)`, `AuthToken::create_for_with_ttl`, lazy expiry deletion in `AuthToken::lookup`, and `AuthToken::prune_expired_for_user` called on login (`plugins/umbral-auth/src/{token.rs,lib.rs,auth_routes.rs}`, pinned by `plugins/umbral-auth/tests/token_expiry.rs`).
39. [x] **[MEDIUM] umbral-core — view-refusal + create validation cover 5 terminals, skipped by 6 siblings** — extracted shared `reject_view_write`, `validate_typed_create_map`, and `validate_typed_create_map_in_tx` (`validate_on_typed_create_in_tx` in `validation.rs`), and wired them across `save`, `upsert`, `bulk_update`, `delete_instance`, `create_in_tx`, `bulk_create_in_tx`, and `QuerySetTx::create` (`crates/umbral-core/src/orm/{validation.rs,queryset/mod.rs,queryset/tx.rs}`).
40. [x] **[MEDIUM] umbral-core — the typed UPDATE path exists three times and the copies disagree** — extracted shared `prepare_update_field_value` in `crates/umbral-core/src/orm/queryset/mod.rs` and routed `QuerySet::build_update_for`, `Manager::save` (UPDATE), and `Manager::bulk_update` through it so normalization, `auto_now`/`auto_user` refresh, and `auto_now_add`/`auto_user_add` freezing are identical across all three paths.
47. [x] **[MEDIUM] umbral-core — `DatabaseRouter` bypassed by M2M instance methods and multi-hop `Relation` chains** — routed `M2M::{fetch, add, remove, clear, set, any_contains, holders_of_any}` through `junction_pool_for_{read,write}_by_junction` in `crates/umbral-core/src/orm/m2m.rs` and updated `Relation<T>::resolve_pool` in `crates/umbral-core/src/orm/relation.rs` to route via `DatabaseRouter::db_for_read`.

92. [x] **[LOW] umbral-core — `try_for_each`'s caveat under-documents what it drops** — extended `try_for_each` caveat docs, added `guard_pg_terminal_unsupported` (refusing `select_related`/`prefetch_related`/`join_related`/`.only()`), and called `row.set_m2m_parent_ids()` on yielded rows in `crates/umbral-core/src/orm/queryset/mod.rs`.
95. [x] **[LOW] umbral-core — model/relation docstrings claim shipped features are out of scope; one error variant name is a lie** — renamed `ReverseError::NonI64Pk` to `ReverseError::PkBindFailed` in `crates/umbral-core/src/orm/reverse_accessor.rs` and refreshed stale module/`PrimaryKey`/`ForeignKey`/`Decimal` docstrings in `crates/umbral-core/src/orm/model.rs`.
102. [x] **[LOW] umbral-core — five `ignore`d doc examples call `.build().await?` on a synchronous builder** — dropped `.await` from all 5 doc examples in `crates/umbral-core/src/{app.rs,cors.rs}` and converted `AppBuilder::cors`'s example to `no_run` so `cargo test --doc` pins the sync signature.
103. [x] **[LOW] umbral-core — `cors()` doc claims "outermost wrapper"; the installed layering says otherwise** — updated `AppBuilder::cors` rustdoc and Phase 5.9 comment in `crates/umbral-core/src/app.rs` to match the real layering order.
104. [x] **[LOW] umbral-core — a middleware short-circuiting from `before_request` never gets its own `after_response`** — explicitly documented the onion short-circuit semantics in `crates/umbral-core/src/middleware.rs` and pinned it with `short_circuit_skips_own_after_response_and_unwinds_outer_only`.
107. [x] **[LOW] umbral-core — no test drives the slash-redirect layer through `App::builder()`** — added `crates/umbral-core/tests/slash_redirect_app.rs` driving `SlashRedirect::Append` through `App::builder()` with a counting `Middleware`.
109. [x] **[LOW] umbral-core — milestone-of-record docs stale in three places, two factually wrong** — replaced stale M4 milestone prose in `crates/umbral-core/src/{backend.rs,check.rs}` with current descriptions.
111. [x] **[LOW] umbral-core — `ratelimit.rs` module doc denies a sweep that shipped (and is untested)** — updated `crates/umbral-core/src/ratelimit.rs` module doc to describe the shipped `SWEEP_EVERY` periodic sweep (covered by the existing auto-sweep test).
116. [x] **[LOW] umbral-core — the Postgres-only SqlType set is duplicated and unpinned** — added exhaustive unit test `is_postgres_only_agrees_with_sqlite_backend_map_type` in `crates/umbral-core/src/check.rs` pinning every `SqlType` variant between `check::is_postgres_only` and `SqliteBackend::map_type`.

117. [x] **[LOW] umbral-macros — `SCREAMING-KEBAB-CASE` is rejected by the allow-list although the transformer and a test implement it** — added `"SCREAMING-KEBAB-CASE"` to `dto_rename_all` allow-list and supported-styles error message in `crates/umbral-macros/src/lib.rs`.
118. [x] **[LOW] umbral-macros — `#[umbral(geometry|geography)]` silently reclassifies ANY field kind** — added a field-spanned compile error in `crates/umbral-macros/src/lib.rs` when `#[umbral(geometry|geography = "...")]` is placed on a non-`Geometry`/`Option<Geometry>` field.
119. [x] **[LOW] umbral-macros — rustdoc + unknown-attribute messages advertise surfaces the derive doesn't have** — refreshed all six drifted docs/error lists (`derive_model`, `FieldAttrs::privileged`, field-level unknown keys, struct-level unknown keys, `is_serde_json_value`, and `#[task]`) in `crates/umbral-macros/src/lib.rs`.
120. [x] **[LOW] umbral (facade) — the `codegen` re-export omits `pascal_case_from_table`** — re-exported `pascal_case_from_table` in `crates/umbral-core/src/codegen.rs` and `crates/umbral/src/lib.rs`.
121. [x] **[LOW] umbral (facade) — `arch.md §2.1` promises escape hatches that don't exist** — updated `arch.md` §2.1 `axum` and `sqlx` rows to reference the shipped surfaces (`umbral::web::*`, `QuerySet::raw`, `umbral::sqlx`, `umbral::db::pool()`).
122. [x] **[LOW] umbral (facade) — crate doc header still says `Status: M0`** — replaced stale `Status: M0` header in `crates/umbral/src/lib.rs`.
123. [x] **[LOW] umbral-cli — generated Cargo.toml's registration hint uses `<project>-posts`** — dropped `{crate_name}-` prefix from the plugin dep hint in `crates/umbral-cli/src/scaffold.rs`.
124. [x] **[LOW] umbral-cli — generated doc comments describe a layout the scaffolder no longer writes** — updated the scaffold file tree doc (`templates/login.html`, `static/`, `styles/`) and `src/views/mod.rs` docstring in `crates/umbral-cli/src/scaffold.rs`.
125. [x] **[LOW] umbral-cli — generated `.gitignore` ignores `Cargo.lock` for a binary application** — removed `Cargo.lock` from the generated `.gitignore` in `crates/umbral-cli/src/scaffold.rs`.
126. [x] **[LOW] umbral-casing — `pascal_case_from_ident` rustdoc contradicts itself and overclaims non-ASCII uppercasing** — updated `pascal_case_from_ident` rustdoc in `crates/umbral-casing/src/lib.rs` to state ASCII-uppercasing and contrast `aPI2` → `API2` vs `Api2`.
127. [x] **[LOW] umbral-casing — non-ASCII behaviors and the deliberate from_ident/from_table divergence are untested** — added `ident_vs_table_divergence_and_non_ascii_passthrough` pinning `aPI2` and `über_café` in `crates/umbral-casing/src/lib.rs`.
128. [x] **[LOW] umbral-testing — sqlx default features re-enable `macros`/`migrate` the facade excludes everywhere else** — switched `crates/umbral-testing/Cargo.toml` to `default-features = false, features = ["sqlite", "postgres", "runtime-tokio", "derive"]`.
129. [x] **[LOW] umbral-testing — `Factory` docstring claims the derive provides `Serialize`/`FromRow`** — updated `Factory::Model` docstring and converted the `Factory` doc example to a compile-tested `no_run` doctest in `crates/umbral-testing/src/lib.rs`.

130. [x] **[LOW] umbral-admin — logout discards the session-destroy result** — logged `tracing::error!` on `destroy_session` failure while still redirecting to login in `plugins/umbral-admin/src/auth.rs`.
131. [x] **[LOW] umbral-admin — bulk selection `parseInt`s row PKs** — sent raw `cb.value` strings (no `parseInt`) and `encodeURIComponent(id)` in `plugins/umbral-admin/templates/_macros/data_table.html`.
132. [x] **[LOW] umbral-admin — `dashboard_catalog` skips the view-level widget gate its sibling enforces** — extracted shared `can_view_widget` checking both `state.widget_gates` and `widget.permission` in `plugins/umbral-admin/src/handlers/dashboard.rs`.
133. [x] **[LOW] umbral-rest — under `NoPagination`, `count` means rows-returned and the 1000-row truncation is invisible** — probed `MAX_LIST_ROWS + 1` under `NoPagination`, emitted `"truncated": true` when capped, and documented `count` per pagination style in `plugins/umbral-rest/src/{pagination.rs,lib.rs}`.
134. [x] **[LOW] umbral-rest — three comments still call `AllowAny` the default permission** — updated stale comments to reflect `ReadOnly` as the default in `plugins/umbral-rest/src/{permission.rs,resource.rs}`.
135. [x] **[LOW] umbral-auth — login collapses every non-`Overloaded` error into 401 with no log** — matched `InvalidCredentials` → 401, `Overloaded` → 503, and logged + returned 500 for unexpected backend errors in `plugins/umbral-auth/src/auth_routes.rs`.
136. [x] **[LOW] umbral-auth — `FnAuthentication` Basic-auth doc example can't compile** — pinned `umbral_auth::authenticate::<umbral_auth::AuthUser>(&user, &pass)` in `crates/umbral-core/src/auth_contract.rs`.
137. [x] **[LOW] umbral-storage — S3 `exists()` maps 401/403 to `Ok(false)`** — mapped only `404` to `Ok(false)` and returned `Err(StorageError::Backend(...))` for `401`/`403` and other non-2xx statuses in `plugins/umbral-storage/src/s3.rs`.
138. [x] **[LOW] umbral-storage — `media_with_storage` rustdoc describes pre-gaps4 #18 behavior** — updated rustdoc to describe proxy-only serving (no local `ServeDir`) in `plugins/umbral-storage/src/lib.rs`.
139. [x] **[LOW] umbral-realtime — worker's reconnect path loses events despite the `Last-Event-ID` comment** — tracked `lastEventId` in the SharedWorker and forwarded `&last_event_id=...` on reconnect with server-side `SseQuery::last_event_id` fallback in `plugins/umbral-realtime/src/{assets.rs,sse.rs}`.
140. [x] **[LOW] umbral-realtime — `viaEventSource` fallback builds the SSE URL without encoding** — wrapped `groups` with `encodeURIComponent(groups)` in `viaEventSource` and pinned it with a unit test in `plugins/umbral-realtime/src/assets.rs`.
141. [x] **[LOW] umbral-realtime — `Target::send` swallows serialization failures into a null payload** — logged `tracing::warn!` and skipped publishing on serialization error in `plugins/umbral-realtime/src/lib.rs`.
142. [x] **[LOW] umbral-sessions — `Messages::add`/`peek` still `unwrap_or_default()` on store errors** — logged `tracing::warn!` on store read failures and skipped writing / returned empty in `plugins/umbral-sessions/src/lib.rs`.
143. [x] **[LOW] umbral-sessions — `clearsessions` is store-blind** — added `SessionStore::purge_expired()` (implemented on `DbStore` / `CachedDbStore`, default no-op for `CookieStore` / `RedisStore`) and routed `ClearSessionsCommand` through `active_store().purge_expired()` in `plugins/umbral-sessions/src/{store.rs,lib.rs}`.
144. [x] **[LOW] umbral-sessions — the `Session` docstring describes an `id` that doesn't exist** — rewrote `Session` docstring to describe `id` as the hex SHA-256 hash of the raw token in `plugins/umbral-sessions/src/lib.rs`.
145. [x] **[LOW] umbral-tasks — a doc-comment was split across `Task` and `EnqueueOptions`** — restored separate doc comments on `Task` and `EnqueueOptions` in `plugins/umbral-tasks/src/lib.rs`.
146. [x] **[LOW] umbral-tasks — cron schedules are evaluated in UTC, undocumented** — documented UTC cron evaluation in `plugins/umbral-tasks/src/lib.rs` and `documentation/docs/v0.0.1/plugins/tasks.mdx`.
147. [x] **[LOW] umbral-openapi — the spec's `required` omits the `col.default` exemption the server honors** — added `&& col.default.is_empty()` to schema `required` computation plus unit test `defaulted_columns_are_not_marked_required_in_openapi_schema` in `plugins/umbral-openapi/src/lib.rs`.
148. [x] **[LOW] umbral-graphql — a transient read error silently drops a subscription event** — distinguished `Ok(None)` vs `Err(e)` with `tracing::warn!` on read errors in `plugins/umbral-graphql/src/subscription.rs`.

149. [x] **[LOW] umbral-cache — read paths still swallow backend errors silently while writes log** — added `tracing::warn!` on backend error in both `SqliteBackend::get` and `RedisBackend::get` in `plugins/umbral-cache/src/lib.rs`.
150. [x] **[LOW] umbral-cache — Redis rounds sub-second TTLs up to ≥1s; memory/SQLite are exact** — switched `RedisBackend` TTL storage from `SETEX` to millisecond-precision `PSETEX` (`conn.pset_ex`) in `plugins/umbral-cache/src/lib.rs`.
151. [x] **[LOW] umbral-cache — plain `set` never prunes old tag membership (all backends)** — pruned prior tag membership on plain `set` across `MemoryBackend`, `SqliteBackend`, and `RedisBackend` plus regression test `plain_set_prunes_prior_tag_membership_memory_and_sqlite` in `plugins/umbral-cache/src/lib.rs`.
152. [x] **[LOW] umbral-permissions — three DB probes swallow errors while the sibling warns and denies** — extracted shared `probe_auth_user_flags` logging `tracing::warn!` on DB error across `middleware.rs` and `rest.rs`, and logged `Err` on `current_user_id_str` and `user_perms` probes.
153. [x] **[LOW] umbral-permissions — rustdoc drift from the i64→String PK migration** — updated `has_perm`/`user_perms` rustdocs to `user_id: &str` and removed shipped `permission_required` from `Deferred` in `plugins/umbral-permissions/src/{lib.rs,perm.rs}`.
154. [x] **[LOW] umbral-tenants — an invalid stored `schema_name` collapses to `None` (= shared) instead of failing closed** — added `INVALID_TENANT_SCHEMA` sentinel in `TenantRouter::schema_for_table`, validated `t.schema_name` with 500 fail-closed in `tenant_resolution_middleware`, updated `Tenant::schema_name` doc, and pinned with tests in `plugins/umbral-tenants/src/lib.rs`.
155. [x] **[LOW] umbral-email — the documented console opt-in doesn't work** — tracked `env_forced_console` on `EmailConfig` and honored `UMBRAL_EMAIL_BACKEND=console` in `console_backend_allowed` (with warn log in non-Dev/Test) plus unit test in `plugins/umbral-email/src/lib.rs`.
156. [x] **[LOW] umbral-email — the SMTP transport is rebuilt per send (no connection reuse)** — cached the built `AsyncSmtpTransport<Tokio1Executor>` in a process-wide `SMTP_TRANSPORT` slot (`cached_smtp_transport`) in `plugins/umbral-email/src/lib.rs`.
157. [x] **[LOW] umbral-security — 404 responses miss every security layer** — moved 404 fallback installation before plugin `wrap_router` layers in `crates/umbral-core/src/app.rs` (Phase 5.48) and added regression test `plugins/umbral-security/tests/not_found_headers.rs`.
158. [x] **[LOW] umbral-signals — the `tokio` dependency is unused by the library** — removed unused `tokio` entry from `[dependencies]` in `plugins/umbral-signals/Cargo.toml`.
159. [x] **[LOW] umbral-logs — `RequestLog.ip` doc repeats core's off-by-one hops description** — corrected `(hops+1)`-th / `(n+1)`-th to `hops`-th / `n`-th from the right in `plugins/umbral-logs/src/lib.rs` and `crates/umbral-core/src/settings.rs`.
160. [x] **[LOW] umbral-logs — `capture_layer`'s "skips the bookkeeping entirely" comment is false** — extracted `LogsConfig::is_excluded` shared by `should_capture` and `capture_layer`, returning `next.run(req).await` immediately before header reads/allocations in `plugins/umbral-logs/src/lib.rs`.
161. [x] **[LOW] umbral-playground — `json_escape` is bare `serde_json` (no `</script>` escaping) while the docs promise breakout-proof inline script** — escaped `<`, `>`, `&`, U+2028, and U+2029 in `json_escape` + unit test `json_escape_is_script_context_safe` and updated integration test in `plugins/umbral-playground/{src/routes.rs,tests/rust_integration.rs}`.
162. [x] **[LOW] umbral-rls — module docs, comments, and `rls.mdx` describe behavior the crate no longer has** — refreshed `plugins/umbral-rls/src/lib.rs`, `plugins/umbral-rls/tests/integration.rs`, and `documentation/docs/v0.0.1/plugins/rls.mdx` to match `FORCE`, transactional apply, Prod SQLite hard-error, and undeclared-policy drop reconciliation.
163. [x] **[LOW] umbral-health — duplicate `HealthCheck` names silently collide in the readiness body** — disambiguated duplicate and reserved (`database`, `migrations`, `shutdown`) check names (`#2`, `#3`, ...) at registration with `tracing::warn!` + unit test in `plugins/umbral-health/src/lib.rs`.
164. [x] **[LOW] umbral-analytics — no default exclusion prefixes (unlike umbral-logs)** — added `DEFAULT_EXCLUDE_PREFIXES` (`/healthz`, `/ready`, `/readyz`, `/favicon.ico`, `/static/`, `/admin/static/`, `/realtime/`, `/__umbral/`) merged additively in `resolved_exclude_prefixes` + unit test in `plugins/umbral-analytics/src/lib.rs`.
165. [x] **[LOW] umbral-analytics — key/host resolvers re-read `from_env` and `on_ready` ignores `ctx`** — threaded `Some(&ctx.settings)` from `on_ready` into `resolve_api_key`/`resolve_host` via `extra_str` (preferring explicit/ambient `Settings` over `from_env()`) + unit test in `plugins/umbral-analytics/src/lib.rs`.
166. [x] **[LOW] umbral-livereload — the body-read failure arm silently returns an empty body** — logged `tracing::warn!` before returning the empty body on body-read error in `plugins/umbral-livereload/src/lib.rs`.

167. [x] **[LOW] repo — root `CHANGELOG.md` has no `[0.0.13]` section** — promoted shipped items under `## [0.0.13]` and updated `[Unreleased]` / `[0.0.13]` compare links in `CHANGELOG.md`.
168. [x] **[LOW] repo — `STABILITY.md` is stale by two releases and claims CI enforcement that doesn't exist** — bumped `STABILITY.md` to `0.0.13` and aligned MSRV/CI prose with `.github/workflows/ci.yml`.
169. [x] **[LOW] repo — `crates/README.md` documents the pre-`ec8dda33` workspace layout** — updated `crates/README.md` to repo-root `target/` / `Cargo.lock` and added `umbral-casing/` and `umbral-testing/` to the crate table.
170. [x] **[LOW] repo — `scripts/create_db.sh` is gitignored yet referenced by an example README** — removed `create_db.sh` from `.gitignore` and committed `scripts/create_db.sh`.
171. [x] **[LOW] repo — `deploy-docs.yml`'s yarn rationale is false and `documentation/` commits two lockfile families** — deleted redundant `documentation/pnpm-lock.yaml` and `documentation/pnpm-workspace.yaml` and fixed the comment in `.github/workflows/deploy-docs.yml`.
172. [x] **[LOW] repo — `planning/REAL-GAPS.md` carries two contradicted claims** — updated row 10 (`umbral-storage` + S3/signed URLs) and row 18 (`TempPool`/`boot()` instead of non-existent per-test DB rollback) in `planning/REAL-GAPS.md`.
173. [x] **[LOW] repo — `arch.md:101` promises `test_with_pool(...)`, never shipped** — struck unshipped `test_with_pool(...)` from `arch.md` and recorded the `TempPool`/`boot()` supersession decision in `docs/specs/01-app-and-settings.md`.
174. [x] **[LOW] repo — credential-bearing actions run on floating tags and there is no dependabot config** — pinned every GitHub Action across all 7 `.github/workflows/*.yml` files to full 40-char commit SHAs and added `.github/dependabot.yml` for `github-actions` and `cargo`.
175. [x] **[LOW] repo — the root README advertises `umbral startapp`, removed in 0.0.13** — replaced `umbral startapp` with `umbral startplugin` and `umbral plugin add` in `README.md`.

178. [x] **[FEATURE] umbral-rls / umbral-admin — expose read-only RLS status widget and full inspection page on the admin dashboard** — added `SUPERUSER_ONLY_PERMISSION` + `.superuser_only()` gating on `AdminView` and `Widget` in `umbral-admin` (enforced even when `PermissionsPlugin` is absent), added read-only `status` snapshot + `pg_class`/`pg_policies` drift reconciliation (`rls_status()`, `reconcile_status()`, `extract_guc_names()`) in `plugins/umbral-rls/src/status.rs`, exposed feature-gated (`admin`, default on; slim `--no-default-features` verified in CI) `umbral_rls::admin_widget()`, `umbral_rls::admin_card_widget()`, and `umbral_rls::admin_view()` (`/admin/custom-views/security/rls/`) in `plugins/umbral-rls/src/admin.rs`, documented in `rls.mdx`, and pinned with unit + end-to-end superuser/403 integration tests (`plugins/umbral-rls/tests/admin_surface.rs`).
