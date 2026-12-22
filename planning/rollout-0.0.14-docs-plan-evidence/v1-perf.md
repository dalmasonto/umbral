# v1-perf: audit of Highlights bullet 1 + "Performance" section of changelog/0.0.14-rc.md

Repo: /home/dalmas/E/projects/umbra-wt/docs @ 37fffbe9, range `umbral-v0.0.13..HEAD`. Read-only. Paths below are relative to that worktree.
Tag date: `umbral-v0.0.13` = 2026-09-24 (the harness, all Oct benches and all Dec perf code are after it). Aside, out of slice: root `CHANGELOG.md:30` heads 0.0.13 as "2026-10-10", but the tag is 2026-09-24.

## Headline problems (details below)

1. **Zero committed evidence for every new number.** 3,457 / 4,319 / 5,091 RPS, 2.21 / 3.96 / 238.5 / 562.8 ms, and every ablation figure (44,945; 9,359->31,106; 6,578->16,102; 5,968->11,298; 56,522) appear nowhere except the changelog files themselves. `harness/bench/results/reports/` ends 2026-10-21; result JSONs are gitignored (`harness/.gitignore:14`) and none exist on disk (worktree or main checkout). The repo's own rule is one curated report per measured result; there is none for Dec.
2. **The silo "before" figures are Oct-14/15 numbers, and most of the win predates the Dec perf work.** The 58.1 ms (10k) and 3,579 RPS (15k) come from the pre-wins baseline. The Oct-15 report (`2026-10-15-post-wins-ramp-and-safe-capacity.md:10`) already measured 10,000 VUs at p95 2.48 ms / 3,454.7 RPS. The new 2.21 ms is -11% vs that; ~23 of the "26.3x" was banked by mimalloc (+20.5%), the post-page statement cut (+13.8%), and the session cache (+8.3%) before any Dec commit.
3. **The 12,500-VU "before" (104.3 ms) is a different era from the 10,000-VU "before" (58.1 ms).** 104.3 ms is the POST-wins knee (same report, line 11); pre-wins 12.5k was never run. Both rows print "26.3x" as if the same comparison.
4. **The silo app cannot exercise most of the bullet-1 list.** `harness/backend/src/bin/bench-prod.rs:114-118` mounts only Sessions(`CachedDbStore`) + Security + Auth(default) + Health. No RestPlugin, GraphqlPlugin, RlsPlugin, `with_db_session_var`, or `with_user_identity_cache()`. So `CompiledResource`, `COUNT OVER`, `CursorPagination`, zero-DOM JSON, GraphQL cache/projection, unnest `set_config`, and "0 DB auth queries" are not in the silo numbers.
5. **Ablation "before" is not 0.0.13.** `harness/ablation/README.md:39`: R0 "already includes" request_memo, CompiledResource+COUNT OVER, zero-DOM JSON, single-pass cookie, QueryParseCache. R0->R6 toggles only allocator (mimalloc), CachedDbStore, UserIdentityCache, and Page->Cursor pagination. The `/graphql` 1.89x cannot come from the AST cache (on in both arms, no switch); 56,522 "hits" = 5.003 s x 11,298 RPS = just the request count.
6. **"Safe ~13,500-15,000 VUs" is unmeasured and contradicts the harness definition.** No 13,500 point exists. The harness defines safe as "single-digit-millisecond tails" (`2026-10-15-post-wins...md:21`); at 15,000 the new p95 is 238.5 ms, p99 562.8 ms. Measured single-digit-ms evidence stops at 12,500. The harness's own intermediate figure (10-11k, post-wins) is skipped.
7. **"lock-free" is false twice.** `UMBRAL_GUC_NAMES` is a `std::sync::RwLock` (`crates/umbral-core/src/db.rs:538`); `request_memo` is a task-local `Mutex<MemoState>` (`crates/umbral-core/src/auth_contract.rs:409,427`).
8. **Several named items are opt-in plumbing, not measured or not used.** `before/after_*_sync` has zero non-test implementors (default falls through to async). `begin_pg_with_session_vars`/`apply_session_vars_local` have zero callers outside db.rs. unnest only fires for >=2 GUCs (1 GUC = plain `set_config`), and `before_acquire` still pays it per pool checkout.
9. **"zero `unsafe`" is not a repo property.** One non-test `unsafe` block exists in crates/ (`crates/umbral-core/src/app.rs:142`, pre-existing), plus one new in harness (below); no `forbid(unsafe_code)` anywhere. True claim: "no `unsafe` added by the performance work".

## Claim table

Verdicts: SOURCED / UNSOURCED / CONTRADICTED / OVERSTATED. Rows grouped by section.

### A. Silo (harness/bench) numbers

| claim | verdict | evidence | suggested wording |
|---|---|---|---|
| Rig: 4 cores cpuset 0,2,4,6; 4 GB app (no swap) | SOURCED | `harness/bench/run.sh:152-154`, `bench/README.md` "What was measured" | keep; add "four P-cores of a thermally throttled laptop (i7-13700H, `run.sh:8`)" |
| PG sibling `postgres:18`, 1 GB, same cpuset, stock settings | SOURCED | `reports/2026-10-14-baseline-postgres.md:126,154` | add "stock Postgres settings" |
| 20k users / 200k posts / 20k shuffled pool | SOURCED (as seed-time scale) | `bench/README.md` dataset row; `2026-10-14-ramp-postgres-20k-pool.md:9` | say "seeded at"; tables grow across runs (606k posts / 3.13M likes by Oct 15, `cycle-e...md:29`); Dec table sizes unrecorded |
| k6 v2.3.0 on cores 8-11 | SOURCED | `bench/README.md` ("k6 v2.3.0, `taskset -c 8,9,10,11`") | keep |
| "5-minute scored holds" | OVERSTATED | `harness/bench/k6/hold.js:3-6`: 60 s ramp + 5 m hold + 30 s ramp-down, "run-level numbers span all three stages, not just the hold" | "5-minute holds (60 s ramp up, 30 s ramp down; percentiles span the whole ~6.5-minute run)" |
| "PASS" | UNDEFINED | thresholds only in `harness/bench/k6/lib.js:196-198`: p95<500 ms, p99<1000 ms, errors<1% | define: "PASS = k6 thresholds p95<500 ms, p99<1 s, <1% failed". 238.5 ms passes this; it is not a "safe" tail |
| "3-4 DB queries/request" | UNSOURCED / stale | pre-wins 4.7 (`2026-10-14-db-bucket-attribution.md:30`); post-page cut -> ~3.7 and session cache -1 -> ~2.7 (derived from `cycle-e...md:13,21`, `cycle-f`) | drop, or say "roughly 3 after the session cache (derived, not recorded)" |
| 10k: 58.1 ms baseline | SOURCED (as baseline) | `2026-10-14-saturation-postgres.md:18` (p95 58.1, p99 93.5; one run; pre-wins binary `8222bfa8`) | "58.1 ms p95 in the 2026-10-14 pre-optimisation baseline (single run)" |
| 10k: 3,457 RPS, p50 0.71, p95 2.21, 0 errors | UNSOURCED | no file; nearest: Oct-15 post-wins 3,454.7 / 0.79 / 2.48 (`post-wins...md:10`) | RPS is demand-pinned (offered ~3,464 = 0.3464 x VUs, `saturation...md:15`) and equals baseline 3,437.8 within 0.6%; do not list RPS as a gain at this level |
| 10k "26.3x lower tail" | OVERSTATED | arithmetic OK (58.1/2.21=26.3); but Oct-15 already had 2.48 ms = 23.4x | "p95 2.2 ms at 10,000 VUs vs 58 ms before the Oct optimisations (2.5 ms after them, before the Dec work)" |
| 12.5k: 104.3 ms "prior knee" | CONTRADICTED as a baseline | `post-wins...md:11`: 104.3 ms is the POST-wins knee; pre-wins 12.5k "not run" | label "the 2026-10-15 post-optimisation knee"; never share a "26.3x" with the 10k row |
| 12.5k: 4,319 RPS, p50 0.86, p95 3.96 | UNSOURCED | no file; Oct-15: 4,285.8 / 1.02 / 104.3 | 4,319 is 99.7% of offered (~4,330); demand-bound |
| two equal "26.3x" | CHECK RAW | 58.1/2.21=26.29, 104.3/3.96=26.34, independent runs agree to 3 s.f. | coincidence is possible; verify against raw JSON before printing |
| 15k: 5,091 RPS, p50 2.19, p95 238.5, p99 562.8 | UNSOURCED | no file; Oct-15 ~4,600 RPS, p95 ~1.0 s (`post-wins...md:12`; `cycle-f...md:25-28`) | add p99 for 10k/12.5k too (baseline p99 at 10k was 93.5 ms); 5,091 = 98% of offered (5,196), so not saturated; "ceiling" is only a lower bound |
| "previously saturated at 3,579 RPS baseline" | SOURCED but skips a step | 3,579.1 RPS, p95 1,628.6 ms, `threshold_failed` (`saturation...md:19`); Oct-15 was already ~4,600 | "+42% vs the pre-optimisation baseline; +~11% vs the Oct-15 post-wins ~4,600" |
| "+42% over baseline" | OVERSTATED (attribution) | 5091/3579=1.42; Oct wins alone measured 3,580 -> ~4,600 (+28%) | as above |
| Safe users "~7,500" before | SOURCED | `2026-10-14-ramp-postgres-20k-pool.md` (no saturation to 7,500), `saturation...md` (knee 7,500-10,000), `post-wins...md:22` "pre-wins comparable point ~7,500" | keep |
| Safe users "~13,500-15,000" after | UNSOURCED + CONTRADICTED by harness definition | no 13,500 run; harness "safe = single-digit-ms tails" (`post-wins...md:21`); measured only to 12,500 (3.96 ms); 15k p95 238.5 ms = queueing onset | "at least 12,500 concurrent VUs at single-digit-ms p95 (single run); 15,000 still met the p95<500 ms threshold but with a 238 ms p95" |
| "Raw ceiling >= 5,091 RPS" | OK as a bound | 98% delivered/offered at 15k | keep ">=", drop "raw ceiling" |
| Hardware / noise omitted | OVERSTATED omission | laptop, throttled ~1.9-2.1 GHz at saturation (`saturation...md:5,37`); +/-15-20% day-to-day RPS (`post-wins...md:29`); p99 spread 27-54% (`results/README.md:129`); fixed-RPS drift +0.1 ms/h (`saturation...md:38`) | add one caveat line; state number of runs per level (1, by operator directive in all committed ramps) |

### B. Ablation (harness/ablation) numbers

| claim | verdict | evidence | suggested wording |
|---|---|---|---|
| 44,945 RPS ping, p50 0.67, p99 1.31 | UNSOURCED | only committed table is SQLite smoke: 48,078 -> 61,515 (`harness/ablation/README.md:30-35`) | cite as "ping floor, mimalloc build, Postgres run, 5 s"; no before given |
| 9,359 -> 31,106 (3.32x), p50 3.39->0.99, p99 4.07->1.83 | UNSOURCED | no file. Arithmetic OK (31106/9359=3.32). Little's law consistent with 32 workers: RPS x p50 = 30.8 / 31.7 | label arms: "R0 (glibc, DbStore, no user cache, PageNumberPagination) -> R6 (mimalloc, CachedDbStore, UserIdentityCache, CursorPagination)" |
| 6,578 -> 16,102 (2.45x) include=category | UNSOURCED + attribution wrong | `?include=` disables the zero-DOM path (`plugins/umbral-rest/src/lib.rs:4401-4403,4421`: `include.is_empty()` required) | gain is allocator + caches + keyset only; no zero-DOM contribution |
| 5,968 -> 11,298 (1.89x) /graphql | OVERSTATED attribution | QueryParseCache + projection are in R0 and have no off switch (`ablation/src/main.rs:165-168`); the pagination knob does not affect GraphQL; "56,522 hits" = request count (11,298 x 5.003 s) | "GraphQL: 1.89x from mimalloc + CachedDbStore + UserIdentityCache; AST cache on in both arms"; drop the hit count |
| "32 concurrent workers" | UNSOURCED | code default is 16 (`main.rs:432`), `run_ablation.sh:13` exports 16, doc-comment says 32 (`main.rs:19`), committed smoke used 8 | state "ABLATION_CONCURRENCY=32 (non-default)" if true; numbers are consistent with 32 |
| 5 s per route (inferred: 56,522/11,298 = 5.003 s), single run, in-process reqwest driver (same machine, no pinning), 1 shared session cookie, 2 users x 250 rows | not disclosed | `main.rs:101,330-340,433`, `run_ablation.sh:12`; one `alice` cookie for every worker (`main.rs:~275-285`) | add: "5 s/route, one run, load driver shares the host, one hot session, 500-row table, first page only (no cursor following)" |
| "non-superuser NOBYPASSRLS ... verified FORCE RLS" | UNSOURCED | harness takes `DATABASE_URL` verbatim, never creates or checks a role (`grep rolbypassrls|pg_roles|relforcerowsecurity` = 0 hits); README example URL is `postgres:postgres@` (superuser, bypasses RLS); `RlsPlugin` emits FORCE at boot (`plugins/umbral-rls/src/lib.rs:149`) but nothing verifies | only claim it if the run output/role setup is recorded; else "RLS policies + FORCE ROW LEVEL SECURITY enabled by RlsPlugin" |
| "full security in path" | OVERSTATED | ablation exempts CSRF on `/api/ping` and `/graphql` (`main.rs:170`); silo exempts `/api` (`bench-prod.rs:115`); throttle/password validation off (`main.rs:~112`) | "CSRF verification exempt on the benchmarked API routes" |
| Ablation vs silo "never cross-compared" | SOURCED / fair | different app, driver, dataset; harness forbids cross-backend diffs (`bench/README.md` table, `compare.sh` exit 3) | keep. Do NOT print SQLite 4.21x/2.78x/1.58x (`ablation/README.md`) next to the PG 3.32x/2.45x/1.89x |

### C. Named items exist in code, introduced after the tag (grep at HEAD; absent at `umbral-v0.0.13`)

| item | verdict | introducing commit | note |
|---|---|---|---|
| `CachedDbStore` | SOURCED | b4ec78cf 2026-10-15 (Cycle F, +8.3%) | opt-in: `SessionsPlugin::default()` is still `DbStore` (`plugins/umbral-sessions/src/lib.rs:279`); TTL 300 s, 65,536 entries; per-process invalidation (TTL is the cross-process bound) |
| `AuthPlugin::with_user_identity_cache` / `UserIdentityCache` | SOURCED | 55037d5e 2026-12-20 | opt-in; not mounted in bench-prod. "0 DB auth queries" proven by `plugins/umbral-auth/tests/improvments_auth_cache_and_memo.rs:133-146` (drops table under cache) |
| request memo (`auth::request_memo`) | SOURCED, "lock-free" CONTRADICTED | 55037d5e | `auth_contract.rs:409,427` task-local `Mutex`; auto-wired (`app.rs:1980`) |
| batched `unnest` `set_config` | OVERSTATED | 55037d5e | only for >=2 vars (`db.rs:611-625`); 1 var = plain `SELECT set_config($1,$2,$3)` (`db.rs:601-609`); ablation sets 1 GUC (`app.user_id`) so it is not exercised; still one round-trip per pool checkout in `before_acquire` |
| `begin_pg_with_session_vars` | EXISTS, UNUSED | 55037d5e | zero callers outside `db.rs` (git grep crates/plugins/harness) |
| "lock-free dirty tracking" | CONTRADICTED | 55037d5e | `RwLock<Arc<[String]>>` (`db.rs:538`); read lock, copy-on-write; replaced a `Mutex<Option<HashSet>>` (0.0.13) |
| `CompiledResource` | SOURCED | 55037d5e | `plugins/umbral-rest/src/lib.rs` |
| single-query `COUNT(*) OVER()` | SOURCED | 55037d5e | `rest/src/lib.rs:4389-4398`; falls back to `COUNT(*)` past the end |
| `CursorPagination` | SOURCED (built-in is new) | 55037d5e `pagination.rs:517` | 0.0.13 had only the `startpagination` scaffold stub named CursorPagination (`commands.rs:92`); keyset is a different, non-drop-in API (first page only in the ablation) |
| `fetch_as_json_bytes` | SOURCED | 78dc17a8 | conditional fast path (`rest/src/lib.rs:4401-4437`): not with include/expand/M2M/file/computed/hydrator/nested fields |
| `QueryParseCache` + projection | SOURCED | 78dc17a8 | `plugins/umbral-graphql/src/schema.rs` |
| `before_request_sync`/`after_response_sync` | EXISTS, UNUSED | 78dc17a8 | only implementor is the test (`crates/umbral-core/tests/sync_middleware_and_headers.rs`); default = `RunAsync` fall-through; no built-in middleware uses it, so no measured effect. "zero-alloc" is the design intent only |
| single-pass cookie extraction | SOURCED | 78dc17a8 | `request_memo::cookie_value` used by `umbral-sessions/src/lib.rs:703`; also borrowed cookie in security (053f5cd0) |
| `PgAnyBind` / `= ANY($1)` | SOURCED | 78dc17a8 | prefetch/M2M batches; SQLite keeps `IN` |
| Security "collapses 10 header layers" | OVERSTATED | 053f5cd0 2026-10-20 | parent had 10 `set_header` calls (`053f5cd0^:plugins/umbral-security/src/lib.rs:~400-437`) but each is conditional; DEFAULT config (`lib.rs:236-259`) yields 5 layers (nosniff, XFO, referrer, xss, COOP). Say "up to 10 (5 by default)". Measured gain: security layer avg 18.0->14.0 us (-22%) / 35.1->29.7 us (-15%), "~0.4% of request time ... Do not quote it as a capacity number" (`2026-10-21-security-hotpath.md:46-50`), v1 diagnostic harness |
| typed `select_related` prefetch via `query_with` + manual `from_row` | SOURCED (net state), "benchmark-verified" OVERSTATED | 5f9cc00c add, b0ae1115 revert (measured -19% ORM wall), 70debad1 re-land, e5dc0c3e fix (all 2026-10-21) | HEAD `orm/queryset/hydration.rs:1100-1133` uses `query_with` + `FromRow::from_row`. Evidence is a same-process micro-benchmark (103-109 vs 126-131 us per 25-row batch, `2026-10-21-typed-prefetch-fix.md`); the end-to-end silo A/B "is the next measurement" and is NOT quoted |

### D. "zero `unsafe`"

- `grep` at HEAD, non-test, non-comment: `crates/umbral-core/src/app.rs:142` (dotenv `set_var`, SAFETY comment, identical at `umbral-v0.0.13`, since 54581e67 rename). `plugins/umbral-email/src/lib.rs:1548` is inside `#[cfg(test)]` (line 1318). Test files have many (`set_var`/`remove_var`, Rust 2024).
- `git diff umbral-v0.0.13..HEAD -- crates plugins | grep '^+.*unsafe'`: only keyword-list strings, message strings, comments (codegen/inspect/macros/casing keyword arrays, a cli log message, a playground test message, a storage doc comment). **No `unsafe` code added in crates/ or plugins/.**
- Added elsewhere: `harness/backend/src/bin/bench-instrumented.rs:49` `unsafe { std::env::set_var("UMBRAL_DB_LOG_STATEMENTS","debug") }` (commit c6f3f959; carried from the old harness `main.rs`, SAFETY comment, diagnostic binary, not the measured `bench-prod`).
- Not compiler-enforced (`forbid(unsafe_code)` / `deny` absent). The headline allocator win depends on the `mimalloc` crate (unsafe FFI inside the dependency; user code needs none).
- Verdict: OVERSTATED as a section title. The policy source is "spec locked decision #8" (`docs/superpowers/specs/2026-10-13-bench-rig-fixed-resource-silo-design.md:43`: "No `unsafe` in optimization work").
- Wording: "No `unsafe` code was added by any of the performance changes."

## Like-for-like findings

- **Silo before/after = different eras on a drifting host.** Baseline 2026-10-14 (glibc, ~4.7 statements/req, `DbStore`, ~200k-post table, host throttled ~2.0 GHz); after = unrecorded Dec run (table size, clock band, load average, binary sha not committed). The harness's own `compare.sh` refuses diffs across allocator/pool/scale; nothing here was run through it in committed form.
- **What the baseline-to-after delta contains** (all in the silo binary): mimalloc (app-level, `harness/backend/src/lib.rs:27`, +20.5% capacity), `/posts/{id}` 3->1 statement (APP change in the harness, `c8802b5f`; +13.8%; plus framework fix `fetch_annotated`+`select_related`), `CachedDbStore` (+8.3%), 053f5cd0, 0df99287, typed prefetch, request_memo, cookie single-pass, `ANY($1)`. The first three are the only A/B-measured items (ABAB at 15k, one hold per arm). Only mimalloc is NOT a framework change (scaffold default added in 78dc17a8).
- **The bullet lists REST/GraphQL/RLS items as the cause, but the silo has none of them** (see headline 4). The honest silo statement is "sessions + auth + security + ORM read path".
- **Safe capacity per the repo**: pre ~7,500 -> Oct-15 10-11k (measured) -> Dec: single unrecorded run at 12,500 (3.96 ms) and 15,000 (238.5 ms). The changelog jumps from the first to a range outside the third.
- **Single runs**: every committed ramp is one hold per level by operator directive; p99 spread across repeated holds is 27-54% (`results/README.md:129`), and RPS at 10k/12.5k is demand-pinned so it cannot show a gain.
- **Knee amplification**: p95 at a knee level (12.5k: 104 -> 4 ms) is a cliff metric. A ratio there says the queueing onset moved right, not that each request is 26x faster. Per-request service-time gains are in the tens of percent (cycle ABABs, security 15-22% of a ~4 us slice, typed prefetch ~20 us/batch).

## What the rewritten perf section can safely say

1. Silo recipe (SOURCED): 4 pinned P-cores of a laptop shared with the Postgres 18 container (1 GB), 4 GB app, no swap, k6 v2.3.0 on cores 8-11, 20k-user/20k-session shuffled pool, 60 s ramp + 5 min hold + 30 s ramp-down, thresholds p95<500 ms / p99<1 s / <1% errors, one run per level, host thermally throttled.
2. Baseline (SOURCED, 2026-10-14): 10,000 VUs p95 58.1 ms / p99 93.5 ms; 15,000 VUs 3,579 RPS, p95 1.6 s, failed thresholds; safe ~7,500.
3. Measured A/B wins on that rig (SOURCED, ABAB at 15,000 VUs): mimalloc +20.5%, one-statement post page +13.8%, `CachedDbStore` +8.3%; combined, 10,000 VUs p95 2.48 ms, 12,500 p95 104 ms, 15,000 ~4,600 RPS (2026-10-15).
4. Dec re-run numbers (10k/12.5k/15k) may be quoted only after a report is committed (UNSOURCED today), framed as: "queueing knee moved from ~10-12.5k to >=12.5k; 15,000 passes thresholds with p95 ~240 ms".
5. Security hot path: security layer's own time -15% to -22% (~4-5 us/request, ~0.4% of request time) - say "diagnostic", not capacity.
6. Typed prefetch: -19% on the helper micro-benchmark only (25-row batch); end-to-end unmeasured; first attempt was reverted for +19% ORM wall.
7. Ablation (after committing the PG run): name the arms, state that R0 already contains the Dec REST/GraphQL work, that it is a 5 s in-process closed loop with one cached session, and that `/graphql` and `?include=` rows do not use the zero-DOM path / get no AST-cache delta.
8. Mechanisms: "0 DB auth queries" only with `with_user_identity_cache()` + `CachedDbStore` (both opt-in, per-process invalidation); `unnest` batching applies to >=2 session GUCs; sync middleware hooks are an opt-in extension point with no built-in users; `= ANY($1)` gives one prepared statement per relation on Postgres.
9. Delete or reword: "lock-free" (x2), "zero `unsafe`" as a headline, "benchmark-verified ... across RLS, REST, GraphQL", "safe ~13,500-15,000", "3-4 DB queries/request", "NOBYPASSRLS ... verified", "56,522 AST cache hits", "26.3x" on both rows.
