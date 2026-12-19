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

1. [ ] **[HIGH] umbral-auth — duplicate session + user DB lookups per request across `db_session_var_layer`, `RestPlugin`, and extractors** — `db_session_var_layer` (`plugins/umbral-auth/src/session_user.rs:316-337`) calls `resolve_user::<U>(headers)` (`plugins/umbral-auth/src/login_required.rs:265-285`), which reads the session and runs `SELECT * FROM auth_user WHERE id = $1 AND is_active = true`, then **discards the entire `U`** and keeps only `user_id: String`. Next, `RestPlugin::list_impl` (`plugins/umbral-rest/src/lib.rs:3672-3685`) calls `cfg.authentication.authenticate(&headers).await` **again**, repeating the session + user lookup (and extractors / `user_context_layer` can trigger a third).
    **Suggestions:**
    1. **Request-scoped memoized identity.** Authenticate once per request, store `Arc<ResolvedUser<U>>` in `req.extensions()` (or a task-local), and have `db_session_var_layer`, `RestPlugin`, GraphQL, and extractors read it with zero extra DB work.
    2. **Slim cached auth projection.** Extend Cycle F's signal-invalidated `CachedDbStore` to cache `(user_id, is_active, is_staff, ...)` alongside the session key, invalidated on `post_save`/`post_delete` of both `session` and `auth_user` (TTL remains the cross-process bound).
    **Acceptance:** An authenticated `RestPlugin` list request behind `db_session_var_layer` performs **0 DB queries for auth on cache hit** (down from 2–4 round-trips) and still returns `401`/empty RLS scope immediately after logout, deactivation, or revocation (verified with wire-level tests matching Cycle F). *(src: codebase audit 2026-12-19)*

2. [ ] **[HIGH] umbral-core (db) — Postgres RLS `before_acquire` runs sequential `set_config` + global mutex on every pool checkout instead of once per request** — `crates/umbral-core/src/db.rs:607-656` runs `before_acquire` on **every** connection checkout, not once per request:
    - Locks the global `UMBRAL_GUC_NAMES` `Mutex<Option<HashSet<String>>>` and allocates a fresh `HashSet<&str>` + `Vec<String>` on every checkout.
    - Sequentially `await`s `SELECT set_config($1, $2, false)` once per GUC variable (and `RESET {name}` once per stale variable).
    - Because each ORM call in a handler acquires from the pool independently (`resolve_user`, `fetch_rows`, `?include`, `COUNT(*)`), a single RLS-protected REST list request pays the `set_config` round-trip **3–4× per request**.
    **Suggestions:**
    1. **Request-scoped Postgres connection / transaction pinning.** When `RouteContext::session_vars()` is non-empty, check out **one** connection (or begin one transaction) per request and apply all GUCs in a single pipelined query using `SET LOCAL` / `set_config(..., true)`. Postgres discards transaction-local GUCs automatically on `COMMIT`/`ROLLBACK` — eliminating stale-GUC leak risk and `RESET` round-trips.
    2. **Batch multiple GUCs into one round-trip.** Replace the sequential `for (name, value) in vars` loop with a single statement (`SELECT set_config($1, $2, true), set_config($3, $4, true)` or `unnest` arrays) when multiple GUCs are set.
    3. **Lock-free GUC name tracking.** Replace the per-acquire `Mutex` + `HashSet` allocation with a static/`OnceLock` / `ArcSwap` snapshot since framework GUC names are stable after boot.
    **Acceptance:** An RLS-enforced REST list request pays at most **1 GUC setup round-trip per request** (0 on non-RLS routes), with a regression test proving zero cross-request/cross-tenant GUC leakage across sequential pooled requests (including anonymous requests after authenticated ones). *(src: codebase audit 2026-12-19)*

3. [ ] **[HIGH] umbral-rest — `list_impl` clones `ModelMeta`/`Column`s per request and pays an extra `COUNT(*)` round-trip for pagination** — in `plugins/umbral-rest/src/lib.rs`:
    - `allowed_model` (`:3619-3632`) walks `registered_plugins()` → `models_for_plugin(&plugin)` and **clones `ModelMeta`** on every request.
    - `list_impl` (`:3672-3865`) **clones every `Column`** into a new `Vec<Column>` (`queryable_fields`) and calls `model_meta_for_table(&table)` to **clone `ModelMeta` a second time** inside the same handler.
    - Pagination runs `fetch_rows` **and** a separate `count_rows_filtered` (`COUNT(*)`) — doubling DB round-trips and RLS pool checkouts (and making offset pagination O(N) on large tables).
    **Suggestions:**
    1. **Precompile `CompiledResource` at `App::build()`.** Store an immutable `Arc` / `&'static` struct per table with pre-filtered `queryable_fields`, hidden-column bitset, `ModelMeta` ref, prebuilt `SELECT` column list, and permission/scope flags. Zero `ModelMeta` or `Vec<Column>` clones on the hot path.
    2. **Avoid the separate `COUNT(*)` round-trip.** Offer/default keyset (cursor) pagination or `LIMIT + 1` (`has_next`) where exact totals aren't required, and use a single `COUNT(*) OVER()` window statement when an exact total is required.
    3. **Zero-copy query param parsing.** Avoid allocating fresh `HashMap<String, String>` / intermediate `Vec`s when parsing standard `page`, `limit`, `ordering`, and `fields` params.
    **Acceptance:** Zero `ModelMeta` and `Column` clones per `list_impl` call; paginated list executes **1 DB query** for the page fetch (no separate `COUNT(*)`), with cursor/keyset mode keeping p95 flat at high page depths. *(src: codebase audit 2026-12-19)*

4. [ ] **[HIGH] umbral-rest / umbral-core (orm) — `serde_json::Value` DOM double-materialization on hot JSON read paths** — `fetch_rows` (`plugins/umbral-rest/src/lib.rs:5438-5510`) builds a dynamic `serde_json::Map<String, Value>` per row, re-walks every row for `apply_overrides_with_meta` and `apply_sparse_fields`, wraps the rows in another `Value` envelope, and then serializes the whole tree to bytes. The silo CPU profile flagged allocator churn as ≥17.3% of all four cores (pre-mimalloc) and `serialize` as the single largest non-DB line on `/api/feed` (86.4 µs). Meanwhile `reports/2026-10-21-typed-prefetch-fix.md` already measured typed `FromRow` decoding at **8.6 µs** vs metadata row→JSON at **28.3 µs** (**3.3× faster**).
    **Suggestions:**
    1. **Direct `Row → JSON bytes` writer.** Serialize rows straight from `SqliteRow`/`PgRow` into a reusable `Vec<u8>` buffer (skipping hidden columns during decode rather than decoding them into a `Map` and removing them afterward).
    2. **Postgres JSON pushdown.** On Postgres list endpoints without per-row Rust overrides, emit the page via `json_agg(jsonb_build_object(...))` so the server returns pre-encoded JSON bytes copied directly to the HTTP body with `Content-Type: application/json`.
    3. **Keep typed `query_with` + manual `FromRow`.** Never regress to `query_as_with` on batch/prefetch paths (saves ~50 µs per 25-row batch).
    **Acceptance:** Hot REST list serialization allocates no intermediate `serde_json::Map`/`Value` tree; benchmark shows ≥2–3× reduction in `serialize` + decode µs and measurable reduction in heap allocations per request (`dhat`). *(src: codebase audit + typed-prefetch benchmark 2026-12-19)*

5. [ ] **[MEDIUM] umbral-core (middleware) — `#[async_trait]` allocates a `BoxFuture` per hook per middleware and separate layers re-parse `Cookie` / `Authorization` headers** — `MiddlewareStack::run_stack` (`crates/umbral-core/src/middleware.rs:143-192`) drives `#[async_trait]` hooks, heap-allocating a `Box<dyn Future>` on **every `before_request` and `after_response`** for every middleware layer on every request (5–8 middleware → 10–16 allocs/frees/req just for dispatch). In addition, separate `wrap_router` layers (`security`, `sessions`, `auth`/`db_session_var`, `rest`) each walk headers and parse `Cookie` / `Authorization` independently.
    **Suggestions:**
    1. **Sync fast-path / zero-alloc dispatch.** Split synchronous hooks (header injection, CSRF prefix check, in-memory rate-limit check) from async hooks — or use enum dispatch for built-in framework layers — so non-awaiting middleware allocates **0 `BoxFuture`s**.
    2. **Single-pass header extraction.** Parse `Cookie`, `Authorization`, and key request metadata once at the outer security boundary into a borrowed/indexed extension reused by `security`, `sessions`, `auth`, and `rls`.
    3. **Default to `mimalloc` in server scaffolds.** Already ABAB-proven at **+20.5%** RPS in Cycle B (`reports/2026-10-14-cycle-b-mimalloc-win.md`); make it the documented/scaffolded default.
    **Acceptance:** Dispatch overhead for a 5-middleware sync stack drops to ~0 heap allocations per request; `Cookie`/`Authorization` are parsed exactly once per request; security invariants (constant-time CSRF compare, handler header precedence) remain locked by existing tests. *(src: codebase audit 2026-12-19)*

6. [ ] **[MEDIUM] umbral-graphql — `serde_json::Value` parent passing, uncached query parsing, and `SELECT *` resolvers** — `plugins/umbral-graphql/src/schema.rs:21` passes a `serde_json::Value` row down as the parent value in every resolver, paying the same DOM allocation/clone churn as REST. Under repeated API traffic, GraphQL queries are also re-parsed/re-validated per request and can fetch unrequested columns.
    **Suggestions:**
    1. **Persisted queries / parsed AST cache.** Cache `hash → parsed & validated execution plan` so repeated queries skip parsing and validation.
    2. **Selection-set column projection.** Push requested GraphQL fields down into `SELECT col1, col2, ...` instead of `SELECT *`.
    3. **Batch DataLoaders on `query_with` + manual `FromRow`.** Reuse the fast typed fetch path proven in `reports/2026-10-21-typed-prefetch-fix.md`.
    **Acceptance:** Repeated paginated GraphQL queries with a relation execute with bounded query count (no N+1), zero re-parsing, and only requested columns transferred. *(src: codebase audit 2026-12-19)*

7. [ ] **[MEDIUM] umbral-core (orm) — variable-length `IN ($1, ..., $N)` batches churn Postgres prepared-statement caches** — batch lookups (prefetches, `?include=`, `?expand=`, DataLoaders) that emit `WHERE id IN ($1, $2, ..., $N)` produce a distinct SQL string for every batch size `N`, reducing prepared-statement cache hit rates and forcing extra parse/plan work on Postgres.
    **Suggestions:**
    1. Emit `WHERE id = ANY($1)` with a single typed array bind on Postgres (keeping `IN (?, ...)` on SQLite).
    2. Ensure `sqlx` statement cache capacity covers the app's REST/GraphQL shapes and keep dynamic query strings canonical.
    **Acceptance:** Postgres `pg_prepared_statements` shows a single cached statement per relation prefetch regardless of batch size; verified across `i64`/`Uuid`/string PKs. *(src: codebase audit 2026-12-19)*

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
