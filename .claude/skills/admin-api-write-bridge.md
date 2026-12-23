---
name: admin-api-write-bridge
description: Use when changing how the admin JSON API (POST/PATCH on /api/models/{table}) writes records or inline rows. The API translates JSON into the form pairs `write::save_parent_and_inlines` takes; this explains the translation, the PATCH-partial tricks, and what each guard is for.
---

# The admin JSON API writes through one form-shaped pipeline

## Context

`POST/PATCH /api/models/{table}[/{id}]` (`src/api/records.rs`, inline rows in `src/api/inline_rows.rs`) do not build SQL themselves. They translate a JSON body into the `(field, value)` pairs a form carries and call `write::{create,update}_parent_and_inlines_pub`, which wrap `write::save_parent_and_inlines`: parent INSERT/UPDATE + inline children + M2M, one transaction. The readonly/`noform`/`noedit`/privileged guards, the audit log and atomicity live there, once. (The server-rendered admin used to be the other caller of that pipeline; it is gone, and the form shape stayed because the ORM's `update_form*` takes it.)

## Approach

1. **Translate** (`records::plan`): per body key, decide write / silently skip / refuse. Skip = pk, readonly, `noedit`/`noform`, auto-stamped (so a client can echo a record back). Refuse = unknown or hidden (secret/private) column, with the SAME message for both so a secret column is never confirmed to exist.
2. **Validate** with `view::validate_form_in` (the form's own rules), then adjust for JSON: drop the error for an RFC 3339 instant (the form check only knows the `datetime-local` shape; the write path parses RFC 3339), and for PATCH keep only errors on fields the body names.
3. **Check references** (FK and M2M ids must exist) so a bad id is a field error, not a database error.
4. **Save** via the `*_pub` wrapper; map `AdminError` to `ApiError` in `write_failure` (UNIQUE -> 422 on the column, FK violation on delete -> 409).

## PATCH is partial: three things the form path gets wrong for JSON

- An absent key keeps its value. `DynQuerySet::update_form*` only writes columns present in the map, so just do not put absent keys in the map.
- An absent many-to-many field means "nothing selected" to the form path: `apply_m2m_selections_in_tx` REPLACES every relation of the model it is given. Give it a clone of the `ModelMeta` whose `m2m_relations` is filtered to the relations the body names.
- `validate_form_in` reports an absent required field as an error; filter its result to the named fields.

## Inline rows

JSON `{"inlines":{"<child table>":[{id?,..,_delete?}]}}` becomes the formset pairs `inline-<table>-TOTAL`, `-<i>-id`, `-<i>-DELETE`, `-<i>-<field>` that `inlines::parse_inline_rows` reads. `<i>` is the array index, which is also the index in error keys (`inlines.<table>.<i>.<field>`). The row id is client input: `save_inlines_in_tx` pins child UPDATE/DELETE to the parent's FK, and the API checks ownership first to answer 422 on the row.

## Pitfalls

- **Never touch the pool inside the transaction.** `save_parent_and_inlines` opens one transaction; anything that reads through the ambient pool while it is open (the viewer's permission set, a lookup) takes a SECOND connection while the first holds the write lock. With a small pool and concurrent saves that is a deadlock that surfaces as `database is locked` in unrelated INSERTs about `busy_timeout` later. Decide authorization and look things up BEFORE `begin()`: `inlines::authorize_rows` does this for the inline rows' child permissions and `can_delete`. (A first version of #61 loaded the codenames inside `save_inlines_in_tx` and made `inlines_permissions` flaky.)
- `WritePlan::reject` collects every problem; only a server failure is an `Err` before `finish` turns the collection into the 422. Do not return early on the first error.
- A user may have `add`/`change` but not `view`: write answers then carry no `record` (`present` in records.rs).
- `registry.get()` is not a membership test (see `admin-registry-is-not-membership`).

## See also

- `plugins/umbral-admin/src/api/mod.rs` header ("Adding an endpoint"), `src/inlines.rs`, `src/write.rs`, `documentation/docs/v0.0.1/admin/data-api.mdx`.
