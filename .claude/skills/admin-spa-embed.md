---
name: admin-spa-embed
description: Use when changing the umbral-admin React SPA (plugins/umbral-admin/ui), its embedded `ui/dist`, the `<admin_base>/` routes, or when `spa_dist` / "embedded admin UI is stale" / a non-reproducible Vite build shows up.
---

# The admin SPA: how `ui/` becomes bytes in the `umbral-admin` crate

## Context

The new admin is a Vite + React + shadcn SPA in `plugins/umbral-admin/ui/`. Production needs no Node: `ui/dist/` is **committed**, `build.rs` turns it into an `include_bytes!` table, and `src/spa.rs` serves it at the admin's base path (`SPA_PREFIX` is `""`; the server-rendered admin that used to own `<admin_base>/{table}/...` is gone, and `legacy_redirect` 308s those URLs to `<admin_base>/models/{table}`).

## Approach

1. **Embed (read-only, loud).** `build.rs::embed_spa_dist` walks `ui/dist`, validates it, and writes `OUT_DIR/spa_assets.rs` (`SPA_ASSETS: &[SpaAsset]`), which `spa.rs` `include!`s. It fails the build, with the exact rebuild command, on: no `ui/dist`, no `index.html`, the bootstrap marker missing, any inline `<script>`, an empty file, an extension not in `SPA_CONTENT_TYPES`, no JS or CSS under `assets/`. It never runs npm and never writes into the tree (that breaks `cargo publish --verify`, and hides a networked step in `cargo build`). Dotfiles (`.source-hash`) are skipped.
2. **Serve.** `spa::router::<S>(admin_base)` is stateless so it merges into the admin's `Router<AdminState>`. `<base>` → 307 to `<base>/` (no such route at a root mount, where the shell is `/`); `<base>/` → rendered shell; `<base>/{*path}` → the API's JSON 404 for `api` / `api/…` (a mistyped API URL must never answer the shell with a 200; `api::mount` also registers `<base>/api/{*rest}` for it), else exact asset, else **404 under `assets/`** (a missing hashed bundle must never answer HTML 200), else the shell (client routes; a dot in the last segment is a record id, not a file). `index.html` requested directly returns the *rendered* shell, never the raw file. `assets/*` is `immutable` (Vite hashes it); everything else is `max-age=3600`; the shell is `no-cache`.
3. **Bootstrap with no inline script.** `ui/index.html` holds `<!--umbral-admin:bootstrap-->`; at boot `spa.rs` replaces it with `<base href=".../">` plus `<meta name="umbral-admin" content="{adminBase,appBase,apiBase}">`. Vite builds with `base: "./"`, so the bundle works at any prefix. `ui/src/lib/bootstrap.ts` reads the meta and throws (rendered on screen, never a silent default) if it is absent. `npm run dev` injects the same tags through a Vite plugin so there is ONE code path.
4. **Staleness guard.** `npm run build` ends with `scripts/source-hash.mjs --write`, which records sha256 over (`package.json`, lockfile, `index.html`, `vite.config.ts`, `tsconfig.json`, `components.json`, `src/**`, `public/**`, minus tests and dotfiles) in `dist/.source-hash`. `tests/spa_dist.rs` recomputes it with the same algorithm and fails with the rebuild command. It is a test, not a `build.rs` check, so a stale UI never breaks `cargo build`. **Change the algorithm in both places or neither.**
5. **Commit `dist/` at milestones, in its own commit** (`chore(admin-ui): rebuild dist`), never mixed with source.

## Why

Committed dist, not gitignored: `cargo package` skips ignored files, release-plz publishes without npm, and every example path-depends on `umbral-admin`, so a gitignored dist would stop them compiling. No placeholder fallback (the `umbral-playground` build.rs does this): a quietly broken admin in production is worse than a failed build.

## Pitfalls

- **A 401 mid-session is not "go to the login page".** `RequireAuth` (`app/session.tsx`) remembers who was signed in (`lastSignedIn`); when the session becomes anonymous after that, it keeps rendering the page (with the last approved bootstrap in context) and mounts `SessionEndedDialog`, which embeds the shared `SignInForm` (`features/login/sign-in-form.tsx`, also the login page's form). `useLogin({resumeAs})`: the same user signing back in keeps all caches and just refetches what failed; a different user purges everything and the gate renders ONLY `<Navigate to home>` for that render, so the old page, its forms and its leave guards unmount before the navigation (a navigate called from the mutation's onSuccess is blocked by the dirty form's guard instead). A deliberate sign-out is `SIGNED_OUT_KEY` in the query cache, NOT a field of the session value: sign-out re-reads the session, so a flag inside it is gone before the gate looks. A fresh visit with no session still redirects to `/login?next=`.

- **Tailwind v4 scans the whole project root by default, including the committed `dist/`.** The CSS then depends on the previous build's JS: two consecutive `npm run build`s on an unchanged tree differed (new filename hashes) until `index.css` pinned the scan: `@import "tailwindcss" source(none);` + `@source ".";`. Proof it holds: plant a junk file with unused classes in `dist/assets/` and the CSS is byte-identical. If a build is "not deterministic", check this first.
- **Stage source commits with `git add -- plugins/umbral-admin/ui ':!plugins/umbral-admin/ui/dist'`, never `git add plugins/umbral-admin/ui`.** The plain form sweeps up any `dist/` you rebuilt earlier (for a cargo request, say) and lands it in a source commit, with a dist that predates the sources next to it. That happened once; `dist/` is committed alone, with `git add -A -- plugins/umbral-admin/ui/dist`.
- **Never edit hashed inputs while a cargo request on the worktree is in flight.** `spa_dist` reads `ui/` at test time, so a mid-run `shadcn add` made it fail (correctly). Rebuild `dist` first, send the request, then keep `ui/` frozen until the result returns. Don't rebuild `dist/` mid-run either: `spa_embed` compares served bytes with the disk.
- A *failing* `spa_dist` on edited sources proves the guard works, not that the Node and Rust hashes agree (a stale hash and a disagreeing algorithm look identical). Only a green `spa_dist` right after a fresh `npm run build` proves parity. That was observed on 2026-12-22, so a red `spa_dist` later means a stale dist, not an algorithm bug, unless you changed the algorithm.
- **Strict CSP is `default-src 'self'`** (`SecurityConfig::production_hardened()`): no inline `<script>`/`<style>`/`style=""` in markup, no `data:` URIs (`build.assetsInlineLimit: 0`), no CDN. That is why the theme is applied by an external `public/theme-init.js`, fonts are self-hosted from `node_modules`, and the JSON/markdown editors are plain textareas (Monaco's loader pulls from a CDN, and CodeMirror injects `<style>` tags, which this policy blocks; see `admin-spa-records`). React's `style` prop is CSSOM-set and allowed. Libraries that inject `<style>` tags (Radix's scroll lock, ApexCharts) still need checking in a real browser under that CSP. Sonner is one that is known to: it inserts its stylesheet as a `<style>` element at module load, so `components/ui/sonner.tsx` also imports `sonner/dist/styles.css`, which bundles the same rules as a file the policy allows.
- shadcn CLI 4.x generates `import { cn } from "cn"` (a package maintained by shadcn), not `@/lib/utils`; `src/lib/utils.ts` just re-exports it. Its `sonner.tsx` imports `next-themes`: patch it to the app's own `useTheme` (one theme source of truth).
- `app` is NOT a reserved first path segment since the SPA moved to the base path (F4); `api` is the only server-owned one, and `legacy_redirect`'s `SPA_SEGMENTS` lists the client routes a legacy URL must never take.

## See also

- `docs/superpowers/specs/2026-12-23-admin-spa-design.md`
- `plugins/umbral-admin/{build.rs,src/spa.rs,tests/spa_embed*.rs,tests/spa_dist.rs}`, `plugins/umbral-admin/ui/scripts/source-hash.mjs`
- `plugins/umbral-admin/README.md` → "Working on the admin UI"; user page `documentation/docs/v0.0.1/admin/spa.mdx`
