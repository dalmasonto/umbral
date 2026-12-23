---
name: admin-custom-views-and-widget-permissions
description: Use when adding/modifying admin custom views (AdminPlugin::view / AdminView), dashboard widgets, or the widget permission gates — explains how a "custom view" is wired and how widget permissions are enforced across the views endpoint, the data endpoint, the export and the sidebar.
---

# umbral-admin custom views + widget permissions

## Context
`AdminPlugin::view(AdminView::new("reports/sales","Sales").section(...))` registers a widget page. The single-page admin draws it at `{admin_base}/views/reports/sales`, from the JSON of `GET {admin_base}/api/views/reports/sales`. It's "a dashboard at any path": it reuses the existing widget system rather than introducing a parallel one. The server-rendered admin (`{base}/custom-views/<path>/`) is gone; `legacy_redirect` answers that old URL with a 308 to the new page. This skill maps the wiring so you don't re-discover it.

## How a custom view is wired (all in `plugins/umbral-admin`)
1. **`AdminView`** (`src/views.rs`) — builder. NOTE the setter/accessor split: setters are `with_subtitle/with_icon/with_group/with_permission/hide()/section()/add_sections()`; accessors are the BARE names (`path/slug/title/subtitle/icon/group/permission/hidden/sections`). Rust forbids a same-name setter+accessor (E0592) — that's why setters carry `with_`/`hide`. `slug()` == the normalized path.
2. **Registration** (`src/lib.rs`) — `AdminPlugin.custom_views: Vec<AdminView>`; `.view()/.views()` builders. In `routes()`, each view's section widgets are **flattened into the same flat `catalog: Vec<Widget>`** that backs `AdminState.widget_catalog`, so the existing `GET {base}/api/dashboard/widgets/{key}/data` endpoint serves them with zero new plumbing. Dup widget keys → `tracing::warn!` (keys are global). `resolved_custom_views()` drops empty and duplicate paths (the views endpoint finds a view by its path, so two on one path would be ambiguous).
3. **The views endpoint** (`src/api/custom_views.rs`) — `gate::staff` → 404 for an unknown path → 403 unless `permcheck::has_codename(user, view.permission())` → each widget as a dashboard catalog entry, a widget the viewer may not see ABSENT, a section left empty absent. A view hidden from the sidebar (`.hide()`) is still served: hidden is about navigation, not access. Fixtures: `ui/src/__contracts__/views.*.json`.
4. **Sidebar** (`src/view.rs::view_groups`, served by `api/nav.rs` and `api/system.rs`) — non-hidden, permission-filtered views grouped by `.with_group()` (default "Pages"). An entry is `{path, label, icon}`; the client builds the link. `urls::admin_view_url` is public (`umbral_admin::admin_view_url`) so a plugin can link to a view without knowing where the admin is mounted.

## Widget permissions — enforcement points (all use one rule)
Permission is a codename string checked via `permcheck::has_codename(user, code)` (graceful no-op → `true` when `PermissionsPlugin` absent; `SUPERUSER_ONLY_PERMISSION` always needs a superuser). There are TWO permission sources:

- **Sources:** a view's `.with_permission(code)` (gates the whole view) AND a widget's own `Widget::permission: Option<&'static str>` field (gates one widget anywhere).
- **One rule:** `dashboard::can_view_widget(state, user, widget)` applies both (`state.widget_gates` maps `widget_key → view_codename`, built at `routes()` for custom-view widgets, then the widget's own `permission`). The catalog, the data endpoint, the CSV export and the views endpoint all ask THIS function — three copies of it is how one of them quietly drifts into the way around the other two (gaps7 #132).
- **The data endpoint is the load-bearing gate** — the views endpoint and the sidebar are UX; `GET /api/dashboard/widgets/{key}/data` is the real boundary (a staff user can hit it directly).

## Why the data-endpoint gate matters
The final review of #76 caught that gating the PAGE while leaving the widget-DATA endpoint on staff-only leaks the data (`gate the door, not the window`). If you add any new widget-data surface, gate it the same way. "Secure by default" (CLAUDE.md) is why all of these sites exist.

## Pitfalls
- Adding a widget to a view but forgetting it lands in the GLOBAL `widget_catalog` — a duplicate key silently resolves to the FIRST match (dashboard wins); watch the dup-key warn.
- `cargo fmt -p umbral-admin` reformats the WHOLE crate if the committed code isn't rustfmt-canonical; `git restore` unrelated churn before committing. Never bare `cargo fmt`.
- gaps3 #6-8 are SHIPPED: the catalog endpoint filters by `widget.permission`; permission checks are batched via `join_all`; view-path validation drops duplicates.

## See also
- `docs/superpowers/specs/2026-07-01-admin-custom-views-design.md` (historical: it describes the server-rendered page that was replaced)
- `.claude/skills/admin-spa-widgets.md`
- CLAUDE.md → "Plugins use the ORM" + "Secure by default" + "Fix, don't patch".
