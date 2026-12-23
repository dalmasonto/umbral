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

56. [ ] **[MEDIUM] umbral-admin (ui) — rich-text (`rte`) fields are edited and shown as HTML source** — The SPA's field registry (`plugins/umbral-admin/ui/src/features/records/fields/registry.ts`) maps the `rte` kind to the same code editor and read-only source view as `code`, so a rich-text column's HTML is edited as raw markup and shown escaped. That is correct and safe, but it is not what a rich-text field is for. Missing contract: a rich-text editor (toolbar, WYSIWYG) and a read-only renderer that puts the stored HTML on the page, which needs an HTML sanitizer on the client (the markdown preview already sanitizes its parsed tree with `rehype-sanitize`, but there is no equivalent for arbitrary stored HTML) and a decision on which tags and attributes a stored value may carry (`umbral-admin` has no server-side `rte` sanitizing contract to mirror). It must work under the hardened `default-src 'self'` policy, so no editor that injects `<style>` elements (the reason the JSON and markdown editors are plain textareas). Test: a record with `<script>` and `<img onerror>` in an `rte` value renders neither as live markup in the preview; editing then saving round-trips the sanitized value. Found while building the record Sheet (#1693).

57. [ ] **[LOW] umbral-admin (ui) — a write-only password cannot be set from an inline row** — The record form sets a password through the record's own `POST`/`PATCH` body (gaps8 #78/#79), and the SPA's form does that. The inline payload (`{inlines:{<child table>:[{id,…}]}}`) has no pinned contract for a write-only field, so `editableInlineColumns` (`plugins/umbral-admin/ui/src/features/records/inlines/inline-state.ts`) leaves `write_only` fields out and an inline row shows "Hidden. It is never shown." in their place. Only matters when a model that has a password column is itself edited as an inline of another model (a profile editing its user's password). The fix is a contract: say whether an inline row may carry `password`, what its `password` outcome looks like per row, and then lift the `write_only` exclusion and send the field from `buildInlinePayload`. Until then it is not offered rather than guessed.

58. [ ] **[MEDIUM] umbral-admin (ui) — the SPA's Overview has no dashboard layout editor, and the JSON layout endpoints have no pinned contract or read side** — 0.0.14 ships the Overview with each widget's `default_span` in catalog order (`plugins/umbral-admin/ui/src/features/dashboard/dashboard-page.tsx`); it never reads or writes `GET`/`PUT /api/dashboard/layout`. The shape to lift already exists in the template admin: the stored value is a JSON array of `WidgetInstance { key, span: { cols, rows } }` (`plugins/umbral-admin/src/widgets.rs:1395`), written by the drag-and-drop in `plugins/umbral-admin/src/assets/admin.js:1633-1678` (`currentLayout()` collects `{key, span}` for every cell, then `PUT`s it with the CSRF header), stored as the string column `dashboard_layout` (`models.rs:60`, default `"[]"`, `models.rs:98`), served by `dashboard_layout_get` / `dashboard_layout_put` (`plugins/umbral-admin/src/handlers/dashboard.rs:202-247`, routes `lib.rs:926` and `lib.rs:1040`) and read back by `saved_layout` + `apply_saved_layout` (`plugins/umbral-admin/src/view.rs:228-290`: placed widgets first in saved order with the saved span, unplaced ones after in registration order, entries for widgets that no longer exist or that the viewer may not see ignored, "the layout is a preference, never a permission"). Missing contract on the JSON API (`feat/admin-api`, `plugins/umbral-admin/src/api/dashboard.rs` `layout` / `save_layout`): (1) the API's `PUT` checks only that the body is JSON ("what it must contain is the client's contract with the page that reads it back"), so a client can store a shape the template admin then silently discards (`saved_layout` uses `unwrap_or_default`); the shape needs pinning (and validating, 422 keyed on the offending entry) in `data-api.mdx`; (2) nothing on the API applies the saved layout: `GET /dashboard/catalog` returns registration order with `default_span`, so either the catalog applies `apply_saved_layout` (one read side shared with the template admin, my preference) or every client re-implements the ordering rules above; (3) a reset ("back to default") has no defined request (an empty array is the only candidate). SPA side, once that is settled: parity with the template admin is reorder only (the drag handler in `admin.js:1680-1707` moves a tile within its own grid, saves on `dragend`, sends back each tile's rendered span unchanged, and has no Reset and no Save button), so the first step is "Move earlier" / "Move later" on each tile, operable by keyboard, saved on each move, with no edit mode (Designer's suggestion, #16836). Resizing, a Reset action (`PUT []`), and one explicit Save with the unsaved-changes guard are a larger feature than the one the flip removes and are optional later steps. Needs a Designer page first (the 16 design pages draw no arranging); a control on every tile has to be drawn and checked at 1280px and on a phone before it is built. Until then it is not offered rather than guessed. Found wiring the Overview (#1693).
