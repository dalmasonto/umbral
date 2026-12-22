# v2b audit: `## Fixed` and `## Security` of changelog/0.0.14-rc.md

Method: every claim traced to a commit in `umbral-v0.0.13..HEAD`, the pre-fix code read at `umbral-v0.0.13:<path>`, and the diff plus its test read at HEAD. Short hashes below. "gaps7/gaps8/gaps6 #N" are the internal tracker (never cite publicly). Verdicts: OK / WRONG / OVERSTATED / NOT-IN-0.0.13 / MISPLACED / INTERNAL-NOISE / UNCLEAR.

## Worst problems (read these first)

1. **WRONG** Realtime: "validates inbound envelopes" is not in any commit. `238cca0c` only adds an opt-in `redis_channel_prefix(...)`. The inbound pump still does a bare `serde_json::from_str::<Envelope>` (HEAD `plugins/umbral-realtime/src/lib.rs:904`). The channel namespacing is also off by default.
2. **OVERSTATED** Security "patched all RustSec advisories (cargo-audit green)": `3c7fcde4` updated Cargo.lock but ADDED 3 new ignores (RUSTSEC-2026-0620, -0459, -0009). `.cargo/audit.toml` went from 6 to 9 suppressed advisories. The same claim is repeated in Highlights.
3. **OVERSTATED** Security "zero-trust secret/private column blocking across admin, REST, and OpenAPI": only admin (changelist search/filter/sort + palette) is enforcement. OpenAPI is schema/TS-client shape only. The REST-side change (`public_fields`/`serializable_fields`, `238cca0c`) has zero non-test callers. "zero-trust" appears nowhere in the code or commits.
4. **OVERSTATED** Security CI: "test matrix" does not exist. `ci.yml` is ONE job (fmt, clippy -D warnings, `cargo test --workspace`, two `--no-default-features` checks).
5. **Security section is mostly a restatement.** 8 of its 11 clauses repeat Fixed bullets verbatim. 2 more (bearer expiry, `allow_auto_create`) repeat Added bullets, and `allow_auto_create` is an opt-in feature, not a fix. Real vulnerabilities fixed in the batches are missing or buried (list at the end): OAuth account pre-hijack, deactivated-user OAuth sign-in, `delete_selected` privilege gap, admin inline mass-assignment, REST nested child UPDATE permission bypass, FileField stored-path-traversal on REST/admin writes, WS-upgrade registration leak (DoS), change-password session/token revocation.
6. **Behavior changes hidden inside "Fixed" wording** (upgrade impact): QuerySetTx/try_for_each now ERROR on `select_related` etc.; new `InvalidFkOrder`/`InvalidIndexTarget` refusals apply to EXISTING migration files; `max_length` now rejected on SQLite too; FK validator now accepts soft-deleted targets; bulk_create heterogeneous maps now error; username pattern + 30-day token TTL + change-password revokes other sessions are on by default. Details in the last section.
7. Internal noise to drop: "unifies commit-then-fire-signals transaction protocol" (pure refactor), log-line-only fixes, lock-poison recovery, tz warn-set cap, closed-watch-channel (marginal; code lives in the post-tag Apalis engine).
8. No bullet in Fixed is a pure post-tag-regression, but 1 pair of sub-claims is (the second index-group commit fixes a false refusal introduced by the first). Duplicated commits are listed below. The typed-prefetch revert/re-land cycle is NOT in Fixed.

---

## Fixed / ORM, Migrations & Database

| claim | verdict | evidence | corrected wording / note |
|---|---|---|---|
| PG `select_related` hydration drops related rows with a datetime column; hydration failures now logged | OK | `11740d35` (byte-identical dup `064ab719`, same patch-id). 0.0.13 `hydration.rs:831-870` decodes PG rows via `backend_pg::row_to_json` (`backend_pg.rs:32-56`: i64,f64,bool,uuid,String,else null) so `timestamptz` -> null -> Deserialize fail -> silently dropped. Fix: `decode_to_json`/`decode_pg_to_json` + `__hydrate_failed` (macros) | "On Postgres, `select_related`/`prefetch_related` no longer return related rows unhydrated when the related model has a `timestamptz` column; a hydration failure is now logged." Fix lives on the JSON path; the typed prefetch (Changed) bypasses it, still correct. |
| `fetch_annotated` + `select_related` now hydrates | OK | `17b187c3` (dup `691ad701`, same patch-id). 0.0.13 `queryset/mod.rs`: `hydrate_select_related` only called in `fetch` (~L2173), never in `fetch_annotated` (~L3215). Test `select_related_composes_with_fetch_annotated` | Note: adds a `HydrateRelated` bound to `fetch_annotated`/`_as` (every derived model has it). |
| PG `count()` strips `ORDER BY` | OK | `f413f938` (gaps8 #11) `queryset/mod.rs:2720` + `tx.rs` `clear_order_by()`. SQLite tolerated it, PG rejects | PG only. |
| PG `SUM`/`AVG` decoding of integer aggregates | OK | `9e0e0208` `backend_pg.rs:230 decode_agg`. 0.0.13 used `try_get::<f64>` for AVG and the declared type for SUM | Also covers `SUM(int2/int4)` -> BIGINT, `SUM(int8)` -> NUMERIC. Wording fine. |
| PG session GUCs applied on a fresh connection's first query | OK (and security-relevant) | `f413f938` (gaps8 #6): 0.0.13 `pg_pool_options` had only `before_acquire`; sqlx skips it on new connections. Fix `after_connect` + `before_acquire` still present at HEAD (`db.rs` `pg_pool_options`). The commit adds no test for it (PG-only path) | RLS policies reading `current_setting('app.user_id')` saw no value on the first query of each new connection. Belongs in Security (RLS). Fails closed for `col = current_setting(..)` policies; not for policies permissive on NULL. |
| `update_values` seals `Masked<T>` | OK (security: data at rest) | `f413f938` (gaps8 #8) `build_update_for(..., seal_masked)`; 0.0.13 passed plaintext to `json_to_sea_value`. Test via `update_or_create` no-double-seal path | Add: rows written through `update_values` before upgrading hold plaintext in the column; re-save them. |
| `update_values` runs field cleaners | OK | `3808fe7a` (gaps6 #23) `prepare_update_field_value` -> `cleaners::apply`. 0.0.13 `build_update_for` only `normalize_json` | fine. |
| `update_values` maps unique violations to `UniqueViolation` | OK | `f413f938` (gaps8 #10) tx and non-tx paths via `classify_sql_error` | fine. |
| SQLite dup-PK code `1555` -> `UniqueViolation` | OK | `f413f938` (#45/gaps8 #4) `validation.rs` `"2067" \| "1555"` | fine. |
| PG constraint-name parsing with underscored table names | OK | `58838650` (#46) `parse_pg_column_from_constraint` longest-suffix match; test `pg_constraint_parser_handles_multi_word_tables` | Separate commit from the 1555 fix; fine to keep as one bullet. |
| Shared view-write refusal / create validation across `save`, `upsert`, `bulk_update`, `delete_instance`, `QuerySetTx` | OK | `a70517f1` (#39) `reject_view_write` `mod.rs:1861`, `validate_typed_create_map(_in_tx)`. 0.0.13: those terminals could write to read-only views and skipped choices/FK/M2M validation | User terms: "`save()`/`upsert()`/`bulk_update()`/`delete_instance()` and in-transaction creates now refuse writes to read-only views and run the same validation as `create()`." |
| Shared UPDATE field prep (normalize, freeze `auto_*_add`, refresh `auto_*`) | OK | `a70517f1` (#40) `prepare_update_field_value` `mod.rs:1904`; `bulk_update` previously rewrote `auto_now_add`/`auto_user_add` columns | User terms: "`bulk_update` no longer overwrites `created_at`-style `auto_now_add` columns; `save()` UPDATEs normalize and stamp consistently." |
| Audit entries on `save`-UPDATE, `upsert`, `delete_instance`; delete audit+signals gated on `affected > 0` | OK | `f9a8651e` (#38) | fine. |
| "unifies commit-then-fire-signals transaction protocol" | INTERNAL-NOISE | `f9a8651e` (#55) `db.rs:1249 run_in_tx`: pure extraction of four copies, diff shows identical behavior | Delete from release notes. |
| Seeds/flushes M2M handles in `save()`/`upsert()` | OK | `21fe1f36` (#3) `row.set_m2m_parent_ids(); take_pending_m2m_into; write_pending_m2m` in upsert/save-INSERT/save-UPDATE; 0.0.13 only did this in `create` (`mod.rs` ~4942-5081) | "M2M values assigned on a model passed to `save()`/`upsert()` are now persisted (they were silently dropped)." Adds `HydrateRelated` bound. |
| `M2M::fetch` filters soft-deleted children | OK | `e2f29144` (#48) | fine. |
| Self-referential soft-delete cascade | OK | `d4f1284e` (#4) `soft_delete_cascade.rs` | fine. |
| "aligns FK-existence validators on soft-delete scope" | UNCLEAR (hides direction) | `3464002d` (#44) adds `.with_deleted()` to ambient `check_fk_row_exists` (`validation.rs`); in-tx variant already counted soft-deleted rows | Behavior change: a write pointing at a soft-deleted parent is now ACCEPTED by the ambient validator (previously rejected). Say so, or move to Changed. |
| M2M / `Relation::resolve_pool` / `Search::across` via `DatabaseRouter` | OK (multi-DB only) | `a70517f1` (#47) `m2m.rs junction_pool_for_*_by_junction`; `e04fd66c` (#43) `search.rs routed_branches` | Only matters with a custom `DatabaseRouter`. |
| Guards `QuerySetTx` and `try_for_each` against unsupported builders | UNCLEAR (breaking) | `e04fd66c` (#41) `tx.rs:59 guard_unsupported_builders` returns `sqlx::Error::Protocol`; `6002bba6` (#92) `mod.rs:1721 guard_pg_terminal_unsupported`. Before: silently returned unhydrated rows / dropped `.only()` | Now an ERROR when `select_related/prefetch_related/join_related/.only()` is used on tx read terminals. Call out in Changed. |
| logs materialized-recompute DB errors | INTERNAL-NOISE | `e2f29144` (#49) log-only | drop. |
| drains `DYNAMIC_POOLS` in `db::close()`; consistent lock-poison recovery | OK / INTERNAL-NOISE | `e2f29144` (#56) real (tenant pools leaked at shutdown); `d51e48d5` (#115) poison policy = internal | Keep first half only. |
| Enforces `max_length` (400 instead of PG 500) | OK but MISPLACED | `3808fe7a` (gaps6 #22) `validate_text_lengths` in all create/update validators; 0.0.13 validated nowhere | Not a migration fix. Behavior change: over-long strings are now 400 on SQLite as well (SQLite never enforced `varchar(N)`). Move to the ORM-write bullet. |
| FK creation ordering | OK (+ upgrade impact) | `3808fe7a` (gaps6 #31) `migrate.rs diff` holds `existing_table_alters` until after `CreateTable`; `InvalidFkOrder` (`migrate.rs:2013`) enforced in `read_migration_file` on both backends | New refusal also applies to EXISTING migration files with the reversed order (SQLite tolerated them before). |
| `db_constraint` diffing | OK | `d4f1284e` (#7) `prev_col.db_constraint != curr_col.db_constraint` in `AlterColumn` trigger | fine. |
| Rejects invalid index target columns (`InvalidIndexTarget`/`InvalidDeclaredIndex`) | OK | `1a73bcbe` (dup `55b57875`, same patch-id). 0.0.13 `migrate.rs` has 0 hits of either variant, HEAD 8. SQLite built a UNIQUE index over two string literals (constant key) | Real corrupt-index bug. Same upgrade-impact note as above (damaged existing migration files are now refused). The companion `4cd5af96` (dup `7e182547`) fixes a false refusal introduced by `1a73bcbe` itself: NOT user-facing, must not be a separate bullet. |
| Newly added PK column no longer routed to `AddColumn` | OK | `d51e48d5` (#53) now `MigrateError::UnsafeAlter` | It now errors (requires manual table recreation). |
| `transferdata` PG `INT4` resume decode | OK | `d4f1284e` (#6) `transfer.rs read_state` | fine. |
| `inspectdb` struct-name collision/escaping | OK | `21a541ca` (#34/#51/#52) | fine. |
| `reset_sequence` error propagation; SQLite backup checked int conversions | OK / minor | `3464002d` (#97/#98) | Could be dropped. |
| `bulk_create` asserts homogeneous columns | OK but MISPLACED | `7ea7f8d0` (#37) `build_insert_many_for` returns `WriteError::Validator` naming row+column; 0.0.13 silently dropped values/PKs | Not a migration/inspectdb/transferdata fix; data-loss fix and now an error for ragged maps. |

## Fixed / REST, GraphQL & Realtime

| claim | verdict | evidence | corrected wording / note |
|---|---|---|---|
| REST object-scope typing (`Restrict`, `RestrictIn`, `object_scope_allows_create`) | OK | `c26ff252`. 0.0.13 `Restrict` bound raw strings (`Expr::col(col).eq(val)`), `RestrictIn` treated any `ForeignKey` as integer (FK to UUID/String PK -> always DenyAll). Fix: `typed_restrict_expr` (`lib.rs:168`) via `fk_effective_type`; `TypedScopeValues::Uuids` | "Fails closed" is true only for known columns; unknown/computed columns keep string binding. |
| Typed temporal/UUID REST filters; `42883` -> 400 | OK | `3808fe7a` (gaps6 #32) `filtering.rs coerce_value` bound `String` for Date/Timestamptz/Timestamp/Time/Uuid in 0.0.13; `lib.rs` maps `42883` to `BadInput("invalid filter or operator for column type")` | "opaque" is accurate. PG only. |
| `.action_by` enforces object scope and output stripping | OK | `4d5b22da` (#18/#20) `action_by_dispatch`: 0.0.13 fetched with `FilterClause::default()` and empty unlock/reveal lists and handed the raw row to `ctx.resolved_row` | Exposure requires a handler that returns the resolved row. Security-relevant, repeated in Security. |
| Nested child UPDATE enforces the child's Update permission | OK, SECURITY-RELEVANT, not in Security | `4d5b22da` (#19) `RestNestedGate::check_update` `rest/lib.rs:5554`; trait default was allow | Authorization bypass: a PATCH with nested child PKs skipped the child's permission. |
| Bulk create/update reject undeclared nested arrays | OK | `7ea7f8d0` (#72) `reject_undeclared_nested` | Behavior change: previously silently dropped. |
| `ActionError::Internal` -> `ApiError::Internal` | OK | `e2f29144` (#73) | fine (DB errors were reported as 400). |
| GraphQL CSRF guard across SSE POST; Origin check on WS | OK (caveat) | `4d5b22da` (#14) `graphql/lib.rs:918`: `route_layer` moved after WS/SSE routes. Origin-vs-Host exact string compare, only when BOTH headers are present | Cross-site WebSocket hijacking fix. Caveat for the notes: a proxy that rewrites `Host`, or a frontend on another origin, now gets 403 on WS. |
| GraphQL owner scope on create | OK | `238cca0c` (#63) `mutation.rs:959 owner_scope`; 0.0.13 applied owner scope on update/delete only (`mutation.rs:216,264`) | Security-relevant; anonymous create on owner-scoped models now refused, owner column injected. |
| Removes flat `RowLoader` batch cap | OK | `4d5b22da` (#15) dropped `.limit(MAX_LIMIT)` in `fetch_where_in` | Was silent truncation. |
| Sanitizes raw ORM/sqlx errors | OK, security (info leak), not in Security | `e2f29144` (#64) `loader.rs` returns generic "database error" | Add to Security. |
| NULL-aware cursor pagination | OK | `f9a8651e` (#62) `order_nulls_last`, `Cursor.v: Option<String>`; 0.0.13 turned NULL sort values into empty-string cursors | Also listed in Added ("NULL-aware ordering"). |
| `on_failed_upgrade` cleans aborted WS upgrades | OK, DoS-relevant | `4d5b22da` (#17) `ws.rs:212`; leaked registrations until `max_connections` (default 10,000) exhausted | Add to Security as availability. |
| "namespaces the Redis backplane channel" | OVERSTATED | `238cca0c` (#71) `redis_channel_prefix(...)` `lib.rs:2331`, default None = old unprefixed channel | "Adds `RealtimePlugin::redis_channel_prefix` so apps sharing a Redis DB can isolate their channels (off by default)." Move to Added. |
| "validates inbound envelopes" | WRONG | No such code. `git diff umbral-v0.0.13..HEAD -- plugins/umbral-realtime/src/lib.rs` has no validation of inbound pub/sub payloads; HEAD `lib.rs:895-911` still just `from_str::<Envelope>` | Delete this clause. |

## Fixed / Auth, Sessions, OAuth, Security & RLS

| claim | verdict | evidence | corrected wording / note |
|---|---|---|---|
| `Action::Insert` RLS policy DDL (`WITH CHECK`, no `USING`) | OK | `f413f938` (#21/gaps8 #7) `rls/lib.rs:386 render_policy_sql`; PG rejects `USING` on `FOR INSERT` and `WITH CHECK` on SELECT/DELETE. Tests `render_insert_policy_*`, `render_select_and_delete_*` | Failed loudly at boot (not silent). Also fixes SELECT/DELETE with `with_check`. |
| RLS apply in one transaction | OK | `e0931f22` (#74) | Closes the DROP-then-CREATE gap. |
| Warns at boot when paired with `umbral-tenants` | OK but not a fix | `d51e48d5` (#75) `tracing::warn!`; policies still cover only the boot pool's schema | Say "known limitation: RLS policies are not applied to tenant schemas; a boot warning now says so." |
| Password hashing off async workers (change/reset) | OK (availability) | `9e0e0208` (#12) `hash_password_async` | fine. |
| Auth throttle keys normalized | OK, SECURITY | `f413f938` (#13) `throttle.rs:233 login_key` (`normalize_username`; email keys via `normalize_email`). Tests `login_and_email_keys_normalize_*` | Brute-force budget bypass via case/whitespace variants. |
| OAuth linking checks `email_verified_at` and `is_active` | OK, SECURITY (under-described) | `e0931f22` (#67/#68) `oauth/policy.rs:137`. 0.0.13 rule 3 linked a provider-verified email to ANY local account with that email, and rules 1/3 never checked `is_active` | Real fixes: OAuth pre-hijacking (attacker pre-registers victim's email unverified) and deactivated users signing in via OAuth. Side effect: a verified-provider login that matches an UNVERIFIED local account now falls to auto-create and hits the unique `email` (`auth/lib.rs:380`), so it errors instead of linking. Say so. |
| "hardens registration/password-reset flows" | UNCLEAR | Nothing named. Actual commits: `43992dd9` (gaps6 #25) username/email validation + `409 username_taken/email_taken` (`DEFAULT_USERNAME_PATTERN`, `auth/lib.rs:142`); (#26) change-password revokes other tokens/sessions; (#30) change-password failure throttle | Name the real items; they are behavior changes/new features (see last section). |
| `max_session_age` enforced on every request | OK, SECURITY (opt-in setting) | `9e0e0208` (#22) `sessions/lib.rs:1448`; 0.0.13 enforced only in `read_session` (L613), not `session_layer` | Applies only when `SessionsPlugin::max_session_age` is set. |
| "never sets a session cookie when store save fails" | OK, wording | `9e0e0208` (#23) `sessions/lib.rs:1530`: logs error and returns 500 | "A failed session save now returns 500 instead of 200 plus a cookie pointing at nothing." |
| Flash messages preserved in `Messages::add`/`read` | OK | `7ea7f8d0` (#77) reads request-scoped record first | fine. |
| `create_session`/out-of-request login via `active_store().save` | OK (non-DB stores only) | `e04fd66c` (#78); 0.0.13 wrote DB rows directly, bypassing Cookie/Redis stores | Only matters with a non-DB `SessionStore`. |
| "Validates `csrf_exempt` prefixes at registration time" | OVERSTATED wording | `e0931f22` (#76) `security/lib.rs:564 from_config` (state build, not registration): ignores empty/`/` prefixes with `warn`, prepends a missing leading `/`; never errors | "Empty or root `csrf_exempt` prefixes (which would have disabled CSRF app-wide) are now ignored with a warning, and slash-less prefixes are normalized." Security-relevant: add to Security. |

## Fixed / Admin, Tasks, Storage, Cache, Email & Dev Tools

| claim | verdict | evidence | corrected wording / note |
|---|---|---|---|
| Throttles admin login with `Retry-After` | OK, SECURITY | `f413f938` (gaps8 #14) `admin/auth.rs:171`; 0.0.13 `umbral-admin/src` had zero throttle hits. `Retry-After` also added to `/api/auth/login` 429 | Duplicated in Security. |
| Blocks secret/private/masked columns from changelist search/filter/sort and palette | OK | `21fe1f36` (#9) `rows.rs:36 is_queryable_col`; `503eb4f2` palette (0.0.13 palette searched every column and could pick a secret column as label) | Blind-oracle fix. |
| Inline readonly skip-set | OK, SECURITY | `d4f1284e` (#8) `inlines.rs`; 0.0.13 inline writes had no mass-assignment skip-set | Missing from Security. |
| Change-password (`update_server_column`) works again | OK | `21fe1f36` (#10) `dynamic.rs:1576`; 0.0.13 `update_one` rejected `noform`/`noedit` password column after gaps4 #1 hardening, so the endpoint always failed | "Admin change-password was broken; fixed." |
| Create-with-password hash retained | OK | `d4f1284e` (#11) `rows.rs insert_row_in_tx` kept `pw_col` out of the skip-set; 0.0.13 computed the hash then dropped it from the INSERT | fine. |
| Bulk `delete_selected` requires `Action::Delete` | OK, SECURITY | `e0931f22` (#30) `actions.rs:86,243` | Hard-delete was gated only by Change permission; missing from Security. |
| Validates FileField/ImageField keys on form writes | OK, DUPLICATE | Same fix as the Storage bullet (#31 "closed by #5", `d4f1284e`) | Merge with Storage bullet. |
| Validates decoded media-proxy keys | OK, DUPLICATE of Security #1 | `f413f938` (#1) | Keep in ONE place (Security). |
| FileField key validation on dynamic writes | OK, SECURITY | `d4f1284e` (#5) `write.rs:607 validate_file_field_json`, called in `dynamic.rs:3282,3550,4501,5397`. 0.0.13 `validate_storage_key` ran only inside typed `Deserialize` (`file_field.rs:227`), so REST/admin JSON writes could store `../..`/absolute keys | Stored path traversal feeding serve/delete-cleanup. Missing from Security. |
| `TypeLimitedStorage::{put, put_stream}` + bounded 8 KiB sniff | OK | `4d5b22da` (#25) + `d4f1284e` (#24) `media.rs:1312 SNIFF_WINDOW`. 0.0.13 `.accept(..)` + `save_deferred()` failed every upload; `store_stream` buffered the whole body before the type check (its comment claimed the size cap bounded it, but the cap runs after) | Add: closes unbounded buffering (memory DoS) on typed uploads. |
| Logs `media_invalidate_on` decode failures | INTERNAL-NOISE | `7ea7f8d0` (#79) log line | drop. |
| `task_timeout` handler cancellation | OK, but an Apalis side-effect | 0.0.13 `tasks/lib.rs` ~1153-1181: `tokio::time::timeout(limit, join)` drops the `JoinHandle`, which DETACHES (does not abort) the handler despite its comment. Fixed by `761e75b8` (Apalis `TimeoutLayer`, `lib.rs:968,1152`); `9e0e0208` only archived #26 | "`task_timeout` now cancels the running handler (0.0.13 only stopped waiting for it)". Tie it to the Apalis item. |
| Restores `periodic_admin_model()` feature gate | OK, wording | `9e0e0208` (#27) `lib.rs:2510`. The gate never existed (added with the fn in `a2daa000`, pre-0.0.13): `--no-default-features` failed to compile | "Fixed `umbral-tasks` failing to build with `default-features = false`." |
| Closed watch channels as clean shutdown | INTERNAL-NOISE (marginal) | `e2f29144` (#80) edits the Apalis `run_with_ctx` closures (post-tag code). 0.0.13 `WorkerOptions::default` leaked its sender, so only a caller-dropped sender could spin | drop. |
| Periodic claim + enqueue in one transaction | OK | `f9a8651e` (#82); 0.0.13 `fire_due_periodic` claimed, then `enqueue_periodic` separately (lost fire) | fine. |
| Disables removed `.periodic()` specs | OK | `58838650` (#83) | fine. |
| `get_or_compute_tagged` guards racing busts | OK | `e0931f22` (#33) | fine. |
| `umbral-email` timed `OnceLock` client + ambient settings | OK | `e2f29144` (#60), `7ea7f8d0` (#61); 0.0.13 built a no-timeout default client per send | fine. |
| `register_tenant_database` re-runnable | OK | `3464002d` (#84) | fine. |
| LiveReload `Content-Encoding` / query strings | OK (dev tool) | `58838650` (#87/#88) | fine. |
| `scrub_path` secret patterns | OK, privacy | `58838650` (#89) | Could sit in Security (secrets leaking into analytics). |
| Caps unknown-timezone warn set | INTERNAL-NOISE | `7ea7f8d0` (#57) | drop. |
| `ensure_dependency` dotted spelling; plugin command flag errors; `Form` derive skip-list; keyword/raw-ident macros | OK, minor | `238cca0c` (#58/#59/#65), `21a541ca` (#66) | #66 also adds a compile error for model names that collide with Rust keywords (behavior change). |

## Security

| claim | verdict | evidence | corrected wording / note |
|---|---|---|---|
| Media proxy key traversal closed | OK, scope it | `f413f938` (#1) `media_gate.rs:26 is_safe_key` (empty, leading `/`, `..`, `\`, NUL, bad UTF-8 -> 403), test `key_for_path_rejects_traversal_absolute_backslash_nul_and_bad_utf8`. Exploitable only on the GATED non-FS proxy (`media_access`/signed URLs configured) with a path-joining backend (`FsStorage` via `media_with_storage`, custom `Storage`); the FS `ServeDir` arm used the key for the access decision only | "Arbitrary file read via percent-encoded keys (`%2Fetc%2Fpasswd`, `..%2F`) on gated media proxy mounts is fixed." Note: `FsStorage::path_for` (`media.rs:233`) still joins unvalidated keys (no defense in depth); the false "storage layer already blocks traversal" comment in `file_field.rs:48` remains. |
| Throttled admin login (Retry-After); normalized throttle keys | OK, RESTATEMENT | see Fixed | merge. |
| Expiring bearer tokens | RESTATEMENT of Added; default behavior change | `a70517f1` (#32) + `43992dd9` (gaps6 #26): `expires_at`, `DEFAULT_TOKEN_TTL_DAYS=30`, `token_ttl`, `token_lifetime(idle,max_age)`, `prune-tokens` | Say "new tokens expire after 30 days by default" and that `auth_token.expires_at` needs `makemigrations`/`migrate`. |
| `is_active` + `email_verified_at` OAuth link checks | OK, RESTATEMENT, under-described | see Fixed | Name the vulnerabilities (pre-hijack, deactivated sign-in). |
| `allow_auto_create` opt-out | MISPLACED | `9e0e0208` (gaps8 #12): new knob, default `true` (`oauth/lib.rs`), no behavior change | Not a hardening; it is Added (already there). |
| GraphQL WS/SSE CSRF + create owner-scope; `action_by` scope/strip; Masked on `update_values`; `max_session_age` | OK, RESTATEMENT | see Fixed | merge. |
| "zero-trust secret/private column blocking across admin, REST, and OpenAPI" | OVERSTATED | Admin: `21fe1f36`/`503eb4f2`. OpenAPI: `d51e48d5` (#69/#70) `client_gen.rs` only changes generated schema/TS (`in_create`/`in_update` omit secret and write-denied columns). REST: only `is_write_denied` re-export; `public_fields`/`serializable_fields` (`238cca0c` #94) have no callers outside `tests/model_exposure.rs` | "Admin search/filter/sort and ⌘K palette can no longer probe secret/private/masked columns; generated OpenAPI/TypeScript Create/Update shapes omit secret and write-denied columns." Drop "zero-trust". |
| Added full workspace CI (fmt, clippy -D warnings, test matrix, feature checks) | OVERSTATED | `21fe1f36`: `.github/workflows/ci.yml` = one job: fmt, `clippy --workspace --all-targets -D warnings`, `cargo test --workspace`, `cargo check -p umbral-tasks --no-default-features`, `-p umbral-rls --no-default-features`. No matrix. `ci.yml` absent at the 0.0.13 tag | CI, not user-facing. If kept: "Added a CI workflow (fmt, clippy, tests, slim-feature builds)". |
| Aligned `deny.toml` / `.cargo/audit.toml` | OVERSTATED | `3464002d` (#90) mirrored the ignore lists; `deny.toml` is still run by no workflow | drop or say "ignore lists mirrored". |
| Patched all RustSec advisories (`cargo-audit` green) | OVERSTATED | `3c7fcde4`: lockfile refresh plus 3 NEW ignores (curve25519-dalek 4.1.3 AVX-512, libsqlite3-sys 0.30.1, time 0.3.45). `.cargo/audit.toml` ignores: 6 at tag, 9 at HEAD (L16-59), each with a written triage reason | "Refreshed dependencies and made `cargo-audit` pass; 9 advisories remain explicitly triaged (upstream-blocked or unreachable)." Fix the Highlights line too. |
| SHA-pinned all GitHub Actions | OK | `b26291d8` (#174): all 24 `uses:` lines across 7 workflows are 40-hex pinned; `dependabot.yml` added | fine. |

## Security-relevant fixes not mentioned in Security

| fix | commit / evidence | where it appears now |
|---|---|---|
| OAuth pre-hijack: provider-verified email auto-linked to an UNVERIFIED local account | `e0931f22` (#67) `policy.rs:137`; 0.0.13 `policy.rs` rule 3 had no `email_verified_at` check | Fixed (one clause) |
| OAuth sign-in by a deactivated user (rules 1 and 3 lacked `is_active`) | `e0931f22` (#68) | Fixed (one clause) |
| Admin bulk `delete_selected` hard-deleted with only Change permission | `e0931f22` (#30) `actions.rs:86,243` | Fixed only |
| Admin inline formsets accepted `noform`/sensitive/`auto_now` columns (mass assignment) | `d4f1284e` (#8) | Fixed only |
| REST nested child UPDATE skipped the child's Update permission | `4d5b22da` (#19) `rest/lib.rs:5554` | Fixed (not named as authz) |
| FileField/ImageField keys unvalidated on REST/admin writes (stored traversal) | `d4f1284e` (#5/#31) | Fixed twice |
| RLS: session GUCs unset on a new connection's first query | `f413f938` (gaps8 #6) | Fixed (ORM) |
| WS-upgrade registration leak -> connection-cap exhaustion | `4d5b22da` (#17) | Fixed (Realtime) |
| `.accept()` uploads buffered whole body before the type check | `d4f1284e` (#24) | Fixed (Storage) |
| GraphQL leaked raw driver error text | `e2f29144` (#64) | Fixed (GraphQL) |
| Empty/root `csrf_exempt` prefix could disable CSRF app-wide | `e0931f22` (#76) | Fixed (Security prefix) |
| change-password revokes the user's OTHER bearer tokens and sessions by default (`revoke_other_sessions_on_password_change`), plus per-user failure throttle on `/change-password` and `prune-tokens` | `43992dd9` (gaps6 #26/#30) `auth/lib.rs:620` | NOWHERE in the notes |
| Tenants: invalid stored `schema_name` fell back to the shared schema; now 500 (fails closed) | `6e181827` (#154) `tenants/lib.rs:187` INVALID_TENANT_SCHEMA; 0.0.13 `schema_for_table` returned `Schema::new(..)`=None | NOWHERE |
| Playground inline JSON not `</script>`-safe | `6e181827` (#161) | NOWHERE |
| 404 responses missed every security header | `6e181827` (#157) | NOWHERE |
| S3 `exists()` mapped 401/403 to `Ok(false)` | `a3073223` (#137) | NOWHERE |
| Admin: floating CDN scripts removed, SRI on lazy editors | `35c12002` (gaps8 #15) | Added (not framed as security) |
| Analytics `scrub_path` leaked token-shaped URL segments | `58838650` (#89) | Fixed only |

## Behavior changes hiding in Fixed wording (suggest a Changed/upgrade-notes entry)

- Tx read terminals / `try_for_each`: now return an error on `select_related`/`prefetch_related`/`join_related`/`.only()` (`e04fd66c`, `6002bba6`).
- Migrations: `InvalidFkOrder` and `InvalidIndexTarget` refuse EXISTING migration files on read, on both backends (`3808fe7a`, `1a73bcbe`). `PK added -> UnsafeAlter` (`d51e48d5`).
- `max_length` rejected pre-DB on every backend, so SQLite apps that stored over-long strings now get 400 (`3808fe7a`).
- `bulk_create` with ragged maps now errors (`7ea7f8d0`); REST bulk create/update reject undeclared nested arrays (`7ea7f8d0`).
- FK existence validator accepts soft-deleted targets (`3464002d`).
- Model names that collide with Rust keywords are a compile error (`21a541ca`).
- `save()`/`upsert()` gain a `HydrateRelated` bound; `fetch_annotated` too (`21fe1f36`, `17b187c3`).
- Auth defaults: username pattern `^[A-Za-z0-9_.-]{2,40}$` and 400/409 error codes (`43992dd9`); 30-day bearer TTL; change-password revokes other tokens/sessions; `auth_token.expires_at` migration needed.
- OAuth: verified-email sign-in matching an unverified local account no longer links (errors on unique email).
- GraphQL WS: cross-origin (Origin != Host) upgrades get 403; breaks proxies that rewrite `Host`.

## Provenance and duplicate commits (none of this belongs in notes)

- Byte-identical cherry-picks (same `git patch-id`): `11740d35`=`064ab719`, `17b187c3`=`691ad701`, `1a73bcbe`=`55b57875`, `4cd5af96`=`7e182547`, `9ff6881f`=`b4ec78cf` (CachedDbStore, an Added item). `1caf46d4`/`68c4fb20` (test flake) and `4a4ca0f2`/`09f25aae` (example manifest pin) are the same pair pattern. All came in via PR #14 and a second landing; each fix still shipped once.
- `4cd5af96`/`7e182547` fixes a regression created by `1a73bcbe` (false refusal of a valid alter + grouped column): never user-facing.
- Typed-prefetch revert/re-land (`5f9cc00c`, `b0ae1115`, `70debad1`, `5bcd2087`, `e5dc0c3e`) does not appear in Fixed.
- Commit messages for the gaps7/gaps8 batches have empty bodies; evidence is in `planning/archive/gaps{6,7,8}-done.md` and the diffs. Several archive entries are closed by "already superseded" or "verified already implemented" (#26, #176) rather than a code change in that commit.
