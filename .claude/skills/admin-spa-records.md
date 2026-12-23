---
name: admin-spa-records
description: Use when changing how the admin SPA shows or edits ONE record (the Sheet, the full-page record, field editors/displays, the save payload, the unsaved-changes guard) or adding a field renderer / widget name.
---

# The admin SPA's record surface

## Context

A record opens in a wide right Sheet over its model's list (`?record=7`, `&mode=edit`, `?mode=create`) and also as a full page (`/models/:table/:id`, `?mode=edit`). Both render ONE component, `RecordSurface` (`ui/src/features/records/record-surface.tsx`); they differ only in the `RecordNav` they pass (what Close / Edit / Cancel navigate to) and the elements that name them (`SheetTitle` vs `h1`). Fields come from `GET /models/{t}/schema`; the record from `GET /models/{t}/{id}`; writes are `PATCH`/`POST` with `{field: value}`.

## Approach

1. **Add or change an editor** in `fields/registry.ts`: `FIELD_RENDERERS[kind or widget name] = { Edit, Display, wide? }`. `rendererFor(field)` looks up `field.widget` first, then `field.kind`, then falls back to text and `console.warn`s once. `Display` receives the API value (for m2m, the doc's link list); `Edit` receives the FORM value and `onChange`. `Cell` (the table cell) is reused by `CellDisplay` for compact kinds, so a new kind usually needs one `Cell` case and one registry line.
2. **Form values are not API values.** `field-codecs.ts` converts per kind, as pure functions: a number is text while typed, a relation keeps the link the server named, a datetime is the viewer's local `YYYY-MM-DDTHH:mm`, JSON is text. `toApiValue` returns `{ok:false,message}` (invalid JSON, a date that is not one) and `value: undefined` meaning "leave this field out". Add a kind in BOTH directions plus a codec test.
3. **What gets sent** is `form-state.ts::buildPayload`: an existing record sends only changed fields (so an untouched field is never rewritten); a new one sends every field with a value. `sortServerErrors` puts a 422's `fields.<name>` under that control and everything else (unknown names, `non_field`) in the top alert, so nothing the server said is dropped.
4. **The unsaved-changes guard** is a router blocker (`use-leave-guard.ts`), not a close handler: closing, Esc, another record, a breadcrumb/sidebar link and Back all become navigations and are held while the form is dirty (`DiscardDialog`); `beforeunload` covers the tab. After a successful save or delete call `guard.allow()` BEFORE the navigation so it does not ask about work it just finished. Do not call `allow()` when no navigation follows ("save and continue editing"): the flag would let the next unrelated navigation through.
5. **Relation filters** (`features/models/relation-filter.tsx`, wired in `list-toolbar.tsx`): a facet with a `relation` and no `values` is chosen by searching `/models/{listed table}/{field}/options`, ONE record at a time (`filters[field] = [id]`; the server's multi-value filter semantics for a foreign key were never pinned, and a reverse-relation link already sends one id). A chip on a related field names the record through `useRecord(related, id)` (shared with the Sheet's cache; a record the viewer may not read shows `#id`). The related model comes from the schema field, else the facet. In tests the density switch is also `role=radio`, so scope radio queries to the menu.
5. **Relations** are searched on the server (`/models/{t}/{field}/options?search=`), debounced 200 ms; `cmdk` runs with `shouldFilter={false}` so it does not filter the server's answer a second time. A link with `label: null` is "Restricted", never a bare id.

## Why

One surface, two shells: the Sheet is the primary place to act on a record, but a deep link and "open in full page" need the same fields, guard and actions without a second implementation. The guard lives in the router because that is the one place every way of leaving passes through.

## Pitfalls

- **Strict CSP (`default-src 'self'`, no `'unsafe-inline'`) blocks `<style>` elements and `style=""` in markup; React's `style={{...}}` prop is set through the CSSOM and is allowed.** The JSON and markdown editors are textareas for that reason, but whether CodeMirror 6 would actually be blocked is UNVERIFIED: its `style-mod` may use constructed stylesheets (`adoptedStyleSheets`) instead of a `<style>` tag, and `EditorView.cspNonce` exists for the fallback. The decision to drop it was made on reading the code, not on a browser run. **The seam is `fields/code-surface.tsx`** (value, onChange, selection handle): the toolbar, validation and preview above it never touch the DOM element, so a CodeMirror surface can replace its body without touching forms or the registry. The CSP browser session should mount one CodeMirror instance in a hidden `?csp-probe` page (lazy chunk) and decide from zero console CSP errors.
- The code surface's Tab indents (two spaces; a selection indents every line; Shift+Tab outdents), and Esc then Tab leaves the box (WCAG: no keyboard trap).
- Radix makes everything outside an open Sheet `aria-hidden`: in tests, query the list behind it with `{ hidden: true }`.
- The Sheet has two buttons named "Close" (header X, footer): query `getAllByRole(...)`.
- Test mock: the handler gets `request.clone()` so reading the body to answer never uses up the body a test reads afterwards (a race otherwise: "Body is unusable").
- A write can answer without a `record` (viewer may change but not view): `useSaveRecord` only caches a full record; check `isFullRecord`.
- `rte` fields are edited as HTML source (gaps8 #56). Files are shown, never rewritten: uploads are not in the JSON record contract yet.
- **Inlines** (`features/records/inlines/`): `inline-state.ts` is pure (rows, payload, error placement) and has the tests; `InlineEditor` renders each cell with the same registry. Sent as `{inlines:{<child table>:[{id,…},{…},{id,_delete:true}]}}` with the id exactly as the server gave it. A 422 reports `inlines.<table>.<i>[.<field>]` where `<i>` is the position in the array SENT, so `buildInlinePayload` returns `sent` (row keys in order) for `sortInlineErrors`. An offered blank row (`extra`) that nobody typed in is not sent and does not make the form dirty.
- **The write-only password** (`kind: "password"`, `write_only: true`, gaps8 #78/#79; renderer `fields/password-edit.tsx`). The record never carries a value, so the control never loads one: closed on edit ("Hidden. It is never shown." + Change password), open on create. The password rides in the body of the record's own `POST`/`PATCH` (no endpoint of its own). `toApiValue` leaves an empty one OUT (the server answers `""` with 422 and an absent key keeps the stored password; `null` would be a clear), so an opened-but-empty field changes nothing. `editableFields` excludes the stored hash column by `isHashColumn` (`name === password_field && !write_only`), not by name alone, so a synthetic entry named like the column still shows. Required marks apply to create only (`RecordForm` clears `required` on edit). The answer's top-level `password` outcome becomes the toast (`password-notice.ts`): counts, "no sessions to end", `sessions_revoked: null` = a warning with `duration: Infinity` + close button, `{changed:true}` alone = "Password changed.". One save, one toast (Designer #16591): the password sentence stands alone when it was the only change and follows "Saved." when more was saved, with the tone of its most serious part (a warning wins). A create reports only "Created the …": a new account has no sign-ins to end. The form promises NOTHING about sign-outs before the save (the outcome is only known after). The editor remounts on a save (keyed by `dataUpdatedAt`), which closes the control and drops the typed value; do not keep a secret in state past the save. Inline rows do not offer write-only fields (gaps8 #57).
- Sonner keeps toasts in a module-level store, so a toast on screen when a test ends is redrawn by the next test's Toaster (and a no-timeout one stays for every test after it). `setup.ts` calls `toast.dismiss()` after each test; in a toast test, close buttons are unclickable to `userEvent` in jsdom (its stylesheet sets `pointer-events: none`), use `fireEvent.click`.
- History is NOT built yet: it waits for Codex's pinned `history` endpoint (room 194). Do not invent its shape.

## See also

- `docs/superpowers/specs/2026-12-23-admin-spa-design.md`
- `.claude/skills/admin-spa-embed.md` (embed, dist, CSP posture)
- `plugins/umbral-admin/ui/src/features/records/` and its `__tests__`; user page `documentation/docs/v0.0.1/admin/spa.mdx`
