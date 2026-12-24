---
name: admin-spa-contracts
description: Use when the admin SPA's types disagree with what the server really sends, when the Data API gains or changes a field, when a contract fixture under ui/src/__contracts__ changes, or when you add a screen and want it tested on real responses.
---

# The admin SPA and the Data API's contract fixtures

## Context

`plugins/umbral-admin/ui/src/__contracts__/*.json` are REAL responses written by the server's own generator (Codex's `api_support::contract` and `tests/api_contracts.rs`, `UPDATE_CONTRACTS=1` regenerates; Atlas adds his endpoints to the same directory). Each file is `{ request, status, body }`. The SPA's TypeScript interfaces (`lib/api-types.ts`) are erased at runtime, so nothing else proves they match the wire.

## Approach

1. **The checker** (`src/__tests__/contract.ts`) is a strict runtime validator: an UNKNOWN key, a MISSING required key, a wrong type and a value outside an enum are all problems. `obj<T>(shape, optional)` is generic over the SPA's own type and `shape` must name EVERY key of `T`, so adding a key to a type without a checker line is a compile error. Enums are written as `members<Union>(record)` so a new union member nobody listed is a compile error too.
2. **The checkers** (`src/__tests__/contract-schemas.ts`) say what the SPA expects of each response. `contracts.test.ts` maps every fixture name to a checker and a status; a fixture with no consumer, or a consumer whose fixture is gone, FAILS (an empty directory must not pass by testing nothing). `fixtures.ts` loads the files through `import.meta.glob`, so they work in jsdom.
3. **The consumers** (`contracts-consumers.test.tsx`) serve the real bodies through the app's own router, client and cache (`reply("dashboard.window_refused")` keeps the fixture's status) and read the screens back. Values are read FROM the fixtures, so a regenerated fixture moves the test with it.
4. **The fixtures come from two generators** (Codex's 32 for the models, schema, records, actions, dashboard and errors; Atlas's 18 for the audit log, System screens, schema graph and views, same directory). Take a new batch with `git checkout <sha> -- plugins/umbral-admin/ui/src/__contracts__` (identical blobs merge cleanly), compare the directory with the commit it came from by GIT TREE OBJECT, which is the stronger check and the one Alpha stamps (`git rev-parse HEAD:plugins/umbral-admin/ui/src/__contracts__` must equal the same path at the commit you took it from; a directory hash such as `find … | sort | xargs sha256sum | sha256sum | cut -c1-16` depends on the recipe and the cwd, and Alpha could not reproduce mine). Before overlaying a batch, check that `main` has not changed the directory since the batch's base (`git diff <base> main -- <dir>` is empty), or the overlay would undo it, then add a checker in `contract-schemas.ts` and a line in `CONSUMERS` for each new file: the test FAILS on a fixture nobody reads.
5. **Fixing a mismatch.** The first run found five: `SchemaField.multi`, `ModelSchema.list.inline_edit` and `.column_widths`, `BadgeSpec.classes` (Tailwind for the template admin, never applied here) and `ListResponse.searchable`; the audit and System fixtures found that the audit screen named only a refused date range, not a refused `actor`/`no_actor` (it now names every refused parameter). Add the key to the type, to the checker and to the test factories in `harness.tsx`; if the SPA should USE it, that is a feature (file a gap), not part of this.
6. **The staleness hash ignores `__contracts__/`** next to `__tests__/` (`ui/scripts/source-hash.mjs` and the Rust `tests/spa_dist.rs`, in lockstep). Fixtures are test inputs, not bundle inputs: without that exclusion, merging the server's fixtures made `spa_dist` and `npm run check:dist` fail for a bundle that had not changed.

## Why

A type that merely compiles is a promise the SPA makes to itself. Two bugs the SPA had were invisible to every other test: the real server words `start` and `end` of a refused window with the SAME sentence (the tile said it twice), and its facet values and action variants differed from what was assumed (fixed earlier by reading the Rust serializers). Reading the serializer once is not enough; the fixtures keep it true.

## Pitfalls

- Only the payload kinds that have a fixture are checked against the server: today `bar`. The other nine (`card`, `kpi`, `line`, `donut`, `radial`, `heatmap`, `progress`, `table`, `feed`) are checked against the SPA's types only, so ask for fixtures when a payload shape is in doubt.
- `RecordDoc.record` is `dict(any)` (its columns are the model's own), so a value inside it is checked only when a check names it: `recordDocWithFiles("avatar")` holds a file column to `fileDescriptor` (a READ: `size` is null for a file stored before the storage plugin), while `uploadedFile` (the `uploaded` map and the editor's upload answer) has `size: num`, because a file just stored has a size. Found by a mutation: making `size` non-nullable in the checker passed the whole suite, because the only null sizes were inside `record`, unchecked.
- A checker you LOOSEN cannot be caught by a positive fixture: no real response is wrong in the way you would need. Pin the stricter claim in "the checker bites" with a value the server would never send (an upload answer with `size: null` must be named). A checker you TIGHTEN is caught by mutation: change it, and the fixture that uses the allowance must go red.
- A consumer test that serves a fixture under a different request than it was recorded for (the generator recorded `?start=..&end=..`) tests the SPA's reading, not the server's routing: say so in the test.
- Do not hand-edit a fixture. Regenerate it on the server side and merge the blob; a hand-edit passes here and lies about the server.

## See also

- `.claude/skills/admin-spa-embed.md` (the dist and its hash), `.claude/skills/admin-spa-widgets.md`, `.claude/skills/admin-spa-system.md`
- `plugins/umbral-admin/tests/spa_dist.rs`, `plugins/umbral-admin/ui/scripts/source-hash.mjs`
