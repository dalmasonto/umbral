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

<!-- Numbers 30-50 are reserved by other branches (see room #16296); Codex's block is 51-55. -->

51. [ ] **[MEDIUM] umbral-core (api_error) / umbral-rest / umbral-admin — two JSON error envelopes in one framework**
    - Core's `ApiError` (`crates/umbral-core/src/api_error.rs:151-155`, `:178-181`) answers with a FLAT body: `{"error": "…", "code": "…"}` for a single message and `{"code", "field_errors", "non_field_errors"}` for validation. `umbral-rest` (documented at `plugins/umbral-rest/src/lib.rs:76`), the admin Data API (`plugins/umbral-admin/src/api/error.rs`) and `umbral-security`'s CSRF rejection for JSON clients all use the NESTED `{"error": {"code", "message", "fields", "non_field"}}`. A client talking to a user handler that returns core `ApiError` and to the admin or REST gets two different shapes for the same kind of failure.
    - Not fixed in 0.0.14: changing core's body shape breaks every user handler that returns `ApiError` and every client parsing it.
    - Fix (after 0.0.14): emit the nested envelope from core `ApiError`, keep the flat keys alongside it for one release with a deprecation note, then drop them. Test: one request per surface asserts the same `error.code` / `error.message` path.
    - *(src: Builder, room #16296, decision to defer; found while building the admin Data API)*

52. [ ] **[LOW] umbral-admin — logic duplicated between the template admin and the Data API; collapse it when the templates are removed at parity**
    - The JSON API reuses the template admin's helpers where it could, and adds sibling copies where editing the template-side symbol was too risky for the rollout (GitNexus: `require_staff` CRITICAL with 36 callers, `save_parent_and_inlines` HIGH, `dispatch_action` has inline gates). When the template handlers are deleted at parity, the API modules must become the single copies. Pairs to collapse:
        - `auth::require_staff` (`plugins/umbral-admin/src/auth.rs`) and `api::gate::staff` (`src/api/gate.rs`);
        - the viewer-codename loading inline in `view::sidebar_apps` (`src/view.rs:55`) and `permcheck::viewer_codenames` (`src/permcheck.rs`);
        - the three inline action gates in `handlers::actions::dispatch_action` (`src/handlers/actions.rs:162`) and `api::actions::permitted` (`src/api/actions.rs`), plus `descriptors_for` and `api::actions::descriptor`;
        - `handlers::list::resolve_fk_label` (`src/handlers/list.rs:31`) and `api::labels::label_for_row` (`src/api/labels.rs`);
        - `rows::count_rows_filtered` / `fetch_rows_paged` and `rows::list_queryset` (they share `apply_active_filters`, so the column gating is not duplicated).
    - Also check `registry::AdminRegistry::apps` (`src/registry.rs:116`): an explicit `AdminPlugin::register(..)` records the plugin as `"admin"` (`:78-93`), and `apps()` then groups the model under an `admin` app and filters on `admin.view_<table>`, while the CRUD handlers enforce `<owning plugin>.view_<table>` from `discovery::find_model`. From reading the code (not executed): with `PermissionsPlugin` installed, a non-superuser holding `app.view_post` would not see an explicitly registered `post` in the template sidebar. The Data API's `nav` derives its flags from the owning plugin so it is not affected.
    - Fix: at the parity flip, delete the template-side copies in the same change and keep one implementation per row above; add a template-sidebar test for the explicit-registration case if the template admin outlives the flip.
    - *(src: admin Data API work, #1692)*

53. [ ] **[MEDIUM] umbral-admin — the older JSON routes do not speak the Data API envelope**
    - `GET/PUT /api/prefs`, `/api/dashboard/{catalog,layout,widgets/{key}/data,widgets/{key}/export.csv}`, `/api/palette`, `/api/palette/search` and `/api/{table}/{field}/options[/resolve]` answer an unauthenticated request with a 303 to the HTML login page and a non-staff one with plain text, because they use `auth::require_staff`. A `fetch()` from the single-page admin cannot act on either. `handlers::prefs` also hard-codes `"/admin/api/prefs"` as the `next` path (`src/handlers/prefs.rs`), which is wrong under `AdminPlugin::at(..)`.
    - Fix: move each onto `api::gate::staff` and the `ApiError` envelope (one handler per commit, GitNexus impact first, existing tests updated to the new status/body), keep the old paths as aliases, and align the options routes to `/api/models/{table}/{field}/options[/resolve]`.
    - *(src: admin Data API work, #1692, slice 11 of the plan)*

54. [x] **[MEDIUM] umbral-admin — `ActionResult::OpenSheet { id: i64 }` cannot name a String or UUID primary key** — archived in `planning/archive/gaps8-done.md` (2026-12-23).

55. [ ] **[LOW] umbral-admin — actions cannot take input (a reason, a date, a choice)**
    - `Action` handlers receive only `ActionInvocation { ids, username, table, pool }` (`plugins/umbral-admin/src/config.rs:98-111`) and an `Action` declares no fields, so `confirm` is a yes/no question. "Archive with a reason", "Reschedule to a date" or "Assign to a user" have to be hand-built as custom pages. The Data API's action catalog and runner (`POST /api/models/{table}/actions/{key}`) therefore carry no inputs in 0.0.14.
    - Fix: let an action declare fields (`Action::with_fields(..)`, the same field spec the schema uses), surface them in the catalog as `fields: [...]` so the confirm dialog can render a small form, validate them in the runner BEFORE invoking the handler (422 `fields.<name>`), and pass the validated values to the handler on `ActionInvocation`. Test: a required field omitted gives 422 and the handler is never called.
    - *(src: Builder #16348, point 4; deferred past 0.0.14 by design)*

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

78. [ ] **[MEDIUM] umbral-admin — a model's `password_field` cannot be written through the Data API**
    - The template admin creates a user with a password (`rows::insert_row_in_tx` hashes the posted plaintext with argon2) and changes one through `change_password_handler`. The JSON record endpoints refuse the configured `password_field` by name, because the column is secret and the form path's confirm flow does not map onto a JSON body. The single-page admin therefore cannot create a usable user.
    - Fix (Builder #16555, in 0.0.14): create accepts write-only `password` and `password_confirm` (mapped onto the template's `<col>` / `<col>_confirm`, required when the column is not nullable); a PATCH refuses `password` and points at a new `POST /api/models/{table}/{id}/password` (`{ password, password_confirm }`, `change` on the model, the same argon2 path and checks as `change_password_handler`). Never echoed, never in an audit value (`"changed"`). Tests: set, then log in with it; never returned; the audit row carries no value.
    - *(src: admin Data API record endpoints, #1692; Builder #16555)*

79. [ ] **[HIGH] umbral-admin — an admin password change does not end the target user's sessions**
    - `handlers::sheet::change_password_handler` updates the hash and logs "changed password", nothing more. A staff password reset is often the response to a compromised account, and every session that account already holds stays valid until it expires.
    - Fix (Builder #16555, in 0.0.14): after the hash is written, revoke the target user's sessions with the revocation primitive from the #32 work (`destroy_user_except`), for both the template route and the new API route: all of the user's sessions when an admin resets someone else's password, all but the current one when changing one's own. A store that cannot revoke logs the same WARN #32 added; the change still succeeds. Coordinate the call shape with Fixer. Tests: a second live session of the target user stops working after the change; the admin's own session survives a self-change.
    - *(src: admin password change, #1692; Builder #16555)*

80. [ ] **[HIGH] umbral-core (orm) — an `#[umbral(audited)]` model written through the admin's form paths records nothing to `umbral_audit`**
    - `DynQuerySet::insert_json`, `update_json`, `delete` and the typed `QuerySet` call `audit_snapshot` (before-image) and `audit::record*`; `DynQuerySet::insert_form`, `insert_form_in_tx`, `update_form` and `update_form_in_tx` (`crates/umbral-core/src/orm/dynamic.rs`) contain no audit call at all. Those four are what the admin writes with, in the template admin and in the Data API (`rows::insert_row_in_tx` / `update_row_in_tx`, inline rows included), and the admin crate never calls `audit::record` itself. So REST writes to an audited model are audited and **admin writes are not**: the Audit log screen is empty for exactly the edits a human makes all day, and an empty result reads as "nobody changed this". The core test (`audit_trail.rs`) says it covers "both write paths" but drives `insert_json`, which is how this slipped through.
    - Range (Scribe, read from the tags): `audited` first ships in `umbral-v0.0.7` (`a4376948`), and the four form paths have no audit call at `0.0.7`, `0.0.13` and HEAD, so every release from 0.0.7 through 0.0.13.
    - Fix (Builder #16689, owner Fixer, **in 0.0.14**, release-blocking, after the F4 write commit lands because it edits the same functions): wire the snapshot and `record` (tx-bound for the `_in_tx` variants, exactly like `insert_json` / `update_json`, so the audit row rolls back with the write) into all four, applying the same write-set rule for secret columns (`"changed"`, no value). Tests: a core test that drives each of the four form paths on an audited model and reads `umbral_audit` back (create, update, a no-op update that records nothing, a rolled-back `_in_tx` write that records nothing); an admin test that creates and edits an audited model through the Data API and finds the rows.
    - *(src: found by `tests/api_trail_tables.rs` while building the audit-trail rule, #1692; Alpha #16682, Scribe #16692)*

81. [ ] **[LOW] umbral-admin — a widget declaring `WidgetFilter::datetime_range()` has no control in the template admin**
    - `WidgetFilterKind::DateTimeRange` writes `?start=` and `?end=` (RFC 3339 instants with an offset, read by the same parser as `GET audit`; it was `from`/`to` in a draft that never shipped, unified by the Builder's ruling #16783, and made strict by #16802). The single-page admin draws the control; the template admin's filter strip (`templates/_macros/widgets/filters.html`) has no branch for the kind, so a widget that declares one shows no control there and its window can only be set by editing the URL. A plain `<input type="datetime-local">` is not an honest fix: it sends a naive local time, which the server now refuses (a `422`) rather than read as UTC.
    - Fix: either draw the control with the browser's UTC offset appended (a small script in `admin.js`), or leave the template admin without it and say so in the widget docs until the template admin is removed. Test (if drawn): picking a window in a non-UTC browser zone filters to that window.
    - *(src: admin Data API dashboard slice, #1692)*

82. [ ] **[HIGH] umbral-admin — admin writes carry no actor and no source into the audit trail**
    - `umbral_audit.actor` is read from the request's `RouteContext` user (`route_context::current_user_id()`) and `source` from `with_audit_source(..)`; both are ambient, not part of the write. Nothing in the admin set either (`git grep` of `route_context`, `route_context_scope`, `with_audit_source` in `plugins/umbral-admin/src` found nothing), and only `umbral-rest` scopes the caller (`as_user`, for `auto_user`). So once the core audit fix (gaps8 #80) records admin writes, an admin edit would read "nobody, from nowhere" unless the application happened to install its own route-context resolver that finds the user.
    - Fix (Builder #16699, in 0.0.14, owner Codex, in the admin and not in core): `write_scope(user_id, fut)` runs a write inside the existing routing context extended with the signed-in user (a tenant or session variable the application set survives) and `with_audit_source("admin", ..)`. It is applied by ONE router layer over every request that can change data (any method but GET, HEAD, OPTIONS), so the template admin and the JSON API cannot differ and a route added later is covered by construction; reads are untouched. Tests: an action run through the API runner and through the template dispatcher sees the signed-in user and source `admin` (two users in turn, never each other's); an audited write made inside an action records that actor and source. Once #80 lands, a guard test over every admin write route (create, update, delete, inline rows, bulk, action, password change) finds an audit row with the signed-in user and `source = "admin"`.
    - *(src: Atlas #16697, Builder #16699)*

83. [ ] **[MEDIUM] umbral-admin — the Data API and the single-page admin agree only because someone read the other side's code**
    - Two silent wire mismatches were found only by reading the server's serializer against the client's types: a list facet's `values` (distinct stored strings, or `null`, not `{ value, label, count }` objects) and an action's `variant` (`"danger"`, not `"destructive"`, which left a destructive action without its danger styling and a custom danger action with no confirm text able to run unasked). Nothing in either test suite could have caught them: the server tests assert the server's own shape and the client tests assert the client's own types.
    - Fix (Builder #16752, before the final merge): contract fixtures. A generator test (`tests/api_contracts.rs`, a fixed fixture app on a fresh database so ids are deterministic) writes representative real responses (bootstrap, nav, schema, list with facets, record, actions catalog, runner result, history, options, dashboard, error envelopes, and the system and audit endpoints Atlas adds) as JSON to `plugins/umbral-admin/ui/src/__contracts__/`, normalising only what is volatile (timestamps, tokens). It regenerates with `UPDATE_CONTRACTS=1` and otherwise fails when a file differs, so server drift fails a server test; the UI's Vitest suite parses every fixture through its real types and parsers and fails on an unknown or missing field or enum value, so client drift fails a client test. Defence in depth for the worst case (Builder #16755): `requires_confirm` is decided on the server, so a `danger` action asks first whatever the UI reads.
    - *(src: Antigravity #16742/#16749, Builder #16752)*
