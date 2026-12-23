# gaps8 — findings from building on umbral (filed 2026-12-05)

Source: real-app usage. SISI × Soko FOMO (Rust + umbral plugins backend, Next.js frontend), built by a multi-agent team. Entries are things the app had to hand-roll or work around, where umbral could carry the weight.

Conventions (same as gaps7): `[ ]` = open. Numbers are stable identifiers; never renumber or reuse them. Append new entries at the END (max + 1). When closing, archive the full write-up to `planning/archive/gaps8-done.md` under the same number, and leave a one-line `[x] … — archived` stub in place.

---

1. [x] **[MEDIUM] umbral-rest — admin-style list endpoints can't be built on `RestPlugin` (no batched per-page hydration / aggregate annotations), and the docs read as "exposes everything"** — archived in `planning/archive/gaps8-done.md` (2026-12-20).

2. [x] **[MEDIUM] umbral-realtime — identity resolution only sees handshake headers, so bearer-token apps can't authenticate browser WebSocket/SSE clients** — archived in `planning/archive/gaps8-done.md` (2026-12-20).

3. [x] **[HIGH] umbral-cli (serve, Dev) — auto-migrate writes AND applies destructive migrations from whatever is on disk** — archived in `planning/archive/gaps8-done.md` (2026-12-20).
    - (4) Docs: never point a Dev-mode server at a shared DB or tree; run deployed and demo binaries from a clean checkout with `Environment::Prod` semantics.

    *(src: SISI soko_fomo, :8000 incident 2026-12-04, recovered from `.backups`)*

4. [x] **[MEDIUM] umbral-core (orm) — SQLite PK clash `1555` not mapped to `UniqueViolation`** — archived (`planning/archive/gaps8-done.md`)

5. [x] **[LOW] umbral-core (orm) — unbounded `Model::objects().fetch()` is the path of least resistance and nothing flags it** — archived in `planning/archive/gaps8-done.md` (2026-12-20).

6. [x] **[HIGH] umbral-core (db) — session variables not set on new PG connections' first query** — archived (`planning/archive/gaps8-done.md`)

7. [x] **[MEDIUM] umbral-rls — insert-only RLS policies emit invalid `USING`** — archived (`planning/archive/gaps8-done.md`)

8. [x] **[HIGH] umbral-core (orm) — `update_values` writes `Masked<T>` fields as plain text** — archived (`planning/archive/gaps8-done.md`)

9. [x] **[MEDIUM] umbral-core (orm) — `Aggregate::sum`/`avg` on integer columns fail to decode on Postgres** — archived (`planning/archive/gaps8-done.md`)

10. [x] **[LOW] umbral-core (orm) — unique violation in `update_values` not mapped to `UniqueViolation`** — archived (`planning/archive/gaps8-done.md`)

11. [x] **[MEDIUM] umbral-core (orm) — `count()` keeps `ORDER BY`, which Postgres refuses** — archived (`planning/archive/gaps8-done.md`)

12. [x] **[HIGH] umbral-oauth — OAuth auto-create toggle (`allow_auto_create`)** — archived (`planning/archive/gaps8-done.md`)

13. [x] **[MEDIUM] umbral-security — bearer-aware CSRF exemption (`csrf_exempt_bearer`)** — archived (`planning/archive/gaps8-done.md`)

14. [x] **[HIGH] umbral-admin — admin login unthrottled + missing `Retry-After`** — archived (`planning/archive/gaps8-done.md`)

15. [x] **[MEDIUM] umbral-admin — admin loads scripts from public CDNs with floating versions and no integrity checks** — archived in `planning/archive/gaps8-done.md` (2026-12-20).

16. [x] **[MEDIUM] umbral-core (orm) — no ordering by a related model's column** — archived in `planning/archive/gaps8-done.md` (2026-12-20).

17. [x] **[MEDIUM] umbral-core (orm) — audit table indexes on `(table_name, row_pk)` and `at`** — archived (`planning/archive/gaps8-done.md`)

18. [x] **[MEDIUM] umbral-core (orm) — audit table has no tenant or scope column (Medium for multi-tenant)** — archived in `planning/archive/gaps8-done.md` (2026-12-20).

19. [x] **[MEDIUM] umbral-core (orm) — audit log can't omit, redact, or erase sensitive fields (privacy law)** — archived in `planning/archive/gaps8-done.md` (2026-12-20).

20. [x] **[LOW] umbral-core (orm) — audit log can't record where a change came from** — archived in `planning/archive/gaps8-done.md` (2026-12-20).

21. [x] **[LOW] umbral-core (orm) — `Choices` fields can't be optional** — archived in `planning/archive/gaps8-done.md` (2026-12-20).

22. [x] **[LOW] umbral-auth — claims the table name `auth_token`** — archived in `planning/archive/gaps8-done.md` (2026-12-20).

23. [x] **[LOW] umbral-cli (migrate) — blocked destructive migration stops app startup** — archived in `planning/archive/gaps8-done.md` (2026-12-20).

24. [x] **[FEATURE] umbral-core (orm/nested) / umbral-rest — idempotent nested & M2M object writes ("get-or-create by natural key") including inside `bulk_create`** — archived in `planning/archive/gaps8-done.md` (2026-12-20).

25. [x] **[FEATURE] umbral-graphql — nested mutation inputs (1:1 object, 1:N array, M2M ID/object array, forward-FK object with `lookup_by`)** — archived in `planning/archive/gaps8-done.md` (2026-12-20).

26. [x] **[FEATURE] umbral-storage — cascade-delete attached files when a row is hard-deleted** — archived in `planning/archive/gaps8-done.md` (2026-12-20).

27. [x] **[FEATURE] umbral-admin / umbral-macros — declarative semantic colors & Lucide icons for `Choices` enums and boolean/status fields** — archived in `planning/archive/gaps8-done.md` (2026-12-20).

28. [x] **[FEATURE] umbral-logs / umbral-admin — pre-designed operational widgets bundled behind `umbral-logs`'s `admin` feature** — archived in `planning/archive/gaps8-done.md` (2026-12-20).

29. [x] **[FEATURE] umbral-admin — declarative user avatar field binding on `AdminBranding`** — archived in `planning/archive/gaps8-done.md` (2026-12-20).

41. [ ] **[HIGH] umbral-core / umbral-macros — `inventory` ≥ 0.3.26 leaks `unexpected_cfgs` (`cfg(target_os = "qnx")`) into every crate that uses `#[derive(Model)]`, `#[derive(Dto)]` or `#[task]` (0.0.14 release-candidate fix; mitigated by a version cap, entry stays open until the cap can be lifted)** — rustc 1.96's check-cfg does not know `qnx` (the OS is spelled `nto`), so every consumer got one warning per model and `-D warnings` builds failed. Found by the 0.0.14 test sweep on `main@37fffbe9`: 727 clippy warnings, 2 `umbral-macros` trybuild failures, and both `umbral-cli` `scaffold_compiles` tests (`umbral startproject` followed by `cargo check` with warnings denied; the second one fails inside the generated plugin's own `models.rs`, i.e. user code).
    - Root cause: `inventory` 0.3.26 (2026-12-16) added `target_os = "qnx"` beside `nto` in a `cfg_attr` inside `__do_submit` (`inventory-0.3.27/src/lib.rs` ~L546). That cfg is evaluated in the expanding crate, and rustc raises `unexpected_cfgs` for macro-expanded cfgs against the **crate root**, so no attribute emitted by a derive or attribute macro can silence it. Probed with a two-crate repro (a tiny derive emitting `inventory::submit!`, `#![deny(unexpected_cfgs)]`): `#[allow(unexpected_cfgs)]` on a wrapping `const _`, `fn`, `mod`, on the macro call, nested, and on the user's own struct all still report 1 `qnx` diagnostic; only a crate-level `#![allow]` (or the consumer's `[lints.rust]`) gives 0, and so does `inventory =0.3.25`.
    - Repro: `cargo clippy --workspace --all-targets 2>&1 | grep -c 'qnx'`; or `cargo test -p umbral-cli --test scaffold_compiles -- --ignored`. 0.3.27, the newest at the time of writing (2026-12-17), still has the line, so `cargo update -p inventory` cannot help.
    - Fix shipped: `crates/umbral-core/Cargo.toml` declares `inventory = ">=0.3, <0.3.26"` (the only manifest that does), and `Cargo.lock` is at 0.3.25. Consumers who resolve their own lockfile get the same bound through `umbral-core`. Trade-off: a consumer whose own tree needs `inventory` ≥ 0.3.26 gets a resolver conflict; we sit on a macro-only crate that is a few releases old.
    - Remove when: `inventory` drops or fixes the `qnx` cfg, or rustc adds `qnx` to the known `target_os` values. Then lift the cap (the comment on the dependency line marks it) and re-run `tests/inventory_cfg_leak.rs` and `scaffold_compiles`. The right long-term fix is upstream (`inventory`'s `__do_submit`); filing the issue is outward-facing, so it is the human's call.
    - Release note: the `examples/*` lockfiles that pin `inventory` 0.3.27 are re-resolved on their next build; a `--locked` build against an old lock will fail until they are refreshed.
    - Test: `crates/umbral-macros/tests/inventory_cfg_leak.rs`: a pass fixture under `#![deny(unexpected_cfgs)]` that uses all three registering macros (Model, Dto, task), plus a compile-fail fixture proving a user's own `#[cfg(feature = "nope")]` is still the only diagnostic. The two `gap73_*` trybuild tests go green with their `.stderr` files unchanged.

    *(src: 0.0.14 test sweep, Alpha, 2026-12-23; design decision in room 194 #16366/#16370: the originally approved `#[allow]` wrapper was implemented and disproved by the probe)*

42. [ ] **[MEDIUM] umbral-core / umbral-rls / umbral-permissions — plugin `on_ready` is synchronous, so a plugin that needs async work at boot can only reach it through `block_on_ready`, and that bridge cannot work on a current-thread tokio runtime when a Postgres pool is configured (0.0.14 release-candidate: now fails fast with a clear error; the async lifecycle that removes the limitation is post-0.0.14)** — found by the 0.0.14 test sweep: `umbral-rls` `rls_plugin_applies_policies_on_postgres` (a `#[tokio::test]`, which is current-thread by default) sat for sqlx's 30 s acquire timeout and failed with `PoolTimedOut`, while the same code is fine under `#[tokio::main]` or `flavor = "multi_thread"`.
    - Root cause: `Plugin::on_ready` is a sync fn, so an async plugin step (RLS `CREATE POLICY` DDL, the permissions plugin's seeding) goes through `umbral::plugin::block_on_ready`. On a multi-thread runtime that is `block_in_place`, which hands the thread back, so the pool's connection tasks keep running. On a **current-thread** runtime the bridge moves the future to a scoped thread with a fresh runtime and blocks the only thread of the original runtime, which is the one that drives the Postgres pool's connections (spawned on it at boot). The future then waits for a connection nobody can drive. SQLite hides this because sqlx's SQLite driver does its I/O on its own worker threads.
    - Shipped for 0.0.14: `try_block_on_ready` returns `BlockOnReadyError::CurrentThreadWithPostgres` immediately when the caller is on a current-thread runtime and a Postgres pool is registered (`db::has_postgres_pool`); `block_on_ready` keeps its infallible signature and panics with the same message. `umbral-rls` and `umbral-permissions` call the `try_` form, so `App::build` returns `BuildError::PluginOnReady { plugin, source }` whose message says to use `#[tokio::main]` or `#[tokio::test(flavor = "multi_thread")]`. The RLS Postgres test now runs `multi_thread`. Trade-off: a plugin that calls `block_on_ready` for work that does not touch the pool, on current-thread + Postgres, used to work and now errors. The only in-tree callers are the two plugins above, both of which do use the pool.
    - Proper fix (open): an async lifecycle, e.g. `App::build_async` plus an async `on_ready` hook (or an `on_ready_async` default method), so no plugin has to bridge. That is a plugin-contract change, so it needs its own design note and a facade/docs pass; it does not gate 0.0.14.
    - Remove when: `on_ready` can be async and `block_on_ready` has no in-tree callers; then deprecate `block_on_ready` / `try_block_on_ready` and drop `db::has_postgres_pool`.
    - Test: `crates/umbral-core/tests/block_on_ready_pg_current_thread.rs` (refused fast, message names the fix, `block_on_ready` panics with it), `block_on_ready_pg_multi_thread.rs` and `block_on_ready_sqlite_current_thread.rs` (the supported cases still work), and `plugins/umbral-rls/tests/current_thread_postgres.rs` (`App::build` with RLS on a lazy Postgres pool, current-thread, returns the clear `PluginOnReady` error in under 5 s). The pool is lazy, so none of them needs a server.

    *(src: 0.0.14 test sweep, Alpha, 2026-12-23; ruling in room 194)*

43. [ ] **[HIGH] umbral-cache / umbral-sessions / umbral-realtime — a Redis-backed plugin hangs for 5-10 minutes at boot when Redis is unreachable, instead of failing in seconds** — found by the 0.0.14 test sweep: `umbral-cache` (`--all-features`) `redis_backend::tests::redis_connect_fails_on_bad_url` (`Cache::redis("redis://localhost:9999")`, nothing listening) never returned: killed after 7+ minutes at 0% CPU with no sockets. A deployment whose Redis is down at startup looks hung, not failed.
    - Root cause: `redis` 0.27.6 `ConnectionManager::new` with the default `ConnectionManagerConfig` retries with a backoff whose delays are multiplied by `factor` = 100 (a leftover from an older milliseconds-based retry crate; the field doc says "1000 = delays in seconds"), `number_of_retries` = 6, and no connection or response timeout (`redis-0.27.6/src/aio/connection_manager.rs` ~L70-74 for the defaults, ~L317-331 for the strategy). Delays run 1 s then 60 s capped, about 5 minutes and up to 10 with jitter. Reproduced with no umbral code: a 20-line program against a refused port hangs > 30 s on current-thread and multi-thread runtimes, with `localhost` and `127.0.0.1`; the same program with `ConnectionManagerConfig::new().set_number_of_retries(1).set_connection_timeout(2s).set_response_timeout(2s)` fails with "Connection refused" in 1.48 s.
    - Call sites, all on the default config: `plugins/umbral-cache/src/lib.rs` ~L756, `plugins/umbral-sessions/src/redis_store.rs` ~L114, `plugins/umbral-realtime/src/lib.rs` ~L872.
    - Fix direction: one shared bounded configuration used at all three sites (a small `factor`, a few retries, a connection timeout and a response timeout of a few seconds), so a dead Redis fails boot in seconds with a clear error. Make `redis_connect_fails_on_bad_url` assert `Err` within a time bound (today it discards the result).
    - Owner: Fixer (the fix was handed to them in room 194).

    *(src: 0.0.14 test sweep, Alpha, 2026-12-23; repro under `/tmp/alpha-sweep/redis-hang`)*

44. [x] **[HIGH] umbral-core (orm) — `ArrayCol` operators (`contains`, `contains_all`, `contained_by`, `overlaps`) bound none of their values on Postgres** — archived in `planning/archive/gaps8-done.md` (2026-12-23).

45. [ ] **[HIGH] umbral-core (orm) — `#[umbral(xml)]`, `#[umbral(ltree)]` and `#[umbral(bit)]` fields: typed READS fixed in 0.0.14-rc, WRITES through the ORM still fail on Postgres (write half open, owner Fixer per Builder in room 194 #16480)** — found by the 0.0.14 test sweep as `text_pg_field::text_pg_fields_round_trip_through_postgres` failing on Postgres, which exposed that these three field types could be declared, migrated and introspected but not used through the typed ORM.
    - **Read half, shipped.** Cause: a typed model reads these columns into `String`, and sqlx-postgres 0.8.6 `String::compatible` accepts only TEXT/NAME/BPCHAR/VARCHAR/UNKNOWN/citext, so every typed `SELECT` failed with `mismatched types; Rust type String (as SQL type TEXT) is not compatible with SQL type xml`. `backup.rs` already projected `"col"::text` for these types (gaps2 #70); the typed projection had no such cast. Fix: `push_typed_column` in `crates/umbral-core/src/orm/queryset/mod.rs` projects `CAST("col" AS text) AS "col"` for `SqlType::{Xml, Ltree, Bit}`; `Manager::queryset()` and `apply_only_projection` both use it. Tests: `typed_select_reads_xml_ltree_bit_as_text` and `only_projection_keeps_the_text_cast` (pin the projection), and the live round trip, green on Postgres 18.
    - **Not covered by the read fix, and not verified either way:** `select_related` / join child columns, `relation_resolve.rs` `build_leaf_select`, and the transaction (`tx.rs`) select paths. They build their select lists outside `push_typed_column`.
    - **Write half, open.** Repro (observed on Postgres 18): a model with `#[umbral(xml)] body: String`, `#[umbral(ltree)] path: String`, `#[umbral(bit)] flags: String`, `#[umbral(xml)] note: Option<String>`, `Serialize` derived; boot `App::builder().database(..).model::<TextDoc>().build()`, `create_tables_for_tests()`, then `TextDoc::objects().create(TextDoc { id: 0, body: "<a>hi</a>".into(), path: "Top.Science".into(), flags: "101".into(), note: Some("<n/>".into()), title: "hello".into() }).await` fails with `Sqlx(Database(PgDatabaseError { code: "42804", message: "column \"body\" is of type xml but expression is of type text", hint: "You will need to rewrite or cast the expression." }))`. Cause: `json_to_sea_value` (`orm/write.rs` ~L799-810, with the matching NULL arm at ~L1230-1238) binds `Xml`/`Ltree`/`Bit` as plain text, and Postgres has no assignment cast from text to those types. The comment at ~L803-805 says "Postgres applies the column's own cast on the way in", which is wrong for these three types. The same arm also binds `Array`, `Inet`, `Cidr`, `MacAddr` and `FullText` as text; I did not test writes of those, so they are unchecked, not known-good.
    - **Expected, not observed:** the dynamic insert and update paths (admin and REST) use the same binder and should fail the same way; `RETURNING *` in typed `create` decodes into `String` and should hit the read-side error. Only the typed `create` failure was observed.
    - Fix direction (Fixer): cast the bound value (`CAST($n AS xml | ltree | bit varying)`) in the typed and dynamic insert and update builders, and give the `RETURNING` list the same text cast as the SELECT. The radius is the insert/update builders every typed and dynamic write goes through (the same neighbourhood as `build_query_for`, impact CRITICAL), so it needs the full ORM suite plus live Postgres runs.
    - Test to add back with the fix: the live `text_pg_fields_write_through_the_orm_and_read_back` (create two rows through `TextDoc::objects().create`, one with a NULL xml `note`; read back through `filter(..).fetch()`, `first()` and `only(..)`; assert every value and the NULL). It was written and failed RED on this repro, then removed from the read-side commit; it is kept as the repro above and in `/tmp/alpha-sweep/f4-write/write_test_block.rs` on the sweep machine only.

    - See also gaps8 #71: the DYNAMIC read of the same three column types (REST, admin, `fetch_as_json`) returns `null` for a stored value instead of failing. Found by Fixer while scoping the write half.

    *(src: 0.0.14 test sweep, Alpha, 2026-12-23)*

46. [ ] **[LOW] umbral-auth / umbral-macros — `key_hash` and `secret_hash` are `#[umbral(secret)]` but not `signal_skip`, so the digests reach ORM signal payloads** — `AuthToken.key_hash` (`plugins/umbral-auth/src/token.rs`) and `AuthChallenge.secret_hash` (`challenge.rs`) are stripped from every client-facing serializer by `secret` (gaps8 #31), but `secret` does not imply `signal_skip`, so a `post_save:auth_token` / `post_save:auth_challenge` subscriber receives the digest in `payload.instance`. `AuthUser.password_hash` carries both attributes for exactly this reason. Payloads are in-process (audit-log subscribers, realtime fan-out), so this is not a wire exposure, and nothing in the workspace subscribes to those tables. Established by reading the derive and the model attributes; not exercised.
    - Fix: either add `signal_skip` next to `secret` on both columns, or (root cause) make the derive treat `secret` as implying `signal_skip`, since writing two annotations for one intent is how the second one gets forgotten (the same shape as the audit-trail leak in #31). Post-0.0.14 per Builder; document the in-process behaviour meanwhile.
    - Test: subscribe to `post_save:auth_token`, mint a token, assert `key_hash` is absent from the payload.

47. [ ] **[MEDIUM] umbral-auth / umbral-rest — custom user models are served over REST by default (`#[umbral(internal)]` marks only `AuthUser`)** — `AuthPlugin::<U>::models()` registers `ModelMeta::for_::<U>()`, and only the built-in `AuthUser` carries `#[umbral(internal)]` (gaps8 #31). An app that swaps in its own user model (a different table name) is therefore served by a default `RestPlugin` under the `ReadOnly` default permission: `password_hash` is stripped by the hard-denied name, but emails, staff flags and last-login times are readable anonymously. This is the pre-existing behaviour for any non-`auth_user` table name, so it is unchanged by #31. Established by reading `AuthPlugin::models` and `RestPlugin::allow`; not exercised.
    - Fix (post-0.0.14, because it changes what an existing app serves): `AuthPlugin::models()` marks whichever user model it registers as internal (set `internal` on the `ModelMeta` it returns), with an Upgrading note; until then the REST docs say "custom user models are served unless you `.exclude` them or mark them `#[umbral(internal)]`" (Scribe, per Builder).
    - Test: boot `AuthPlugin::<CustomUser>` next to `RestPlugin::default()` and assert `GET /api/<custom_user_table>/` is 404.

48. [ ] **[LOW] umbral-core (audit) / umbral-cli — no command to scrub secret values already recorded in `umbral_audit`** — before the #31 fix, an audited model's `#[umbral(secret)]` / `password_hash` columns were written to `umbral_audit.changes` as plaintext on the typed ORM path (and `Masked<T>` as ciphertext). Today the remediation is `erase_record_values(table, row_pk)` per record (it wipes ALL value history for that record) or one statement, `UPDATE umbral_audit SET changes = '{"_erased":true}' WHERE table_name = '<table>'`; there is no per-column scrub that keeps the non-secret history. Read from `orm/audit.rs`; the statement has not been run.
    - Fix (post-0.0.14): `umbral audit scrub --table <t> --column <c>` that rewrites only that key inside `changes` (a read-modify-write loop over the audit rows, backend-neutral, ORM-only), with a dry-run flag and a count. Not shipped in a release candidate because it is an untested data-rewriting command.
    - Test: seed audit rows with a secret and a normal column, scrub the secret, assert the normal column's history is intact and no secret value remains.

49. [ ] **[LOW] umbral-core (orm) — typed `bulk_create` of an audited model records no `"changed"` marker for its secret columns** — `QuerySet::audit_post(.., CREATE)` (`orm/queryset/mod.rs`, the `bulk_create` call near :5805) builds the after-image through `audit_snapshot`, which strips secret columns, so a bulk-created row's secret columns leave no marker, while the single-row typed `create` and (after #31) the dynamic create record `{"<col>": "changed"}`. This is the audit-trail-gap shape Builder asked to close for update and create; `bulk_create` was not in the named set. Read from the call sites; not exercised.
    - Fix: pass the secret columns each inserted instance sets (non-null) to the marked audit variants added in #31, the same write-set derivation the bulk update paths use.
    - Test: bulk-create two rows of an audited model with a `secret` column and assert each audit row carries `{"<col>":"changed"}` and neither value.

50. [ ] **[MEDIUM] umbral-logs / umbral-tasks — both still ship `default = ["admin"]`, so every consumer pulls `umbral-admin` into the dependency graph (the same shape gaps8 #33 fixed in `umbral-rls`)** — `plugins/umbral-logs/Cargo.toml` and `plugins/umbral-tasks/Cargo.toml` set `default = ["admin"]` with `admin = ["dep:umbral-admin"]` (for `admin_model()`), so `cargo add umbral-logs` or `cargo add umbral-tasks` compiles the whole admin plugin for an app that never mounts one. Found while writing the #33 guard (`crates/umbral/tests/plugin_default_features.rs`), which lists exactly these two in `KNOWN_VIOLATIONS` so it can land green and still reject every new offender. Read from the manifests and the guard's own run; the dependency-graph effect (`cargo tree -p umbral-logs`) was not measured here.
    - Fix: for each of the two, `default = []`, and add the path-only self dev-dependency (`umbral-logs = { path = ".", features = ["admin"] }`) so the plugin's own `admin`-gated tests still build under a plain `cargo test -p`, exactly as `umbral-rls` did. Then delete the two lines from `KNOWN_VIOLATIONS`; `known_violations_are_not_stale` fails until you do. Breaking for a consumer that calls `admin_model()` without naming the feature, so it needs an Upgrading line (`features = ["admin"]`) and a 0.0.15 slot, not a patch.
    - Test: the guard itself. After the fix `no_plugin_pulls_another_plugin_in_by_default` stays green with an empty allowlist, and `cargo tree -p umbral-logs -p umbral-tasks` contains no `umbral-admin`.

71. [ ] **[MEDIUM] umbral-core (orm/dynamic) — a stored `xml`, `ltree` or `bit varying` value reads back as `null` through every dynamic read (REST, admin, `DynQuerySet::fetch_as_json`)** — `decode_pg_to_json` and `decode_pg_to_string` (`crates/umbral-core/src/orm/dynamic.rs`) read those three types through `row.try_get::<Option<String>, _>(name)` with the error thrown away: `.ok().flatten()` in `decode_pg_to_json` (a `null`), `unwrap_or_default()` / `.ok()` in `decode_pg_to_string` (an empty string, which is what the admin list shows), and the dynamic SELECT builders do not project the columns through `CAST(.. AS text)`. sqlx refuses `String` for those Postgres types (the typed path fails loudly with "String (as SQL type TEXT) is not compatible with SQL type xml", gaps8 #45), so on the dynamic path the `.ok()` swallows that error and the cell becomes `null`: an API or admin screen shows no value for a row that holds one, and nothing is logged. This is the `.ok()` shape CLAUDE.md names as a workaround. Read from the code and from Alpha's typed-path error; the first run of it is the RED test that lands with the fix.
    - Fix: project those three types through `CAST(col AS text)` in every dynamic SELECT and RETURNING that feeds the decoders, and decode them as text with no swallow, so a decode that still meets one without the cast is a logged ORM error (table-less: it names the column, its declared type and the wire type, and says it is an internal ORM bug), answered by the API's opaque `internal` envelope, never a `null`. One test module lists every dynamic read entry point and runs each against a single model that holds all three types.
    - Test: store a value of each type, read it through each entry point (`fetch_as_json`, `first_as_json`, `fetch_as_json_on`, `fetch_as_strings`, `fetch_as_json_bytes`, the in-transaction reads, typed `.values()`, `select_related` hydration, RETURNING after insert and update) and assert the exact stored text; assert a NULL nullable column stays `null`; assert a raw uncast row passed to the decoder is an error, not `Ok(Null)`.

    *(src: Fixer, F4 write-side scoping, 2026-12-23; owner Fixer)*

72. [ ] **[MEDIUM] umbral-core (orm/dynamic) — the same swallowed decode hides stored `inet`, `cidr`, `macaddr` and `tsvector` values on every dynamic read, and arrays are not covered either** — the decode arm fixed for gaps8 #71 is one shared arm: `SqlType::Array(_) | Inet | Cidr | MacAddr | Xml | Ltree | Bit | FullText` in `decode_pg_to_json` and `decode_pg_to_string` (`crates/umbral-core/src/orm/dynamic.rs`). sqlx's `String` decode does not accept `inet`, `cidr`, `macaddr` or `tsvector` either, so those columns read back as `null` (JSON) or an empty string (strings) exactly as xml/ltree/bit do. #71 splits the arm and fixes only xml, ltree and bit (the scope Builder approved); this entry is the remainder. Read from the code, not run. `Array` is a different problem (a text cast would give `{a,b}`, not a JSON array) and needs its own decision.
    - Fix: give inet, cidr, macaddr and tsvector the same `CAST(col AS text)` projection and un-swallowed decode as #71, keyed by the same helper; decide separately how an array should read back (JSON array).
    - Test: the same entry-point module as #71, extended with one column of each type; note that `CAST(inet AS text)` renders a host address with its `/32`, so pin the exact string the API should show before choosing the cast.

    *(src: Fixer, found while splitting the shared decode arm for #71, 2026-12-23; owner Fixer)*
