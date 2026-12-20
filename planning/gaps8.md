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

15. [ ] **[MEDIUM] umbral-admin — admin loads scripts from public CDNs with floating versions and no integrity checks** — admin page templates load assets including `lucide@latest` from unpkg.com and Tailwind from its CDN. Compromise executes code in a superuser's session, an outage breaks the admin, and a strict CSP has to allow those hosts.
    **Suggested fix:** bundle and serve the assets locally from `umbral-admin`; failing that, pin exact versions and add `integrity` (SRI) attributes. *(src: multi-tenant Postgres + umbral-rls app, `umbral-issues.md` B4, 2026-12-19)*

16. [x] **[MEDIUM] umbral-core (orm) — no ordering by a related model's column** — archived in `planning/archive/gaps8-done.md` (2026-12-20).

17. [x] **[MEDIUM] umbral-core (orm) — audit table indexes on `(table_name, row_pk)` and `at`** — archived (`planning/archive/gaps8-done.md`)

18. [x] **[MEDIUM] umbral-core (orm) — audit table has no tenant or scope column (Medium for multi-tenant)** — archived in `planning/archive/gaps8-done.md` (2026-12-20).

19. [x] **[MEDIUM] umbral-core (orm) — audit log can't omit, redact, or erase sensitive fields (privacy law)** — archived in `planning/archive/gaps8-done.md` (2026-12-20).

20. [x] **[LOW] umbral-core (orm) — audit log can't record where a change came from** — archived in `planning/archive/gaps8-done.md` (2026-12-20).

21. [x] **[LOW] umbral-core (orm) — `Choices` fields can't be optional** — archived in `planning/archive/gaps8-done.md` (2026-12-20).

22. [x] **[LOW] umbral-auth — claims the table name `auth_token`** — archived in `planning/archive/gaps8-done.md` (2026-12-20).

23. [x] **[LOW] umbral-cli (migrate) — blocked destructive migration stops app startup** — archived in `planning/archive/gaps8-done.md` (2026-12-20).

24. [x] **[FEATURE] umbral-core (orm/nested) / umbral-rest — idempotent nested & M2M object writes ("get-or-create by natural key") including inside `bulk_create`** — archived in `planning/archive/gaps8-done.md` (2026-12-20).

25. [ ] **[FEATURE] umbral-graphql — nested mutation inputs (1:1 object, 1:N array, M2M ID/object array, forward-FK object with `lookup_by`)** — `umbral-rest` + `umbral::orm::nested` now support full 5-level nested graphs including 1:1 single objects, 1:N arrays, M2M object get-or-create, and self-referential reverse-FK trees in one transaction (`gaps8 #24`). `umbral-graphql`'s `create<Model>` / `update<Model>` mutations still expose only flat scalar columns (`plugins/umbral-graphql/src/mutation.rs`).
    **Suggested fix:** allow `GraphqlPlugin` to declare `.nested(...)` / `.lookup_by(...)` (or auto-expose opt-in relation input fields), generate matching nested `InputObject` fields (1:1 object, 1:N list, M2M list/object), and delegate writes to `umbral::orm::nested::write_nested_tree_gated` / `update_nested_tree_gated` on one transaction so GraphQL shares the exact same atomic + scoped behavior as REST. *(src: owner feedback in TaskFlow #170 msg 14802, 2026-12-20)*

26. [x] **[FEATURE] umbral-storage — cascade-delete attached files when a row is hard-deleted** — archived in `planning/archive/gaps8-done.md` (2026-12-20).

27. [ ] **[FEATURE] umbral-admin / umbral-macros — declarative semantic colors & Lucide icons for `Choices` enums and boolean/status fields** — allow attaching `tone` (`Primary`/`Success`/`Warning`/`Info`/`Destructive`/`Accent`/`Muted`) and `icon` to `Choices` variants and via `AdminModel::field_badge(...)` so DataTables, detail headers, schema inspector, and `⌘K` previews render WCAG-AA theme-aware semantic badges automatically. Full proposal in `planning/admin-ergonomics-gaps.md` §1. *(src: Designer `#TSK1638`, 2026-12-20)*

28. [ ] **[FEATURE] umbral-logs / umbral-admin — pre-designed operational widgets bundled behind `umbral-logs`'s `admin` feature** — ship opt-in composable widgets (`logs_2xx_rate`, `logs_4xx_summary`, `logs_5xx_spikes`, `logs_status_distribution`) querying `logs_requestlog` with click-to-filter links and RBAC inheritance. Full proposal in `planning/admin-ergonomics-gaps.md` §2. *(src: Designer `#TSK1638`, 2026-12-20)*

29. [ ] **[FEATURE] umbral-admin — declarative user avatar field binding on `AdminBranding`** — expose `AdminBranding::user_avatar_field(table, column)` to render avatars (with token-tinted monogram fallbacks) in the sidebar footer, topbar, FK user cells, audit log actor column, `RequestLog` user column, and `⌘K` results. Full proposal in `planning/admin-ergonomics-gaps.md` §3. *(src: Designer `#TSK1637`, 2026-12-20)*
