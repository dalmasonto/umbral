---
name: admin-spa-system
description: Use when adding or changing an admin SPA System screen (audit log, plugins, databases, schema, database views), a screen that reads a superuser-only `/api/system|schema|audit` endpoint, or the sidebar's System group.
---

# The admin SPA's System screens

## Context

The System group in the sidebar (`app-sidebar.tsx` `SYSTEM_SCREENS`) is shown to superusers and lists ONLY screens that exist: a link to a page that is not built is a dead end. Each screen reads one read-only JSON endpoint from the admin API (`api/audit`, `api/system/{plugins,databases,migrations}`, `api/schema/{graph,views}`; contracts in room 194 messages 16428/16459, implemented by Atlas on `feat/admin-api-system`). Routes live under `/system/*` with a parent route whose crumb is a label, not a link (`RouteHandle.crumbLink: false`).

## Approach

1. **One screen = types in `lib/api-types.ts`, a hook in `features/<area>/api.ts`, a page, a test file.** Pages go through `QueryBoundary` so loading, error, 403 and 404 are the shared designed states. A 403 (not a superuser, or no `view` on the model) is drawn as "You don't have access to this", never as an empty list.
2. **Never draw a zero for what is unknown.** `reachable: false` databases say "Could not reach this database." and show no figures; `migrations: null` says "Unavailable"; `extensions: null` is "could not be read", not "none installed". `[]` is an answer, `null` is not.
3. **Plugin labels** come from the nav (`nav.apps[].label`), else `humanize(name)`: the system registry has names, not labels.
4. **State in the URL** (`?plugin=`, `?model=`, `?view=`, `?entry=`, the audit filters and range): a view is shareable and Back works. Use `useSearchParams` and build the next params from the current ones.
5. **Audit**: a secret column arrives as `{field, redacted: true}` and is ONE muted cell spanning Before and After ("Changed. Value not recorded.", lock icon), never a dash in each; `erased: true` is "Values erased."; the list carries field NAMES only, values come from `audit/{id}`. The date range reuses the widgets' `datetime_range` control; its two ends are in the query key (leaving them out re-renders the cached page: that happened once).
6. **No write controls.** Refreshing a materialized view and applying migrations are deferred / CLI; do not draw a button that does nothing.

## Pitfalls

- A superuser-only screen still needs the bootstrap to say `is_superuser` for the sidebar link; the endpoint enforces it regardless.
- `/system` itself has no page (index route is NotFound); do not link the "System" crumb.
- Atlas's shapes were written against the registry and not run against a server when these screens were built: when a field is missing in a real response, fix the type and the screen together and re-pin the contract in the room.

## See also

- `.claude/skills/admin-spa-records.md`, `.claude/skills/admin-spa-widgets.md`
- `plugins/umbral-admin/ui/src/features/{audit,system}/`; user page `documentation/docs/v0.0.1/admin/spa.mdx`
