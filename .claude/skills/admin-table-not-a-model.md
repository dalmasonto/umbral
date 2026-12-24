---
name: admin-table-not-a-model
description: Use when a table must not appear in the admin as a model (sidebar, search, Schema picker, per-model routes), or when a payload names a table whose `target` is "none" and needs a note saying why. Triggers on "hide X from the admin sidebar", "User preferences shows up as a model", "target none caption".
---

# A table the admin does not serve as a model

## Context

The admin lists every registered model by default. Some tables are the admin's own bookkeeping or an evidence trail, and shown as a model they are a puzzle (a `User ID 1` column, raw JSON) or a hole (staff could edit the audit log). 2026-12-24 (#18911) `admin_user_pref` was one of these; the audit trails (`umbral_audit`, `admin_audit_log`) already were.

## Approach

ONE rule, in `plugins/umbral-admin/src/discovery.rs`. Do not add a second mechanism (a flag on the model, a filter in one screen): every surface must ask the same question or they drift.

1. Put the table in a list there: `TRAIL_TABLES` (evidence the admin records into) or `OWN_STATE_TABLES` (what each person chose in the admin). A new kind gets its own list and is added to `is_unserved_table`, the one predicate.
2. These already ask `is_unserved_table`, so nothing else changes: `find_model` (404 on every per-model verb, the JSON API and the template admin), `browsable_models` (command palette `GET search`, the dashboard's model counts), the registry (`register` drops an explicit registration with a warning, `apps` leaves it out of the sidebar), and `catalog::target_of` (which makes it `"none"`, so the Schema picker, whose `modelsInScope` keeps only `"model"` targets, leaves it out).
3. The table stays a NODE in the schema graph and a name on the plugin screen: `discover_models()` is for places that must show the table as what it is.
4. `"none"` needs a reason a person can read. `catalog::target_note_of(table)` returns it (`Some` for exactly the `"none"` tables), and `catalog::add_target_note(&mut value, "target_note", table)` puts it in a payload: `target_note` next to `target`, `from_target_note` / `to_target_note` next to an edge's `from_target` / `to_target`. Present only when the target is `"none"`. Carried by: `schema/graph` nodes and edges, `schema/views`, `system/plugins` models, the audit event's `model` (not `record`, not `actor`). A new payload that names a model with a `target` must call it too.
5. Tests: `tests/api_trail_tables.rs` and `tests/api_own_state_tables.rs` (404 on every verb with rows unmoved, nav, search, graph node plus note, plugin screen, and that the person's own controls still work). Contract fixtures that move: `nav.json`, `schema.graph.json`, `system.plugins.json`; regenerate them ALONE in their own commit and tell the UI owner (the strict contract check requires a note exactly when the target is `"none"`).

## Why

The first idea, `#[umbral(internal)]`, only closes REST: `AdminUserPref` already had it and still showed in the sidebar. The trail rule already covered every other surface, so the fix is one more list, not new plumbing. The client used to hard-code "Read through each record's History." for every `"none"` model, which is false for preferences, so the server now says it.

## Pitfalls

- Existing tests encode the old rule: `api_audit.rs` (`expected_target`), `api_catalog.rs` (the graph nodes loop) and `api_admin_create_flag.rs` (the preferences create used to expect the model's own 403, it is now a 404). Search for `admin_audit_log` in `tests/` when you add a table.
- A seed row shared with another test of the same binary moves under you: one test seeded `user_id 1`, the `PATCH prefs` test wrote the same row, and "a row moved" failed. Seed a user nobody else writes.
- Removing the only browsable model of a plugin removes its whole sidebar group (the "Admin" group left `nav.json`). That is right, but say so to the UI owner.

## See also

- `admin-spa-contracts.md` (fixture regeneration with `UPDATE_CONTRACTS=1`)
- `documentation/docs/v0.0.1/admin/system-api.mdx` ("Where a link goes")
