# gaps8 — findings from building on umbral (filed 2026-12-05)

Source: real-app usage. SISI × Soko FOMO (Rust + umbral plugins backend, Next.js frontend), built by a multi-agent team. Entries are things the app had to hand-roll or work around, where umbral could carry the weight.

Conventions (same as gaps7): `[ ]` = open. Numbers are stable identifiers; never renumber or reuse them. Append new entries at the END (max + 1). When closing, archive the full write-up to `planning/archive/gaps8-done.md` under the same number, and leave a one-line `[x] … — archived` stub in place.

---

1. [ ] **[MEDIUM] umbral-rest — admin-style list endpoints can't be built on `RestPlugin` (no batched per-page hydration / aggregate annotations), and the docs read as "exposes everything"** — found building SISI (soko_fomo) admin v2: the team hand-wrote `GET /api/admin/shops|vendors|sales` instead of using `RestPlugin`. Two causes:
    - **(a) Perception (docs).** `plugins/rest.mdx` opens with "walks the model registry and mounts a JSON CRUD surface for every model you've registered". The lead read that as opt-out exposure of PIN hashes, tokens, sessions and sync ledgers, and ruled the plugin out. The safe defaults (`DEFAULT_BLOCKED_TABLES`, the `HARD_DENIED_FIELDS` denylist, the `ReadOnly` default permission, `include_only`/`exclude`) are real but not visible up front.
    - **(b) A real capability gap.** A typical admin row is not one table: shop + vendor phone (reverse/forward hop) + active market listings (reverse FK, filtered `active`) + per-market stall + `sold_today` (SUM over `sale` GROUP BY shop, today's window). `ResourceConfig::computed` is a **sync, per-row closure with no DB access** (`Fn(&Map) -> Value`), so none of these can be computed without an N+1 or a second endpoint. Relation filters can't express "shops with an *active* listing in market X" (reverse-FK + predicate), and `sort=sold_today` (order by an aggregate) has no seam. The error envelope is fixed (`{"detail": …}`); apps with an existing contract (`{error:{code,fields,message}}`) need an adapter. The list envelope and page-size policy *are* already pluggable via `Pagination` (good).

    **Suggestions:**
    1. **An async page-hydration hook.** `ResourceConfig::hydrate_page(|rows: &mut [Map], ctx| async { … })` runs once per page after the LIMIT/OFFSET fetch, with the page's PKs, so `ID.in(page_ids)` batch queries can attach joined and aggregate fields (one query per relation per page). Same for retrieve.
    2. **Declarative aggregate annotations.** `.annotate("sold_today", Sum::over("sale", "total").filter(created_at.gte(today_start)))`, rendered as a correlated subquery or a GROUP BY join so it is filterable and **sortable** (`?ordering=-sold_today`).
    3. **Reverse-FK exists filters.** `?listings__market=kilifi&listings__active=true` → `EXISTS (…)`, or a `custom_filter("market", |value| FilterClause)` hook mapping a query param to SQL.
    4. **A pluggable error renderer.** `RestPlugin::error_renderer(Fn(RestError) -> Response)`, so apps keep one error contract.
    5. **Docs.**
        - Lead `plugins/rest.mdx` with the safe-by-default facts: blocked tables, the field denylist, the ReadOnly default, and "use `include_only` when your app has sensitive tables".
        - Add a recipe: "admin-only list API on an allowlist under `/api/admin/rest`" (`include_only` + custom `Authentication` for an app token + `IsStaff` + `PageNumberPagination::with_max_page_size` + custom envelope).

    **Acceptance:** SISI's admin shops list (filters `q`/`status`/`category`/`market`, `sort=name|newest|sold_today`, rows with vendor phone, markets, per-market stall, `sold_today`) is expressible as one `RestPlugin` resource with a bounded number of queries per page (no N+1). *(src: SISI soko_fomo admin v2 / BE-20, owner discussion 2026-12-05)*

2. [ ] **[MEDIUM] umbral-realtime — identity resolution only sees handshake headers, so bearer-token apps can't authenticate browser WebSocket/SSE clients** — found building SISI (soko_fomo) live updates: `IdentityResolver` is `Fn(HeaderMap) -> Future<Option<String>>`, and browsers cannot set `Authorization` on `new WebSocket(...)` or `EventSource`. An app whose auth is bearer tokens (SPA, mobile PWA, umbral `AuthToken`) has to invent a side channel: SISI mints a short-lived single-use HttpOnly `sisi_live` ticket cookie via an authed `POST`, then reads `Cookie` in the resolver. That works only when the API and page share a site, and it's easy to get wrong (replay, expiry, cookie scope).
    **Fix (any of):**
    - (1) A first-class **ticket flow**: `RealtimePlugin::tickets()` mounts `POST {base}/ticket`, which authenticates with the app's normal auth and returns a 30–60 s single-use token; the client connects with `?ticket=`, which the plugin consumes and strips from logs.
    - (2) A resolver that receives the full request parts (URI + headers), so apps can read a query ticket.
    - (3) Accept a token via `Sec-WebSocket-Protocol` (e.g. `bearer.<token>`) and echo the chosen subprotocol.

    Ship the served JS client with matching `ticket`/`protocols` options, and document the "bearer-token app" recipe next to the cookie-session default. *(src: SISI soko_fomo BE-25, 2026-12-05)*

3. [ ] **[HIGH] umbral-cli (serve, Dev) — auto-migrate writes AND applies destructive migrations from whatever is on disk** — found running SISI's shared demo server: `serve` in `Environment::Dev` runs `migrate::make()` and then `migrate::run()` (`umbral-cli/src/lib.rs:1058-1081`). The binary was built from committed code, but its working directory held a teammate's uncommitted migration (`assistant/0003`, new tables). `run()` applied it. Then `make()` diffed the binary's models (which don't have those tables) against that history, **wrote `0004` with `DropTable`s and applied it on the same boot**. The DB lost the tables silently; the only output was two `eprintln!` lines. We recovered from a backup. Dev is exactly where several people share one tree, and nothing distinguishes "my model change" from "a file somebody else dropped in".
    **Fix:**
    - (1) Auto-make on serve must never emit destructive ops (`DropTable`, `DropColumn`, type narrowing): write them for review, skip applying them, and print a loud warning. Or refuse to boot unless `--allow-destructive`.
    - (2) Before `run()`, warn or refuse when a migration file on disk was not produced from the running binary's model state (e.g. its models are unknown to the registry). That is the "binary and tree disagree" case.
    - (3) Make auto-make opt-in separately from auto-apply (`auto_migrate_on_serve().make(false)`).
    - (4) Docs: never point a Dev-mode server at a shared DB or tree; run deployed and demo binaries from a clean checkout with `Environment::Prod` semantics.

    *(src: SISI soko_fomo, :8000 incident 2026-12-04, recovered from `.backups`)*

4. [ ] **[MEDIUM] umbral-core (orm) — SQLite PRIMARY KEY clashes (extended code `1555`) are not mapped to `WriteError::UniqueViolation`** — `orm/validation.rs` maps SQLite `2067` (`SQLITE_CONSTRAINT_UNIQUE`) only. An insert that collides on a **primary key**, common with client-generated ids (offline-first sync, idempotency keys), fails with extended code `1555` (`SQLITE_CONSTRAINT_PRIMARYKEY`, "UNIQUE constraint failed: tbl.id"). That surfaces as an unclassified DB error → 500, where PG's `23505` gives a clean `UniqueViolation`. SISI hit it on a concurrent duplicate of an idempotent assistant action and had to hand-roll "re-read on any insert error". The `get_or_create` / `UniqueViolation` re-fetch pattern documented in `orm/mod.rs:208` silently doesn't apply on SQLite for PK collisions.
    **Fix:** add `"1555"` to the same arm as `"2067"` (same message format, so `sqlite_columns_from_message` works unchanged). Add a test inserting a duplicate explicit PK on SQLite that asserts `UniqueViolation { field: Some("id") }`, plus a concurrent `get_or_create` with a client-supplied string PK. *(src: SISI soko_fomo BE-15 review, 2026-12-04)*

5. [ ] **[LOW] umbral-core (orm) — unbounded `Model::objects().fetch()` is the path of least resistance and nothing flags it** — SISI's admin endpoints loaded whole tables (`Shop::objects().fetch()`, `ShopListing::objects().fetch()`, all vendors and items) on a view polled every 5 s, then filtered and joined in Rust. Ten such sites survived review because they look idiomatic and work on demo-sized data. The app is now adding its own grep-based `cargo test` guard (BE-20c).
    **Fix (any of):**
    - (1) A Dev-mode `tracing::warn!` when a `fetch()` with no `WHERE` and no `LIMIT` returns more than N rows (configurable, default 1000), naming the model and call site (`#[track_caller]`).
    - (2) Rename or document: `fetch()` on an unfiltered queryset is `fetch_all()`, with a doc callout pointing to `Paginator`, `count()`/`aggregate()`, and `ID.in_(ids)` hydration.
    - (3) A docs page, "Reading at scale": paged lists, aggregates over row loads, batch hydration instead of N+1, and how the REST page hooks (gaps8 #1) do it for you.

    *(src: SISI soko_fomo BE-20c, owner review 2026-12-05)*
