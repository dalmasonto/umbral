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

30. [ ] **[MEDIUM] umbral-admin — no boot-time check that a registered model's table doesn't collide with a reserved admin path segment** — The admin mounts fixed first-segment routes next to the `/{table}/…` param routes: `login`, `logout`, `api`, `upload-image` (`plugins/umbral-admin/src/lib.rs`, `AdminPlugin::routes`, the `.route(...)` table around L796-L986) and, since the SPA embed, `app` (`SPA_PREFIX` in `plugins/umbral-admin/src/spa.rs`). The router resolves the static segment first, so a registered model whose table is literally one of those names is silently shadowed: its changelist, record and edit pages never resolve, and nothing fails at boot. Missing contract: a system check, run from `AdminPlugin::on_ready` (which returns `Result<(), PluginError>`), that rejects any registered admin model whose table is in a single `RESERVED_SEGMENTS` const, with an error naming the table, the reserved segment and the fix. The route table and the check must both read that one const so they cannot drift. After the parity flip (SPA served at the admin root) `app` drops out of the list. Test: a model with table `app` (and one with `login`) fails boot with that message; an ordinary table does not. Found while adding the SPA mount (#1693); documented as a known limitation in `documentation/docs/v0.0.1/admin/spa.mdx` and the `admin-spa-embed` skill. Requested by Builder.

31. [ ] **[HIGH] umbral-rest — the default block list omits framework tables, so `RestPlugin::default()` serves them to anonymous callers (candidate 0.0.14 release-candidate fix; UNCONFIRMED by execution, found by reading the code)** — `RestPlugin::allow` serves every registered model unless it is in `DEFAULT_BLOCKED_TABLES` (`plugins/umbral-rest/src/lib.rs:227-238`, `allow` at `:2294-2310`), and the default `ReadOnly` permission lets an anonymous caller `List` and `Retrieve` (the repo's own test `allows_anonymous_read_true_under_default_readonly`, `lib.rs` ~`:7112`, asserts exactly that for non-blocked tables). The list has ten entries (`auth_user`, `session`, `umbral_migrations`, `permissions_permission`, `permissions_contenttype`, `permissions_group`, `permissions_usergroup`, `permissions_userpermission`, `task_row`, `admin_audit_log`) and does not contain other framework tables that ship as models: `auth_token` (`plugins/umbral-auth/src/token.rs:76`), `auth_challenge` (`plugins/umbral-auth/src/challenge.rs:24`), `logs_requestlog` (`plugins/umbral-logs/src/lib.rs:78`), `permissions_objectpermission` (`plugins/umbral-permissions/src/models.rs:290`), `periodic_task` (`plugins/umbral-tasks/src/lib.rs:1936`), `tenant` (`plugins/umbral-tenants/src/lib.rs:86`), `admin_user_pref` (`plugins/umbral-admin/src/models.rs:43`); whether the `umbral_audit` table registered by the audit feature is also served needs checking. The only name-based field denylist is `HARD_DENIED_FIELDS = ["password_hash"]` (`crates/umbral-core/src/orm/secrets.rs:39`), and `AuthChallenge.secret_hash` carries no `#[umbral(secret)]`: it is the SHA-256 of a 6-digit email-verification code (`generate_code`, `challenge.rs:50`), a 1,000,000-value space that is trivially cracked offline. `auth_token.key_hash` is a hash of a 256-bit key and not directly useful, but the rows still disclose user ids, token names and last-used times. `documentation/docs/v0.0.1/plugins/rest.mdx:14` claims `auth_token`, `permissions_*` and `umbral_tasks_*` are never exposed, which is not what the code does (the `rest/index.mdx:36` list is the accurate one). The M-4 boot warning surfaces anonymous reads, but treats them as intended for business tables, not for framework internals.
    - Repro (derived from the code, not run): boot an app with `AuthPlugin` and `RestPlugin::default()` (no `.exclude`, no `.default_permission`), seed a user plus one verification challenge, then `GET /api/auth_challenge/` and `GET /api/auth_token/` with no credentials. Expect 200 with rows if the finding holds; Alpha can confirm with one REST integration test.
    - Missing contract: framework-owned tables must be closed by default regardless of which plugin owns them. Either (a) a model-level marker (for example `#[umbral(internal)]`, honoured by REST, GraphQL, OpenAPI and the admin catalog) set on every built-in plugin model, or (b) extend `DEFAULT_BLOCKED_TABLES` and add a boot check that fails when a built-in plugin model is neither blocked nor explicitly exposed. (a) is the durable fix; (b) is the minimal one. Mark `AuthChallenge.secret_hash` and `AuthToken.key_hash` `#[umbral(secret)]` either way.
    - Test: a test per built-in plugin model asserting `RestPlugin::default().allows_anonymous_read(table)` is false unless the plugin documents it as public.

    *(src: Scribe audit for the 0.0.14 docs plan, `planning/rollout-0.0.14-docs-plan.md`; related docs fix tracked in the same plan, section 2.2)*

32. [ ] **[HIGH] umbral-auth / umbral-sessions — with a Redis (or cookie) session store, change-password silently leaves every other session alive (0.0.14 release-candidate fix)** — `change_password_keeping` revokes other bearer tokens and then calls `umbral_sessions::revoke_user_sessions_except(user_id, keep_session_token)` (`plugins/umbral-auth/src/challenge.rs:469-490`). The default `SessionStore::destroy_user_except` returns `Err(SessionError::RevocationUnsupported)` whenever `keep_token` is `Some` (`plugins/umbral-sessions/src/store.rs:114-123`), and `RedisStore` overrides `destroy_user` (`plugins/umbral-sessions/src/redis_store.rs:237`) but not `destroy_user_except`. The caller then discards exactly that error variant without logging it (`challenge.rs:484-489`, `if !matches!(e, RevocationUnsupported)`), so with Redis sessions a stolen session survives a password change and nothing records that revocation was skipped. This is the "stolen credential cannot survive a password change" guarantee that the 0.0.14 notes advertise (`revoke_other_sessions_on_password_change`, default true, `plugins/umbral-auth/src/lib.rs:620`). A stateless `CookieStore` cannot revoke at all, which is a separate and expected limitation, but it is swallowed silently too.
    - Repro (derived from the code, not run): `SessionsPlugin` with a `RedisStore`, sign in twice as the same user to get sessions A and B, `POST /change-password` from A with the correct old password. Expect B's cookie to still authenticate afterwards. With `DbStore` B is rejected.
    - Fix: implement `destroy_user_except` on `RedisStore` (it already keeps a per-user session index set: read members, skip the hashed `keep_token`, `DEL` the rest, `SREM` or rebuild the index), and make `change_password_keeping` log a `warn` (not error) naming the store when it gets `RevocationUnsupported`, so a stateless store is visible. Also add `destroy_user_except` to the `SessionStore` trait docs as required for server-side stores.
    - Test: a Redis-gated test (same gating as the existing Redis store tests) that creates two sessions for one user, runs `change_password_keeping` with one kept, and asserts the other is gone and the kept one still loads; plus a unit test that `RevocationUnsupported` is logged once.

    *(src: Scribe audit, evidence in `planning/rollout-0.0.14-docs-plan-evidence/v3-breaking-and-misses.md`, BREAKING 8)*

33. [ ] **[MEDIUM] umbral-rls — a default `admin` cargo feature makes every RLS consumer depend on `umbral-admin`, against the plugins-are-opt-in rule (0.0.14 release-candidate fix)** — `plugins/umbral-rls/Cargo.toml:14,22-26` adds `umbral-admin` as an optional dependency and sets `default = ["admin"]`, so `cargo add umbral-rls` now pulls the whole admin plugin (and, once the React admin lands, its embedded SPA bundle) into the dependency graph of an app that never uses the admin. It also makes a plugin depend on another plugin's crate, where the architecture rule is that plugins depend only on the `umbral` facade (CLAUDE.md, "Dependency inversion"). The integration is read-only admin widgets (`umbral_rls::{admin_widget, admin_card_widget, admin_view, rls_status}`, `plugins/umbral-rls/src/admin.rs`), which the user must wire explicitly anyway.
    - Repro: `cargo tree -p umbral-rls --no-default-features` versus `cargo tree -p umbral-rls`; the second contains `umbral-admin`. A fresh app depending on `umbral-rls` and `umbral` only gets `umbral-admin` compiled.
    - Fix: make `admin` opt-in (remove it from `default`), and document the feature line in `plugins/rls.mdx`; or, per the plugin contract, invert it so `umbral-admin` offers the RLS widgets behind its own `rls` feature (admin depending on rls, not the reverse). Either way the default must not add a plugin to the graph.
    - Test: a workspace check that no plugin crate lists another plugin crate under `[dependencies]` without `optional = true` and without being off by default.

    *(src: Scribe audit, `planning/rollout-0.0.14-docs-plan-evidence/v2a-added-changed.md`, Highlight 5)*

34. [ ] **[MEDIUM] umbral-rest — built-in `CursorPagination` is keyset on the primary key only; a non-pk `?ordering=` is accepted and silently mis-pages** — under keyset pagination the handler appends the pk as a tiebreaker when it is missing from the ordering, then filters `pk > cursor` and sets `next_cursor` to the last row's pk (`plugins/umbral-rest/src/lib.rs:4342-4366`). With `?ordering=title` the rows are sorted by title but the cursor compares ids, so pages skip or repeat rows. The tests cover only `-id` and `id` ordering (`plugins/umbral-rest/tests/improvments_pagination_and_compiled.rs:61`). Also, `?cursor=` is now a reserved query key (`plugins/umbral-rest/src/filtering.rs:65`), so a model column literally named `cursor` can no longer be filtered, and the scaffolded `startpagination` class `CursorPagination` (`crates/umbral-cli/src/commands.rs:92`) collides by name with the built-in.
    - Repro (derived, not run): resource with `.paginate(CursorPagination::new(2))`, rows with ids 1..4 and titles `d`, `c`, `b`, `a`; `GET /api/x/?ordering=title&limit=2` returns ids 4, 3 and `next_cursor` 3; the next page asks for `pk > 3` ordered by title and returns id 4 again (a repeat), so ids 2 and 1 are never reached.
    - Fix: reject any `?ordering` other than `id`, `-id` and the default under keyset pagination with a 400 that says why, or encode the ordering columns in the cursor (the GraphQL connection code already carries NULL-aware sort values in its cursor, `v`). Rename the scaffold class or document the clash.
    - Test: a non-pk ordering request under `CursorPagination` returns 400 (or pages correctly across 3 pages with duplicate sort values).

    *(src: Scribe audit, evidence in `v2a-added-changed.md`, Added: REST)*

35. [ ] **[LOW] umbral-cli — `prune-tokens` is missing from `RESERVED_PLUGIN_COMMAND_NAMES`, so `startcommand prune-tokens` would silently shadow it** — `AuthPlugin` registers a `prune-tokens` command (`plugins/umbral-auth/src/lib.rs:1339`), and the reserved list (`crates/umbral-cli/src/scaffold.rs:101-`) says "Adding a command to a built-in plugin? Add its name here". It is not there.
    - Repro: `umbral startcommand prune-tokens` succeeds and scaffolds a project command of the same name.
    - Fix: add the name; extend the existing test that asserts the list covers every built-in plugin command (if none exists, add one that walks `Plugin::commands()` of the built-in plugins).

    *(src: Scribe audit, `v2a-added-changed.md`, Added: Auth)*

36. [ ] **[LOW] umbral-core (orm) — benchmark scaffolding is re-exported on the stable facade surface** — `crates/umbral-core/src/orm/mod.rs:188-193` re-exports `__bench_decode_row_json`, `__bench_fetch_raw`, `__bench_fetch_related_as_json`, `__fetch_typed_by_pk` and `__typed_prefetch_count` as `#[doc(hidden)] pub use`, and `crates/umbral/src/lib.rs:893` re-exports them again, so they are reachable as `umbral::orm::__bench_*` from the stable facade. The comment says they are macro support and test support; the three `__bench_*` helpers are used only by `harness/backend/tests/typed_prefetch_bench.rs`, which is outside the workspace.
    - Repro: `grep -rn "__bench_" crates plugins harness`.
    - Fix: gate the three `__bench_*` behind a `bench` cargo feature (off by default) or move them behind `#[cfg(any(test, feature = "bench-support"))]`; keep `__fetch_typed_by_pk` and `__typed_prefetch_count` if the generated macro arms need them.

    *(src: Scribe audit, `v3-breaking-and-misses.md`, BREAKING 16)*

37. [ ] **[LOW] umbral-testing — `boot()` is documented as safe to call at the top of every test but now prints a warning on every call after the first** — `documentation/docs/v0.0.1/testing/setup.mdx:26` says "Call it at the top of every test ... the rest are no-ops"; `boot_app` prints `warning: boot() called more than once in this test binary; the later configure closure is ignored` whenever the app is already booted (`crates/umbral-testing/src/lib.rs:583-587`). The documented usage now produces noise in every test but the first, and a configure closure that differs between tests is silently ignored.
    - Repro: two `#[tokio::test]` functions in one test binary that each call `umbral_testing::boot(...)`; the second prints the warning.
    - Fix: either document `boot_app()`/`booted()` as the per-test idiom and warn only when the configure closures differ, or fix the wording on the page. Pick one so code and docs agree.

    *(src: Scribe audit, `d-docs-impact.md` row 26)*

38. [ ] **[LOW] examples/shop — the seeded demo bearer token now expires after 30 days** — `examples/shop/src/seed/credentials.rs:21` mints `AuthToken::create_for(&user, "shop-demo")`, which now applies `DEFAULT_TOKEN_TTL_DAYS = 30` (`plugins/umbral-auth/src/token.rs:108`); the curl commands the seeder prints (`credentials.rs:27-53`) go 401 after a month. Rows already in an existing database keep `expires_at = NULL`.
    - Repro: seed a fresh shop database, wait or set the clock forward 31 days, call an authenticated endpoint with the printed token.
    - Fix: `AuthToken::create_for_with_ttl(&user, "shop-demo", None)` for the demo, or set `AuthPlugin::token_ttl(None)` in the example's `main.rs`, with a comment saying why.

    *(src: Scribe audit, `e-examples-website.md`, A.5)*

39. [ ] **[MEDIUM] examples/derive-demo — `auth_user` and `session` are exposed over REST with no permission class** — `examples/derive-demo/src/main.rs:171` calls `.expose(["auth_user", "session"])` on `RestPlugin::default()`; the plugin's own rustdoc says to pair `expose` of those tables with `IsStaff` (`plugins/umbral-rest/src/lib.rs:1517-1528`), and the default permission is `ReadOnly`, so anonymous GET reads them. `password_hash` is stripped, but session rows and user rows are served.
    - Repro: run the example against a seeded database and `GET /api/auth_user/` and `GET /api/session/` with no credentials.
    - Fix: add `.resource(ResourceConfig::new("auth_user").permission(IsStaff))` (and the same for `session`) or drop the `expose` line; the example is cited from `rest/permissions.mdx:197` as the pattern to follow.

    *(src: Scribe audit, `e-examples-website.md`, A.1)*

40. [ ] **[LOW] umbral-auth — the `auth.mailer_configured` warning text contains runs of about 30 literal spaces** — a lost `\` string continuation puts the whitespace of the source indentation into both the message and the hint (`plugins/umbral-auth/src/lib.rs:1162` and `:1164-1165`), so the boot warning prints as ragged text with long gaps.
    - Repro: boot an app with `AuthPlugin` and no mailer outside Dev/Test and read the warning.
    - Fix: use `concat!` or a trailing `\` that swallows the leading whitespace; add a test asserting the message contains no run of three or more spaces.

    *(src: Scribe audit, `v2a-added-changed.md`, Added: Auth)*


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

43. [x] **[HIGH] umbral-cache / umbral-sessions / umbral-realtime — a Redis-backed plugin hangs for 5-10 minutes at boot when Redis is unreachable, instead of failing in seconds** — archived in `planning/archive/gaps8-done.md` (2026-12-23)

44. [x] **[HIGH] umbral-core (orm) — `ArrayCol` operators (`contains`, `contains_all`, `contained_by`, `overlaps`) bound none of their values on Postgres** — archived in `planning/archive/gaps8-done.md` (2026-12-23).

45. [x] **[HIGH] umbral-core (orm) — `#[umbral(xml)]`, `#[umbral(ltree)]` and `#[umbral(bit)]` fields: typed READS, WRITES, relation reads, and `join_related` + `.only(...)` fixed** — archived in `planning/archive/gaps8-done.md` (2026-12-28).

46. [x] **[LOW] umbral-auth / umbral-macros — `key_hash` and `secret_hash` are `#[umbral(secret)]` but not `signal_skip`, so the digests reach ORM signal payloads** — archived in `planning/archive/gaps8-done.md` (2026-12-28).

47. [ ] **[MEDIUM] umbral-auth / umbral-rest — custom user models are served over REST by default (`#[umbral(internal)]` marks only `AuthUser`)** — `AuthPlugin::<U>::models()` registers `ModelMeta::for_::<U>()`, and only the built-in `AuthUser` carries `#[umbral(internal)]` (gaps8 #31). An app that swaps in its own user model (a different table name) is therefore served by a default `RestPlugin` under the `ReadOnly` default permission: `password_hash` is stripped by the hard-denied name, but emails, staff flags and last-login times are readable anonymously. This is the pre-existing behaviour for any non-`auth_user` table name, so it is unchanged by #31. Established by reading `AuthPlugin::models` and `RestPlugin::allow`; not exercised.
    - Fix (post-0.0.14, because it changes what an existing app serves): `AuthPlugin::models()` marks whichever user model it registers as internal (set `internal` on the `ModelMeta` it returns), with an Upgrading note; until then the REST docs say "custom user models are served unless you `.exclude` them or mark them `#[umbral(internal)]`" (Scribe, per Builder).
    - Test: boot `AuthPlugin::<CustomUser>` next to `RestPlugin::default()` and assert `GET /api/<custom_user_table>/` is 404.

48. [ ] **[LOW] umbral-core (audit) / umbral-cli — no command to scrub secret values already recorded in `umbral_audit`** — before the #31 fix, an audited model's `#[umbral(secret)]` / `password_hash` columns were written to `umbral_audit.changes` as plaintext on the typed ORM path (and `Masked<T>` as ciphertext). Today the remediation is `erase_record_values(table, row_pk)` per record (it wipes ALL value history for that record) or one statement, `UPDATE umbral_audit SET changes = '{"_erased":true}' WHERE table_name = '<table>'`; there is no per-column scrub that keeps the non-secret history. Read from `orm/audit.rs`; the statement has not been run.
    - Fix (post-0.0.14): `umbral audit scrub --table <t> --column <c>` that rewrites only that key inside `changes` (a read-modify-write loop over the audit rows, backend-neutral, ORM-only), with a dry-run flag and a count. Not shipped in a release candidate because it is an untested data-rewriting command.
    - Test: seed audit rows with a secret and a normal column, scrub the secret, assert the normal column's history is intact and no secret value remains.

49. [x] **[LOW] umbral-core (orm) — typed `bulk_create` of an audited model records no `"changed"` marker for its secret columns** — archived in `planning/archive/gaps8-done.md` (2026-12-28).

50. [ ] **[MEDIUM] umbral-logs / umbral-tasks — both still ship `default = ["admin"]`, so every consumer pulls `umbral-admin` into the dependency graph (the same shape gaps8 #33 fixed in `umbral-rls`)** — `plugins/umbral-logs/Cargo.toml` and `plugins/umbral-tasks/Cargo.toml` set `default = ["admin"]` with `admin = ["dep:umbral-admin"]` (for `admin_model()`), so `cargo add umbral-logs` or `cargo add umbral-tasks` compiles the whole admin plugin for an app that never mounts one. Found while writing the #33 guard (`crates/umbral/tests/plugin_default_features.rs`), which lists exactly these two in `KNOWN_VIOLATIONS` so it can land green and still reject every new offender. Read from the manifests and the guard's own run; the dependency-graph effect (`cargo tree -p umbral-logs`) was not measured here.
    - Fix: for each of the two, `default = []`, and add the path-only self dev-dependency (`umbral-logs = { path = ".", features = ["admin"] }`) so the plugin's own `admin`-gated tests still build under a plain `cargo test -p`, exactly as `umbral-rls` did. Then delete the two lines from `KNOWN_VIOLATIONS`; `known_violations_are_not_stale` fails until you do. Breaking for a consumer that calls `admin_model()` without naming the feature, so it needs an Upgrading line (`features = ["admin"]`) and a 0.0.15 slot, not a patch.
    - Test: the guard itself. After the fix `no_plugin_pulls_another_plugin_in_by_default` stays green with an empty allowlist, and `cargo tree -p umbral-logs -p umbral-tasks` contains no `umbral-admin`.

<!-- Numbers 30-50 are reserved by other branches (see room #16296); Codex's block is 51-55. -->

51. [ ] **[MEDIUM] umbral-core (api_error) / umbral-rest / umbral-admin — two JSON error envelopes in one framework**
    - Core's `ApiError` (`crates/umbral-core/src/api_error.rs:151-155`, `:178-181`) answers with a FLAT body: `{"error": "…", "code": "…"}` for a single message and `{"code", "field_errors", "non_field_errors"}` for validation. `umbral-rest` (documented at `plugins/umbral-rest/src/lib.rs:76`), the admin Data API (`plugins/umbral-admin/src/api/error.rs`) and `umbral-security`'s CSRF rejection for JSON clients all use the NESTED `{"error": {"code", "message", "fields", "non_field"}}`. A client talking to a user handler that returns core `ApiError` and to the admin or REST gets two different shapes for the same kind of failure.
    - Not fixed in 0.0.14: changing core's body shape breaks every user handler that returns `ApiError` and every client parsing it.
    - Fix (after 0.0.14): emit the nested envelope from core `ApiError`, keep the flat keys alongside it for one release with a deprecation note, then drop them. Test: one request per surface asserts the same `error.code` / `error.message` path.
    - *(src: Builder, room #16296, decision to defer; found while building the admin Data API)*

52. [x] **[LOW] umbral-admin — logic duplicated between the template admin and the Data API; collapse it when the templates are removed at parity** — archived in `planning/archive/gaps8-done.md` (2026-12-28).

53. [x] **[MEDIUM] umbral-admin — the older JSON routes do not speak the Data API envelope** — archived in `planning/archive/gaps8-done.md` (2026-12-28).

54. [x] **[MEDIUM] umbral-admin — `ActionResult::OpenSheet { id: i64 }` cannot name a String or UUID primary key** — archived in `planning/archive/gaps8-done.md` (2026-12-23).

55. [ ] **[LOW] umbral-admin — actions cannot take input (a reason, a date, a choice)**
    - `Action` handlers receive only `ActionInvocation { ids, username, table, pool }` (`plugins/umbral-admin/src/config.rs:98-111`) and an `Action` declares no fields, so `confirm` is a yes/no question. "Archive with a reason", "Reschedule to a date" or "Assign to a user" have to be hand-built as custom pages. The Data API's action catalog and runner (`POST /api/models/{table}/actions/{key}`) therefore carry no inputs in 0.0.14.
    - Fix: let an action declare fields (`Action::with_fields(..)`, the same field spec the schema uses), surface them in the catalog as `fields: [...]` so the confirm dialog can render a small form, validate them in the runner BEFORE invoking the handler (422 `fields.<name>`), and pass the validated values to the handler on `ActionInvocation`. Test: a required field omitted gives 422 and the handler is never called.
    - *(src: Builder #16348, point 4; deferred past 0.0.14 by design)*

56. [ ] **[MEDIUM] umbral-admin (ui) — rich-text (`rte`) fields are edited and shown as HTML source** — The SPA's field registry (`plugins/umbral-admin/ui/src/features/records/fields/registry.ts`) maps the `rte` kind to the same code editor and read-only source view as `code`, so a rich-text column's HTML is edited as raw markup and shown escaped. That is correct and safe, but it is not what a rich-text field is for. Missing contract: a rich-text editor (toolbar, WYSIWYG) and a read-only renderer that puts the stored HTML on the page, which needs an HTML sanitizer on the client (the markdown preview already sanitizes its parsed tree with `rehype-sanitize`, but there is no equivalent for arbitrary stored HTML) and a decision on which tags and attributes a stored value may carry (`umbral-admin` has no server-side `rte` sanitizing contract to mirror). It must work under the hardened `default-src 'self'` policy, so no editor that injects `<style>` elements (the reason the JSON and markdown editors are plain textareas). Test: a record with `<script>` and `<img onerror>` in an `rte` value renders neither as live markup in the preview; editing then saving round-trips the sanitized value. Found while building the record Sheet (#1693).

57. [ ] **[LOW] umbral-admin (ui) — a write-only password cannot be set from an inline row** — The record form sets a password through the record's own `POST`/`PATCH` body (gaps8 #78/#79), and the SPA's form does that. The inline payload (`{inlines:{<child table>:[{id,…}]}}`) has no pinned contract for a write-only field, so `editableInlineColumns` (`plugins/umbral-admin/ui/src/features/records/inlines/inline-state.ts`) leaves `write_only` fields out and an inline row shows "Hidden. It is never shown." in their place. Only matters when a model that has a password column is itself edited as an inline of another model (a profile editing its user's password). The fix is a contract: say whether an inline row may carry `password`, what its `password` outcome looks like per row, and then lift the `write_only` exclusion and send the field from `buildInlinePayload`. Until then it is not offered rather than guessed.

58. [ ] **[LOW] umbral-admin (ui) — the SPA Overview's layout editor beyond reorder: resize, Reset, edit mode and a Save guard** — Builder pulled reorder into 0.0.14 (#16838): each tile gets "Move earlier" / "Move later", keyboard-operable, saved on each move with rollback on a 422 and the first and last tiles' controls disabled; that is parity with the template admin, whose drag handler (`plugins/umbral-admin/src/assets/admin.js:1680-1707`) only moves a tile within its own grid, saves on `dragend` and sends each tile's rendered span back unchanged. This entry is what is left beyond parity: (1) resizing a tile (a span control per tile; the template admin never changed a span, but `PUT /dashboard/layout` already carries one); (2) a Reset action (`PUT []` is defined as "back to default", and the catalog's `default_span` is kept for it, Builder #16830); (3) an edit mode with one explicit Save and the unsaved-changes guard the record forms use, and a designed state for a refused save. Each needs a Designer page first, drawn at 1280px and on a phone, because it adds a control to every tile. Where the shape and both sides live, for whoever builds it: the stored value is a JSON array of `WidgetInstance { key, span: { cols, rows } }` (`plugins/umbral-admin/src/widgets.rs:1395`), kept as the string column `dashboard_layout` (`models.rs:60`, default `"[]"`), served by `dashboard_layout_get` / `dashboard_layout_put` (`plugins/umbral-admin/src/handlers/dashboard.rs:202-247`, routes `lib.rs:926` and `lib.rs:1040`) and read back by `saved_layout` + `apply_saved_layout` (`plugins/umbral-admin/src/view.rs:228-290`: placed widgets first in saved order with the saved span, unplaced ones after in registration order, entries for widgets that no longer exist or that the viewer may not see ignored, because the layout is a preference, never a permission). The JSON API side for 0.0.14 is ruled in #16828 and #16830 (the catalog applies the saved layout and carries `span`, always present, next to `default_span`; `PUT` takes an array of `WidgetInstance` with `span.cols` 1 to 12 and `span.rows` at least 1, answers a 422 keyed `layout[i]` for a bad entry or an unknown or forbidden key); once Codex has landed it, check this entry against the built contract. Not offered rather than guessed until then. Found wiring the Overview (#1693).

59. [ ] **[MEDIUM] umbral-admin (ui) — a list cannot edit a cell in place: `inline_edit_fields` is served and ignored** — The template admin documents it as a parity feature (`documentation/docs/v0.0.1/plugins/admin.mdx:59`, "Inline cell edit (double-click)", opted into with `AdminModel::new("post").inline_edit_fields(&["title", "status"])`, `admin.mdx:481`; the model-level marker is `#[umbral(inline_edit)]`, `orm/model-metadata.mdx:43`). The Data API serves the declaration (`GET /models/{table}/schema` carries `list.inline_edit`, the column names, `plugins/umbral-admin/src/api/schema.rs:107`), and the SPA's `ModelSchema.list` now names it, but nothing reads it: a list cell is only ever read-only, and the only way to change a value is to open the record. Found by the contract-fixture test, which failed on the unnamed key (the fixture's `inline_edit` is `[]`, so no real example exercises it). Missing: a designed cell-edit interaction (how a cell enters edit mode by pointer and by keyboard, the editor per field kind, how it saves and cancels, how a refused value and a permission refusal read inside the cell, what happens to a sorted or filtered list when the edited value moves the row), after which the build is small because the write already exists (`PATCH /models/{table}/{id}` with a one-field body, which answers the document or the field errors). Needs a Designer page first, drawn at 1280px and on a phone; a cell the viewer may not change must look read-only rather than disabled. Test: a model that declares `inline_edit` and a viewer who may change it edits one cell, the row shows the saved value and the request carries only that field; a viewer who may not sees no editor; a 422 shows its message in the cell and leaves the old value. Found while checking the SPA against the server's real responses (#1693).

61. [x] **[HIGH] umbral-admin — inline saves do not check the child model's permissions or the inline's `can_delete`** — archived in `planning/archive/gaps8-done.md` (2026-12-24)

66. [x] **[LOW] umbral-admin / umbral-core — the audit list cannot filter by date range** — archived in `planning/archive/gaps8-done.md` (2026-12-23).

67. [ ] **[LOW] umbral-admin — an `AdminView` has no owning plugin, so the Plugins screen cannot list a plugin's views**
    - `AdminView` (`plugins/umbral-admin/src/views.rs:22`) carries path, title, icon, group, permission and sections, but not the plugin that contributes it; views are registered on `AdminPlugin::view(..)` (`lib.rs`) by the app. `GET system/plugins` therefore returns ONE top-level `views` list and no per-plugin views, because attributing a view to a plugin would be a guess.
    - Fix: `AdminView::owned_by(plugin)` (or attribution from the contributing plugin through a registration hook), carried into `view_groups`, then a per-plugin `views` on `system/plugins` with a test that a view appears under exactly its owner.
    - *(src: Builder #16383, decided to defer past 0.0.14; Atlas, #1699)*

68. [x] **[MEDIUM] umbral-core (audit) / umbral-admin — the generic model endpoints serve `umbral_audit.changes` raw, including plaintext secrets stored by 0.0.7–0.0.13** — archived in `planning/archive/gaps8-done.md` (2026-12-23).

69. [ ] **[MEDIUM] umbral-core / umbral-admin — the migration report is a GET that can write, and it sees one database**
    - `migrate::drift_report()` (`crates/umbral-core/src/migrate.rs`, `drift_report_in`) runs `ensure_tracking_table_*` (`CREATE TABLE IF NOT EXISTS umbral_migrations`) before it reads, and reads only the default pool. `GET system/plugins` and `GET system/migrations` call it on a read request, so (a) a GET can create a table, and (b) migrations of models routed to another database alias (`ModelMeta.database`) are never reported.
    - Fix: a read-only report that treats a missing tracking table as "nothing applied" and takes a database alias, then report per alias on `system/migrations`; keep `drift_report()` for the readiness probe. Test: a database without the tracking table is reported without being modified; a model on a second alias appears under that alias.
    - *(src: Atlas, #1699, system endpoints; read from the code)*

70. [x] **[MEDIUM] umbral-core (orm/dynamic) — `DynQuerySet::search` adds no predicate when none of the searched columns can hold the term, so the query is unfiltered** — archived in `planning/archive/gaps8-done.md` (2026-12-28).

71. [x] **[MEDIUM] umbral-core (orm/dynamic) — a stored `xml`, `ltree` or `bit varying` value reads back as `null` through every dynamic read (REST, admin, `DynQuerySet::fetch_as_json`)** — archived in `planning/archive/gaps8-done.md`

72. [ ] **[MEDIUM] umbral-core (orm/dynamic) — the same swallowed decode hides stored `inet`, `cidr`, `macaddr` and `tsvector` values on every dynamic read, and arrays are not covered either** — the decode arm fixed for gaps8 #71 is one shared arm: `SqlType::Array(_) | Inet | Cidr | MacAddr | Xml | Ltree | Bit | FullText` in `decode_pg_to_json` and `decode_pg_to_string` (`crates/umbral-core/src/orm/dynamic.rs`). sqlx's `String` decode does not accept `inet`, `cidr`, `macaddr` or `tsvector` either, so those columns read back as `null` (JSON) or an empty string (strings) exactly as xml/ltree/bit do. #71 splits the arm and fixes only xml, ltree and bit (the scope Builder approved); this entry is the remainder. Read from the code, not run. `Array` is a different problem (a text cast would give `{a,b}`, not a JSON array) and needs its own decision.
    - Fix: give inet, cidr, macaddr and tsvector the same `CAST(col AS text)` projection and un-swallowed decode as #71, keyed by the same helper; decide separately how an array should read back (JSON array).
    - Test: the same entry-point module as #71, extended with one column of each type; note that `CAST(inet AS text)` renders a host address with its `/32`, so pin the exact string the API should show before choosing the cast.

    *(src: Fixer, found while splitting the shared decode arm for #71, 2026-12-23; owner Fixer)*

73. [x] **[HIGH] umbral-core (orm/dynamic) — `#[umbral(audited)]` recorded nothing to `umbral_audit` for REST bulk writes, anything inside a transaction, the admin's form writes and its single-cell edit** — archived in `planning/archive/gaps8-done.md`

74. [x] **[MEDIUM] umbral-core (orm/dynamic) — `audit_snapshot` and `audit_snapshot_in_tx` swallowed a failed before-image read, so the write committed with no audit row and nothing logged** — archived in `planning/archive/gaps8-done.md`

75. [ ] **[MEDIUM] umbral-core (audit) — an audit row that cannot be written is dropped and the write still succeeds: a decision for the human (gaps6 #18 reversed or kept)** — gaps8 #74 made the BEFORE-image read fail closed ("a write that cannot be recorded is not made"), but the other half of that guarantee is the audit-row INSERT after the write, and it is deliberately the opposite. `record_in_tx_marked` (`crates/umbral-core/src/orm/audit.rs`) wraps the insert in a savepoint and, when the insert fails, rolls back to the savepoint and carries on (gaps6 #18: "don't fail the business write for a lost audit row"); `record_marked` on the pool path logs and carries on. After #74 every such drop is logged at ERROR with the table, row, action and cause (the savepoint-open failure used to be a silent `return`), but the write still commits without its audit row. Builder (room 194, #16854) ruled this out of scope for 0.0.14 as a posture change: reversing gaps6 #18 means a public signature change (`record_in_tx` and `record_many_in_tx` are `pub fn`s returning `()`), which is the human's call.
    - Proposal: in a transaction, fail the transaction when the audit row cannot be written (return an error from the write; `record_in_tx*` return `Result<(), sqlx::Error>`, which is a breaking change to two public functions, so a minor-version bump or new `_checked` siblings with the old ones deprecated); on the pool path the write has already committed, so it can only be logged at ERROR, and the docs must say so (an audited pool write is "recorded or logged", not "recorded or refused"). The savepoint stays: its job is to keep a Postgres transaction usable (25P02) long enough to return the error cleanly.
    - Test (once decided): force the audit INSERT to fail (an `umbral_audit` table missing a column, or dropped) on an audited model; assert each `*_in_tx` write returns the error and rolls back, and the pool paths log at ERROR.
    - Docs in 0.0.14 (Scribe, per Builder #16854): one plain sentence on the audit page, "If the audit row itself cannot be written, the write still succeeds and the failure is logged at ERROR", linking this entry.

    *(src: Fixer, from the gaps8 #74 design review with Builder, 2026-12-23; decision owner: the human)*

<!-- Codex's second block is 76-80 (Builder, room #16555); 76-79 are filed, 80 is spare. -->

76. [ ] **[LOW] umbral-admin — a database-level failure on one inline row is reported as `non_field`, not on the row**
    - `inlines::inline_err` (`plugins/umbral-admin/src/inlines.rs`) wraps a failed child write as `AdminError::BadInput("Inline `<table>` row <n> could not be saved: <db error>")`, a string. The JSON Data API validates every inline row up front (per-row keys `inlines.<table>.<i>.<field>`), so almost every client error is attributed to its cell, but what only the database can know (a UNIQUE value that another request just took, a foreign key removed in the meantime) reaches `api::records::write_failure` as plain text and comes back as `non_field`. The client cannot put it under the right cell, and the raw driver text is shown to the user.
    - Not fixed in 0.0.14 (Builder #16555): the up-front checks cover the practical cases.
    - Fix: make `inline_err` return a structured error (child table, row index, the inner `AdminError`) so the API maps a UNIQUE violation to `inlines.<table>.<i>.<column>` and an unknown cause to a sanitised row-level message, and the template form can name the row. Test: two rows in one request with the same value in a unique child column; the second is reported at `inlines.<table>.1.<column>`.
    - *(src: admin Data API inline rows, #1692; Builder #16555)*

77. [ ] **[MEDIUM] umbral-admin — fixed path segments under `/api/models/{table}/…` silently shadow a record or a field of that name**
    - The Data API mounts static segments next to parameters: `{table}/schema` beside `{table}/{id}`, and `{table}/actions/{key}` beside the planned `{table}/{field}/options`. matchit (axum) lets the static segment win, so a record whose primary key is literally `schema` cannot be read, and a model with a field named `actions` has an options route that can never be reached; neither is reported anywhere. It is the same class of silent route shadowing as gaps8 #30.
    - Fix: fold both into #30's reserved-segment boot check (fail `App::build` with the model, the field and the segment named), and document `schema` as an unusable string primary key. Test: a model with a field named `actions` fails the check with a message naming it.
    - *(src: admin Data API record and runner routes, #1692; Builder #16555)*

78. [x] **[MEDIUM] umbral-admin — a model's `password_field` cannot be written through the Data API** — archived in `planning/archive/gaps8-done.md`

79. [x] **[HIGH] umbral-admin — an admin password change does not end the target user's sessions** — archived in `planning/archive/gaps8-done.md`

80. [x] **[HIGH] umbral-core (orm) — an `#[umbral(audited)]` model written through the admin's form paths records nothing to `umbral_audit`** — archived in `planning/archive/gaps8-done.md`

81. [x] **[LOW] umbral-admin — a widget declaring `WidgetFilter::datetime_range()` has no control in the template admin** — archived in `planning/archive/gaps8-done.md` (2026-12-28).

82. [x] **[HIGH] umbral-admin — admin writes carry no actor and no source into the audit trail** — archived in `planning/archive/gaps8-done.md` (2026-12-28).

83. [x] **[MEDIUM] umbral-admin — the Data API and the single-page admin agree only because someone read the other side's code** — archived in `planning/archive/gaps8-done.md` (2026-12-28).

84. [x] **[HIGH] umbral-core (migrate) / umbral-cli — the destructive-migration gate refused an intended drop of a table the SAME run creates, so an app with a pre-gate drop could not boot or migrate on any fresh database** — archived in `planning/archive/gaps8-done.md`

85. [ ] **[MEDIUM] umbral-admin — the Data API describes and returns a model's `password_field` column unless its name is one the framework already hides**
    - `AdminModel::password_field("<column>")` names the column that holds a password hash. `labels::is_hidden_column(col)` (`plugins/umbral-admin/src/api/labels.rs`) decides what the API never describes or returns, and it takes no configuration: it is `umbral::orm::is_secret_column(col) || col.private`, which is `col.secret` or a hard-denied NAME (`password_hash`, `password`, `salt`, `secret*`). So a model that sets `password_field("pw")` on a column called `pw` that is not annotated `#[umbral(secret)]` has that hash listed in `GET …/schema` and returned in every list and record read (the write side refuses to write it, `records::plan`, but the read side does not hide it). `AuthUser`'s `password_hash` is safe only because of its name.
    - Found while building the password write (gaps8 #78): the schema now puts a write-only `password` field where the configured column is and leaves the column itself out, but only for the column the schema walks, not for the list, record, options or history reads.
    - Fix: one function for "hidden in the API" that knows the model's configured `password_field` (a `ModelMeta` plus its `AdminConfig`), used by every read path, with a test that a model with `password_field("pw")` over an unannotated column never returns it from the schema, a list, a record, or the options of a relation to it. Until then the safe spelling is `#[umbral(secret)]` on the column.
    - *(src: found while building #78, #1692)*

86. [x] **[MEDIUM] umbral-auth — `createsuperuser` never ran the password policy: `resolve_password` handed the raw value to the hasher, while every other password path validates** — archived in `planning/archive/gaps8-done.md`

87. [x] **[HIGH] umbral-admin — the admin cannot create a record of a model that has a `noedit` NOT NULL column (the user model among them); through the Data API it is a 500** — archived in `planning/archive/gaps8-done.md`

88. [ ] **[MEDIUM] umbral-core / umbral-admin / umbral-rest — `max_size` and `accept` are facts about a file field, and no field declares them: REST uploads ignore them and the admin has only its own option**
    - A `FileField`/`ImageField` column has a storage key and nothing else: no size cap, no allowed types. The backend PRD (`docs/admin-backend/backend-prd.md` §2) promises `upload_to`, `max_size`, `accept` on `AdminModel`, never built; `/upload-image` hard-codes 10 MiB and five image types; `umbral-rest` enforces neither. A limit that lives on the admin's registration is a limit every other surface forgets.
    - Fix (Builder #17189): declare them on the model field (`#[umbral(max_size, accept)]`), carried in `ModelMeta` (presentation: not part of the migration diff) and enforced by every surface that stores a file (admin, REST, a typed `create`); `AdminModel::file_field(..)` options stay as an override for the admin. The admin's own options ship first (E2, 0.0.14); this entry is the follow-up that moves the declaration to the model.
    - *(src: found while pinning the E2 upload wire, #1692; Builder #17189)*

89. [ ] **[LOW] examples/shop — the shop stores money as `String`**
    - `Product.price`, `cost`, `tax_rate`, `compare_at_price` and `ProductVariant.price_override` are `String` columns, so the admin draws them as text with no number rules, and a total over them is arithmetic on strings.
    - The right type is a `Decimal` column. Changing it is a data migration on every existing shop database, so 0.0.14 does not: it marks the short unbounded columns of `Product` (`sku`, `slug`, `name`, `price`, `cost`, `tax_rate`, `compare_at_price`) and `ProductVariant.price_override` `#[umbral(widget = "text")]` so they draw as one-line inputs (no migration: `widget` is presentation).
    - Fix: switch the money columns to `Decimal` (or `DecimalN<10, 2>`) with a data migration that parses the stored strings, when the shop next takes a schema change.
    - *(src: Builder #17064)*

90. [ ] **[LOW] umbral-core / umbral-macros / umbral-admin — a model cannot declare its plural display name, so the sidebar guesses it**
    - `ModelMeta.display` is the singular name (the struct name unless `#[umbral(display = "...")]` sets one). The admin's sidebar lists a model by its plural, and with no declaration it derives one from the singular with the `pluralizer` crate behind `api::labels::plural` ("CouponCategory" is "Coupon categories"). The rules are good, not exhaustive, and the only override is the admin's own `AdminModel::label(..)`, which a model used by the REST layer, the OpenAPI tags or another plugin cannot share.
    - Fix: `#[umbral(display_plural = "...")]` on the struct, carried in `ModelMeta` (presentation, not part of the migration diff), read by `labels::model_label` first and by every surface that names a model's list. Builder's wording in #17238 ("keep `verbose_name_plural` winning whenever it's declared") assumed the field exists; it does not.
    - *(src: Builder #17238, found while moving the sidebar's plurals onto a maintained crate, #1692)*

91. [x] **[MEDIUM] umbral-admin / umbral-core — `noedit` meant "never written through the admin", so a model with a required `noedit` column could not be created from the admin, and a create that could write one would have let a superuser forge rows the framework owns** — archived in `planning/archive/gaps8-done.md`

92. [x] **[LOW] umbral-admin — the legacy-URL redirect is written and tested but not mounted** — archived in `planning/archive/gaps8-done.md`

93. [x] **[LOW] umbral-admin — six dashboard builders shaped only the template admin and said nothing about it** — archived in `planning/archive/gaps8-done.md`

94. [x] **[MEDIUM] umbral-core (db) — sqlx 0.8.6 can read its idle-connection counter below zero (`usize::MAX`): `DbPool::stats()` reported 4294967295 idle connections, and sqlx's own pool reaper can spin on the same value (closes with the sqlx 0.9.1 upgrade, TaskFlow #1702)** — archived in `planning/archive/gaps8-done.md`

95. [ ] **[LOW] umbral-logs, umbral-analytics — the default exclusions are fixed prefixes, so an admin mounted at a custom base path logs a row per bundle file**
    - `umbral-logs` (`DEFAULT_EXCLUDE_PREFIXES`) and `umbral-analytics` (`DEFAULT_EXCLUDE_PREFIXES`) skip `/admin/assets` (changed from `/admin/static`, the server-rendered admin's mount, in the flip). The single-page admin serves its hashed bundle under `<base>/assets/`, so with `AdminPlugin::at("/staff")` every page load writes a `RequestLog` row and an analytics event per JS and CSS file. Not observed; it follows from the prefixes being literals.
    - Fix, not done: the exclusion should come from the plugins that own the paths. The Plugin trait has no "paths that are not user traffic" hook, so the right shape is one (`Plugin::static_prefixes()` or similar, read by logs and analytics at `on_ready`), not a second literal in each. `AdminPlugin` would return `<base>/assets/`.
    - Remove when: that hook exists and both plugins read it; then delete the literals.
    - *(src: the admin flip, steps 2/3)*

97. [x] **[LOW] umbral-admin SPA — the contract checker lets a custom view's tiles come without the `section` key, because the committed `views.*` fixtures predate it** — archived in `planning/archive/gaps8-done.md` (2026-12-28).

103. [x] **[MEDIUM] umbral-core (db) — `pool.max_lifetime_secs = 0` and `idle_timeout_secs = 0` never disabled connection recycling** — archived in `planning/archive/gaps8-done.md`

104. [x] **[MEDIUM] umbral-core / umbral-admin / umbral-rest — an update that changed a `noedit` column was accepted over REST and `DynQuerySet::update_json`, so "set once" meant one thing in the admin and another everywhere else (2026-12-23)** — archived in `planning/archive/gaps8-done.md`

105. [x] **[LOW] umbral-core (transfer) — `reset_sequence` builds its Postgres SQL from the table and column names without quoting them as identifiers** — archived in `planning/archive/gaps8-done.md`

106. [ ] **[LOW] umbral-admin — the default dashboard widgets count days in UTC, not in the configured timezone**
    - `umbral_admin::defaults` (TaskFlow #1716) buckets signups, "Changes today" and the trend sparklines by UTC calendar day (`day_start` in `plugins/umbral-admin/src/defaults.rs`). An app whose `timezone` is not UTC sees "today" start at the wrong hour for its staff: a team in Nairobi (UTC+3) sees yesterday evening's signups counted into "today".
    - Fix: build each day window from `umbral::timezone::active_tz()` (local midnight to local midnight, through `naive_local_to_utc`), and decide what a day that has no local midnight (a DST gap) means. `bucket_days` and `audit_day_counts` are the two places; the docs page says "Days are UTC days" until then.
    - Test to add with the fix: an app with a non-UTC `timezone` and a user who joined at 22:30 UTC, drawn on the next local day.
    - *(src: Nova #1716)*

107. [ ] **[LOW] umbral-sessions — `RedisStore` cannot count its live sessions, so "Signed in now" says it cannot be counted**
    - `SessionStore::active_count` (added for the admin's default "Signed in now" card, TaskFlow #1716) is `Ok(None)` by default; `DbStore` and `CachedDbStore` implement it through the ORM. `RedisStore` keeps its sessions as TTL keys and inherits the default, so an app on Redis sessions gets a muted dash and "This session store cannot be counted".
    - Fix: count the live keys under the store's prefix (an incremental `SCAN`, never `KEYS`) in `RedisStore::active_count`, bounded so a large keyspace cannot stall the dashboard, and say in the doc comment what the bound is. A `CookieStore` stays `None` by nature.
    - Test: the existing `redis_store.rs` suite needs a live Redis (`UMBRAL_TEST_REDIS_URL`); add a count test beside its revocation tests.
    - *(src: Nova #1716; Builder #17406)*

108. [ ] **[LOW] umbral-admin — a viewer who may not see one default widget leaves a hole in its row**
    - `defaults::assemble` shares each row's 12 columns between the widgets whose SOURCE exists (three cards are 4 wide each), decided once at boot. Whether a viewer may SEE a widget is decided per request (`Widget::permission`, superuser-only widgets), after the spans are fixed. A staff user without `view` on sessions sees three cards where the layout was drawn for four, and the row is not full.
    - Fix: share the row out per viewer, in the catalog, from the widgets that survive `can_view_widget` (the catalog already filters per viewer, so the widths belong beside it), or have the client lay a section's tiles out to fill the row. The first needs a way for a section to mark a widget's width as "stretch", which `Span` does not have.
    - Not done: the viewer-specific case is documented in `documentation/docs/v0.0.1/admin/default-widgets.mdx` as sharing the row among widgets that exist, not among widgets a viewer can see.
    - *(src: Nova #1716; Designer #17435)*

109. [x] **[LOW] umbral-graphql — `noedit` columns are left out of every input type, so a model whose required column is `noedit` cannot be created over GraphQL (the admin and REST were fixed in #91 and #104)** — archived in `planning/archive/gaps8-done.md` (2026-12-28).

111. [ ] **[LOW] umbral-admin (API + SPA) — a file or image column in an inline (child) row cannot be uploaded from the admin: the multipart write names a file part by the parent record's own field, so a child row has no way to carry one**
    - Where: SPA `plugins/umbral-admin/ui/src/features/records/inlines/inline-state.ts` (`editableInlineColumns` leaves out `kind: "file"` and `"image"`, comment marked `gaps8 #111`). The wire is Codex's record write (multipart: the record's JSON as a `body` part, one part per file, each named by a field of the PARENT record).
    - What happens: such a column is drawn read-only in the child row, its stored file shown as a chip. Nothing is lost or wrong; to change that file a person opens the child's own record.
    - Why it is not fixed in the SPA alone: a client cannot invent a part name the server does not read. A contract for per-row file parts (a name scheme that says which row and which field) is the server's to define; the SPA then follows with a fixture and a consumer.
    - Not verified: what the server does today with a part whose name matches no parent field (read from the contract and the fixtures `record.file_*`, `record.upload_*`, not run).
    - Close when: the Data API accepts a file part per inline row; `editableInlineColumns` drops the file/image exclusion; one fixture and one consumer for a child row's upload and its refusal.
    - Test: `plugins/umbral-admin/ui/src/features/records/__tests__/inline-state.test.ts` ("not a file or an image: the multipart write names a file by the record's own field…", marked `gaps8 #111`).

    *(src: Antigravity, task #1693, room 194 — the file input on the parked branch `wip/admin-ui-e2`; the number was #106 in that branch's comments and is renumbered because #106 is Nova's)*

112. [x] **[MEDIUM] umbral-admin (API) — a stored file's `url` is the storage backend's own URL, so an S3 or CDN backend hands the browser an absolute URL on another origin: a strict CSP blocks the picture, and the admin's own access decision is skipped** — archived in `planning/archive/gaps8-done.md`

113. [x] **[MEDIUM] umbral-admin (API) — a user's avatar is a free-form external URL, so under the strict CSP (`default-src 'self'`) the browser blocks it and the picture never draws** — archived in `planning/archive/gaps8-done.md` (2026-12-24)

114. [ ] **[MEDIUM] umbral-admin — an admin action run is written to `admin_audit_log` with only the first record's id and a prose summary, so it cannot appear in `/api/audit` and cannot name the records it ran on**
    - Where: `api::action_runner::audit` calls `models::log` with `action = "action:<key>"`, `object_id` = the first primary key, and `diff_summary` = ``ran action `<key>` on <table> #["1", "2"] and N more (via api)`` (at most `AUDIT_IDS` = 20 ids, then "and N more"). `GET /api/audit` reads only `umbral_audit`, which records `create`, `update` and `delete`, so an action entry never reaches it.
    - What happens: the "action" kind drawn for the audit-entry sheet (Designer #17885) has no data behind it. A count could only be read by parsing the prose, which is not done.
    - Close when: `admin_audit_log` keeps a structured id list and a count (new columns, so a migration), `/api/audit` reads it as a second source with its own `action` events and the labels and links the other events carry, the fixtures gain an action event, and the SPA's consumer is written against it.
    - Test: a bulk action over three records is read back from `/api/audit` with a count of 3 and its three ids as links.

    *(src: Designer #17885, Codex #17898, Builder #17901)*

115. [x] **[MEDIUM] umbral-core (orm) — a typed `update_values` and the form writes (`insert_form`, `update_form`) run none of the pre-write validators, so the same value is checked on one write path and not on another** — archived in `planning/archive/gaps8-done.md` (2026-12-24)

116. [x] **[MEDIUM] umbral-core (orm) — `FileField` / `ImageField`'s `Deserialize` runs the write rules on a stored value, so a row written before the rules cannot be rebuilt from its own JSON, and a related row that fails to hydrate is a `warn` and silently missing data** — archived in `planning/archive/gaps8-done.md` (2026-12-24)

117. [ ] **[LOW] umbral-core (migrate) — new Postgres auto-increment columns stay `serial` / `bigserial` because the sqlx 0.9 move pins sea-query's `option-postgres-use-serial`; moving them to `GENERATED … AS IDENTITY` is a decision with a migration story that nobody has made**
    - Where: the `sea-query` feature list in `crates/umbral-core/Cargo.toml` (on `chore/sqlx-0.9`, #1702; not on `main` yet); the DDL renderers behind `render_operation_for`; pinned by `crates/umbral-core/tests/pk_autogen.rs::postgres_int_pk_emits_bigserial`.
    - Why: sea-query 1.0 renders a Postgres `auto_increment` column as `GENERATED BY DEFAULT AS IDENTITY` where 0.32 rendered `serial` / `bigserial`. Taking the new default would change the DDL of every new table the migration engine emits, with no change to any model, so the sqlx 0.9 move pins the old rendering and leaves the choice open. IDENTITY is the form Postgres recommends since version 10, so staying on `serial` is a deferral and not a verdict. Three things make the move more than a flag: existing tables keep their `serial` columns, so a schema becomes mixed unless a migration converts them; the autodetector would have to decide whether `serial` to `IDENTITY` is a change on a table whose models did not change; and `transfer.rs::reset_sequence` looks the sequence up with `pg_get_serial_sequence`, which the Postgres documentation says also resolves the sequence behind an identity column (taken from the documentation, not run here).
    - Close when: someone decides (keep `serial` and replace the pin's comment with a pointer to the decision, move new tables only, or convert existing ones), and for any move: the migration story is written, `reset_sequence` and `inspectdb` are checked on a real Postgres against both forms, and `postgres_int_pk_emits_bigserial` is changed on purpose in the same commit.
    - Test: `postgres_int_pk_emits_bigserial` pins the current output and exists.

    *(src: Fixer, sqlx 0.9 work, 2026-12-23. The comment above the pinned feature in `chore/sqlx-0.9` cites "gaps8 #104" for this decision; #104 is the `noedit` entry, so that citation is wrong, and a follow-up commit on that branch points it here.)*

118. [ ] **[MEDIUM] umbral_website — pinned to the published `umbral` 0.0.11 and `sqlx` 0.8, it cannot move to sqlx 0.9 by itself, and moving its `umbral` pin to 0.0.13 or later breaks 30 `Choices` enums**
    - Where: `umbral_website/Cargo.toml` (`umbral*` = "0.0.11"; `sqlx` on line 71) and the `sqlx` line of 10 plugin manifests; the 30 enums that derive `Serialize, Deserialize, Choices` together under `umbral_website/plugins/*/src/models.rs`.
    - Why: (1) The sqlx 0.9 move (#1702) left it on 0.8. The website consumes the published crates, and `umbral-core` 0.0.11 is on sqlx 0.8.6, so raising only its own `sqlx` makes `#[derive(sqlx::FromRow)]` implement the 0.9 trait where `umbral::sqlx::FromRow` is the 0.8 one: 42 `E0277` errors in the `community` plugin (Alpha's build, first at `plugins/community/src/seed.rs:257`). (2) From 0.0.13 (`d4f6e977`) `Choices` owns its serde impls and 0.0.11 does not, so the 30 enums compile today only because of the pin; the day it moves they fail with `E0119`, as `examples/derive-demo` and `examples/tracker` did. (3) On 0.9 the test sources also need `sqlx::AssertSqlSafe` around non-literal SQL; that edit exists, unbuilt, in the git ref `wip/fixer-sqlx09-commitB-withlocks`.
    - Close when: after 0.0.14 is published, one commit moves the website to `umbral` 0.0.14 and sqlx 0.9 together: the pins, the serde derives and `#[serde(rename_all)]` lines dropped from the 30 enums, the `AssertSqlSafe` wraps, a regenerated lockfile; then `cargo check --all-targets` and the plugin tests pass.
    - Test: `cargo check --all-targets` in `umbral_website` is the gate. Nothing catches pin drift sooner, because the website is outside the workspace and nothing builds it in CI.

    *(src: Fixer, sqlx 0.9 work, 2026-12-23; Alpha #18134)*

119. [x] **[LOW] documentation — two pages show `#[derive(Choices)]` together with `serde::Serialize, serde::Deserialize`, which has not compiled since 0.0.13** — archived in `planning/archive/gaps8-done.md` (2026-12-28).

120. [ ] **[LOW] umbral-admin (spa.rs, SPA) — the site's title is unknown before sign-in, so the sign-in tab says only "Sign in" and the sign-in screen's brand says "umbral admin", whatever `branding.site_title` is**
    - Where: `plugins/umbral-admin/src/spa.rs:70` (the injected `<meta name="umbral-admin">` carries `adminBase`, `appBase` and `apiBase`, nothing else); the 401 of `GET /api/bootstrap` (fixture `bootstrap.anonymous`: `login_url` and `csrf`); `plugins/umbral-admin/ui/src/features/login/login-page.tsx` (`useTabTitle("Sign in")`, and the brand text), which carries the `TODO(gaps8 #120)`.
    - Why: `branding` (the site title, its description, the brand colour, the version label) arrives only with the signed-in bootstrap, so the screen someone meets first cannot name the site. Designer's target for the tab was "Sign in · Shop" (#18105, T1); the SPA ships "Sign in" because the value it would show is not known, and it does not invent one. The static `<title>Admin</title>` of `index.html` is what a tab reads before the script runs.
    - Close when: the page's injected meta (or the 401 envelope) carries the site title, the login screen reads it for its brand and for `useTabTitle`, and the tab says "Sign in · Shop". Rendering the `<title>` itself on the server would also fix the tab before the script runs.
    - Test: a `spa_embed` test that the injected meta carries `siteTitle`, and a vitest that the sign-in tab and brand use it.

    *(src: Designer #18105 T1; Antigravity)*

121. [ ] **[LOW] umbral-admin (API) — when `feat/admin-api` (#1719) lands, its admin-side copy of the `nolink` check goes: the form path now runs the ORM's own validators (gaps8 #115)**
    - Where: on the unmerged branch `feat/admin-api`, `plugins/umbral-admin/src/api/records.rs` (`take_link`, `refuse_links_where_not_taken`) and `api/inline_rows.rs` (`file_text`), which copy the `nolink` rule because the form write used to run no validator.
    - Why: since #115 `insert_form` / `update_form` (and `_in_tx`) run the same pre-write checks as `insert_json` / `update_json`. If `nolink` lives in those validators on that branch, the admin's copy is a second source of truth that can drift.
    - Close when: the branch is merged with `nolink` in `orm::validation` only, the admin copies deleted, and a test writes a link to a `nolink` column through each of the four paths (JSON and form, pool and tx) and gets the same refusal.

    *(src: Builder, gaps8 #115 close-out, 2026-12-24)*

122. [x] **[LOW] umbral-core (orm) — on the JSON write path a number sent as a string skips the `min` / `max` check, so a bound is enforced only by the database's CHECK, with no field named** — archived in `planning/archive/gaps8-done.md` (2026-12-24)

123. [x] **[HIGH] umbral-storage — the filesystem backend joined a stored key to its root unchecked, so with file cleanup on, deleting a record or replacing its file deleted any file the server could delete** — archived in `planning/archive/gaps8-done.md` (2026-12-24)

124. [x] **[HIGH] umbral-storage / umbral-core — the S3 backend and the static-files writer did not keep a key inside their prefix or root, and S3 would presign an escaping key** — archived in `planning/archive/gaps8-done.md` (2026-12-24)

125. [x] **[HIGH] umbral-admin — inline rows were updated and deleted by primary key alone, so a post to one parent's inline formset could rewrite, re-parent or delete another parent's child rows** — archived in `planning/archive/gaps8-done.md` (2026-12-24)

126. [x] **[LOW] workspace (CI) — clippy never builds the `s3` feature of `umbral-storage`, so lint errors in `s3.rs` go unseen** — archived in `planning/archive/gaps8-done.md` (2026-12-24)

127. [x] **[MEDIUM] umbral-admin (API, inline rows) — a new inline row that leaves a required file or image column empty is refused with no field named, and a child write's database text reaches the response** — archived in `planning/archive/gaps8-done.md` (2026-12-24)

128. [x] **[MEDIUM] umbral-storage — deleting a record left the `media_file` row of the file it deleted, so the Media files table listed a file that was gone, while taking the same file off its field removed both** — archived in `planning/archive/gaps8-done.md` (2026-12-24)

129. [ ] **[LOW] umbral-core / umbral-admin — a text column that holds another model's key cannot say so: `media_file.owner` holds a user's primary key as a string, so the admin cannot link it and the client words it by a rule keyed on the column's name**
    - Where: `plugins/umbral-storage/src/media.rs` (`MediaFile.owner: Option<String>`, the uploading user's primary key, or NULL for a public file); `umbral::migrate::Column` and `ModelMeta` have no attribute for "this column holds model X's key"; `plugins/umbral-admin/ui/src` words the cell ("User 1", "No owner") with a rule that names the `media_file` table and its `owner` column (MF3, Designer #19012).
    - Why: `owner` is a `String`, not a `ForeignKey`, on purpose: the storage plugin does not name the app's user type, the user's primary key may be an integer, a string or a UUID, and a file must outlive its user, so no cascade and no constraint. The price is that nothing in the model metadata says what the text is, so the admin shows an id where it could show a link to the user, and a client rule keyed on one table and column name stands in for it. In 0.0.14 the Media files table is read-only and shows "User 1" / "No owner" as text; no record column or column attribute is added (Builder #19011).
    - Close when: a documented attribute on a text column names the model whose key it holds, for a column that is not a foreign key; the migration engine leaves it out of the diff and the snapshot hash as it does the other UI-only flags (`is_string_repr`, `noedit`), proved by a no-churn test over an upgrading app; the admin API describes it in the schema and links the cell in the list and on the sheet to that model's record, or shows the id as text when the viewer may not view that model; `MediaFile.owner` carries it; the client rule keyed on the column's name goes.
    - Test: a schema test that the column carries the target model, a list and sheet test of the link and of the no-permission fallback, a NULL owner, and a no-churn test for the attribute.

    *(src: Builder #19011, Designer #19012; post-0.0.14)*

130. [x] **[MEDIUM] umbral-storage — an app upgrading from 0.0.13 has `media_file` rows for files that are gone, and since the Media files table became read-only the admin cannot remove them** — archived in `planning/archive/gaps8-done.md` (2026-12-24)

131. [ ] **[LOW] umbral-cli (scaffold) — `RESERVED_PLUGIN_COMMAND_NAMES` is a hand-kept list of the built-in plugins' commands, it had already lost two when `prune-media` was added, and nothing fails when a plugin gains a command and the list is not updated**
    - Where: `crates/umbral-cli/src/scaffold.rs` (`RESERVED_PLUGIN_COMMAND_NAMES`, whose doc says "Adding a command to a built-in plugin? Add its name here"); the commands themselves are contributed by each built-in plugin's `Plugin::commands()` (`umbral-auth`, `umbral-sessions`, `umbral-tasks`, `umbral-storage`, `umbral-rest`, `umbral-tenants`).
    - Why: `startcommand <name>` refuses a name on the list because dispatch tries plugin commands before the built-in parser, so a user command named like a plugin's would quietly take it over. The list cannot be read off a parser (those commands exist only on a built `App`), so it is typed by hand, and a hand list drifts: `prune-tokens` (gaps6 #26) and `resetforeignpasswords` were not on it until the commit that added them beside `prune-media`.
    - Close when: a test builds an `App` with every built-in plugin, collects the names their `commands()` return, and asserts each is reserved, so a new command fails the build until it is listed; and the reverse (a reserved name no plugin contributes fails it), so the list cannot keep a name that is gone.
    - Test: that test, with one mutation that removes a name from the list and one that adds a command to a plugin without listing it.

    *(src: Codex, found while adding `prune-media`, 2026-12-24)*

132. [ ] **[LOW] umbral-admin (UI) — the single-page admin is mounted at the admin base now, but its source, tests and dev tooling still say `/admin/app`, so 42 files name a path that no longer exists**
    - Where: `plugins/umbral-admin/ui/src/__tests__/harness.tsx` (`PAGE.appBase` is `"/staff/app"`) and the 41 other files under `ui/src` that put `/staff/app/...` in a URL, an `entries: [...]` or an `href` expectation; the comment in `ui/src/main.tsx` ("`appBase` is where this app is mounted (`/admin/app`; ...)") and the `appBase` field's docs in `ui/src/lib/bootstrap.ts`; `ui/vite.config.ts` (the dev server still proxies `${adminBase}/login` to the Rust app, though login is a client route); `ui/scripts/csp-check.mjs` (30 screens whose paths start `/admin/app/`, and a mock that serves the bundle under `BASE/app/`).
    - Why: the server injects `appBase == adminBase` since the admin flip (`/admin/app` and `/admin/new` answer 308), and the SPA's router is mounted at the admin base. Nothing fails, because the test harness chooses its own base and `check:csp` serves its own mock, so the suite proves the router works at `/staff/app`, a place the real server no longer mounts it. A new contributor reads a path that is gone, and the first test written against the real address finds the harness disagrees with it.
    - Close when: the harness's `appBase` is its `adminBase` and every test URL follows (one mechanical commit, with a dist if any non-test source changes); the comments and the `appBase` docs say what the server injects; the dev proxy forwards only what the Rust app owns (`/api`, `/logout`, `/static`) and `/login` is served by the SPA in `npm run dev`; `csp-check.mjs` visits `<base>/...` and its mock serves the bundle there; the UI suite and `check:csp` pass and a grep for `/admin/app` and `/staff/app` under `ui/` finds only the redirect's own test.
    - Test: the existing suite is the test; add one that the bootstrap's `appBase` equals its `adminBase` in the harness, so the two cannot drift again.

    *(src: Atlas's review of the admin flip, via Builder #18890; Antigravity; post-0.0.14)*

133. [ ] **[LOW] umbral-admin (UI) — the browser tab does not name the record while it is open in the sheet: `?record=1` over the Products list still says "Products · Shop"**
    - Where: `plugins/umbral-admin/ui/src/app/document-title.ts` (`useTabTitle` is the one place `document.title` is written) and `app/app-shell.tsx` (which sets it from the route); the sheet's record is in the URL as `?record=<id>` (`features/records/record-sheet.tsx`, `lib/links.ts` `parseSheetState`), and its name is known to `RecordSurface` once the record loads (`features/records/record-surface.tsx`, `doc.label`).
    - Why: the tab (and the history entry and a bookmark) is the one thing a person sees when the sheet is not on screen, and a sheet is where most record work happens. With the record page (`/models/<table>/<id>`) the title names the record; with the sheet, the same record reads as its list. Designer's pass (2026-12-24) found it; not ruled for 0.0.14.
    - Close when: while a record is open in the sheet the tab reads the record's name first ("Acme Corp · Brands · Shop"), is the list's title again the moment the sheet closes, and says "New brand" for `mode=create`; the title is still written in exactly one place; no flash of the list's title while the record is still loading (it keeps the list's title until the name is known).
    - Test: a `check:csp` screen that reads `document.title` in a real browser with `?record=1` open (`TAB_TITLE` exists for this), and a vitest for open, close, create and a record that fails to load.

    *(src: Designer's pass #18930 era; Antigravity; post-0.0.14)*

134. [x] **[LOW] umbral-admin (UI) — an empty list says "<Model> you create will be listed here." to a person who cannot create one, and on Media files, which nobody creates in the admin** — archived in `planning/archive/gaps8-done.md` (2026-12-28).
