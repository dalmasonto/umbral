---
name: admin-spa-shell
description: Use when changing the admin SPA's shell: the sidebar tree, the top bar, the breadcrumb trail, the browser tab's title (`document.title`), the Not found screen, the ⌘K palette, the shared header height, scrollbars, cursors, type weights, or anything in `app/app-sidebar.tsx`, `app/trail.ts`, `app/document-title.ts`, `app/page-name.ts`, `app/palette*.ts(x)`, `index.css` base rules. Also when a CSS-only change needs proof and jsdom cannot see it.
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

**The trail, the tab title and the Not found screen (`app/trail.ts`, `document-title.ts`, `page-name.ts`).** One trail feeds both the breadcrumbs and the tab: `useTrail()` builds it from the matched routes' `handle.ancestors` (a plugin, a group of views: `page: false`) and `handle.crumb` (`page: true`, except a `crumbLink: false` heading like "System"). `tabTitle` reads the PAGES backwards and ends with the site (`siteTitle(branding)`, the same fallback as the sidebar): "Acme Widget · Products · Shop", "Audit log · Shop", "Dashboard · Shop". `document.title` is written in ONE place (`useTabTitle`); the shell calls `useDocumentTitle()` and the login page `useTabTitle("Sign in")` (the site's title is not known before sign-in: gaps8 #120). What a route cannot know, a page says with `usePageName({ notFound?, title? })`, a small per-pathname store that clears when the page leaves (layout effect, so the first paint carries it): a loaded record gives its label (the route only has "#5"), and `NotFoundPage` gives `notFound`, which collapses the trail to "Not found" so the raw `nope` from the URL is never a crumb. An address that holds nothing is ONE screen (`NotFoundPage`: h1 "Not found", the admin's own sentence, "Back to the dashboard"), reached by an unmatched path and, through `QueryBoundary`'s `notFound` prop, by a model, a record's model or a view whose API answers 404; a 403 stays "You don't have access" and a record that does not exist in a model that does keeps its own screen.

## Proving CSS (jsdom cannot)
jsdom does not process stylesheets, so scrollbar and cursor changes need a real browser. Build to a scratch dir (`npx vite build --outDir /tmp/x --emptyOutDir`, never `dist/`), copy the `index-*.css` next to a static page holding one element per case, open it in a PRIVATE headless Chrome over CDP (`google-chrome --headless=new --remote-debugging-port=…`, python `websockets`, run WITHOUT `-I` from `/tmp`) and read `getComputedStyle(el).cursor` / `.scrollbarWidth` / `.scrollbarColor`. Include the negative cases (disabled, aria-disabled, a plain span): the first probe of the cursor rule caught a disabled `<button role="checkbox">` matching the role selector. Never touch the human's browser or start a shop for this.

**Preferences are the account's (`app/prefs.ts`, E4).** Theme, density, `sidebar_collapsed` and the hidden columns of each list are `bootstrap.prefs`, changed with `PATCH /api/prefs` (any subset; a named table's hidden list is REPLACED; one 422 keeps the whole change out). The session query holds the ONE copy: `usePrefsUpdate()` writes the change into it before the request goes (`onMutate`), replaces it with the server's answer (`onSuccess`), and on failure puts back exactly the keys it touched (`undoPrefsChange`, which leaves what changed meanwhile alone) and toasts "Could not save that setting: <the server's sentences>". Signed out it does nothing and returns false. Everything reads `useBootstrapData().prefs`: the shell's `SidebarProvider` is CONTROLLED (`open`/`onOpenChange`), a list reads its density and `hidden_columns[table]`.
- **The theme has a browser copy** (`localStorage` `umbral-admin-theme`, read before first paint by `public/theme-init.js`) and the account's value. `ThemeSync` (mounted in `AppShell`) applies `prefs.theme` whenever it changes; `useChooseTheme()` (the top bar's menu and the account menu's Appearance both use it) changes ONLY the account when signed in, and only the browser on the login screen. **Do not also set the local theme when signed in**: a refused save whose undo lands in the same tick as the optimistic change leaves `prefs.theme` unchanged for React, so a separately-set local theme stays wrong (found by the "refused save puts the theme back" test). Consequence: the theme shows a tick after the click, so tests `waitFor` the `dark` class.
- Test server: `signedInServer()` keeps the account's preferences (`api.account.prefs`, `.patches`, `.refuseWith(() => Response)`, `.hold()`), and the bootstrap shows what was stored, so a test can change one, load again and read it back. The harness default density is `compact`, as the server's.

## Why
The alternatives lost for stated reasons: an icon rail for the sidebar says nothing with 46 identical icons; fuzzy `cmdk` matching found "PeriodicTask" for "prod"; loose CSS for the scrollbar leaves a scroller on the default the day someone adds a container.

## Pitfalls
- In tests, a group button's accessible name is "Club3" in jsdom (inline spans join without a space) but "Club 3" in a browser: match with `new RegExp(`^${title}\\s?${count}$`)`.
- Plugin titles appear twice on a model page (sidebar group button and the page's own subtitle): scope queries to `[data-slot="sidebar"]`, or filter it out.
- Page-entry "Recent" rows for the audit page only exist when the viewer has the capability (use `superuserBootstrap`).
- Model use is counted per pathname visit, not per render: keep it in its own effect, not one that depends on the target list.

- A crumb must not be turned into "Not found" from the NAV alone ("not in the nav" is also a model that exists and is reachable by a link but is not listed, or one the viewer may not open): only the page that got the 404 may say so, which is why it goes through `usePageName`.
- `useSyncExternalStore` needs a stable snapshot: the page-name store hands back the object it stored, and the effect re-stores only when `notFound` or `title` changes.
- The mock in `check:csp` answers 404 for a model it does not know, which is how its "a model that does not exist" screen reaches the Not found screen; its `TAB_TITLE` and `NOT_FOUND_SCREEN` checks read the real tab and the real DOM.

## See also
`admin-spa-contracts.md` (fixtures and strict checkers), `admin-spa-system.md` (the System group), `admin-spa-widgets.md`, design pages `admin-shell` v17, `admin-palette`.
