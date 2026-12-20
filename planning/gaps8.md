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

3. [x] **[HIGH] umbral-cli (serve, Dev) — auto-migrate writes AND applies destructive migrations from whatever is on disk** — archived in `planning/archive/gaps8-done.md` (2026-12-20).
    - (4) Docs: never point a Dev-mode server at a shared DB or tree; run deployed and demo binaries from a clean checkout with `Environment::Prod` semantics.

    *(src: SISI soko_fomo, :8000 incident 2026-12-04, recovered from `.backups`)*

4. [x] **[MEDIUM] umbral-core (orm) — SQLite PK clash `1555` not mapped to `UniqueViolation`** — archived (`planning/archive/gaps8-done.md`)

5. [ ] **[LOW] umbral-core (orm) — unbounded `Model::objects().fetch()` is the path of least resistance and nothing flags it** — SISI's admin endpoints loaded whole tables (`Shop::objects().fetch()`, `ShopListing::objects().fetch()`, all vendors and items) on a view polled every 5 s, then filtered and joined in Rust. Ten such sites survived review because they look idiomatic and work on demo-sized data. The app is now adding its own grep-based `cargo test` guard (BE-20c).
    **Fix (any of):**
    - (1) A Dev-mode `tracing::warn!` when a `fetch()` with no `WHERE` and no `LIMIT` returns more than N rows (configurable, default 1000), naming the model and call site (`#[track_caller]`).
    - (2) Rename or document: `fetch()` on an unfiltered queryset is `fetch_all()`, with a doc callout pointing to `Paginator`, `count()`/`aggregate()`, and `ID.in_(ids)` hydration.
    - (3) A docs page, "Reading at scale": paged lists, aggregates over row loads, batch hydration instead of N+1, and how the REST page hooks (gaps8 #1) do it for you.

    *(src: SISI soko_fomo BE-20c, owner review 2026-12-05)*

6. [x] **[HIGH] umbral-core (db) — session variables not set on new PG connections' first query** — archived (`planning/archive/gaps8-done.md`)

7. [x] **[MEDIUM] umbral-rls — insert-only RLS policies emit invalid `USING`** — archived (`planning/archive/gaps8-done.md`)

8. [x] **[HIGH] umbral-core (orm) — `update_values` writes `Masked<T>` fields as plain text** — archived (`planning/archive/gaps8-done.md`)

9. [x] **[MEDIUM] umbral-core (orm) — `Aggregate::sum`/`avg` on integer columns fail to decode on Postgres** — archived (`planning/archive/gaps8-done.md`)

10. [x] **[LOW] umbral-core (orm) — unique violation in `update_values` not mapped to `UniqueViolation`** — archived (`planning/archive/gaps8-done.md`)

11. [x] **[MEDIUM] umbral-core (orm) — `count()` keeps `ORDER BY`, which Postgres refuses** — archived (`planning/archive/gaps8-done.md`)

12. [x] **[HIGH] umbral-oauth — OAuth auto-create toggle (`allow_auto_create`)** — archived (`planning/archive/gaps8-done.md`)

13. [x] **[MEDIUM] umbral-security — bearer-aware CSRF exemption (`csrf_exempt_bearer`)** — archived (`planning/archive/gaps8-done.md`)

14. [x] **[HIGH] umbral-admin — admin login unthrottled + missing `Retry-After`** — archived (`planning/archive/gaps8-done.md`)

15. [ ] **[MEDIUM] umbral-admin — admin loads scripts from public CDNs with floating versions and no integrity checks** — admin page templates load assets including `lucide@latest` from unpkg.com and Tailwind from its CDN. Compromise executes code in a superuser's session, an outage breaks the admin, and a strict CSP has to allow those hosts.
    **Suggested fix:** bundle and serve the assets locally from `umbral-admin`; failing that, pin exact versions and add `integrity` (SRI) attributes. *(src: multi-tenant Postgres + umbral-rls app, `umbral-issues.md` B4, 2026-12-19)*

16. [ ] **[MEDIUM] umbral-core (orm) — no ordering by a related model's column** — filters support FK traversal (`membership::ACCOUNT.to(account::FULL_NAME.icontains(q))`), but `order_by` accepts only the model's own columns, so `order_by(membership::ACCOUNT.to(account::FULL_NAME.asc()))` does not compile. Lists sorted by a related field cannot be paginated in the DB and must load all rows to sort in application code.
    **Suggested fix:** support `.order_by(FK.to(col.asc()))`, reusing the join machinery `.to()` already uses in filters. *(src: multi-tenant Postgres + umbral-rls app, `umbral-issues.md` C1, 2026-12-19)*

17. [x] **[MEDIUM] umbral-core (orm) — audit table indexes on `(table_name, row_pk)` and `at`** — archived (`planning/archive/gaps8-done.md`)

18. [ ] **[MEDIUM] umbral-core (orm) — audit table has no tenant or scope column (Medium for multi-tenant)** — `umbral_audit` stores `table_name`, `row_pk`, `action`, `actor`, `at`, and `changes`, with nothing identifying which tenant (organisation, workspace, club…) owns the change. Multi-tenant apps can neither filter the audit log by tenant in SQL nor protect it with RLS like other tenant tables, forcing row-by-row checks against source records.
    **Suggested fix:** add an optional scope column populated from a configured session variable or a model attribute such as `#[umbral(audited(scope = "club"))]` so RLS policies apply directly to `umbral_audit`. *(src: multi-tenant Postgres + umbral-rls app, `umbral-issues.md` C3, 2026-12-19)*

19. [ ] **[MEDIUM] umbral-core (orm) — audit log can't omit, redact, or erase sensitive fields (privacy law)** — `orm/audit.rs` `diff` records every changed field including private ones, with no way to omit a field, record only that it changed, or erase a person's historical values on deletion requests. Apps subject to data-erasure rules must exclude those models from auditing and maintain a separate log.
    **Suggested fix:** add a per-field attribute such as `#[umbral(audit = "skip" | "redact")]` (where `"redact"` records `"changed"` without values) plus a helper to erase one record's audit values. *(src: multi-tenant Postgres + umbral-rls app, `umbral-issues.md` C4, 2026-12-19)*

20. [ ] **[LOW] umbral-core (orm) — audit log can't record where a change came from** — `actor` in `umbral_audit` is a user or `NULL`, with no field distinguishing web, API token, background job, CLI, or bot edits in admin screens.
    **Suggested fix:** add an optional `source` column set from a session or request value (e.g. `with_audit_source("job")`). *(src: multi-tenant Postgres + umbral-rls app, `umbral-issues.md` C5, 2026-12-19)*

21. [ ] **[LOW] umbral-core (orm) — `Choices` fields can't be optional** — `Option<SomeChoices>` is unsupported, forcing optional choice columns to be stored as plain text and losing enum validation.
    **Suggested fix:** support nullable `Choices` columns. *(src: multi-tenant Postgres + umbral-rls app, `umbral-issues.md` D1, 2026-12-19)*

22. [ ] **[LOW] umbral-auth — claims the table name `auth_token`** — `umbral-auth`'s migration creates `auth_token`, causing a late migration-time collision if an app wants its own `auth_token` table.
    **Suggested fix:** prefix umbral-owned tables (e.g. `umbral_auth_token`) and/or document the reserved table names. *(src: multi-tenant Postgres + umbral-rls app, `umbral-issues.md` D2, 2026-12-19)*

23. [ ] **[LOW] umbral-cli (migrate) — blocked destructive migration stops app startup** — a migration that drops a column halts `migrate` until rerun with `--allow-destructive`. That guard is sensible, but in container deploys that run migrations on start, the service stays down until manual intervention.
    **Suggested fix:** emit a `makemigrations` warning when a destructive operation is generated, and add a mechanism to approve a specific migration ahead of time. *(src: multi-tenant Postgres + umbral-rls app, `umbral-issues.md` D3, 2026-12-19)*

24. [x] **[FEATURE] umbral-core (orm/nested) / umbral-rest — idempotent nested & M2M object writes ("get-or-create by natural key") including inside `bulk_create`** — archived in `planning/archive/gaps8-done.md` (2026-12-20).

25. [ ] **[FEATURE] umbral-graphql — nested mutation inputs (1:1 object, 1:N array, M2M ID/object array, forward-FK object with `lookup_by`)** — `umbral-rest` + `umbral::orm::nested` now support full 5-level nested graphs including 1:1 single objects, 1:N arrays, M2M object get-or-create, and self-referential reverse-FK trees in one transaction (`gaps8 #24`). `umbral-graphql`'s `create<Model>` / `update<Model>` mutations still expose only flat scalar columns (`plugins/umbral-graphql/src/mutation.rs`).
    **Suggested fix:** allow `GraphqlPlugin` to declare `.nested(...)` / `.lookup_by(...)` (or auto-expose opt-in relation input fields), generate matching nested `InputObject` fields (1:1 object, 1:N list, M2M list/object), and delegate writes to `umbral::orm::nested::write_nested_tree_gated` / `update_nested_tree_gated` on one transaction so GraphQL shares the exact same atomic + scoped behavior as REST. *(src: owner feedback in TaskFlow #170 msg 14802, 2026-12-20)*

26. [ ] **[FEATURE] umbral-storage — cascade-delete attached files when a row is hard-deleted** — deleting a model/table entry that has `FileField` / `ImageField` columns leaves the underlying blobs orphaned in local/S3/R2/whichever storage backend holds them.
    **Suggested fix:** subscribe `StoragePlugin` to `post_delete:<table>` (or a post-commit hook fired by the ORM, never inside an open tx so a rolled-back delete cannot wipe live files) for models with file/image columns, extract each stored key/handle (including any generated image variants/thumbnails), and delete it through the backend that owns it (logging failures without failing the already-committed DB delete). Leave files intact on soft-delete (`deleted_at` set) so restore still works; only delete on hard delete / purge. Consider also handling file replacement/clearing on update and optional async retry via `umbral-tasks`. *(src: owner request, 2026-12-20)*

27. [ ] **[FEATURE] umbral-admin / umbral-macros — declarative semantic colors & Lucide icons for `Choices` enums and boolean/status fields** — allow attaching `tone` (`Primary`/`Success`/`Warning`/`Info`/`Destructive`/`Accent`/`Muted`) and `icon` to `Choices` variants and via `AdminModel::field_badge(...)` so DataTables, detail headers, schema inspector, and `⌘K` previews render WCAG-AA theme-aware semantic badges automatically. Full proposal in `planning/admin-ergonomics-gaps.md` §1. *(src: Designer `#TSK1638`, 2026-12-20)*

28. [ ] **[FEATURE] umbral-logs / umbral-admin — pre-designed operational widgets bundled behind `umbral-logs`'s `admin` feature** — ship opt-in composable widgets (`logs_2xx_rate`, `logs_4xx_summary`, `logs_5xx_spikes`, `logs_status_distribution`) querying `logs_requestlog` with click-to-filter links and RBAC inheritance. Full proposal in `planning/admin-ergonomics-gaps.md` §2. *(src: Designer `#TSK1638`, 2026-12-20)*

29. [ ] **[FEATURE] umbral-admin — declarative user avatar field binding on `AdminBranding`** — expose `AdminBranding::user_avatar_field(table, column)` to render avatars (with token-tinted monogram fallbacks) in the sidebar footer, topbar, FK user cells, audit log actor column, `RequestLog` user column, and `⌘K` results. Full proposal in `planning/admin-ergonomics-gaps.md` §3. *(src: Designer `#TSK1637`, 2026-12-20)*
