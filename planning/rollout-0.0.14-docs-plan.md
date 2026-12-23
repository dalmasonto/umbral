# Rollout 0.0.14: docs, examples, website and changelog plan

Owner: Scribe (task #1695). Status: read-only audit, no repo files other than this plan were changed. Branch `docs/rollout-0.0.14` at main `37fffbe9`.

Baseline: the tag `umbral-v0.0.13` (2026-09-24). There is no bare `v0.0.13` tag; every crate has its own `umbral-<crate>-v0.0.13` tag. `git log umbral-v0.0.13..main` is 201 commits spanning 2026-09-24 to 2026-12-21. The workspace version in `Cargo.toml` is still `0.0.13`; release-plz bumps it.

How this was produced: six read-only verification passes (performance claims, Added/Changed, Fixed/Security, breaking changes and omissions, docs impact, examples and website), each tracing claims to commits and to code at HEAD and at the tag. The raw reports are kept next to this file in `planning/rollout-0.0.14-docs-plan-evidence/` so every verdict below can be re-checked. I spot-checked the findings that carry the most weight myself (marked "re-checked" where I did).

## Progress (2026-12-23)

Builder approved decisions D2 (keep the rolling `v0.0.1` docs folder) and D4 (Scribe files the gap entries), and gave a go for P1 and for the plan-2.2 extends. Everything below is docs only, one logical change per commit on `docs/rollout-0.0.14`.

| Done | Commits |
|---|---|
| Gap entries gaps8 #31-#40 (#31 confirmed by execution and now a release blocker; #32 and #33 are release-candidate fixes) | `39ffab7e` |
| P1 fixes: 29 `<Tab title>` and 2 invalid Callouts; wrong table names (`plugins/auth`, `plugins/rest`); storage and file-field cleanup rewrite; stale `NonI64Pk`, `Option<Choices>` and timeout claims; Redis revocation and Swagger asset claims; `startproject` vs the scaffold; version banner (D2) | `f9a9b30b`, `5252eaa1`, `6935ab93`, `d722f0f7`, `0fa3bf09`, `5d503522`, `e0451b1d` |
| Five new pages: `rest/pagination`, `rest/nested-from-custom-views`, `graphql/nested-mutations`, `auth/bearer-tokens`, `migrations/destructive-operations` | `9694bc78`, `04e45698`, `12bc3b92`, `8e607e51`, `01f0e861` |
| Advisory analysis for #31 (section 5.8) | `07a50948` |
| Plan-2.2 extends: grouped counts, related-column ordering, `update_values_and_emit`, Dev unbounded-fetch warning, audit scope/source/privacy/erasure, `csrf_exempt_bearer`, OAuth link rules, signup validation and `change-password`, realtime `to_identity(ies)`, GraphQL WebSocket origin check, environment-only knobs, tasks `parallelize` and upgrade steps, `prune-tokens`, user identity cache, `AuthPlugin` builder table, REST `lookup_by`/1:1/node ceiling, embedded-relation filters, sync middleware hooks, testing helpers, tenancy `schema_name`, analytics excludes | `f5375150` .. `b883b30f` |
| Skill `changelog-claims-audit` (the audit method, with the docs link-check script) | `f24eeadd` |
| Draft `changelog/0.0.14.md` (Security first, Upgrading, Performance capped at October, Known limitations and untested S3); unlanded fixes and the admin are HTML-commented `PENDING` / `ADMIN` markers; the rc file stays until the release PR | `6a5d9f98` |
| Fix-dependent docs for #31 and the audit leak, one commit per fix: internal models (`rest/exposure`, `plugins/rest`, `rest/index`, `plugins/openapi`, `rest/bulk`, `plugins/auth`, the REST example page), secret digests (`plugins/auth`, `auth/bearer-tokens`), audit secrets (`orm/audit-trail`) | `de13f913`, `5b2324f9`, `0f718f21` |
| Changelog: advisory fix paragraph, Upgrading item and known limitation for the REST fix; audit-secrets entry in Security | `37dfc72b`, `6942fa18` |
| Changelog `PENDING` notes for the admin inline ownership and permissions fixes, the audit entry's scope, the inventory cap decision and the reverse-filter finding; gaps8 #61 filed | `8bf68358`, `7ddbc0a2`, `0dcaf4b6`, `609b77c0`, `9ad49239`, `f5b4d078`, `93a627c4`, `1ea6d843`, `02fa7ba3`, `48fcbaea` |
| Fix-dependent docs for the rest of the security batch: reverse-filter note (`rest/expand`), inline ownership and child-permission Security bullets, #32 (Redis revocation: `plugins/sessions`, `auth/bearer-tokens`), F5 (bounded Redis connect: sessions, cache, realtime scaling, the `redact_url_userinfo` helper in settings), #33 (`plugins/rls`), and the matching changelog entries | `917135f3`, `1a7e9f24`, `5c463738`, `6821bb20`, `bf305c58`, `061a515f`, `b1476972`, `bbf0cd0d` |

**Deferred on purpose.** `Choices` `tone`/`icon` (what the admin does with them is being rebuilt); `plugins/rls.mdx` (`admin_card_widget`, `rls_status`) and `plugins/logs.mdx` (`admin_widgets()`), which describe admin widgets and wait for the SPA, plus the #33 install-feature edit; `UMBRAL_TYPED_PREFETCH` (the source calls it a diagnostic switch, not a user-facing setting; decide whether the notes name it).

**Waiting on fixes, each to be its own commit when the fix lands.** #31 (Fixer): `plugins/rest.mdx`, `plugins/auth.mdx`, `rest/exposure.mdx`, `rest/index.mdx`, plus how a third-party plugin marks tables internal. #32: delete the "DbStore-only" paragraph in `plugins/sessions.mdx` and the matching callout in `auth/bearer-tokens.mdx`. #33: `plugins/rls.mdx` install lines. #34: the first "Know the limits" bullet in `rest/pagination.mdx`.

**Release-PR additions found while writing.** The sample version outputs in `cli/management-commands.mdx:29` ("e.g. `umbral 0.0.12`") and `cli/plugin-add.mdx:16` ("Adding umbral-auth v0.0.12") are illustrative and are not covered by the version-pin test; bump them with the 13 manifest pins (section 6.1, item 1).

**Corrections to the plan text above.** (a) The tenants entry in 5.3 ("now returns 500") is right for the request path (the middleware answers 500 "tenant resolution failed" for a resolved tenant with an invalid `schema_name`), and queries also fail closed through the router's sentinel schema. (b) The `exclude(..)` workaround list in 5.8 is the best-known list, not an inventory; the guard test for #31 is the authority.

## 0. Summary

The human's instinct is right: `changelog/0.0.14-rc.md` is off, and not in one place. The problems cluster into six groups.

1. **The performance section cannot be published as written.** None of the December benchmark numbers (3,457 / 4,319 / 5,091 RPS, 2.21 / 3.96 / 238.5 ms, and every ablation figure) appears in any committed file outside the changelog drafts (re-checked: `git grep` finds nothing; `harness/bench/results/reports/` ends 2026-10-21 and the result JSONs are gitignored). The "before" columns are October numbers, and the repo's own 2026-10-15 report already shows 10,000 VUs at p95 2.48 ms, so about 23 of the claimed "26.3x" was banked by the October allocator, one-statement and session-cache wins before any December commit. The "104.3 ms prior knee" is the October post-wins knee, not a baseline (re-checked in the report). "Safe 13,500-15,000 VUs" was never measured. Sections 1.3 and 5 say what can be said instead.
2. **Factually wrong claims.** "validates inbound envelopes" (realtime) is not in any commit. "Lock-free" is wrong for both the GUC name tracking (`std::sync::RwLock`, `db.rs:538`) and the request memo (task-local `Mutex`). "Apalis 1.3" is stale (manifest requires `1`, lock resolves 1.5.0). "Dev-mode `auto_migrate_on_serve`" applies in every environment. "Patched all RustSec advisories" hides nine ignored advisories, three added by that very commit. "Zero `unsafe`" is not a property of the repo (`crates/umbral-core/src/app.rs:142`). "Cascade file cleanup" is not new, only its default-on discovery is.
3. **Missing: an upgrade section.** Four built-in plugin tables need `umbral makemigrations && umbral migrate` (`auth_token.expires_at`, `umbral_audit` scope/source plus three indexes, `task_row` three override columns, `periodic_task.priority`), existing migration files are now validated on read and can be refused, and a long list of defaults changed. The rc notes have no Upgrading, Removed or Breaking section at all.
4. **Missing: real vulnerabilities.** The Security section restates Fixed items and omits OAuth account pre-hijack, deactivated-user OAuth sign-in, admin `delete_selected` gated only by Change permission, admin inline mass-assignment, REST nested child UPDATE skipping the child's permission, stored path traversal through FileField keys on REST and admin writes, the WebSocket-upgrade registration leak, and change-password now revoking other sessions and tokens.
5. **Internal material in a user-facing file.** Rig methodology, harness names, CI pinning, clippy fixes, private types (`CompiledResource`, `PgAnyBind`, `QueryParseCache`, `AbortOnDrop`) and refactors.
6. **The admin claims will be obsolete.** The SPA replaces the template admin, so the bundled-vendor-assets, badge-tone and ⌘K bullets describe code that is deleted at parity.

Examples need no source change for any removed API (none was removed); they need migrations. The website pins crates.io `0.0.11`, so it can only move after 0.0.14 is published, and its prose is far more stale than its code. Docs: see section 2 for the recommendation on versioning.

### 0.1 Decisions I need from Builder or the human

| # | Question | My recommendation |
|---|---|---|
| D1 | Where did the December benchmark numbers come from? | **Resolved by Builder (room message 16274):** nothing committed or on disk backs them (searched including gitignored dirs). The notes drop the December figures, "26.3x" and "13,500-15,000 VUs", describe the perf work qualitatively, and cite only October figures from committed reports, correctly labelled. Builder is asking the human whether raw files exist elsewhere; if they do, they get committed as a curated report first and the section can then quote them. |
| D2 | Docs version folder: keep one rolling `documentation/docs/v0.0.1/` or cut `v0.0.14`? | See section 2.4. |
| D3 | The admin SPA is at `<admin_base>/app/` until parity. Do the docs and the changelog describe the SPA at `/admin/` (post-flip) or `/admin/app/` (as it ships first)? | Write admin docs only after the flip lands, against `/admin/`. Keep the changelog admin section a placeholder until then. |
| D4 | Several audit findings are code defects, not docs defects (list in 0.2). Do you want gap entries filed? I will not touch the trackers during the read-only phase. | File them as new entries at the end of the right tracker (max + 1, archive included). I can draft the text. |
| D5 | Release date and final label for the notes (`0.0.14`, no `-rc`)? | Decide at release time; the plan assumes `changelog/0.0.14-rc.md` is renamed with `git mv`. |

### 0.2 Code or product defects found during the audit (candidate gap entries, not docs work)

These came out of verifying the notes. Each one either changes what the notes may claim or should be fixed before release. Evidence is in the report files.

1. Built-in `CursorPagination` is keyset on the primary key only. A non-pk `?ordering=` is not rejected, so pages skip or repeat rows (`plugins/umbral-rest/src/lib.rs:4345-4365`).
2. `change_password_keeping` silently swallows `RevocationUnsupported`, and `RedisStore` does not override `destroy_user_except`, so with Redis sessions other sessions are not revoked and nothing is logged (`plugins/umbral-auth/src/challenge.rs:485`, `plugins/umbral-sessions/src/redis_store.rs`).
3. `prune-tokens` is not in `RESERVED_PLUGIN_COMMAND_NAMES` (`crates/umbral-cli/src/scaffold.rs:101`), so `startcommand prune-tokens` would shadow it.
4. Bench scaffolding (`__bench_decode_row_json`, `__bench_fetch_raw`, `__bench_fetch_related_as_json`, `__fetch_typed_by_pk`, `__typed_prefetch_count`) is re-exported from `umbral::orm` (`crates/umbral-core/src/orm/mod.rs:191`, `#[doc(hidden)]`).
5. `umbral-rls` now depends on `umbral-admin` by default through a new `admin` cargo feature, a plugin-to-plugin dependency that cuts against the "plugins import only the facade" rule (`plugins/umbral-rls/Cargo.toml:22`).
6. `begin_pg_with_session_vars` is `pub` in core with zero callers and is not re-exported through the facade; the sync middleware hooks have no non-test implementor. Both are advertised in the rc notes as shipped performance.
7. The template admin's new badge tone classes are not compiled into `admin.css`, the CDN fallback is gone, and Inter is no longer loaded. Moot if the SPA replaces the template admin before release.
8. A user-facing warning in `plugins/umbral-auth/src/lib.rs:1162,1164` contains runs of about 30 literal spaces (a lost `\` continuation).
9. The `inventory` 0.3.26 `unexpected cfg value qnx` warning leaked into every consumer crate (Alpha's F1; fix approved by Builder). If it merges, one line under Fixed.
10. `examples/derive-demo` exposes `auth_user` and `session` over REST with no `ResourceConfig::permission` (`examples/derive-demo/src/main.rs:171`). The shop demo token minted at `examples/shop/src/seed/credentials.rs:21` now expires after 30 days.
11. The root `CHANGELOG.md` `[0.0.13]` heading says 2026-10-10 and the tag says 2026-09-24, and that section still carries internal tracker IDs (`gaps4 #61`, `features #91`).

## 1. What changed since v0.0.13

### 1.1 Shape of the range

| Bucket | Commits | Notes |
|---|---|---|
| Touch `crates/` or `plugins/` | 83 | The real product change. |
| Harness only (`harness/`) | 57 | Internal benchmark rig, specs, plans, results. Not user-facing. |
| Docs site only (`documentation/`) | 12 | Example fixes, specra 0.2.68, cached-store page. |
| Everything else | 42 | Planning, skills, GitNexus stats, changelog drafts, CI. |
| Touch `examples/` / `umbral_website/` | 5 / 1 | sentinmail example, website nav links. |

The rows overlap (a commit can touch several areas, and the last row is a subset of the others), and three merge commits carry no files, so the rows do not sum to 201.

The 2026-10-14/15 bench-rig commits and the 2026-10-20 reconciliation of PR #14 left **duplicate commits** (same patch applied twice, byte-identical patch-ids): `11740d35`=`064ab719` (prefetch hydration), `17b187c3`=`691ad701` (`fetch_annotated`), `1a73bcbe`=`55b57875` and `4cd5af96`=`7e182547` (migration index groups), `9ff6881f`=`b4ec78cf` (`CachedDbStore`), plus a test-flake pair and the docs manifest pin pair. Each change shipped once; counting by subject double-counts. `4cd5af96` fixes a false refusal that `1a73bcbe` itself introduced, so it was never user-facing. The typed-prefetch add, revert and re-land cycle (`5f9cc00c`, `b0ae1115`, `70debad1`, `5bcd2087`, `e5dc0c3e`) nets to "added".

### 1.2 User-facing changes by area (net, deduplicated)

| Area | What changed | Anchor commits |
|---|---|---|
| Tasks | Engine runs on Apalis 1.x behind unchanged `TaskRow`/`PeriodicTask` models; per-task timeout and backoff overrides and periodic priority persisted in new nullable columns; `WorkerOptions::{concurrency, parallelize}`; `task_timeout` now actually cancels the handler (0.0.13 only stopped waiting); periodic claim and enqueue in one transaction; beat disables periodic rows not registered in code. | `761e75b8`, `1e3a2139`, `f9a8651e`, `58838650` |
| ORM and database | Related-column `order_by` through FKs; grouped conditional counts with zero-count groups kept; `update_values_and_emit`; nullable `Choices`; Dev unbounded-`fetch()` warning; `UMBRAL_DB_LOG_STATEMENTS` on both backends; `DuplicateTableName` boot error; typed `select_related` prefetch (`UMBRAL_TYPED_PREFETCH` escape hatch); batched Postgres session GUCs; `= ANY($1)` relation hydration; audit log scope, source, erasure and indexes. | `86b9b457`, `fc6a95e2`, `3808fe7a`, `bc6d08be`, `4f0969bd`, `55037d5e`, `78dc17a8`, `5f9cc00c`..`e5dc0c3e` |
| ORM fixes | PG `select_related` datetime hydration; `fetch_annotated`+`select_related`; `update_values` seals `Masked<T>`, runs cleaners, maps unique violations; shared write validation across `save`/`upsert`/`bulk_update`/`QuerySetTx`; M2M handles saved on `save()`/`upsert()`; soft-delete cascade fixes; first-query Postgres GUCs. | `064ab719`, `691ad701`, `f413f938`, `a70517f1`, `21fe1f36`, `d4f1284e` |
| Migrations | Destructive-operation guardrails (`allow_destructive`, `UMBRAL_ALLOW_DESTRUCTIVE_MIGRATIONS`); migration files validated on read (`InvalidIndexTarget`, `InvalidFkOrder`); FK creation order; `db_constraint` diffing; adding a PK column is now an unsafe-alter error. | `58838650`, `55b57875`, `3808fe7a`, `d51e48d5` |
| REST | `CursorPagination`, single-query `COUNT(*) OVER()`, zero-DOM JSON path for plain list requests; admin-style list endpoints (`hydrate_page`, `annotate`, `custom_filter`, `error_renderer`); natural-key `lookup_by` and 1:1 nested writes; public `nested_*` helpers and `ApiError`; type-aware object-scope binding for numeric/UUID/string PKs; typed temporal and UUID filters; nested child UPDATE permission; `action_by` scope and output stripping. | `55037d5e`, `78dc17a8`, `d880bb57`, `2e0d59c8`, `1f9ea5af`, `01f83275`, `c26ff252`, `3808fe7a`, `4d5b22da` |
| GraphQL | Atomic nested mutations (opt-in `nested`/`nested_one`/`lookup_by`); structured validation errors in `extensions` for every mutation; parse cache and root-field column projection; CSRF on SSE and Origin check on WebSocket; owner scope on create; sanitized DB errors; NULL-aware cursors. | `0b7e05ec`, `31bc43c8`, `78dc17a8`, `4d5b22da`, `238cca0c`, `e2f29144` |
| Auth, sessions, OAuth, security | Opt-in `CachedDbStore` and `with_user_identity_cache()`; bearer token expiry (30 days for new tokens) with `token_lifetime` and `prune-tokens`; username pattern and 409 `username_taken`/`email_taken`; change-password revokes other sessions and tokens; mailer boot warning and scaffolded email templates; OAuth link rules (verified email, active account) and `allow_auto_create`; opt-in `csrf_exempt_bearer`; `max_session_age` on every request; one-pass security headers; 404s now pass through security layers. | `b4ec78cf`, `55037d5e`, `43992dd9`, `a70517f1`, `932c73e1`, `82313e16`, `e0931f22`, `9e0e0208`, `053f5cd0`, `6e181827` |
| RLS | Correct `INSERT` policy DDL, single-transaction reconcile, read-only admin widget and view (opt-in wiring), boot warning when paired with tenants, first-query GUC fix. | `f413f938`, `e0931f22`, `81672c2e`, `d51e48d5` |
| Realtime | Single-use tickets for browser WS/SSE auth, `Sec-WebSocket-Protocol: bearer.<token>`, `to_identity`/`to_identities`, opt-in Redis channel prefix, aborted-upgrade cleanup (closes a connection-cap leak). | `d880bb57`, `fc6a95e2`, `238cca0c`, `4d5b22da` |
| Storage | Gated-proxy key validation (closes a file-read traversal), FileField/ImageField key validation on REST and admin writes, streaming type-limited uploads with a bounded sniff, cascade cleanup now on by default with `without_auto_cleanup()`. | `f413f938`, `d4f1284e`, `4d5b22da`, `bc6d08be` |
| Admin (template) | Login throttle with `Retry-After`, secret/private/masked columns blocked from search, filter, sort and ⌘K, `delete_selected` requires Delete, inline mass-assignment skip-set, change-password and create-with-password fixes, vendored htmx/lucide/apexcharts, avatar and badge config, `umbral-logs` widgets. Superseded by the SPA. | `f413f938`, `21fe1f36`, `e0931f22`, `d4f1284e`, `35c12002` |
| Core, CLI, testing | Per-route timeouts, sync middleware hooks (no built-in users), request memo, `Settings::from_env_with_secrets`, `startproject` explicit workspace members and mimalloc, auth email template starters, `umbral-testing` `boot_app`/`booted`/`booted_router` and `TempPool` PRAGMAs (foreign keys now enforced), macro diagnostics. | `43992dd9`, `78dc17a8`, `82313e16`, `21fe1f36`, `d03e73da` |
| Supply chain | RustSec refresh (nine advisories remain triaged and ignored), CI workflow, SHA-pinned Actions, clippy clean on Rust 1.100. | `3c7fcde4`, `b26291d8`, `21fe1f36` |
| Docs, examples, website | Self-contained doc examples, specra 0.2.68, cached-store page, `sentinmail` example, website nav links to the hosted docs. | `fb348460`, `08b62add`, `68c98c90`, `634dfa86`, `1c23125e` |
| Internal only | Benchmark harness and its 57 commits, planning, skills, review sweep, GitNexus stats. | `c6f3f959`.., `5861dab9`, `6e518e26` |

### 1.3 What `changelog/0.0.14-rc.md` gets wrong, misses or overstates

Verdict key: **WRONG** (false as written), **OVERSTATED** (true in part, framed beyond the evidence), **MISPLACED** (right fact, wrong section or double-counted), **INTERNAL** (not release-note material). Evidence is short hashes plus `file:line` at HEAD. The full per-bullet tables are in the evidence files (`v1-perf`, `v2a-added-changed`, `v2b-fixed-security`).

#### A. Wrong

| # | Claim in the rc notes | What is true | Evidence |
|---|---|---|---|
| A1 | Realtime: "validates inbound envelopes" | No commit adds this. The Redis pump still does a bare `from_str::<Envelope>`. The only change is an opt-in `redis_channel_prefix(...)` (default off). | `238cca0c`; `plugins/umbral-realtime/src/lib.rs:895-911` unchanged (re-checked) |
| A2 | "Lock-free" GUC dirty tracking and "lock-free `request_memo`" | The GUC name set is `RwLock<Arc<[String]>>` (read lock per acquire); the memo is a task-local `std::sync::Mutex<MemoState>`. Say "allocation-free read path". | `crates/umbral-core/src/db.rs:536-540` (re-checked), `auth_contract.rs:417-427` (re-checked); `55037d5e` |
| A3 | "Apalis 1.3" | Manifest requires `1`, lock resolves 1.5.0 (it was 1.3.0 only at the introducing commit). Say "Apalis 1.x". | `plugins/umbral-tasks/Cargo.toml:34-36`, `Cargo.lock`; `761e75b8` |
| A4 | "Dev-mode `auto_migrate_on_serve` refuses to silently apply destructive drops" | The guard runs whenever `auto_migrate_on_serve()` is enabled, in every environment; on refusal it also deletes the migration files auto-written that boot. | `crates/umbral-cli/src/lib.rs:1068-1100` (re-checked); `58838650` |
| A5 | "Patched all RustSec advisories (`cargo-audit` green)" (Highlights and Security) | Green is achieved with nine ignored advisories; the same commit added three of the ignores (curve25519-dalek, libsqlite3-sys bundled SQLite, time). | `.cargo/audit.toml` 6 ignores at the tag, 9 at HEAD (re-checked); `3c7fcde4` |
| A6 | Cascade file cleanup listed as a new feature | Opt-in `StoragePlugin::cleanup_on_delete::<M>()` already existed at the tag. New: auto-discovery is on by default for every model with a file/image column, post-commit, soft-delete safe, thumbnails. It is a behaviour change (apps lose blobs on hard delete) with an opt-out `without_auto_cleanup()`. | `bc6d08be`; `plugins/umbral-storage/src/lib.rs:883,1327-1370` |
| A7 | "namespaces the Redis backplane channel" | Only when `redis_channel_prefix()` is set; default channel name unchanged. | `238cca0c`; `plugins/umbral-realtime/src/lib.rs:2331` |
| A8 | CI "test matrix" | `ci.yml` is one job: fmt, clippy `-D warnings`, `cargo test --workspace`, two slim-feature checks. | `21fe1f36`; `.github/workflows/ci.yml:22` |
| A9 | "Collapsed 10 response-header tower layers" | Ten is the maximum (each is conditional); the default config produced five. The measured gain is 15-22% of the security layer's own ~4 us, about 0.4% of request time, and the report says not to quote it as capacity. | `053f5cd0`; `harness/bench/results/reports/2026-10-21-security-hotpath.md:46-50` |
| A10 | "Grouped conditional counts ... filter-scoped" | The real API is `group_count_by`, `group_count_where_by`, `join_model`, `Aggregate::count_where`, `F::outer`/`F::subquery`; the point is that groups with zero matching rows survive with count 0. | `fc6a95e2`; `queryset/mod.rs:3342-3399` |
| A11 | Highlights: "with zero `unsafe`" | One production `unsafe` block exists (`crates/umbral-core/src/app.rs:142`, dotenv `set_var`, present since the June rename); nothing forbids `unsafe`; one more was added to the diagnostic harness binary. True claim: "no `unsafe` was added by the performance work". | `app.rs:142` (re-checked); `harness/backend/src/bin/bench-instrumented.rs:49` |
| A12 | Realtime/Added: ticket and bearer WS/SSE auth presented as general | `Sec-WebSocket-Protocol: bearer.<tok>` is WebSocket only; the ticket store is in-memory per process (TTL 60 s), so with a Redis backplane and several instances a ticket minted on one cannot be consumed on another. `to_identity` is an alias of the existing `to_user`. | `d880bb57`; `plugins/umbral-realtime/src/lib.rs:118,2437` |

#### B. Overstated

| # | Claim | Reality | Evidence |
|---|---|---|---|
| B1 | Performance section (all of it) | See 1.3.1 below. | `v1-perf.md` |
| B2 | "0 DB auth queries", session and user identity caching | Both opt-in and per-process. TTLs 300 s (sessions) and 60 s (user), so a revoked session or deactivated user stays valid in other processes for up to that long. Only both enabled give 0 queries. | `plugins/umbral-sessions/src/store.rs:316-344`, `plugins/umbral-auth/src/user_cache.rs:29-34`, test `improvments_auth_cache_and_memo.rs:133-146` |
| B3 | Built-in `CursorPagination` "zero `COUNT(*)`" keyset | Keyset on the primary key only; non-pk `?ordering=` is accepted and mis-pages. `?cursor=` is now a reserved query key. | `plugins/umbral-rest/src/lib.rs:4345-4365`; `filtering.rs:65` |
| B4 | "arbitrarily deep" natural-key nesting | Capped at 16 levels plus a node budget; opt-in per resource via `ResourceConfig::lookup_by`; GraphQL has its own opt-in. | `crates/umbral-core/src/orm/nested.rs:42,108`; `2e0d59c8`, `0b7e05ec` |
| B5 | GraphQL performance | `QueryParseCache` is private, always on, fixed 1,024 entries; projection applies only to root list and connection fields. The ablation's 1.89x cannot come from the AST cache (on in both arms). | `plugins/umbral-graphql/src/schema.rs:647,718`; `78dc17a8` |
| B6 | "Batched `unnest` `set_config`" | Only for two or more GUCs (one GUC is a plain `set_config`); `begin_pg_with_session_vars` is public in core with zero callers and not re-exported by the facade. | `db.rs:591-625,655`; `55037d5e` |
| B7 | "Postgres `= ANY($1)` (`PgAnyBind`)" | `pub(crate)`; used by relation hydration batches only, not by user `.in_(..)` filters. | `hydration.rs:1249`; `78dc17a8` |
| B8 | Typed `select_related` "~19% faster" and "benchmark-verified" | A same-process micro-benchmark of the helper (103-109 vs 126-131 us per 25-row batch). The first attempt measured about 19% slower end to end and was reverted; the end-to-end A/B was never re-run. Undocumented `UMBRAL_TYPED_PREFETCH=0` escape hatch. Forward and nullable FK arms only. | `5f9cc00c`, `b0ae1115`, `70debad1`, `5bcd2087`; `2026-10-21-typed-prefetch-fix.md:30-36` |
| B9 | Audit log "GDPR-ready" | `erase_record_values` rewrites `changes` to `{"_erased":true}`; actor, row pk and timestamps remain. Nothing in the framework calls `with_audit_source`, so `source` stays NULL unless the app sets it. Needs `makemigrations`. | `crates/umbral-core/src/orm/audit.rs`; `86b9b457` |
| B10 | "Bearer token expiry ... 30-day default TTL" | Applies to newly minted tokens only; existing rows get `expires_at = NULL` and never expire. `None` disables; `token_lifetime(idle, max_age)` and `prune-tokens` are not mentioned. | `plugins/umbral-auth/src/token.rs:103-143`; `43992dd9`, `a70517f1` |
| B11 | "`csrf_exempt_bearer` exempts explicit `Authorization: Bearer` requests" | Opt-in (default false); matches any `Authorization` scheme with no session cookie present; never inspects "Bearer". | `plugins/umbral-security/src/lib.rs:166,244,642`; `9e0e0208` |
| B12 | "Zero-trust secret/private column blocking across admin, REST and OpenAPI" | Enforcement is admin search/filter/sort and ⌘K only. OpenAPI only changes generated schema and TypeScript shapes. The REST helpers changed have no non-test callers. | `21fe1f36`, `503eb4f2`, `d51e48d5`; `238cca0c` |
| B13 | "Validates `csrf_exempt` prefixes at registration" | At state build: empty or `/` prefixes are ignored with a warning (CSRF stays on), slash-less prefixes get `/` prepended. Never an error. | `plugins/umbral-security/src/lib.rs:564,593`; `e0931f22` |
| B14 | "Enforces `max_session_age` on every request" | Opt-in setting; unset means no enforcement, so no default changed. | `plugins/umbral-sessions/src/lib.rs:317,1448` |
| B15 | "Destructive migration guardrails" | `--allow-destructive` already existed on `migrate` at the tag. New: per-file `allow_destructive`, the env var, the `makemigrations` warning, and the serve-time gate (see A4). | `migrate.rs:1652,4087`; `crates/umbral-cli/src/lib.rs:146,1182,1204` |
| B16 | "Dev unbounded-`fetch()` warning" | Fires only for a fetch with no WHERE and no LIMIT; threshold adjustable only via `set_unbounded_fetch_warn_threshold` (not env). | `crates/umbral-core/src/orm/queryset/mod.rs:2256-2279` |
| B17 | "`UMBRAL_DB_LOG_STATEMENTS` now governs both" | Default off on both. Postgres previously logged statements at sqlx's default level, so PG users lose that output unless they set `debug`. | `crates/umbral-core/src/db.rs:833-865`; `4aea727a`, `4f0969bd` |
| B18 | "`MultiChoice` validation check" | A boot-blocking Error, not a warning. | `check.rs:236,907` |
| B19 | Admin polish: bundled assets, semantic colors | Vendor JS is local, but rich editors still lazy-load EasyMDE/Quill/CodeMirror from CDNs (pinned, SRI). New tone classes are absent from the shipped `admin.css`; the Tailwind CDN fallback is gone; Inter is no longer loaded. All moot if the SPA replaces the template admin. | `35c12002`; `plugins/umbral-admin/src/assets/admin.css`, `admin.js:1187-1211` |
| B20 | RLS admin surface | Must be wired by the app (`AdminPlugin::view(umbral_rls::admin_view())` plus widgets), superuser-only, behind a new default-on `admin` cargo feature that pulls `umbral-admin` into every RLS consumer. | `81672c2e`; `plugins/umbral-rls/src/admin.rs:25-35`, `Cargo.toml:22` |
| B21 | "Examples & benchmarks" | `sentinmail` is a repo example, `harness/` is workspace-excluded and unpublished; neither ships. | `634dfa86`, `e30efe83` |

##### 1.3.1 The performance section in detail

| Claim | Verdict | Why |
|---|---|---|
| 3,457 / 4,319 / 5,091 RPS; p95 2.21 / 3.96 / 238.5 ms; p99 562.8 ms; every ablation figure; "56,522 AST cache hits" | Unsourced | Appear nowhere in the repo outside the changelog files (re-checked). Result JSONs are gitignored; no December report exists. |
| 10k VUs "58.1 ms to 2.21 ms, 26.3x" | Overstated | 58.1 ms is the 2026-10-14 pre-optimisation baseline. The 2026-10-15 report already measured 2.48 ms (23x) after the October allocator (+20.5%), one-statement post page (+13.8%) and session cache (+8.3%) wins. RPS at this level is demand-pinned (offered ~3,464), so RPS shows no gain. |
| 12.5k VUs "104.3 ms prior knee to 3.96 ms, 26.3x" | Contradicted | 104.3 ms is the October post-wins knee (re-checked); pre-wins 12.5k was never run. The two "26.3x" figures are different comparisons. |
| 15k VUs "5,091 RPS, previously saturated at 3,579" | Skips a step | 3,579 is the pre-optimisation ceiling; October already reached about 4,600. 5,091 is 98% of offered load, so it is a lower bound, not a ceiling. |
| "Safe ~7,500 to ~13,500-15,000 VUs" | Unmeasured | No 13,500 run exists. The harness defines safe as single-digit-millisecond tails; at 15k p95 is 238.5 ms. The repo's own intermediate figure is 10-11k. |
| The silo explains the REST/GraphQL/RLS items | Contradicted | `bench-prod` mounts only Sessions (`CachedDbStore`), Security, default Auth and Health. No REST, GraphQL, RLS or user identity cache is in the silo numbers. |
| Ablation "before" | Not 0.0.13 | The README says R0 already includes the request memo, `CompiledResource`, zero-DOM JSON, single-pass cookies and the AST cache. R0 to R6 toggles only the allocator, `CachedDbStore`, the user cache and page-vs-cursor pagination. It is a 5 s in-process closed loop with one hot session, 500 rows, first page only. `?include=` requests skip the zero-DOM path. CSRF is exempt on the benchmarked routes. The `NOBYPASSRLS`/`FORCE RLS` verification is not performed by the harness. "32 workers" is not the code default (16). |
| "PASS", "5-minute scored holds", "3-4 queries/request" | Undefined or inflated | PASS is k6 thresholds (p95 < 500 ms, p99 < 1 s, < 1% errors); percentiles span the 60 s ramp up and 30 s ramp down; queries per request are about 2.7-3.7 after the wins and not recorded. Every committed ramp is a single hold per level on a thermally throttled laptop (p99 spread 27-54% across repeats). |

What the rewritten Performance section can safely say is in section 5.4.

#### C. Misplaced, duplicated or internal

| # | Item | Action |
|---|---|---|
| C1 | NULL-aware ordering (`order_nulls_last`) under ORM Added | It is a GraphQL connection change; also listed again under Fixed. List once, under GraphQL. |
| C2 | GraphQL structured errors, OpenAPI TS accuracy, ⌘K `#[umbral(str)]`, lease heartbeat, transactional beat fire | Bug fixes presented as Added and double-counted in Fixed. Move to Fixed, once. |
| C3 | `max_length` and `bulk_create` homogeneity under "migration fixes" | Behaviour changes in ORM writes; move and describe as such (over-long strings now 400 on SQLite too; ragged `bulk_create` now errors). |
| C4 | Media-proxy fix and FileField-key fix each appear twice (Fixed and Security) | List once under Security. |
| C5 | "Unifies commit-then-fire-signals transaction protocol", materialized-recompute log lines, lock-poison recovery, unknown-timezone warn-set cap, closed-watch-channel handling, `media_invalidate_on` decode logging | Internal. Drop. |
| C6 | `CompiledResource`, `PgAnyBind`, `QueryParseCache`, `AbortOnDrop`, `CustomBackend`, `model_meta_ref_for_table` | Private or `pub(crate)`. Describe the effect, not the type. |
| C7 | Harness methodology, rig CPU sets, k6 version, SHA-pinned Actions, `deny.toml` alignment | Repo hygiene. At most one line under a Supply chain heading. |
| C8 | `task_timeout` enforcement, "restores `periodic_admin_model()` gate" | The timeout fix is a side effect of the Apalis swap (state it there). The gate "never existed"; the real fix is `umbral-tasks` building with `default-features = false`. |
| C9 | Security section | Eight of eleven clauses repeat Fixed bullets; `allow_auto_create` and bearer expiry are features, not fixes. Rewrite around distinct vulnerabilities (section 5). |

#### D. Missing

| # | What the notes omit | Evidence |
|---|---|---|
| D1 | A whole **Upgrading** section; also no Removed, Deprecated or Breaking section (0.0.13 had Removed; the root `CHANGELOG.md` promises patch bumps call breakage out). | structural |
| D2 | **Schema upgrade actions** (run `makemigrations` then `migrate`): `auth_token.expires_at`; `umbral_audit` `scope`, `source` and three plain `CREATE INDEX` builds (no `CONCURRENTLY`, so a large audit table blocks writes on Postgres); `task_row` `timeout_ms`/`backoff_base_ms`/`backoff_max_ms`; `periodic_task.priority`. No built-in plugin ships migrations. Run the migration before deploying the new worker. | `plugins/umbral-auth/src/token.rs:103`, `crates/umbral-core/src/orm/audit.rs:136-149`, `plugins/umbral-tasks/src/lib.rs:246-255,1959` |
| D3 | **Existing migration files are validated on read**: `migrate` and `makemigrations` now hard-fail on a history with an index group naming a missing column or an FK to a table created later in the same file. Notes mention these only under Fixed. | `crates/umbral-core/src/migrate.rs:4205-4210`; `55b57875`, `3808fe7a` |
| D4 | **Compile-time breaks**: `ReverseError::NonI64Pk` renamed `PkBindFailed`; new variants on non-`#[non_exhaustive]` enums (`BuildError::DuplicateTableName`, `MigrateError::{InvalidIndexTarget, InvalidDeclaredIndex, InvalidFkOrder}`, `Aggregate::CountWhere`); new pub fields on struct-literal types (`AuthToken.expires_at`, `TaskRow` override fields, `PeriodicTask.priority`, `SecurityConfig.csrf_exempt_bearer`, `AdminBranding.user_avatar_field`, `ModelMeta` audit/choice fields); `Manager::save`/`upsert` gained a `T: HydrateRelated` bound; `#[derive(Dto)]` now rejects `#[serde(flatten)]`; explicit-turbofish `FK.to::<Target>(..)` no longer compiles. | `v3-breaking-and-misses.md` BREAKING 9-15 |
| D5 | **Behaviour changes**: GraphQL WebSocket 403 when `Origin` host differs from `Host`, no opt-out; tenants with an invalid `schema_name` now get 500 instead of the public schema; signup enforces `^[A-Za-z0-9_.-]{2,40}$` and returns distinct 409 codes; `change-password` revokes other sessions and tokens by default and is throttled; `upsert` now emits signals (always `created=false`); `max_length` enforced on SQLite; writes to `view` models now `ReadOnlyView`; transactional reads error on `select_related`/`prefetch_related`/`join_related`/`.only()`; a POST to an unknown path without a CSRF token now gets 403 not 404; `umbral-analytics` default excludes; `umbral-testing` `TempPool` enforces foreign keys; `?cursor=` reserved; `UMBRAL_EMAIL_BACKEND=console` honoured in Prod. | `v3-breaking-and-misses.md` BREAKING and BEHAVIOR-CHANGE |
| D6 | **Real vulnerabilities fixed**: OAuth pre-hijack (`email_verified_at`) and deactivated-user OAuth sign-in (`e0931f22`); admin `delete_selected` with only Change (`e0931f22`); admin inline mass-assignment (`d4f1284e`); REST nested child UPDATE bypass (`4d5b22da`); stored traversal via FileField keys on REST/admin writes and unbounded upload buffering (`d4f1284e`); WS-upgrade registration leak (`4d5b22da`); GraphQL raw driver errors (`e2f29144`); empty or root `csrf_exempt` prefix (`e0931f22`); RLS GUCs unset on a new connection's first query (`f413f938`); tenant schema fail-open (`6e181827`); 404s without security headers (`6e181827`); playground inline JSON `</script>` (`6e181827`); S3 `exists()` mapping 401/403 to false (`a3073223`). | `v2b-fixed-security.md` last two sections |
| D7 | **New surface not named**: `UMBRAL_TYPED_PREFETCH`, `Settings::from_env_with_secrets`, `AuthPlugin::{token_lifetime, username_pattern, revoke_other_sessions_on_password_change, password_attempt_throttle}`, `prune-tokens`, `umbral_sessions::revoke_user_sessions_except`, `Realtime::{mint_ticket, to_identities}`, `StoragePlugin::{without_auto_cleanup, cleanup_variants}`, `TenantsPlugin::ensure_tenant_database`, `umbral::web::{route_timeout, RouterTimeoutExt}`, `umbral::migrate::{ALLOW_DESTRUCTIVE_ENV, classify_file_safety}`, `umbral_testing::booted_router`, `#[derive(Choices)]` `tone`/`icon`, `umbral-rls` default `admin` feature. | `v3-breaking-and-misses.md` NEW-NOT-IN-NOTES |
| D8 | Behaviour caveats a reader needs: session/user cache staleness windows; ticket store is per process; Redis sessions skip other-session revocation; `CursorPagination` pk-only; CSRF-exempt bearer is opt-in. | see B2, B3, A12 |

#### E. Structural problems

1. The title "0.0.14-rc" and the date 2026-12-21 are draft state; `changelog/README.md`, the root `CHANGELOG.md` and the website changelog all repeat the rc claims and must be updated together.
2. The notes are organised by subsystem with the symbol list as the content. `changelog/0.0.13.md` leads with outcomes and keeps symbols to one clause. The 0.0.14 file is about twice the length of 0.0.13 for a release whose user-facing surface is smaller than its commit count suggests.
3. The root `CHANGELOG.md` `[0.0.13]` section (dated 2026-10-10, tag says 2026-09-24) lists four admin and email items from a mid-cycle draft and omits the headline 0.0.13 content, and carries internal tracker IDs. It is independent of `changelog/0.0.13.md`.

## 2. Docs impact map (`documentation/docs/v0.0.1/`, 150 MDX pages)

Page paths are relative to `documentation/docs/v0.0.1/`. Every row was checked against code at HEAD; the full table with file:line quotes is `d-docs-impact.md` in the evidence directory. "Extend" means add a section to an existing page, "New" means a new page per the CLAUDE.md rule (purpose paragraph, one example, link to the spec, MDX only, Specra components global, frontmatter `title`/`description`/`sidebar_position`, no hard-wrapped prose). Another agent has an untracked `admin/data-api.mdx` (position 11) in the `admin-api` worktree; do not duplicate it.

Already covered correctly (no action): `sessions/cached-store.mdx`, the `orm/models.mdx` typed-prefetch and composite-index sections, `plugins/rest.mdx` admin-list recipe, `plugins/tasks.mdx` Apalis and override material, `plugins/realtime.mdx` tickets and subprotocol, `orm/connection-pooling.mdx` `UMBRAL_DB_LOG_STATEMENTS`, `plugins/email.mdx` and `auth/mailer.mdx` sentinmail material, the `CLAUDE.md`-style self-contained examples fixed in December.

### 2.1 Missing pages (the "ship a feature, ship its doc page" gap)

| New page | Purpose in one line |
|---|---|
| `rest/pagination.mdx` (pos 15) | `PageNumberPagination`, limit/offset, keyset `CursorPagination` (primary key only, `?cursor=&limit=`, reserved `cursor` key, envelope), the single-query count; fix the name clash with the scaffolded `CursorPagination` in `rest/scaffolding-classes.mdx:23,86,94`. |
| `rest/nested-from-custom-views.mdx` (pos 16) | The REST-gated public `nested_create`/`nested_update`/`nested_bulk_create` (+ `_model`, `_in_tx`) and `ApiError` for custom views and actions. |
| `graphql/nested-mutations.mdx` (pos 2) | `GraphqlPlugin::{nested, nested_one, lookup_by}`, both tables `.expose()` and `.mutable()`, structured `extensions` errors. |
| `auth/bearer-tokens.mdx` (pos 10) | Expiry, `token_ttl`, `token_lifetime`, `create_for_with_ttl`, `prune-tokens`, change-password revocation. |
| `migrations/destructive-operations.mdx` (pos 9) | Guardrails: `makemigrations` warning, per-file `allow_destructive`, `UMBRAL_ALLOW_DESTRUCTIVE_MIGRATIONS` grammar, the every-environment `auto_migrate_on_serve` gate. |
| optional `deployment/performance.mdx` (pos 4) | One place for mimalloc, `CachedDbStore`, the identity cache, `CursorPagination`, pool knobs, `UMBRAL_DB_LOG_STATEMENTS`, with the staleness windows. Only sourced numbers. |
| optional `deployment/boot-checks.mdx`, `rest/error-envelope.mdx` | Catalogue of boot checks and severities; `RestError` and `error_renderer`. |

### 2.2 Pages to extend

| Page | Add or fix |
|---|---|
| `rest/nested.mdx` | Natural-key get-or-create (`lookup_by`, opt-in; an undeclared nested object is a 400 with a hint), 1:1 objects, bulk nested, the 1,000-node ceiling. The rustdoc at `resource.rs:1108` is stale too ("already-created siblings are deleted"). |
| `rest/expand.mdx`, `rest/index.mdx:38` | Filtering on embedded relations and annotations (`?listings__market=`, `?sold_today__gte=`), cursor mention, link to the new pagination page. |
| `web/request-limits.mdx:48`, `web/routes.mdx:48`, `web/middleware.mdx` | Per-route timeouts (the "keep the global timeout" advice is now wrong); sync middleware hooks (opt-in). |
| `orm/aggregates.mdx`, `orm/relation-traversal.mdx`, `orm/models.mdx:460`, `orm/signals.mdx:26`, `orm/querying.mdx`, `orm/column-types.mdx:438-458` | `group_count_where_by` and friends; `order_by(FK.to(..))`; `update_values_and_emit` and where it is signposted; the Dev unbounded-fetch warning; `Option<Choices>` (the page currently says it is not accepted, contradicting `orm/forms-relations.mdx:93`); `tone`/`icon` on `Choices`. |
| `orm/audit-trail.mdx` | Scope, source, privacy policy, erasure and indexes. Note `with_audit_scope(scope, fut)` and `with_audit_source(src, fut)` are async wrappers in `umbral::orm::audit`, not builder methods (the rc notes imply builders). |
| `plugins/storage.mdx:585-650`, `orm/file-image-fields.mdx:57-80` | **Rewrite**: both pages say cleanup is opt-in per model, a `pre_delete` handler, and that bulk delete does not clean up. All false now (default-on, post-commit `post_delete`, bulk included, `without_auto_cleanup`, `cleanup_variants`). |
| `sessions/cached-store.mdx`, `plugins/sessions.mdx:135-224`, `plugins/auth.mdx` | Identity cache section; cross-links. Fix `plugins/sessions.mdx:207` ("revocation works only with `DbStore`"), contradicted by :158 and the code. |
| `auth/oauth.mdx:250-262`, `plugins/oauth.mdx` | Link policy (verified email, active account), `allow_auto_create`. |
| `auth/users-and-passwords.mdx`, `auth/form-endpoints.mdx` | Username pattern, 409 codes, change-password revocation and throttle. |
| `plugins/security.mdx:33` | `csrf_exempt_bearer` (opt-in; any `Authorization` header, no session cookie), prefix validation. |
| `realtime/getting-started.mdx:126-128`, `realtime/gating.mdx` | `to_identity`/`to_identities`; bearer apps; per-process tickets. |
| `graphql/index.mdx:225-263` | WebSocket Origin check (a SPA on another origin gets 403). |
| `plugins/rls.mdx:204-232` | `admin_card_widget`, `rls_status()`, default `admin` feature; the hard-coded `/admin/custom-views/security/rls/` URL must be re-verified after the SPA flip. |
| `plugins/logs.mdx:33-49`, `plugins/tenancy.mdx:335`, `plugins/analytics.mdx` | `admin_widgets()`; `schema_name` rule and `ensure_tenant_database`; default exclude prefixes. |
| `getting-started/settings-and-env.mdx` | A small "env-only knobs" table: `UMBRAL_DB_LOG_STATEMENTS`, `UMBRAL_ALLOW_DESTRUCTIVE_MIGRATIONS`, `UMBRAL_TYPED_PREFETCH`, `Settings::from_env_with_secrets`. |
| `testing/setup.mdx:26` | "Call `boot()` at the top of every test; the rest are no-ops" now prints a duplicate-boot warning; add `boot_app`/`booted`/`booted_router`. Fix code or wording. |
| `cli/startproject.mdx:60-122,105,160,200,261`, `cli/management-commands.mdx` | `members = []`, scaffold tree (`static/`, `styles/`, `templates/login.html`, `templates/auth/email/*`), compiled Tailwind not CDN (stale since before 0.0.13), mimalloc, a `prune-tokens` entry. |
| `plugins/tasks.mdx` | `WorkerOptions::parallelize`; the migration note. |
| `plugins/auth.mdx:36-44`, `plugins/rest.mdx:14` | **Wrong tables**: the reserved-table list names `permissions_user_group`, `umbral_tasks_job` etc.; real names are `permissions_contenttype/permission/group/usergroup/userpermission`, `task_row`, `periodic_task`. `plugins/rest.mdx:14` claims `auth_token`, `permissions_*`, `umbral_tasks_*` are never exposed; the code's block list (`rest/lib.rs:227-238`) omits `auth_token`, `periodic_task`, `umbral_audit` and the M2M junction. If `auth_token` is meant to be blocked this is a code gap, not a docs fix. |

### 2.3 Stale-reference sweep (all 150 pages)

Greps for `startapp`, `scaffold_app`, `Op::`, `run_beat`, CDN hosts (jsdelivr, cdnjs), `pnpm` and "0.0.14" found nothing. `.resolved()` appears once as an intentional migration note and is accurate. `run_worker` is still a real public fn. Dead links: 0 across 266 doc links and 96 anchors (checked offline because the build only warns on dead links: `svelte.config.js` sets `handleHttpError`/`handleMissingId`/`handleUnseenRoutes` to `'warn'`).

| Page:line | Problem | Fix |
|---|---|---|
| `orm/relationships.mdx:633` | `ReverseError::NonI64Pk` | `PkBindFailed` |
| `examples/basic.mdx:31`, `examples/rest-api-service.mdx:36-39`, `examples/batteries-included.mdx:35-42` | 13 manifest pins `"0.0.13"`. A `0.0.x` caret pins exactly that patch, so these never resolve 0.0.14. `crates/umbral-cli/tests/version_pins.rs::docs_manifests_pin_the_current_version` fails unless they move in the same release PR. | bump in the release PR |
| `orm/gis.mdx:19`, `plugins/storage.mdx:183,273,755`, `plugins/live-reload.mdx:39`, `plugins/cache.mdx:44`, `plugins/email.mdx:84`, `plugins/tasks.mdx:621`, `observability/index.mdx:64`, `realtime/scaling.mdx:49` | Inline-table pins at `0.0.11`, `0.0.6`, `0.0.1` (not caught by the test) | `cargo add umbral-x --features y`, the style used elsewhere |
| `cli/management-commands.mdx:29`, `cli/plugin-add.mdx:16` | Sample output shows `0.0.12` | update samples |
| `plugins/openapi.mdx:186` | "Swagger UI assets load from unpinned `unpkg.com`"; the code pins `swagger-ui-dist@5.17.14` with SRI and has `OpenApiPlugin::swagger_asset_base(..)` (stale since before 0.0.13) | rewrite callout |
| `plugins/admin.mdx:75,77-78` | "HTMX loaded via CDN", "Tailwind CDN in development" (false since the vendored assets) | superseded by the SPA rewrite |
| `features.mdx:12,20`; `documentation/src/routes/+page.svelte:144`, `:34,81` | "21 official plugins" vs "All 22"; "Staff-only Basic Auth gate" (it is an HTML login form); `softwareVersion: 'v0.0.1'` and the hero chip "v0.0.1 · pre-alpha" | fix; both `llms.txt` copies still say "batteries-included" (branding was retired) |
| 10 pages, 29 tags (`rest/typescript-client.mdx`, `plugins/storage.mdx`, `migrations/renames.mdx`, `auth/public-base-url.mdx`, `realtime/model-subscriptions.mdx`, `web/middleware.mdx`, `rest/versioning.mdx`, `realtime/gating.mdx`, `auth/oauth.mdx`, `security/object-level-authorization.mdx`) | `<Tab title="..">`; Specra 0.2.68's `Tab` only has a `label` prop (verified in the package), so tab buttons likely render blank | `label=` (six existing tags already use it) |
| `security/object-level-authorization.mdx:100`, `admin/inlines.mdx:88` | `<Callout type="warn">`; valid types are info, warning, success, error, tip, note, danger | `warning` |
| `sidebar_position` collisions | `orm/` (16 x3, 15 x3, 14 x2, 17 x2, 9 x2; `model-exposure` is 90), `rest/` (10, 9, 7), `web/` (1, 8), `auth/` (3), tab-group collisions graphql=rest=9 and admin=sessions=7; `getting-started` label renders "Gettingstarted" | renumber (new orm pages start at 28; new rest pages at 15, 16) |
| `_version_.json` | Has `"icon": "book"` (the schema is `additionalProperties:false` and has no `icon`); the banner is the Specra scaffold default text | drop the icon, rewrite the banner |

### 2.4 Specra versioning and the question "new version folder for 0.0.14?"

How it works (verified against the `specra@0.2.68` sources): a version is any immediate sub-directory of `docs/`; `src/params/product.ts` treats a first path segment that does not match `/^v\d/` as a product slug, so a folder must be named `v<digit>...` (renaming to `latest` would break routing). `_version_.json` supports only `label`, `hidden`, `badge`, `banner`, `tabGroups`. The switcher renders nothing when only one version is visible. `site.activeVersion` is only a redirect target; the landing page (`src/routes/+page.svelte:17`) and the footer link hard-code `/docs/v0.0.1/about`. There is no cut-a-version CLI; copying a folder is the only supported mechanism. History: the folder was named `v0.0.1` on 2026-05-30 when the Specra scaffold was configured, and never changed in 13 releases, so it is de facto a rolling "latest".

References to `/docs/v0.0.1/`: 276 occurrences in 69 doc pages; 33 in each `llms.txt` copy; 22 plugin READMEs (frozen on crates.io for every published version); `crates/umbral-cli/src/scaffold.rs:363 DOCS_URL`, which every generated project's README and templates use (frozen in published `umbral-cli <= 0.0.13`); about 29 in the website and examples; about 8 in CLAUDE.md, CONTRIBUTING.md, code comments and `plugins/umbral-admin/tests/version_label.rs:89-90`.

**Recommendation: keep `v0.0.1` as the rolling latest folder for 0.0.14** (decision D2). Published READMEs and scaffolded projects point at `/docs/v0.0.1/` forever, so that URL must stay live and current whatever we do; cutting `v0.0.14` means duplicating 150 pages (25k lines), doubling every later doc edit, rewriting about 280 links in the copy, and solving the static prerender crawl for the legacy folder (no `entries()` export exists; the switcher uses `goto()`); and with lockstep pre-1.0 releases a frozen 0.0.13 tree has little reader value. Cheap mitigations: set a `label` such as "0.0.14 (latest)", rewrite the banner, replace the hero chip and `softwareVersion` with the real release or "0.0.x", bump or replace the 13 manifest pins, and reword the "served from `documentation/docs/v0.0.1/`" lines in CLAUDE.md and CONTRIBUTING.md as "the rolling docs folder".

If the human wants real versioned docs instead: `cp -r` to `docs/v0.0.14/`, set `activeVersion`, change `+page.svelte:17`, the footer link and `softwareVersion`, sed the copy's links, relabel `v0.0.1` as a visible "0.0.1-0.0.13 (legacy)" version (do not set `hidden`, hidden versions redirect to the active one), add an `entries()` export or an index page linking every legacy slug, and update the path rule plus `version_label.rs`. About one day of mechanical work plus a doubled maintenance surface; scaffold and README links would still point at `v0.0.1`.

### 2.5 Admin pages (React + shadcn SPA at `<admin_base>/app/`, flipped to `<admin_base>/` at parity; JSON API under `<admin_base>/api/`)

All admin documentation waits for the flip (decision D3). Today `/admin/api/*` already exists inside the template admin and mixes JSON and HTMX fragments; the SPA work adds `GET /api/bootstrap`, `/api/nav` and an error envelope (`{ "error": { "code", "message", "fields", "non_field", "login_url" } }`, posted by Codex in the room); the draft `admin/data-api.mdx` covers them.

| Page | Verdict |
|---|---|
| `plugins/admin.mdx` (717 lines) | **Major rewrite (~60%).** Keep install, `AdminPlugin::default()` knobs and `.at()` mount, model discovery, auth gating, the `AdminModel` shape (list_display, filter, search, ordering, actions, readonly), audit-log recording. Rewrite or delete the shell, sidebar and theme, the CDN claims, the HTML login flow and redirect rules, the Phase 2/3 DataTable/Sheet/HTMX endpoint tables, `HX-Trigger` toasts, the HTMX user-prefs/dashboard/palette parts, and the "Deferred" list. Also internally inconsistent already (`⌘K` is "a placeholder" at :73 and fully documented at :670). |
| `admin/widgets.mdx` | Partial: Rust API (widgets, kinds, spans, filters, export) unaffected; rewrite "How it wires together" (:442-452, `hx-get` and per-kind macros) and the drag-reorder note; keep the `/admin/api/dashboard/widgets/{key}/data` and `.../export.csv` JSON endpoints. New spec items to document: `DateTimeRange` filter, widgets as data, field renderers by name (`#[umbral(widget = "markdown")]`, `json`). |
| `admin/custom-views.mdx` | Re-verify the mount path `/admin/custom-views/<path>/` and "renders the admin chrome" once the SPA owns routing. |
| `admin/inlines.mdx`, `admin/version-label.mdx` | Minor wording (`HTMX right-side panel`); fix `type="warn"`; version label unaffected unless the SPA drops it. |
| `plugins/rls.mdx`, `plugins/logs.mdx`, `plugins/tasks.mdx` (admin visibility) | Partial/minor: URLs and `admin_widgets()`. |
| `orm/file-image-fields.mdx`, `orm/soft-delete.mdx`, `orm/column-types.mdx` ("Admin form widget" rows) | Describe UI behaviour that tracks the SPA's field editors; rewrite wording after the SPA. |
| `orm/model-metadata.mdx`, `orm/str-display.mdx`, `orm/models.mdx` | Unaffected, but the SPA must honour `list_display`, `str` and icons (check ⌘K `str` rendering). |
| Landing and llms | `llms.txt:126,192` "auto CRUD UI (Tailwind)" becomes the React admin; drop "Basic Auth gate" from `documentation/src/routes/+page.svelte:144`. |

### 2.6 Docs tooling

`pnpm-lock.yaml` and `pnpm-workspace.yaml` were deleted in the repo-hygiene sweep (`b26291d8`); `documentation/yarn.lock` is the only lockfile and resolves `specra@0.2.68` (the current npm `latest`). `.github/workflows/deploy-docs.yml` already uses yarn (`--frozen-lockfile`, `yarn build`, publish to `gh-pages`, manual dispatch only). **Gap:** no workflow builds the docs on a PR or push, so MDX mistakes such as the `<Tab title>` issue are only found on a manual deploy; a `yarn build` job is cheap (`ci.yml` now has a single fmt, clippy and test job; a separate docs job would not slow it). Worth a gap entry, not part of this audit. Housekeeping: nine tracked `*.new` Specra template leftovers under `documentation/src/`, a committed `.specra/manifest.json`, four scaffold sample specs in `static/api-specs/`, an unused `SPECTRA_TOKEN` in `.env.sample`; safe to delete in a cleanup commit.

## 3. Examples impact

All eight examples are standalone Cargo projects (edition 2024, no `rust-version`, no `[patch]`, no git deps). Every umbral dependency is `path = "../../crates/..."` or `"../../plugins/..."`, so none pins a version and all of them track the workspace. The root `Cargo.toml` excludes `examples/` and CI never builds them, so nothing guards them. No example commits a database file (`*.db*` is gitignored; `examples/shop/.env.sqlite` is committed dev config only). Local dev databases the owner may have must not be touched; the only path for schema change is `makemigrations` then `migrate` (CLAUDE.md).

**No example or website source uses a removed or renamed public API.** The signature-churn candidates resolved to additive or private changes (`transaction`, `umbral_testing::boot`, the auth `token` and sessions `store` re-exports, `run_worker`/`run_beat`, `graphql::loader::fetch_list`). The one real rename, `ReverseError::NonI64Pk` to `PkBindFailed`, is unused by any example. The one struct literal that gained a field (`SecurityConfig` in the website, `main.rs:213`) uses `..Default::default()`. Every `csrf_exempt` prefix in the examples is valid. A heuristic scan found no `DuplicateTableName` collision; unconfirmed until built.

What does need work is schema and prose. Four nullable columns on built-in tables appear in `makemigrations` output for any app that uses the plugin: `auth_token.expires_at` (AuthPlugin), `task_row.{timeout_ms, backoff_base_ms, backoff_max_ms}` and `periodic_task.priority` (TasksPlugin). `umbral_audit` changes only for apps with an `#[umbral(audited)]` model, and no example or website model was audited when this was written (the shop's `Order` is, from `68b382e5` on `feat/admin-api-system`; see its row).

| Example | Plugins | Required change | Migration | Re-check after the admin SPA lands | Optional 0.0.14 showcase | Prose fixes |
|---|---|---|---|---|---|---|
| `derive-demo` | OpenApi, Rest, Playground, Auth, Sessions, Admin, Permissions | none | `auth`: add `auth_token.expires_at` (its `0001_auto.json` lacks it). The app self-migrates on `serve` (`main.rs:268`); run `makemigrations` deliberately, review, commit. | `main.rs:205-228` `AdminModel::new("article")` options, `auth_user` `password_field` | `CursorPagination`, `with_user_identity_cache()` + `CachedDbStore`, `token_ttl` | README stale: `/articles` is HTML now (JSON is `/api/articles`), port, "M3 surface", "compare with hello". **Review item:** `main.rs:171` exposes `auth_user` and `session` over REST with no `ResourceConfig::permission`; REST falls back to ReadOnly (anonymous GET). Fix before showcasing. |
| `hello` | none | none (`connect_sqlite`, `JsonResponse`, `.limit(25).fetch()` unchanged) | none (no `migrations/`) | none | mimalloc, as the scaffold now does | README describes an M0 app (`/`, `/settings`, `umbral::db::connect`); actual `main.rs` is a 4-endpoint benchmark app. Rewrite or retitle. |
| `read-replica` | none (custom `DatabaseRouter`) | none | none | none | 0.0.14 routes `M2M`, `Relation::resolve_pool` and `Search::across` through the router: add a related-model read to prove FK/M2M reads hit the replica | README current. |
| `sentinmail` | Auth, Email (`features = ["auth"]`); library crate, tests only | none (`EmailBackend`, `AuthMailer`, `MailKind`, `EmailError` untouched) | none | none | mention the new `auth.mailer_configured` boot warning | No README of its own; `examples/README.md` bullet exists. Build artefacts already gitignored. |
| `shop` | Auth, Sessions, Admin, Rest, Graphql, OpenApi, Playground, Tasks, Health, Permissions, Storage, Security, Logs (`otel`) + local `content`, `ecommerce` | none | `auth`: `auth_token.expires_at`. `tasks`: `task_row` x3 and `periodic_task.priority`. `ecommerce`, once the `#[choices(label = ...)]` edit on `Currency` is on the branch the human runs `makemigrations` on (Builder ruled A, #17069): exactly 3 `AlterColumn` ops, one per `currency` column (`product`, `order`, `payment`), choices only, because `choice_labels` changed from `Usd`/`Eur`/`Gbp`/`Kes` to the new labels; any other op in the `ecommerce` migration is unexpected and should be read before committing. It renders no SQL on SQLite and swaps the CHECK constraint on Postgres. Read from `migrate.rs` (the `AlterColumn` list and `alter_is_choices_only`) and pinned by Fixer's `5cb27b32` (`migrate_diff_presentation_and_choices.rs`, 3 passed on Alpha's #22): a labels-only change gives exactly one `AlterColumn`, renders no SQL on SQLite and non-empty SQL on Postgres (the exact Postgres SQL is not asserted), and a `widget`-only change gives no operation. The six `widget = "text"` edits add nothing. `app`, once `#[umbral(audited)]` on `Order` (Atlas, `68b382e5` on `feat/admin-api-system`, example-only) is on the branch the human runs on: a NEW `migrations/app/` directory (the shop has none; models that belong to no plugin, including the audit table the framework registers when any model is audited, live in `app`, as in `derive-demo`) holding one `CreateTable umbral_audit` (columns `id`, `table_name`, `row_pk`, `action`, `actor`, `scope`, `source`, `at`, `changes`; its three indexes `(table_name, row_pk)`, `(at)` and `(scope)` ride inside that one op) and nothing for `ecommerce`; an `AddColumn` or `AlterColumn` on `order` would be unexpected. Until it is applied, an `Order` write records no audit row and logs the failure, so seed no fresh database on that commit before the human's run. Read from `audit_meta()` and `app.rs:1346-1358`, not run. `auto_migrate_on_serve()` is on, so the first dev `serve` would autodetect and apply them; prefer explicit `makemigrations` then `migrate`, commit the files. | The largest consumer: `main.rs:122-201` (`site_title`, `register_for`, `dashboard_*`, `builtin_*_widget`), `src/widgets/*` (~28 widget builders over `CardPayload`, `Span`, `Widget`, `WidgetDataFn`, `WidgetKind`, `WidgetPayload`), `templates/500.html:12` links `/admin/` | `with_user_identity_cache()`, `CachedDbStore`, `CursorPagination`, `ResourceConfig::lookup_by(["slug"])` on `Brand`/`Category`, `EnqueueOptions` overrides on `NotifyContactTask`, `periodic_with_priority`, `umbral_logs::admin_widgets()`, `AdminBranding::user_avatar_field`, badge maps for `OrderStatus`/`PaymentStatus` | **Behaviour:** `src/seed/credentials.rs:21` mints a demo token that now expires after 30 days, so the printed curl commands go 401 after a month; use `create_for_with_ttl(.., None)` or `token_ttl(None)`. **TypeScript client:** `web/src/api/{client.ts,models.ts}` and four `web/src/api-*` dirs are `gen-client` outputs and will change (`expires_at`, secret/hidden columns omitted from Create/Update DTOs); regenerate after `makemigrations` with `cargo run -- gen-client --out web/src/api/`. README: `startapp inventory` (removed in 0.0.13) becomes `startplugin`; the route table omits GraphQL, tasks, health, security, logs, storage, realtime; the docs links use `umbral.dev` instead of the hosted site. `Cargo.toml` comment says graphql is "not on crates.io yet" (it has been since 0.0.8). |
| `starknet-explorer` | Tenants + three local plugins; Postgres only | none | none (tenants table unchanged; committed `migrations/*` complete) | none | tenant-scoped audit (`#[umbral(audited(scope = "..."))]`, `with_audit_scope`), `ensure_tenant_database`; note the new RLS-with-tenants boot warning | README current. Tenants now fail closed on an invalid `schema_name` (500 instead of public schema). |
| `umbra-tenants` | Tenants | none | none | none | as above | **Directory name is `umbra-tenants` while the crate and the docs say `umbral-tenants`** (`plugins/tenancy.mdx:342`): `git mv` the directory or fix the link (owner's call). No README, no `.gitignore`. |
| `tracker` | Auth (bearer), Sessions, Admin, Rest, OpenApi, Security, Graphql, Playground, Logs, Storage, Tasks, Health + local `projects` | none (`.owned_by("comment","author")` is subject to the new GraphQL create owner-scope; behaviour check only) | `auth`: `auth_token.expires_at`. **Gap:** `TasksPlugin` is registered and `celebrate_task` exists, but `migrations/` has no `tasks/` directory (only admin, auth, projects, sessions), so the next `makemigrations` creates the tasks tables from scratch. | `main.rs:57-68`, `templates/home.html:23,52,98`, `templates/base.html:33` link `/admin/` | `ResourceConfig::lookup_by(["name"])` on `Label` is the textbook nested natural-key write; `CursorPagination` on `/api/task/`; caches; `EnqueueOptions` overrides | README links all resolve. `Cargo.toml` comment shows `umbral-logs = { version = "0.0.10" ... }`; a comment mentions `startapp`. |

Other example housekeeping:

1. `examples/README.md` lists only `sentinmail/`; seven of the eight are unlisted, and it promises a canonical blog app and porting-validation apps that do not exist. `llms.txt:211` lists four of eight (add tracker, starknet-explorer, umbra-tenants, sentinmail), then copy to `documentation/static/llms.txt`.
2. Committed `Cargo.lock` files in five examples (derive-demo 0.0.6 pins, hello 0.0.11, read-replica, starknet-explorer, umbra-tenants 0.0.1) are long stale. Decide whether to regenerate or delete; not release-blocking.
3. Docs pages that only link to example code (none paste example source verbatim): `plugins/email.mdx:150-182`, `auth/mailer.mdx:161-163` (sentinmail), `plugins/tenancy.mdx:215,341-342` (starknet-explorer, umbra-tenants), `orm/database-router.mdx:87`, `orm/database-routing.mdx:147,163` (read-replica), `rest/permissions.mdx:197`, `templates/rendering-html.mdx:210` (derive-demo), `web/forms.mdx:232-233` (shop; uses GitHub URLs under `dalmas-ogembo/umbral`, every other link uses `dalmasonto/umbral`), `orm/relationships.mdx:467`, `migrations/inspectdb.mdx:147`, `cli/startproject.mdx:80` (shop).
4. Builds are Alpha's. Per the resource policy, never build examples except Alpha, one at a time, deleting each example's `target/` right after. I will not run `makemigrations`; it writes files into live migration histories, and the owner should review each generated migration.

## 4. Website (`umbral_website/`)

The website is a single umbral app (its own `[workspace] members = ["plugins/*"]`) deployed by the manual `deploy-website` workflow: `cargo build --release --locked` in `rust:1-bookworm`, then scp of the binary, the sops-decrypted env and `templates/plugins/migrations/static/` to the box, where a one-shot `migrate` service runs before `web`. It does not embed the docs or `changelog/`: nav Docs links point at the hosted GitHub Pages site (`1c23125e`), `/docs` links to GitHub tree URLs, and `/changelog` is a database table (`ChangelogEntry`). Its README states the rule: it can only use framework APIs that have been **released**, so it moves last, after the crates are on crates.io.

| Where | What is stale or needed | Proposed update or open question |
|---|---|---|
| `Cargo.toml:38,39,44-54,57-62`; the ten local `plugins/*/Cargo.toml` (20 lines) | Every umbral pin is crates.io `"0.0.11"`: three releases behind. | Bump to `0.0.14` after publish, `cargo update`, commit `Cargo.lock` (19 `umbral*` entries; CI builds `--locked`). |
| `plugins/public/src/lib.rs:33` | `UMBRAL_VERSION = "0.0.11"` (hero badge); a unit test fails the build if it differs from the `umbral =` pin. | Bump in the same commit as `Cargo.toml`. |
| `migrations/auth/` (0001-0004) | No `auth_token.expires_at`. The prod `migrate` service applies only committed files, and `main.rs` does not use `auto_migrate_on_serve`. | `makemigrations` on a copy, review, commit `migrations/auth/0005_*.json` **before** deploying. Never wipe. Unconfirmed whether the autodetector emits other diffs from 0.0.12/0.0.13. |
| `README.md:27`, `:7,13` | `umbral = "0.0.6"`; "`umbral startapp --local`" (removed in 0.0.13); app table lists a non-existent `prebuilt_plugins`. | Rewrite without a literal version; `startplugin`; real apps are site_content, features, plugin_directory, reviews, showcase, security_reports, accounts, community, sponsor, public. |
| `startapp` in about 12 places (`site_content/src/seed.rs:100,235`, `public/templates/public/home.html:217,243`, `plugin_directory/templates/.../prebuilt.html:17,38`, `Cargo.toml:75`, `design/*.dc.html` not deployed) | Removed command advertised in the hero terminal. | `startplugin`. |
| `plugins/plugin_directory/src/seed.rs` (22 x `version: "0.0.9"`) | Every official plugin listed at 0.0.9. | Set `0.0.14`. `backfill_plugin_content` re-asserts versions and content, but compose runs `serve` (which does not seed), so after deploy run `docker compose run --rm web seed_plugins`. |
| `plugin_directory/src/seed.rs:464,481,494,2040`, `site_content/src/seed.rs:445` | Tasks page says `cargo run -- worker` (actual `tasks-worker`) and `register_send_welcome();` at startup (handlers are autodiscovered since 0.0.11); described as Experimental/Alpha with a `FOR UPDATE SKIP LOCKED` engine. | Rewrite for the Apalis-backed engine: per-task timeout and backoff, periodic priority, migration note. |
| `plugin_directory/src/seed.rs:73-140, 1641-.., 1478`; `src/widgets/reports.rs:3,27`; `src/main.rs:259` | Admin page and feature tracker describe the old Tailwind admin and a custom page at `/admin/custom-views/reports/`. | Rewrite after the SPA lands; verify the custom-view URL still resolves. |
| `plugins/features/src/seed.rs:65-74, 95,103,105,106` | Admin "Dashboard widgets" InProgress/Beta and "Bulk actions & inlines" Planned; "Nested writable serializers", "WebSockets / SSE", "Email sending" all Planned/Design; "Task queue" Experimental/Alpha. All shipped. | Update. The features seed is insert-only per slug, so prod rows need an admin edit or a new idempotent refresh path (no backfill exists for features; unconfirmed). Add rows for 0.0.14 items: `CursorPagination`, session/user identity caches, `lookup_by` nested writes, audit scope and erasure, RLS admin view, per-task timeout/backoff. |
| `site_content/src/seed.rs:553-610` (`seed_changelog`) | Changelog table seeded with `v0.0.1` and a "toward v0.1" row only; short-circuits if any row exists, so prod has whatever was admin-entered. `models.rs:368` doc says versions look like "0.0.1" but the seed uses "v0.0.1". | Add 0.0.2 to 0.0.14 rows via admin or a new idempotent get-or-create seeder (owner's call). |
| `site_content/src/seed.rs:459-460`, `features.mdx:12` | "Twenty-one plugins" / "21 official plugins"; the workspace has 22 plugin crates (28 crates incl. six support). | 22. |
| `public/templates/public/roadmap.html:702-725,800-865` | Roadmap says "v0.0.1 core loop released", "current milestone v0.1: email, tasks, testing...", "next: realtime, SSE, nested writable serializers". All of that shipped. | Rewrite around the real state; needs product input. |
| `site_content/src/seed.rs:239`, `site_content/src/models.rs:121-124` | A blog snippet `umbral-admin = "0.1"`; a TODO that `auto_uuid` is unsupported (it exists). | Fix during the bump; check whether removing the TODO workaround needs a migration. |
| `src/main.rs:146,157,167,178,189`, `templates/base.html:287,334`, `home.html:225,300` | Realtime notification and nav deep links to `/admin/<table>/`. | Re-check after the SPA flips from `<base>/app/` to `<base>/`. |
| `src/main.rs:218-261`, `src/widgets/*` (~31 widget builders + `AdminView::new("reports",..)`) | Dashboard widgets and custom view; kinds in use across shop and website: Card, Donut, Line, Table, Radial, Heatmap, Progress, Bar, Feed, Kpi. | Verify against the new admin API and renderer; the SPA must render all ten. |
| `src/main.rs:100-104` (OAuth) | New link rules: auto-link by email only when the local account's email is verified; inactive accounts rejected; `allow_auto_create` (default true). | Verify the login/signup flow for existing unverified local accounts. |
| `src/main.rs:139-190` (Realtime) | `tickets()` and `to_identity` are new; existing callbacks unchanged. | Optional: use tickets for browser WS/SSE auth. |
| Performance claims | None in the website source. | Decide whether to add 0.0.14 headline numbers; only sourced numbers (see 5.4). |
| `templates/base.html:399`, root `llms.txt`, `documentation/static/llms.txt` | Footer links the hosted `llms.txt`; the two copies are byte-identical today. | Keep in sync when `llms.txt` changes. |

### 4.1 Root files that carry version or feature claims

| File | Needs |
|---|---|
| `STABILITY.md:3,17` | "Current release: 0.0.13" and "umbral 0.0.13 is unambiguous": two lines, bump at release time. |
| `CHANGELOG.md` | `[Unreleased]` is empty; `[0.0.14-rc]` restates the possibly-wrong notes; no `[0.0.14-rc]` link reference at the bottom; the `[0.0.13]` heading says 2026-10-10 (tag: 2026-09-24) and carries internal tracker IDs. Rename the section to `[0.0.14] - <date>`, add the compare link, fix the 0.0.13 date, strip the IDs. Release-plz does not touch this file. |
| `changelog/README.md` | The `0.0.14-rc` row carries the perf claims (3.32x, ~2x capacity, "Apalis 1.3", "UserIdentityCache"); rename the link to `./0.0.14.md`, drop `-rc`, set the date, re-write the theme from the verified notes. The "Upcoming" paragraph still says 0.0.14 is next. |
| `README.md`, `CONTRIBUTING.md:45`, `crates/README.md:13`, `llms.txt:128` | "`worker`" should be `tasks-worker`/`tasks-beat`; re-word the admin row once the SPA lands (`README.md`, `llms.txt:126`). |
| `llms.txt:17,139,211` | Partial plugin and CLI lists (omit `tasks-beat`, `typegen`, `gen-client`, `transferdata`, `startplugin`/`startcommand`, `plugin add`/`doctor`); example list covers four of eight. |
| `SECURITY.md` | Supply-chain roadmap still says `cargo-audit`/`cargo-deny` are "planned"; `audit.yml` exists. Verify with the CI owner. |
| `CONTRIBUTING.md:114-122` | Release flow does not mention the hand-maintained `changelog/*.md`, root `CHANGELOG.md` and docs pins the release must also touch. |
| `FEATURES.md` | A June 2026 backlog (`umbral-static` is now `umbral-storage`, "HTTP Basic Auth gate", `run_worker_once`). Banner it historical or archive; not blocking. |

## 5. Outline for `changelog/0.0.14.md`

Style target is `changelog/0.0.13.md`: a title and date, one framing paragraph, **Highlights** that lead with outcomes (one clause of symbols each), then Added, Changed, Removed, Fixed, Security. Rules from CLAUDE.md and the role instructions: user-facing, no internal tracker IDs (`gaps`, `features #`, review numbers), no commit hashes, prose on single lines, no private type names. Two sections are new relative to 0.0.13 because this release needs them: **Upgrading from 0.0.13** and **Performance**. Git handling: `git mv changelog/0.0.14-rc.md changelog/0.0.14.md`, then rewrite.

Every bullet below is already verified against code (evidence files); wording is a proposal. Items marked **[opt-in]** must say so in the final text.

### 5.1 Skeleton

```
# 0.0.14 - <theme: "A new admin, a hardened core, nested writes">   (final theme after the admin lands)

_<release date>_

<one paragraph: the new admin, the hardening sweep, the Apalis task engine, natural-key nested writes; a sentence that this release needs a migration>

Versions follow Semantic Versioning; sections follow Keep a Changelog. Per-crate detail lives in each crate's CHANGELOG.md.

## Highlights
## Upgrading from 0.0.13
## Added
## Changed
## Removed
## Fixed
## Security
## Performance
## Known limitations
```

### 5.2 Highlights (6 bullets, outcome first)

1. **A new admin.** `[PLACEHOLDER until the SPA reaches parity]` React + shadcn single-page admin embedded in the `umbral-admin` crate (no Node in production), served from the plugin, driven entirely by a JSON API under `<admin base>/api/` derived from your models and plugins. Fill in: screens shipped, widgets-as-data, field renderers (`markdown`, `json`), the `admin_base` bootstrap, CSP-clean (no inline scripts, no CDN), what happened to the template admin and its settings. Do not carry over the template-admin bullets from the rc (bundled vendor assets, badge tones, ⌘K `str`, avatar branding) unless they exist in the SPA.
2. **A hardening sweep across every crate.** Authorization, injection and exposure fixes in auth, OAuth, admin, REST, GraphQL, storage, realtime, RLS and migrations, plus a dependency refresh. The vulnerabilities are named in Security; the schema steps are in Upgrading.
3. **A durable task engine on Apalis.** `umbral-tasks` now runs workers and the periodic beat on Apalis 1.x over the same `TaskRow`/`PeriodicTask` tables, with per-task timeout and backoff overrides, periodic priority, handler timeouts that really cancel the handler, and transactional beat fires. Needs a migration (four nullable columns).
4. **Nested writes by natural key.** Opt-in `lookup_by` get-or-create deduplicates shared entities across nested and bulk writes on REST (up to 16 levels, 1:1, 1:N, M2M); the same machinery is public as `umbral_rest::nested_*` for custom views and mirrored as atomic nested mutations in GraphQL (`nested`, `nested_one`, `lookup_by`).
5. **Opt-in caches for the hot path.** `CachedDbStore` for sessions and `AuthPlugin::with_user_identity_cache()` take authenticated requests to zero auth queries, keyset `CursorPagination` and a single-query count for REST lists, a GraphQL parsed-query cache. All opt-in, per process, with documented staleness windows (300 s and 60 s).
6. **An audit log for multi-tenant apps.** Scope, source and per-field `skip`/`redact` policy, an erasure helper that scrubs recorded values while keeping the timeline, and indexes. Needs a migration.

### 5.3 Upgrading from 0.0.13 (new)

1. **Run `umbral makemigrations && umbral migrate`, in that order, before deploying the new worker.** No built-in plugin ships migrations; each lands in your app's `migrations/<plugin>/`. Changes: `auth_token.expires_at` (nullable); `task_row.timeout_ms`, `backoff_base_ms`, `backoff_max_ms` and `periodic_task.priority` (nullable); and for apps with an `#[umbral(audited)]` model, `umbral_audit.scope`, `source` and three indexes. The index builds are plain `CREATE INDEX` and block writes on Postgres for the build, so schedule it for a large audit table.
2. **Bearer tokens expire.** New tokens live 30 days; existing rows keep no expiry. `AuthPlugin::token_ttl(None)` restores the old behaviour, `token_lifetime(idle, max_age)` adds an idle timeout, `umbral prune-tokens` deletes expired rows.
3. **Migration files are validated when read.** `migrate` and `makemigrations` now refuse a history with an index or `unique_together` naming a column the table lacks, or an FK to a table created later in the same file. Fix the offending JSON.
4. **`auto_migrate_on_serve()` refuses destructive pending operations in every environment** (and removes the migration files it just auto-wrote). Pre-approve with `"allow_destructive": true` in the migration or `UMBRAL_ALLOW_DESTRUCTIVE_MIGRATIONS`.
5. **Defaults that changed.** GraphQL WebSocket upgrades return 403 when `Origin` and `Host` differ. Signup enforces a username pattern and returns 409 `username_taken`/`email_taken` (`AuthPlugin::username_pattern` to override). `change-password` revokes other sessions and tokens by default (`revoke_other_sessions_on_password_change(false)` to opt out). File and image blobs are deleted automatically on hard delete (`StoragePlugin::without_auto_cleanup()` to opt out). `max_length` is enforced before the database on every backend. `upsert` now emits signals. Writes to `view` models are refused. Transactional read terminals now error on `select_related`/`prefetch_related`/`join_related`/`.only()`. Postgres statement logging is off unless `UMBRAL_DB_LOG_STATEMENTS` is set. A tenant row with an invalid `schema_name` now returns 500 instead of routing to the public schema. A POST to an unknown path without a CSRF token is now 403, not 404. `umbral-testing`'s `TempPool` enforces foreign keys.
6. **Rust source changes.** `ReverseError::NonI64Pk` is now `PkBindFailed`. New variants on `BuildError`, `MigrateError`, `Aggregate`. New public fields on `AuthToken`, `TaskRow`, `PeriodicTask`, `SecurityConfig`, `AdminBranding`, `ModelMeta` (use `..Default::default()` where available). `Manager::save`/`upsert` need `T: HydrateRelated` (derived models have it). `#[derive(Dto)]` rejects `#[serde(flatten)]`. `FK.to::<Target>(..)` turbofish no longer compiles. `umbral-rls` enables an `admin` feature by default that pulls in `umbral-admin` (`default-features = false` to opt out).
7. **Regenerate generated artefacts.** `umbral gen-client` / `typegen` output changes: Create/Update DTOs omit secret, hard-denied and hidden columns.
8. **Nothing was removed.**

### 5.4 Performance (rewrite; only what is sourced)

Decision D1 is resolved (Builder, room message 16274): no December figure, "26.3x" or "13,500-15,000 VUs" appears in the notes. Describe the performance work qualitatively and quote only October numbers from committed reports, labelled with their date and rig. If the human finds the raw December files and a curated report is committed, this section can be extended; until then it is capped at the October record below.

Safe to state now, each backed by a committed report:

1. Recipe: four pinned cores of a thermally throttled laptop shared with a 1 GB Postgres 18 container, 4 GB app, k6 on separate cores, a 20k-user shuffled session pool, 60 s ramp + 5 min hold + 30 s ramp-down, thresholds p95 < 500 ms / p99 < 1 s / < 1% errors, one run per level.
2. Baseline (2026-10-14): 10,000 VUs p95 58.1 ms; 15,000 VUs 3,579 RPS, p95 1.6 s, thresholds failed; safe about 7,500 users.
3. Measured wins on that rig, alternating A/B at 15,000 VUs: mimalloc global allocator +20.5% capacity, one-statement post page +13.8%, `CachedDbStore` +8.3%. Combined: 10,000 VUs p95 2.48 ms; 12,500 p95 104 ms; 15,000 about 4,600 RPS (2026-10-15).
4. Security hot path: the security layer's own time is 15-22% lower (about 4-5 us per request, 0.4% of request time); diagnostic, not capacity.
5. Typed `select_related` prefetch: about 19% faster on the helper micro-benchmark only; end-to-end not measured; `UMBRAL_TYPED_PREFETCH=0` restores the JSON path.
6. Mechanisms to describe without numbers: zero auth queries needs both caches; batched `set_config` applies to two or more session variables; `= ANY($1)` batches relation hydration on Postgres; keyset `CursorPagination` removes the count query.

Not safe: any December silo or ablation figure until a report is committed; "26.3x"; "safe 13,500-15,000"; "3-4 queries"; "benchmark-verified"; "lock-free"; "zero `unsafe`" as a headline (write "no `unsafe` was added by the performance work").

### 5.5 Added (by area, user terms)

- **ORM and database.** Order by related columns through FKs (`order_by(FK.to(col.asc()))`, including multi-hop and nullable). Grouped counts with zero-count groups preserved (`group_count_by`, `group_count_where_by`, `Aggregate::count_where`, `join_model`). `update_values_and_emit` returns the updated rows and emits signals. `Option<Choices>` works with nullable string columns and `#[derive(Form)]`. A Dev warning for an unfiltered, un-limited `fetch()` returning more than 1,000 rows. `UMBRAL_DB_LOG_STATEMENTS` on SQLite and Postgres. `Settings::from_env_with_secrets` for injected secrets. `UMBRAL_TYPED_PREFETCH`.
- **Migrations.** Per-file `allow_destructive` and `UMBRAL_ALLOW_DESTRUCTIVE_MIGRATIONS`; `makemigrations` warns when it writes a destructive operation. `DuplicateTableName` and `model.table.unique` boot errors for colliding table names; `field.multichoice_values` boot error.
- **Audit log.** `scope` (column, `with_audit_scope`, session variable or tenant), `source` (`with_audit_source`; the framework does not set it for you), `#[umbral(audit = "skip" | "redact")]`, `erase_record_values`.
- **REST.** `CursorPagination` (keyset on the primary key), single-query counts, a faster path for plain list requests. `ResourceConfig::{hydrate_page, annotate, custom_filter, lookup_by}`, `RestPlugin::error_renderer`, filters on annotations and reverse-FK `EXISTS`. Public `nested_*` helpers and `ApiError`. 1:1 nested objects.
- **GraphQL.** Atomic nested mutations; structured per-field validation errors in `extensions` on every mutation; parsed-query cache and root-field column projection; NULL-last ordering for connections.
- **OpenAPI / typed client.** Generated Create/Update shapes omit secret and write-denied columns; conditionally visible private columns emit optional fields.
- **Auth, sessions, security.** Opt-in `CachedDbStore` and `with_user_identity_cache()`. Bearer token expiry, `token_lifetime`, `prune-tokens`. Username pattern. Password-change throttle and session revocation. Opt-in `SecurityPlugin::csrf_exempt_bearer` (any request with an `Authorization` header and no session cookie). `OAuthPlugin::allow_auto_create`. A boot warning when no auth mailer is wired outside Dev/Test and scaffolded `auth/email/*` templates.
- **RLS.** A read-only RLS status widget and view for the admin (explicit wiring, superuser only, behind the default `admin` feature).
- **Tasks.** Per-task `timeout`/`backoff` overrides, `periodic_with_priority`, `WorkerOptions::{concurrency, parallelize}`.
- **Realtime.** Single-use tickets (`RealtimePlugin::tickets()`, `?ticket=`; per process), `Sec-WebSocket-Protocol: bearer.<token>` on WebSockets, `to_identity`/`to_identities`, opt-in `redis_channel_prefix`.
- **Storage.** Cascade file and thumbnail cleanup on by default (see Upgrading), `cleanup_variants`, streaming type-limited uploads.
- **Core, CLI, testing.** Per-route timeouts (`route_timeout`, `with_timeout`). Optional zero-allocation `before_request_sync`/`after_response_sync` middleware hooks. `umbral-testing` `boot_app`, `booted`, `booted_router`. `startproject` writes explicit workspace members and a mimalloc global allocator (needs a C toolchain). `tone`/`icon` on `Choices` variants. `umbral::codegen::pascal_case_from_table`.
- **Examples.** `examples/sentinmail` (bring-your-own `EmailBackend` and `AuthMailer`).

### 5.6 Changed, Removed, Fixed, Security, Known limitations

- **Changed.** The Upgrading defaults list belongs here in one-line form (details above); typed `select_related` prefetch decodes through `FromRow`; security headers are set in one pass (same values); `startproject` stops gitignoring `Cargo.lock` and writes `members = []`; `ReverseError::NonI64Pk` renamed; `Dto` accepts `SCREAMING-KEBAB-CASE` and rejects `serde(flatten)`; email now caches its SMTP transport and honours `UMBRAL_EMAIL_BACKEND=console` in Prod. Admin changes belong to the admin section.
- **Removed.** None. Keep the heading with "Nothing was removed in this release."
- **Fixed** (only bugs that existed in 0.0.13; list each once). ORM: Postgres `select_related` dropped related rows with a `timestamptz` column and now logs hydration failures; `fetch_annotated` ignored `select_related`; Postgres `count()` with `ORDER BY`; Postgres `SUM`/`AVG` over integer columns; session variables missing on a new connection's first query; `update_values` wrote `Masked<T>` plaintext and skipped cleaners; unique violations mapped on SQLite duplicate-PK and underscored Postgres tables; `save()`/`upsert()`/`bulk_update()` skipped view guards, validation and audit, and `bulk_update` rewrote `auto_now_add`; M2M values assigned on `save()`/`upsert()` were dropped; soft-delete cascade on self-referential models; `bulk_create` silently dropped values from ragged maps. Migrations: FK ordering, `db_constraint` changes, an index over a missing column built a constant-key unique index on SQLite. REST: object-scope binding on Postgres for UUID, string and FK-to-non-i64 keys (the `bigint = text` error), typed temporal and UUID filters, bulk and nested validation. GraphQL: NULL-aware cursors, row-loader truncation. Realtime: aborted-upgrade cleanup. Auth and sessions: password hashing off the async workers, throttle keys normalised, flash messages kept, failed session saves return 500. Tasks: `task_timeout` cancels the handler, periodic claim and enqueue in one transaction, `umbral-tasks` builds with `default-features = false`. Storage: `.accept(..)` uploads failed or buffered whole bodies. Macros and CLI: dotted `ensure_dependency`, plugin command flag errors, Rust-keyword model names, `inspectdb` struct-name collisions. Dev tools: LiveReload preserves query strings and respects `Content-Encoding`. If Alpha's F1 fix merges: derived models no longer emit `unexpected cfg` warnings on newer toolchains.
- **Security.** Rewrite around distinct, named items: gated media proxy key traversal (arbitrary file read on gated non-FS proxy mounts); OAuth account pre-hijack and deactivated-user sign-in; admin `delete_selected` now requires Delete; admin inline formsets no longer mass-assign; REST nested child UPDATE enforces the child's permission; FileField/ImageField keys validated on REST and admin writes; typed uploads no longer buffer unbounded bodies; WebSocket upgrade registration leak; GraphQL CSRF on SSE, Origin check on WebSocket, owner scope on create, sanitised DB errors; RLS session variables on first query and correct `INSERT` policy DDL; throttled admin login with `Retry-After`; secret/private/masked columns blocked from admin search, filter, sort and ⌘K; tenant schema fail-closed; empty `csrf_exempt` prefix; 404s now carry security headers; playground inline JSON; S3 `exists()`; analytics path scrubbing; supply chain (dependencies refreshed, nine advisories triaged and ignored with written reasons, Actions pinned to SHAs) in one line.
- **Known limitations.** Built-in `CursorPagination` pages by primary key only. Session and user caches are per process; a revoked session or deactivated user can remain valid in other processes for up to 300 s and 60 s. Realtime tickets are per process. With a Redis session store, change-password does not revoke other sessions (until the store implements `destroy_user_except`). RLS policies are not applied to tenant schemas (boot warning). A gated proxy on a path-joining backend still relies on key validation only.

### 5.7 Cross-file consistency (same release PR)

`changelog/0.0.14.md` is the source of truth; derive from it, never the other way round: the root `CHANGELOG.md` `[0.0.14]` highlights (keep short; link here), the `changelog/README.md` table row (theme sentence without perf numbers unless sourced), the website `ChangelogEntry` rows, and the docs. Root `CHANGELOG.md` must also fix its `[0.0.13]` date and strip tracker IDs.

### 5.8 Security advisory: default REST exposure of framework tables (draft entry for the top of Security)

Requested by Builder after gaps8 #31 was confirmed by execution on the current tree (Alpha: anonymous `GET /api/auth_token/` and `GET /api/auth_challenge/` return rows under a default `RestPlugin`). This section records how far back it goes and drafts the notes entry. **Disclosure is Builder's and the human's call; nothing here has been posted outside the repo.**

**How the affected range was established (read-only, from git).** `RestPlugin::allow()` and `DEFAULT_BLOCKED_TABLES` are the same at every release tag: ten entries (`auth_user`, `session`, `umbral_migrations`, `permissions_permission`, `permissions_contenttype`, `permissions_group`, `permissions_usergroup`, `permissions_userpermission`, `task_row`, `admin_audit_log`), served-unless-blocked, from `umbral-v0.0.1` through `umbral-v0.0.13` and the `v0.0.4` hotfix. The default permission is `ReadOnly` (`default_permission: Arc::new(ReadOnly)`, `ReadOnly::check` passes for every read action regardless of identity) at every tag. `AuthToken` is a registered model (`AuthPlugin::models()`) from 0.0.1; `AuthChallenge` from 0.0.3. Neither `key_hash` nor `secret_hash` ever carried `#[umbral(secret)]`, and the hard-denied field list is just `password_hash`. Reproduce a data point with `git show umbral-v0.0.N:plugins/umbral-rest/src/lib.rs | awk '/const DEFAULT_BLOCKED_TABLES/,/\];/'` and `git show umbral-v0.0.N:plugins/umbral-auth/src/lib.rs | grep 'ModelMeta::for_::<Auth'`.

| Table | Plugin | First release containing the model | Notes |
|---|---|---|---|
| `auth_token` | `umbral-auth` | 0.0.1 | user id, label, created, last used (and `expires_at` from 0.0.14), and `key_hash`. The digest is SHA-256 of a 256-bit random key and cannot be used to authenticate. |
| `auth_challenge` | `umbral-auth` | 0.0.3 | `secret_hash` for email-verification codes is SHA-256 of a **6-digit** code (recoverable offline in microseconds); password-reset tokens are 256-bit and are not. |
| `logs_requestlog`, `periodic_task`, `tenant`, `admin_user_pref`, `media_file`, `social_account` | logs, tasks, tenants, admin, storage, oauth | 0.0.1 (as plugin models; `social_account` token columns are `Masked`, so already stripped) | Same mechanism; **not exercised**, to be covered by the fix's guard test. |
| `permissions_objectpermission` | `umbral-permissions` | 0.0.6 | Same mechanism; not exercised. |
| `umbral_audit` | core (registered when any model is `audited`) | 0.0.7 | Field-level change history with old and new values. Same mechanism; **not exercised**, and potentially the most sensitive of the unblocked tables. |

Per-crate tags exist as `umbral-rest-v*` and `umbral-auth-v*` for 0.0.1 to 0.0.13 except 0.0.4 (the hotfix has only the workspace tag `v0.0.4`, so I could not tell from git which crates it published to crates.io; its source at that tag is affected in the same way).

**What an attacker needs.** An app that mounts `RestPlugin` without `include_only`, with the default permission or any permission that allows anonymous reads, and that installed the plugin that owns the table (`AuthPlugin` with the default `AuthUser` for the two auth tables). With `.default_permission(IsAuthenticated)` the same rows are readable by any signed-in user instead.

**What the verify-email path adds.** `verify_email(email, code)` is an unauthenticated JSON/form endpoint (`POST <auth prefix>/verify-email`, mounted by `with_default_routes`); it takes an email address and a code and does not need the victim's session. Its attempt cap does not constrain offline cracking of a leaked digest, so an attacker who can read a pending `email_verify` challenge can mark that user's email verified without access to the mailbox. This is derived from reading the code; it was **not** exercised.

**Draft Security entry (user-facing wording, no tracker IDs or hashes):**

> **The default REST API served framework tables to anonymous callers.** With `RestPlugin` mounted and no `include_only` or `exclude`, every registered model that was not on a short built-in block list was served at `/api/<table>/` to unauthenticated clients, because the default permission allows reads for everyone. The block list covered `auth_user`, `session`, `umbral_migrations`, the `permissions_*` tables, `task_row` and `admin_audit_log` but not the other tables that built-in plugins register. The ones that matter most are `auth_token` (user id, label, created and last-used times, and a SHA-256 digest of each bearer token; the digest cannot be used to sign in) and `auth_challenge` (pending email-verification and password-reset challenges, each with a digest of its secret). A six-digit email-verification code can be recovered from its digest offline, and the verify-email endpoint (`/api/auth/verify-email` by default) accepts an email address and code without a session, so an attacker could mark another user's address as verified. Password-reset tokens are 256-bit random values and cannot be recovered from their digests. The same mechanism applied to `logs_requestlog`, `permissions_objectpermission`, `periodic_task`, `tenant`, `admin_user_pref`, `media_file`, `social_account` and, when a model is audited, `umbral_audit`.
>
> **Affected:** every published release, 0.0.1 through 0.0.13 (`auth_token` from 0.0.1, `auth_challenge` from 0.0.3, `umbral_audit` from 0.0.7), for apps that mount `RestPlugin` with its defaults.
>
> **Fixed in 0.0.14:** framework-internal tables are closed to REST by default (opt in with `.expose(table)`), and the digest columns are marked secret so they are never serialised. Upgrade to 0.0.14 (fill in the final mechanism from the fix when it lands).
>
> **If you cannot upgrade yet:** serve only what you name, which is also the safest default for a public API:
>
> ```rust
> RestPlugin::default().include_only(["article", "comment"])
> ```
>
> or keep the defaults and block the framework tables you do not mean to expose:
>
> ```rust
> RestPlugin::default().exclude([
>     "auth_token", "auth_challenge", "logs_requestlog", "permissions_objectpermission",
>     "periodic_task", "tenant", "admin_user_pref", "media_file", "social_account", "umbral_audit",
> ])
> ```
>
> Treat pending email-verification codes as exposed: delete unused `auth_challenge` rows with `purpose = 'email_verify'` so users request a fresh code. Existing bearer tokens do not need rotating, but their labels, owners and activity times were readable.

Workaround verification: `RestPlugin::include_only` and `RestPlugin::exclude` exist with the same signatures (`IntoIterator<Item = impl Into<String>>`) at `umbral-v0.0.1`, `0.0.3`, `0.0.9` and `0.0.13`, and `allow()` applies `include_only` first, then `expose`, then the built-in block list, then `exclude`, so both forms close the tables on every affected release. Not executed against old tags: an integration test per affected release would need Alpha and a checkout of each tag. The `exclude` list above should be re-checked against whatever the guard test finds (it is the authoritative inventory).

## 6. Phases and ordering

Nothing below starts until Builder says go, after the admin SPA lands and Alpha's sweep is green (role instructions). Builder merges; nobody commits to main; Alpha owns every cargo build, one at a time. What I can do without any build: documentation, prose, changelog, README and website seed text. What needs Alpha: anything that compiles (`makemigrations` output for examples, `gen-client` regeneration, `cargo test -p umbral-cli --test version_pins`, the website `public::version_tests`).

| Phase | Work | Needs | Output |
|---|---|---|---|
| P0 (now) | This audit. | nothing | this plan and its evidence files |
| P1 | Docs fixes that do not depend on the admin: the wrong-table pages, storage cascade rewrite, `NonI64Pk`, `<Tab label>`, `Callout type`, sidebar renumbering, stale pins, `startproject` page, the five new pages and the extends in 2.1-2.2. One commit per logical change (CLAUDE.md), each page with the purpose/example/spec-link shape. | the code at HEAD (read-only) | a docs-only branch Builder can merge early |
| P2 | Admin-dependent docs: `plugins/admin.mdx`, `admin/*.mdx`, `plugins/rls.mdx` URLs, screenshots if any. | SPA at parity and flipped to `<admin_base>/`; the final endpoint table | |
| P3 | Examples: `makemigrations` then `migrate` per example (shop, tracker, derive-demo), tracker's missing tasks migration, regenerate shop's TypeScript client, README rewrites, `examples/README.md`, `umbra-tenants` rename decision, shop demo token TTL, derive-demo REST permission. | Alpha builds, one example at a time, deleting each `target/` right after | |
| P4 | `changelog/0.0.14.md` from section 5, plus root `CHANGELOG.md`, `changelog/README.md`, `STABILITY.md`, `llms.txt` (both copies), root README. | decisions D1 and D5; the admin section filled | |
| P5 | Website, only after 0.0.14 is on crates.io: pins, `UMBRAL_VERSION`, `migrations/auth/0005`, seeds and templates, `seed_plugins` on the box. | publish; Alpha build and `cargo test --workspace` on the website | |

### 6.1 Release-PR checklist (what release-plz does not do)

release-plz bumps `[workspace.package].version` and the 52 sibling pins in 28 manifests, regenerates the 19 per-crate changelogs and tags `umbral-vX.Y.Z`. It does **not** touch: root `CHANGELOG.md`, `changelog/<ver>.md`, `changelog/README.md`, `STABILITY.md`, docs `.mdx`, examples, the website, `llms.txt`. In the same release PR:

1. Bump the 13 pinned manifests in `examples/basic.mdx`, `examples/rest-api-service.mdx`, `examples/batteries-included.mdx` (or the version-pin test goes red), the inline-table pins the test does not catch (2.3), and the sample outputs that print a version (`cli/management-commands.mdx:29`, `cli/plugin-add.mdx:16`).
2. `git mv changelog/0.0.14-rc.md changelog/0.0.14.md` and rewrite it; update `changelog/README.md` (row, date, theme, "Upcoming").
3. Root `CHANGELOG.md`: rename the section, add the compare links, fix the `[0.0.13]` date to 2026-09-24, strip tracker IDs.
4. `STABILITY.md:3,17`; `llms.txt` and `documentation/static/llms.txt` (keep identical).
5. `documentation/docs/v0.0.1/_version_.json` label and banner; landing `softwareVersion` and hero chip.
6. Verify (Alpha): `cargo test -p umbral-cli --test version_pins`; each example builds; website `cargo test --workspace`.
7. Publish with `release-plz release` (known from earlier releases: the dry run always false-fails, so do not gate on it).
8. Website (P5).

## 7. Open questions and follow-ups

| # | Item | Owner |
|---|---|---|
| Q1 | D1 (resolved): December numbers dropped. Open sub-question: Builder is asking the human whether raw December files exist elsewhere; if they do, they come to me to commit as a curated report. | Builder / human |
| Q2 | D2: keep the rolling docs folder (recommended) or cut `v0.0.14`. | Builder / human |
| Q3 | D3: admin docs wait for the `/admin/` flip; confirm. The new admin API contract is posted in the room (error envelope, `bootstrap`, `nav`, planned JSON login with no remember-me, no forgot-password and no OAuth buttons in 0.0.14 per Designer); I will document what ships, not what is drafted. | Builder |
| Q4 | D4: file the defects in 0.2 as gap entries (I will not touch the trackers while read-only); includes whether `auth_token`, `periodic_task` and `umbral_audit` should be on the REST default block list (code or docs?). | Builder |
| Q5 | The shop and website dashboards use ten widget kinds (Card, Donut, Line, Table, Radial, Heatmap, Progress, Bar, Feed, Kpi); the SPA must render all ten for P3 and P5 to hold. | Antigravity / Designer |
| Q6 | `examples/umbra-tenants` directory vs `umbral-tenants` everywhere else. | Builder |
| Q7 | Do we want a `yarn build` docs job in CI? | Builder |
| Q8 | Should I write a repo skill for this audit method (tag naming, patch-id duplicate detection, claim-to-commit tracing)? CLAUDE.md asks for skills when something non-obvious is learned; I propose one small file, as its own commit. | Builder |

## 8. Admin flip: docs inventory

Source: Codex's flip inventory (room #17141, read from `main` `bed69f59`, not compiled) and Builder's rulings on it (#17145). The docs branch merges together with the flip (Builder #16935), so every page below is written for the flipped state: the SPA at `{base}/`, no template admin. Nothing here is written yet; each page waits for the item it depends on to be verified on `main` or the flip branch, and quotes labels, paths and shapes from the merged code and its contract fixtures only. The landing screen is called Dashboard.

Rulings the docs and notes must carry (Builder #17145):

| Ruling | What the docs say | Where |
|---|---|---|
| Old admin deleted; SPA at `{base}/` with its own `/login`; the SPA's client routes are `models`, `system`, `views`, `login`, `csp-probe` and `assets/` | Removal and the new URL | Upgrading, Removed, `admin/spa.mdx`, `plugins/admin.mdx` |
| E1: `noedit` no longer blocks insert (the admin could not create an `auth_user`) | Fixed | Fixed (gaps8 #87) |
| E2: file and image columns edit through multipart on `POST`/`PATCH` (same field names, a remove flag, `max_size` and `accept` enforced); a staff-gated `POST /api/uploads` exists for editor images but has no SPA consumer in 0.0.14 | Wire contract from Codex's fixtures; do not describe an editor upload in the SPA | `admin/data-api.mdx`, `plugins/admin.mdx` |
| E3: `GET /api/views/{path}` serves a custom view; the dashboard catalog stops listing view widgets once it is green; views are not reorderable and have no options menu | Custom views page rewritten | `admin/custom-views.mdx`, Fixed (reorder line already staged) |
| E4: enveloped `PATCH /api/prefs`; the SPA writes theme and sidebar through it later, not a flip gate | Only what the merged code does | `admin/data-api.mdx`, `plugins/admin.mdx` |
| E5: 308 redirects from `{base}/{table}/...`, `{base}/{table}/{id}` and `{base}/custom-views/{path}/` to the new shapes, only for a registered model, never over the SPA's own segments | Old links keep working | Upgrading |
| Saved table columns (Designer #17153, ruled in for 0.0.14 by Builder #17154): `PATCH /api/prefs` carries `columns: { [table]: string[] }`, reads the existing per-table `AdminUserPref` data unchanged, and rejects a name that is not a listable column of the model with 422; the SPA takes the server value first and uses `localStorage` only until the first answer | Saved column choices carry over and follow the person between browsers. Word it from the merged code and fixture | Upgrading (nothing to do), `admin/data-api.mdx` |
| E6: `dashboard_models_hidden/only/all`, `dashboard_models_title/subtitle` and `restore_last_path` become `#[deprecated]` no-ops, each naming its replacement; **inline cell edit is deferred past 0.0.14 (editing works in the sheet)** | Deprecations and the loss | Upgrading, **Changed (Builder asked me to record the cell-edit loss there)** |

Page by page (line numbers are on `docs/rollout-0.0.14` at `d58f43d7`):

| Page | What describes the template admin | Fate | Waits for |
|---|---|---|---|
| `plugins/admin.mdx` (724 lines) | "The admin shell (phase 1)" `:68`, "Login flow (HTML form, not Basic Auth)" `:84`, "Form widgets" `:128`, "Phase 2: changelist + sheet" `:304-400` (DataTable, HTMX endpoints `:332`, Sheet `:347`, field editor catalog `:362`, Markdown image upload `:382`, confirm dialog, extending the DataTable), "Phase 3" `:400-504` (action descriptors, action endpoints `:454`, async FK picker `:460`, M2M chip picker, sheet stacking, "Inline cell edit" `:482`, toasts), "Phase 4" `:504-698` (server-side preferences `:515`, widgets `:581`, file previews `:643`, command palette `:677`), "Deferred admin features" `:698`, "What is NOT in v1" `:710` | Rewrite around the SPA and the Data API; keep the registration surface (`AdminModel`, `list_display`, `actions`, `readonly_fields`, audit); remove the htmx/template sections; record the cell-edit deferral | Codex's flip commits, E2 contract, E4 |
| `admin/widgets.mdx` (540) | `view_all_url: "/admin/auth_user/"` `:373`, feed rendered "through the admin's `naturaltime` filter" `:377`, "HTMX `hx-get`" flow `:447-448`, drag reorder `:514`, `dashboard_models_*` examples `:424-439` | Fix the URL shape, the render flow (tiles are JSON now), mark the builder methods deprecated, describe sections (`section {index, title, subtitle}`) and the saved-layout rule (a widget stays in its section, 422 otherwise) | Codex's sections batch, E6 |
| `admin/widgets.mdx`, Added, and a docs example (new, TaskFlow #1716, Nova, branch `feat/admin-default-widgets`, gap block 106-108; contract from Builder #17398 and the task) | Default dashboard widgets so a new admin is not empty: `umbral_admin::defaults::*` has one constructor per widget; each is registered only when its source exists (no user model, no signups widget); `AdminPlugin::default()` shows them in their own section unless `.default_widgets([...])` lists the ones to keep or `.no_default_widgets()` turns them off. Designer draws the "At a glance" section. The SPA already draws the optional payload fields that section needs (on main; the server side comes with Nova's merge): a card's `href` (its title becomes the link) and `state` (`unreadable` or `uncountable`: a dash and a caption instead of the figure), `view_all_label` and a footer link on bar and radial, a line `area`, a bar `horizontal`, a radial `status` line with a mark, and "No user" for a feed item with an empty actor | New section on the widgets page, with the payload fields listed from the merged server code and an Added bullet, both from the merged code; the shop registers its own ten widgets, so say how the two interact | Nova's merge |
| File and image fields take a link (new, TaskFlow #1719; the human chose option B, store the link as is and never download it, Builder #17635 and the human's #17637; Codex server half, Antigravity UI half, Designer's File links v2) | A field holds an upload or an `https://` link (no userinfo, no `javascript:`, `data:` or `http:`); `FileField::url()` returns it unchanged; the admin shows a link chip, never an inline image or player; no thumbnail, no size or type check, the link can break; a per-field opt-out and an app-wide off switch, names and default from the merged code; no outbound request and no HTTP client dependency; what counts as a link versus a key (Builder #17818, approved as Codex described): a scheme plus `//`, or one of the dangerous pseudo-schemes, is judged as a link, and a bare `token:` stays a key, which closes the gap where `https://evil.example/x` passed as a relative key; check the exact rule in the merged code. Rulings since (Builder #17850, Codex #17851, Designer's File links v5): a link counts as a value for a required field (`require_files` accepts it); the read is `{ kind: "link", url, host }` with no size, type or thumbnail; the sheet row shows the whole link and the list cell only the host; a long link is cut in the middle (the start and the last 20 characters, the full link in `title`); the link opens in `_blank` with `rel="noopener noreferrer"` and is never a `src`; the field errors are Designer's sentences ("This is not a link.", "The link must start with https://", "The link must not contain a user name or password.", "This field does not take a link."); when links are turned off after one was stored, the stored link is still read and can be removed, and a new or changed link is refused (422) while a clear goes through | A section on the file field in `admin/data-api.mdx` and `plugins/storage.mdx`, a short page for the link input, an Added bullet; no fetch-guard text. The page keeps "the price of B" (Builder #17850): types and size limits apply to uploads only, and a link can die without anyone noticing | Codex's merge |
| Admin API rulings after Designer's integ6 pass (Builder #17808; Codex builds them after the plural commit and before #1719, one commit per item) | U1: a text column is one line by default, and a textarea only when the model declares it long (the existing `widget` or long-text option) or its column name is on a short documented list (`description`, `body`, `content`, `notes`, `message`, `bio`, `summary`). F1: `fields[].label` is sentence case, built like the model titles, with the acronyms `SKU`, `ID`, `URL`, `UUID`, `API`, `IP` kept ("Compare at price", "External ID"); a choice's fallback label follows the same rule ("Pending review") and an explicit `choice_labels` entry is never touched (Builder #17818). U1 also changes the template admin's inputs until the flip deletes it, and an explicit `widget` hint always wins. The server's preference defaults become `theme: "system"` and `density: "compact"`. H1: the `last_login` help text becomes "Empty until the first login.", and any other help text that says `NULL` follows. P2 (Atlas): a plugin states its own title through the `Plugin` trait, with a default derived from its key | `orm/column-types.mdx` and `admin/data-api.mdx` (the textarea rule and its name list, the label rule, the preference defaults), a Changed bullet for the one-line default and the new defaults, `plugins/*.mdx` and `plugin-authoring` pages if the `Plugin` title method is public surface (check the facade). Write all of it from the merged code; the exact name list and defaults are to be read there | Codex's commits, Atlas's P2 |
| `admin/spa.mdx`, "Audit log" section (the human's request, Builder #17840; Designer redraws the page, Antigravity builds it) | An audit entry opens in the same wide right sheet the records use, not the narrow panel beside the list: header with the action, the model and a link to the record, who did it and when; a Field and Value table for a create or a delete (the field's label, the column name in `title`); Esc and Close return focus to the row; the list keeps its full width | Rewrite the section from the merged build, including the line that says what the entry panel shows; send the SHA when it lands. Also `admin/audit-api.mdx`: each change row in `GET /api/audit/{id}` carries a `label` next to the column name, from the same function as the F1 field labels, and falls back to the column name when the column no longer exists on the model (Builder #17843, Codex, one commit after F1, fixture regenerated) | Antigravity's commit, Codex's label commit |
| File and image descriptors in the admin use the same-origin media proxy URL (Builder #17855, gaps8 #112, owner Codex, lands after H1 and the audit label and before #1719) | The admin never hands the browser a storage backend's absolute URL (a CDN or S3 origin breaks under the strict CSP and skips the access gate): the descriptor's `url` and thumbnail point at the media proxy whatever the backend, and `img-src` is not widened. CAUTION: Codex (#17873) found that the non-FS proxy is mounted only when a gate is configured (`media_access` or `media_signed_urls`) and that `S3Storage::url` is always absolute, so the design may change from Builder's #17855; write nothing about it until the merged code shows what the descriptor returns. Designer's tile rule: a picture that fails to load shows the image mark and the row keeps its name, facts and actions, in the file row and the 24px list thumbnail | `admin/data-api.mdx` (the file descriptor's `url` and thumbnail), `plugins/storage.mdx` if it says what `Storage::url` feeds, `admin/spa.mdx` (the tile fallback), a Fixed or Changed bullet; check what the merged code returns for a CDN-style backend before writing it | Codex's #112 commit, Antigravity's tile |
| `admin/custom-views.mdx` (73) | The whole page: `custom-views/` namespace, admin chrome, `GET /admin/custom-views/reports/sales/` `:54` | Rewrite to `views/{path}` and the JSON shape; permission behaviour kept (403 envelope, hidden from the sidebar) | Atlas's views API verified (Alpha #9) |
| `admin/data-api.mdx`, `system-api.mdx`, `schema-api.mdx`, `audit-api.mdx`, `spa.mdx` | Written by the admin agents, arrived on `main`; not yet reviewed by me against the code; `spa.mdx` says `/admin/app/` in its description and `:23` | Review for tone, internal ids, the flipped path, and a verbatim check of every example against a fixture or test; add multipart, `PATCH /api/prefs`, search, views | The flip |
| `admin/inlines.mdx`, `admin/version-label.mdx` | `inlines.mdx`: check what the API keeps (`create_parent_and_inlines_pub` stays); `version-label.mdx:28` says "the admin's own templates" | Reword | The flip |
| `plugins/rls.mdx` `:227` | Links `/admin/custom-views/security/rls/` | New view URL | Atlas's views API and the `umbral-rls` re-point |
| `plugins/logs.mdx` `:53` | The logger skips `/admin/static` | Check whether the prefix still exists once `Plugin::static_files()` goes | Codex step 3 |
| `templates/rendering-html.mdx` `:84`, `:212` | `Redirect::to("/admin/post/?...")` example; "when the admin plugin lands" | New URL shape; drop the stale sentence | E5 |
| `cli/startproject.mdx` `:199` | "a fresh `/admin/`" and `overview_section()` | Check the name the new admin uses | Merged code |
| `examples/batteries-included.mdx` `:274-382` | `/admin/` links | Probably fine; check | The flip |
| `plugins/umbral-admin/README.md` (87 lines), `DESIGN.md` (19) | Three mentions each of templates, htmx, tailwind or `/admin/app` | Mine (Codex #17141); `CHANGELOG.md` there is generated, leave it | The flip |
| Examples and website | `examples/shop/src/main.rs:150` calls the deprecated `dashboard_models_*`; `examples/shop/src/widgets/content.rs:15` links the old shape; `umbral_website/src/main.rs:146-189` has five `/admin/<app>/<model>/` links, a two-segment shape that Fixer says never resolved even before the flip (#17222), so the 308 redirects will not rescue them: re-point them at `{base}/models/<table>` when the website moves after publish | Re-point links; replace deprecated calls | E5/E6, publish |
| Changelog | Highlights 1, Upgrading (template admin removed, saved dashboard layouts carry over, redirects, deprecations, files, strict CSP), Added, Changed (cell edit deferred), Removed (template admin, htmx and Tailwind pipeline), Fixed (reorder line staged, gaps8 #87) | Written from merged code after the flip | The flip |

Open in the room, not decided by me: whether the dashboard catalog's `section` and the views API shapes change again after Alpha's runs; CSP at zero violations is a gate on the flip (Builder #17118).

## 9. sqlx 0.9 upgrade: docs inventory

Source: Builder #17251 (the human ruled the sqlx 0.9.1 upgrade ships before 0.0.14; TaskFlow #1702, critical, blocks the release; Fixer leads on `chore/sqlx-0.9`; Atlas sweeps tests, examples and website), and Atlas's cost report #17240 (counts are regex over the source, nothing compiled). Decisions already made: MSRV becomes 1.94; PostGIS stays through our own sqlx 0.9 `Type`/`Encode`/`Decode` for the geometry type on top of geozero's EWKB codec; `AssertSqlSafe` only where our own builder generates the SQL. Nothing below is written; every fact is quoted from the merged code, and the order of commits is sea-query 1.0 and `sea-query-sqlx`, then sqlx 0.9, then the PostGIS bridge, then the facade re-export and the MSRV.

| Where | What changes | Waits for |
|---|---|---|
| `changelog/0.0.14.md`, Upgrading | New item: an app's own `sqlx` dependency must move to 0.9 (the facade re-exports `umbral::sqlx`, and `#[derive(sqlx::FromRow)]` needs a direct dependency); the minimum Rust version is 1.94 (the workspace declares 1.85 today); user code that passes a non-literal string to `sqlx::query*` needs a literal or `AssertSqlSafe`; the PostGIS feature's wire type changes. Also check what the facade re-exports of sea-query, and say so if any public type changes | Fixer's merged diff of the facade and the manifests |
| `changelog/0.0.14.md`, staged Known limitations comment (the sqlx idle counter) | Builder: keep it until #1702 lands, then replace it with a Fixed line. It is no longer a limitation of this release | #1702 on main |
| `changelog/0.0.14.md`, Highlights and Changed | One clause if the upgrade is user-visible beyond the dependency bump | The merged diff |
| `cli/startproject.mdx:132`, `examples/rest-api-service.mdx:41`, `examples/batteries-included.mdx:44`, `examples/basic.mdx:33` | `sqlx = { version = "0.8", ... }` examples; bump to 0.9 and check the feature names against the merged scaffold output | The scaffold commit (`scaffold.rs:559` pins 0.8 and is Fixer's) |
| `STABILITY.md:28` | MSRV is "Rust 1.85"; becomes 1.94 | The release PR (root file) |
| `plugins/auth.mdx:403`, `testing/setup.mdx:64` | Pass string literals to `sqlx::query*`, valid under the new `&'static str` rule | Nothing expected |
| `about.mdx`, `plugins/rest.mdx`, `orm/models.mdx`, `orm/column-types.mdx`, `orm/relationships.mdx` | Mention sea-query | Re-read only if they name a type or a version that moves |
| `orm/connection-pooling.mdx:21`, `getting-started/settings-and-env.mdx:27-28,49` | "0 disables" the pool timeouts; correct once gaps8 #103 is on main | #103 |
| 24 standalone manifests (`sqlx = "0.8"`, now counting `two_proc_worker`), including the 11 `umbral_website` manifests and `harness/` | Fixer's commit B bumps all of them and the 16 query sites (Fixer #17763), so I do NOT edit `umbral_website/**/Cargo.toml` or `harness/` on the docs branch: two branches would change the same lines. I take them from the sqlx merge. README and `Cargo.toml` comments that name a version are mine to check afterwards | Fixer's commit B (`wip/fixer-sqlx09-commitB`) |

## Appendix: evidence files

Kept in `planning/rollout-0.0.14-docs-plan-evidence/`, copied verbatim from the verification passes (they use the internal tracker numbers and short hashes freely; none of that may reach the public notes):

| File | Covers |
|---|---|
| `v1-perf.md` | Highlights bullet 1 and the whole Performance section: claim table, like-for-like analysis, what can safely be said. |
| `v2a-added-changed.md` | Highlights 2-7, Added, Changed. |
| `v2b-fixed-security.md` | Fixed and Security, security-relevant fixes not mentioned, behaviour changes hidden in Fixed wording, duplicate commits. |
| `v3-breaking-and-misses.md` | Breaking changes, upgrade actions, behaviour changes, new surface not in the notes, items to drop. |
| `d-docs-impact.md` | Feature-to-page map, stale-reference sweep, admin pages, Specra versioning, tooling. |
| `e-examples-website.md` | Per-example and website impact, root files, version-bump checklist. |
| `e_api_diff.txt` | The raw public-API diff used for the examples scan. |
