---
name: admin-registry-is-not-membership
description: Use when an admin endpoint must decide whether a model "is in the admin", what its sidebar label is, or which plugin owns it. AdminRegistry::get() holds only EXPLICIT registrations; every discovered model is in the admin by default.
---

# `AdminRegistry::get()` is not a membership test

## Context

You are writing admin code (an API endpoint, a nav filter, a "related records" list) and you reach for `state.registry.get(table)` to answer "is this model in the admin?" or "what is it called?". `get()` returns `None` for any model the developer did not register explicitly with `AdminPlugin::register(AdminModel::new(..))`. That is most models.

## Approach

- **Membership:** every model in `umbral::migrate::registered_models()` is in the admin. Walk `discovery::discover_models()` (one pass, `Vec<(owner_plugin, ModelMeta)>`), not `find_model` per table (it clones every model's metadata per call). `AdminRegistry::apps(user, codenames)` is the same set, grouped for the sidebar.
- **Label:** `state.registry.label_for(&meta)` (explicit label, else the default `apps()` synthesises from `meta.display`). Never re-derive it, or two endpoints will name one model differently.
- **Owner plugin (permission codename prefix):** the owner from `discover_models()` / `find_model`, NOT `AdminRegistration::plugin`. An explicit `register(..)` records the placeholder plugin `"admin"`, so `<reg.plugin>.view_<table>` is a codename that does not exist and the model is wrongly hidden or mis-grouped.
- **Permission:** `AdminPerms::for_viewer(codenames.as_ref(), owner, table)`.

## Why

Two shipped bugs came from the same misreading: the sidebar grouped an explicitly registered model under a phantom `admin` group and gated it on a non-existent codename, and the record document's `reverse` list was empty because it skipped every model `get()` returned `None` for. Both passed review because `get()` reads like a lookup.

## Pitfalls

- `registry.get(&table)` returning `Some` means "customised", not "present". Use it only to read customisation (icon override, explicit label).
- `AdminRegistry::all()` is also explicit-only.

## See also

- `plugins/umbral-admin/src/registry.rs` (`apps`, `get`, `label_for`), `src/discovery.rs`, `src/api/nav.rs`, `src/api/records.rs::reverse_relations`.
