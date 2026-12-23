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

61. [ ] **[HIGH] umbral-admin — inline saves do not check the child model's permissions or the inline's `can_delete`** — `save_inlines_in_tx` (`plugins/umbral-admin/src/inlines.rs:354`) creates, updates and deletes child rows after the caller has been authorised only against the **parent** model (Add at `handlers/crud.rs:309`, Change at `:533`/`:623`); no `permcheck::require` runs for the child table, and `inline.can_delete` is read only to render the delete checkbox (`inlines.rs:217,268`), never on the save path, so a posted `inline-<name>-<i>-DELETE` deletes the row even when the inline sets `can_delete(false)`. A staff user with Change on a parent but no Change or Delete on the child model can still edit or delete child rows. Present since inlines were introduced (before `umbral-v0.0.1`). Derived from reading the code; not executed. It is a different defect from the ownership bug fixed in 0.0.14 (child rows were selected by primary key alone) and from the column skip-set fix.
    - Repro: configure an inline for a child model, give a staff user Change on the parent only, open the parent's edit page, tick the inline DELETE box (or hand-post `inline-<name>-0-DELETE=on` with a child id) and save; the child row is deleted. With `can_delete(false)` the box is not rendered, but posting it still deletes.
    - Fix: before the writes, require Add for new rows, Change for updated rows and Delete for deleted rows on the child model (superusers pass), and honour `can_delete` on the server; return the same per-row inline error the form already renders. RED tests: a user lacking the child permission cannot create, change or delete through the parent form; `can_delete(false)` rejects a posted delete.

    - Decision: Builder #16419: fix in 0.0.14, owner Codex, in `save_inlines_in_tx` as a separate commit from the ownership fix; any child-permission denial rejects the whole save (403 in the API, the form's error path in the template admin); `can_delete(false)` enforced on the server; RED tests on both the template route and `/api`.

    *(src: Scribe, found while tracing the inline ownership range for Builder #16413)*
