---
name: admin-spa-system
description: Use when adding or changing an admin SPA System screen (audit log, plugins, databases, schema, database views), a screen that reads a superuser-only `/api/system|schema|audit` endpoint, or the sidebar's System group.
---

# The admin SPA's System screens

## Context

The System group in the sidebar (`app-sidebar.tsx` `SYSTEM_SCREENS`) lists ONLY screens that exist (a link to a page that is not built is a dead end) and only those the viewer may open: each entry has `needs: keyof Capabilities`, read from `bootstrap.capabilities` (`audit_log` = may read the audit log, `system` = the other four screens), and the whole group is absent when nothing is left. Absent, never disabled. The list header's History button (`/system/audit?model=`) follows `capabilities.audit_log` the same way. Each screen reads one read-only JSON endpoint from the admin API (`api/audit`, `api/system/{plugins,databases,migrations}`, `api/schema/{graph,views}`; contracts in room 194 messages 16428/16459, implemented by Atlas on `feat/admin-api-system`). Routes live under `/system/*` with a parent route whose crumb is a label, not a link (`RouteHandle.crumbLink: false`).

**A plugin's name on screen is `PluginInfo.title`, not a derived one.** `GET api/system/plugins` sends `title` for EVERY plugin ("REST", "OAuth", "Row-level security", else the key in title case), so the Plugins screen names a plugin by it, including one that owns no model and so has no sidebar label; a name the registry does not list (a dependency never registered) is shown as the key it was given, never invented. The Schema, Database views and Databases screens still read the sidebar's labels (`nav.apps[].label`, the same words) and fall back to `humanize(name)`: they name plugins that OWN models, which the nav always labels, so the fallback only runs for a model the nav does not list. A new field on the plugins payload goes through the strict checker (`systemPlugins`), the test factory in `plugins.test.tsx` (whose default title mirrors the server's key-in-title-case rule), and the fixture `system.plugins`.

## Approach

1. **One screen = types in `lib/api-types.ts`, a hook in `features/<area>/api.ts`, a page, a test file.** Pages go through `QueryBoundary` so loading, error, 403 and 404 are the shared designed states. A 403 (not a superuser, or no `view` on the model) is drawn as "You don't have access to this", never as an empty list.
2. **Never draw a zero for what is unknown.** `reachable: false` databases say "Could not reach this database." and show no figures; `migrations: null` says "Unavailable"; `extensions: null` is "could not be read", not "none installed". `[]` is an answer, `null` is not.
3. **Plugin labels** come from the nav (`nav.apps[].label`), else `humanize(name)`: the system registry has names, not labels.
4. **State in the URL** (`?plugin=`, `?model=`, `?view=`, `?entry=`, the audit filters and range): a view is shareable and Back works. Use `useSearchParams` and build the next params from the current ones.
5. **Audit**: a secret column arrives as `{field, redacted: true}` and is ONE muted cell spanning Before and After ("Changed. Value not recorded.", lock icon), never a dash in each; `erased: true` is "Values erased."; **`after_unavailable: true`** (always present, `false` for an ordinary event; `erased` wins, Builder #16881) means the new values were not recorded: `AfterUnavailableNote` once above the changes (warning icon, text in ink), and each change arrives as `{field, before}` with NO `after` key, drawn as "Not recorded" in muted text; the test is `"after" in change`, NEVER `after === null` (a real `after: null` is an emptied field and still shows as the dash); a marker with no fields is the note alone, no empty table; History and the list rows carry nothing for it (Designer #16886); the list carries field NAMES only, values come from `audit/{id}`. The date range reuses the widgets' `datetime_range` control; its two ends are in the query key (leaving them out re-renders the cached page: that happened once).
6. **The audit entry is a sheet, not a panel** (the human's ask, room 194 #17839): `AuditSheet` (`features/audit/audit-detail.tsx`) is a `Sheet` with the record sheet's classes (`md:w-[60vw] md:max-w-5xl`) and `useFocusReturn` (`components/use-focus-return.ts`, shared with `RecordSheet`: Esc, Close or a click outside puts focus back on the row, K1). The list keeps its full width behind it (`AUDIT_SHEET_FITS` measures that). Radix wants a `SheetTitle` in every state: the record heading is the title once the entry is here (`SheetTitle asChild` on the `h2`), an sr-only one while it loads or fails. The footer's Close is `onClose` itself, the X in the corner is the sheet's own.
6. **No write controls.** Refreshing a materialized view and applying migrations are deferred / CLI; do not draw a button that does nothing.

## Pitfalls

- The sidebar follows `bootstrap.capabilities`, never `is_superuser` (the audit log is permission-gated, not superuser-only: gaps8 #68/#79); the endpoint enforces its own rule regardless.
- **A model reference carries `target: "model" | "audit" | "none"`, decided by the server** (system/plugins `models[]`; schema/graph `nodes[]` and each edge's `from_target` / `to_target`; schema/views rows; an audit event's `model`, `record` and `actor`; Atlas's `catalog::target_of`, documented in `system-api` "Where a link goes"). `EntityRef` takes it: `model` = the list, `audit` = System → Audit log, `none` = `EntityLink` draws plain text (same ink, no underline) plus the caption "Read through each record's History."; `entityPath` THROWS for `none` (a record of an `audit` table links to its entry, `/system/audit?entry=<id>`; a record of a `none` table is plain text). A model that is not `model` is never the schema centre (`modelsInScope`) and has no Open records. Absent means `model`. `design-rules.test.ts` fails if any UI source names `umbral_audit` or `admin_audit_log`: never branch on a table name.
- `/system` itself has no page (index route is NotFound); do not link the "System" crumb.
- Atlas's shapes were written against the registry and not run against a server when these screens were built: when a field is missing in a real response, fix the type and the screen together and re-pin the contract in the room.

## See also

- `.claude/skills/admin-spa-records.md`, `.claude/skills/admin-spa-widgets.md`
- `plugins/umbral-admin/ui/src/features/{audit,system}/`; user page `documentation/docs/v0.0.1/admin/spa.mdx`
