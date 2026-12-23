---
name: admin-spa-shell
description: Use when changing the admin SPA's shell: the sidebar tree, the top bar, the ⌘K palette, the shared header height, scrollbars, cursors, type weights, or anything in `app/app-sidebar.tsx`, `app/palette*.ts(x)`, `index.css` base rules. Also when a CSS-only change needs proof and jsdom cannot see it.
---

# Admin SPA shell: sidebar, palette, scrollbars, cursors, weights

## Context
The shell is what the human looks at first, and fidelity to the design surface (`admin-shell`, `admin-palette`, tokens) is graded by eye. The rules below are the ones that were decided by Designer's fix lists and are easy to undo by accident.

## Approach

**Sidebar (`app/app-sidebar.tsx`, `app/sidebar-state.ts`).** A tree: Dashboard (the only row with an icon), then one `TreeGroup` per plugin (title 14px/500 full ink, model count, chevron; models 13px/400 on a guide rail, the current one with an accent fill, `font-medium` and a `w-0.5` marker), then Views and System as groups of the same kind. `collapsible="offcanvas"`: the toggle hides the sidebar; there is no icon rail.
- Which groups are open: forced open while the filter has text; else what the person last chose in this click session; else what is remembered (`localStorage` `umbral.admin.sidebar.v1`, `{ "plugin:<key>": bool }`); else the group holding the current page, else the first plugin (and Views/System default open). The group holding the current page is open whatever was remembered. An unreadable memory is no memory.
- `SYSTEM_PAGES` (in `palette-model.ts`) is the one list of System screens and their capability: the sidebar and the palette both read it.

**Shared header height.** `SHELL_HEADER_HEIGHT` (`app/shell-metrics.ts`, `h-14`) is used by the top bar AND the sidebar header, so the two rules form one line. Do not hard-code `h-14` in either.

**Palette (`app/palette.tsx`, `palette-model.ts`, `palette-store.ts`).** `cmdk` with `shouldFilter={false}`: matching is ours (`matchLabel`: start of a word, each query word needs its own label word; ranking = label starts with the query, then how often you opened it, then nav order). Recent entries and model-use counts live in `localStorage` `umbral.admin.palette.v1`; a record is remembered when its sheet loads a doc, a page when it is visited. Unmatched label text must be a plain text node, NOT a `<span>`: a span trims whitespace in the accessible name ("Salesreport"). Records are a separate group fed by `GET /api/search?q=` (fixtures `search.results`, `search.too_short`), at most 8, `truncated` shows the see-all row.

**Scrollbars (`index.css`, `styles/tokens.css`).** `@utility scrollbar-themed` (standard `scrollbar-width: thin` + `scrollbar-color`, WebKit pseudo-elements only under `@supports not (scrollbar-color: auto)`), applied to `*` from the base layer and named explicitly on the page, sidebar list, table wrapper, record sheets, menus, select and palette list. The thumb colours are the design's own tokens `--scrollbar-thumb(-hover)` mirrored in `tokens.css`; never add a per-theme value.

**Cursors (`index.css` base layer).** Tailwind v4's preflight makes every `<button>` `cursor: default`. One base rule gives the pointer to `button`, `select`, `summary`, `label[for]` and any pressable `role` (button, checkbox, switch, radio, tab, menuitem*, option), except `:disabled`, `[aria-disabled=true]`, `[data-disabled]`. A `cursor-*` utility on a component beats the base layer, which is why menu/select/command items say `cursor-pointer` themselves; do not put `cursor-default` back on an item.

**Weights.** Only three things are 600: the app name, the page title (`text-xl font-semibold tracking-tight`) and the sheet title. Buttons, tabs, labels, plugin titles and the current model are 500; everything else 400. Table column headings are `text-xs font-medium text-muted-foreground`. A count beside a title is `text-sm tabular-nums text-muted-foreground`.

## Proving CSS (jsdom cannot)
jsdom does not process stylesheets, so scrollbar and cursor changes need a real browser. Build to a scratch dir (`npx vite build --outDir /tmp/x --emptyOutDir`, never `dist/`), copy the `index-*.css` next to a static page holding one element per case, open it in a PRIVATE headless Chrome over CDP (`google-chrome --headless=new --remote-debugging-port=…`, python `websockets`, run WITHOUT `-I` from `/tmp`) and read `getComputedStyle(el).cursor` / `.scrollbarWidth` / `.scrollbarColor`. Include the negative cases (disabled, aria-disabled, a plain span): the first probe of the cursor rule caught a disabled `<button role="checkbox">` matching the role selector. Never touch the human's browser or start a shop for this.

## Why
The alternatives lost for stated reasons: an icon rail for the sidebar says nothing with 46 identical icons; fuzzy `cmdk` matching found "PeriodicTask" for "prod"; loose CSS for the scrollbar leaves a scroller on the default the day someone adds a container.

## Pitfalls
- In tests, a group button's accessible name is "Club3" in jsdom (inline spans join without a space) but "Club 3" in a browser: match with `new RegExp(`^${title}\\s?${count}$`)`.
- Plugin titles appear twice on a model page (sidebar group button and the page's own subtitle): scope queries to `[data-slot="sidebar"]`, or filter it out.
- Page-entry "Recent" rows for the audit page only exist when the viewer has the capability (use `superuserBootstrap`).
- Model use is counted per pathname visit, not per render: keep it in its own effect, not one that depends on the target list.

## See also
`admin-spa-contracts.md` (fixtures and strict checkers), `admin-spa-system.md` (the System group), `admin-spa-widgets.md`, design pages `admin-shell` v17, `admin-palette`.
