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

42. [ ] **[MEDIUM] umbral-core / umbral-rls / umbral-permissions — plugin `on_ready` is synchronous, so a plugin that needs async work at boot can only reach it through `block_on_ready`, and that bridge cannot work on a current-thread tokio runtime when a Postgres pool is configured (0.0.14 release-candidate: the bare timeout now becomes a clear error; the async lifecycle that removes the limitation is post-0.0.14)** — found by the 0.0.14 test sweep: `umbral-rls` `rls_plugin_applies_policies_on_postgres` (a `#[tokio::test]`, which is current-thread by default) sat for sqlx's 30 s acquire timeout and failed with `PoolTimedOut`, while the same code is fine under `#[tokio::main]` or `flavor = "multi_thread"`.
    - Root cause: `Plugin::on_ready` is a sync fn, so an async plugin step (RLS `CREATE POLICY` DDL, the permissions plugin's seeding) goes through `umbral::plugin::block_on_ready`. On a multi-thread runtime that is `block_in_place`, which hands the thread back, so the pool's connection tasks keep running. On a **current-thread** runtime the bridge moves the future to a scoped thread with a fresh runtime and blocks the only thread of the original runtime, which is the one that drives the Postgres pool's connections (spawned on it at boot). The future then waits for a connection nobody can drive. SQLite hides this because sqlx's SQLite driver does its I/O on its own worker threads.
    - Shipped for 0.0.14 (narrowed after review): `block_on_ready` runs the future exactly as before, on every runtime, so a future that never touches the pool keeps working on a current-thread runtime with Postgres (the first version refused those up front and was withdrawn: it would have broken working apps, e.g. an app's own `#[tokio::test]` suites). The new `block_on_ready_checked` is for a fallible `on_ready` future and returns a `PluginError`: only when the caller is on a current-thread runtime, a Postgres pool is configured (`db::has_postgres_pool`), and the error is (or has in its `source()` chain) sqlx's `PoolTimedOut`, it replaces the bare timeout with `BlockOnReadyError::CurrentThreadWithPostgres { cause }`, whose message says to use `#[tokio::main]` or `#[tokio::test(flavor = "multi_thread")]` and keeps the original error text. Every other error, and every error on a multi-thread runtime, passes through unchanged. Known limitation: sqlx also reports a refused connection as `PoolTimedOut` (it retries with backoff until the acquire deadline), so on a current-thread runtime an unreachable database ends in the same mapped error; the message therefore names both causes ("if the database is reachable, the runtime is the problem ...; if it is not, fix the connection") instead of blaming the runtime alone. `umbral-rls` and `umbral-permissions` call it, so `App::build` returns `BuildError::PluginOnReady`. The RLS Postgres test now runs `multi_thread`. Trade-off: the stall itself is not shortened. A pool-using future on current-thread plus Postgres still waits out sqlx's acquire timeout (30 s by default) before the clear message arrives; a blanket shorter timeout would cut legitimate slow pool-free futures, so it is deliberately not applied.
    - Proper fix (open): an async lifecycle, e.g. `App::build_async` plus an async `on_ready` hook (or an `on_ready_async` default method), so no plugin has to bridge. That is a plugin-contract change, so it needs its own design note and a facade/docs pass; it does not gate 0.0.14.
    - Remove when: `on_ready` can be async and `block_on_ready` has no in-tree callers; then deprecate `block_on_ready` / `block_on_ready_checked` and drop `db::has_postgres_pool`.
    - Test (no Postgres server needed: a lazy pool, or a TCP listener that accepts and never answers, with a 1 s `acquire_timeout`): `crates/umbral-core/tests/block_on_ready_pg_pool_free.rs` (a pool-free future runs on current-thread plus Postgres: the regression the first version caused), `block_on_ready_pg_current_thread.rs` (a pool-using future that times out gets the clear error with its cause kept, in about the acquire timeout; a pool-free future runs; other errors, including a sqlx error that is not a pool timeout, pass through untouched), `block_on_ready_pg_multi_thread.rs` (the same timeout on a multi-thread runtime stays sqlx's `PoolTimedOut`), `block_on_ready_sqlite_current_thread.rs`, and in `plugins/umbral-rls/tests/`: `current_thread_postgres.rs` (a stalled RLS boot gets the clear error) and `current_thread_postgres_unreachable.rs` (an unreachable server ends in the same mapped error, and the message names both causes).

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

    *(src: 0.0.14 test sweep, Alpha, 2026-12-23)*
