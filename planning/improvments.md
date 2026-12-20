# improvments — performance roadmap toward 17.5× on the security-critical stack (filed 2026-12-19)

Source: codebase audit + existing 4-P-core silo benchmark reports (`harness/bench/results/reports/`). Target: moving an authenticated, RLS-enforced, paginated `auth + rls + rest (+ graphql) + security middleware` server toward **17.5×** throughput/capacity without weakening security or tenant isolation.

Baseline snapshot (from `reports/2026-10-15-post-wins-ramp-and-safe-capacity.md`, `2026-10-14-cpu-profile-of-the-silo.md`, `2026-10-14-layer-ledger-sqlite.md`, `2026-10-21-security-hotpath.md`, `2026-10-21-typed-prefetch-fix.md`):
- Post-wins ceiling: **~4,600 RPS** (after mimalloc **+20.5%**, single-statement post page **+13.8%**, `CachedDbStore` **+8.3%**); safe knee **10k–11k concurrent users** (p95 **2.48 ms** / p50 **0.79 ms** at 10k).
- CPU split at saturation: **67% app** (30% diffuse app code, **≥17.3% glibc malloc/free** pre-mimalloc, 11.7% kernel), **27% Postgres** competing on the same 4 cores.
- Layer ledger: **83.3% DB/ORM wall**, **6.25% middleware** (security headers+CSRF was 3.74% / 40.6 µs, cut −15% to −22% by `053f5cd0`; sessions 1.48%), 3.66% serialize, 1.85% render, 0.64% routing.
- Key takeaway: **17.5× is achieved by multiplying a 6–10× cut in DB round-trips/req by a 2–3× cut in per-request CPU/allocs** — not by leaf-tuning middleware alone.

Conventions (same as gaps8): `[ ]` = open. Numbers are stable identifiers; never renumber or reuse them. Append new entries at the END (max + 1). When closing, archive the full write-up to `planning/archive/improvments-done.md` under the same number, and leave a one-line `[x] … — archived` stub in place.

*(Note: the earlier `planning/improvements.md` SQLite WAL pragma log from 2026-06-02 is kept intact.)*

---

1. [x] **[HIGH] umbral-auth — duplicate session + user DB lookups per request across `db_session_var_layer`, `RestPlugin`, and extractors** — archived in `planning/archive/improvments-done.md` (2026-12-20).

2. [x] **[HIGH] umbral-core (db) — Postgres RLS `before_acquire` runs sequential `set_config` + global mutex on every pool checkout instead of once per request** — archived in `planning/archive/improvments-done.md` (2026-12-20).

3. [x] **[HIGH] umbral-rest — `list_impl` clones `ModelMeta`/`Column`s per request and pays an extra `COUNT(*)` round-trip for pagination** — archived in `planning/archive/improvments-done.md` (2026-12-20).

4. [x] **[HIGH] umbral-rest / umbral-core (orm) — `serde_json::Value` DOM double-materialization on hot JSON read paths** — archived in `planning/archive/improvments-done.md` (2026-12-20).

5. [x] **[MEDIUM] umbral-core (middleware) — `#[async_trait]` allocates a `BoxFuture` per hook per middleware and separate layers re-parse `Cookie` / `Authorization` headers** — archived in `planning/archive/improvments-done.md` (2026-12-20).

6. [x] **[MEDIUM] umbral-graphql — `serde_json::Value` parent passing, uncached query parsing, and `SELECT *` resolvers** — archived in `planning/archive/improvments-done.md` (2026-12-20).

7. [x] **[MEDIUM] umbral-core (orm) — variable-length `IN ($1, ..., $N)` batches churn Postgres prepared-statement caches** — archived in `planning/archive/improvments-done.md` (2026-12-20).

8. [ ] **[MEDIUM] harness / bench — standalone Postgres ablation server for `auth + rls + rest + graphql + pagination + security middleware` (R0–R6)** — current silo measurements exercise the social-feed harness (SQLite + Postgres without the full `rls + rest + graphql + security` composition). Without a dedicated benchmark for this stack, we cannot honestly track progress toward **17.5×** or isolate which layer delivered each multiplier.
    **Suggestions:**
    Build a small standalone Postgres server under `harness/` mounting `SecurityPlugin` + `SessionsPlugin` + `AuthPlugin::with_db_session_var` + `RlsPlugin` + `RestPlugin` + `GraphqlPlugin`, with four routes:
    - `GET /api/ping` (security/middleware floor: headers + CSRF-exempt + rate limit)
    - `GET /api/items?page=1&limit=25` (auth + RLS + paginated REST, with/without `?include=`)
    - `GET /api/items?cursor=...&limit=25` (keyset pagination comparison)
    - `POST /graphql` (auth + RLS + paginated GraphQL query with relation)

    Run one-variable-at-a-time ablations, recording **RPS, p50/p95/p99, DB round-trips/req, SQL bytes, and allocs/req** (`dhat`):
    - **R0** baseline today (`DbStore`, `db_session_var_layer`, `PageNumberPagination` + `COUNT(*)`, default allocator) — ~6–10 DB round-trips/req
    - **R1** `mimalloc` + single header/cookie parse + sync middleware fast-path (item #5)
    - **R2** request-scoped auth memoization + cached `(session, user_active)` projection (item #1)
    - **R3** request-scoped conn/tx + single `SET LOCAL` / batched `set_config` + lock-free GUC list (item #2)
    - **R4** `CompiledResource` + `LIMIT + 1` / keyset or `COUNT(*) OVER()` (item #3)
    - **R5** direct `Row → JSON bytes` / Postgres `json_agg` + `= ANY($1)` (items #4, #7)
    - **R6** GraphQL persisted-query cache + column projection + `query_with` DataLoaders (item #6)
    *(Also note deployment lever: pin Postgres and app onto separate cores so PG doesn't compete for 27% of the app's cpuset, and place PgBouncer in transaction mode for multi-process scaling.)*
    **Acceptance:** Recorded R0 baseline with verified DB round-trips/req, allocs/req, RPS, and p50/p95/p99, followed by per-step ABAB deltas against R0 showing the real multiplier toward 17.5×. *(src: performance review 2026-12-19)*
