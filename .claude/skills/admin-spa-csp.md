---
name: admin-spa-csp
description: Use when the admin SPA reports a Content-Security-Policy violation, when adding a library or component that might inject a <style> or set a style attribute, or when bumping Sonner, ApexCharts, Radix or react-remove-scroll.
---

# The admin SPA under a strict CSP

## Context
`SecurityPlugin::production_hardened()` sends `default-src 'self'; frame-ancestors 'none'; base-uri 'self'; form-action 'self'`: no inline `<style>`, no inline `style=` attribute, no inline script. A blocked style is not harmless: the browser reports a violation each time, and the flip is gated on zero. CSSOM writes (`el.style.x = ...`, which React does for `style={{...}}`) are allowed; only an inline `<style>` element or `setAttribute("style", …)` is blocked.

## Approach
1. **Measure, do not guess.** `npm run check:csp` (scripts/csp-check.mjs) builds into a scratch dir, serves it with a mock API from the contract fixtures under exactly that policy, drives a private headless Chrome through six screens and prints every violation WITH the position in the bundle that caused it. Add a screen to `SCREENS` when a new screen could inject. `SHOTS=/tmp/x npm run check:csp` also saves screenshots: look at them, that is how a sparkline spilling past its card was found.
2. **The three known causes, and their fixes** (each pinned in `src/__tests__/csp.test.tsx`):
   - ApexCharts appends its base stylesheet and a legend `<style>` per chart: every chart config must set `chart.injectStyleSheet: false` (the CSS is imported as a file in `apex-chart.tsx`). A new chart type must go through `base()` or set it itself; the test lists every type.
   - Sonner calls `__insertCSS("<stylesheet>")` at import: `sonnerWithoutInlineStyle()` in `vite.config.ts` cuts it out and throws if it can no longer find the call. The CSS comes from `import "sonner/dist/styles.css"`.
   - Every Radix dialog/sheet/popover/menu renders `react-remove-scroll`, whose `RemoveScrollBar` (package `react-remove-scroll-bar`) appends a `<style>`: a Vite alias points that one import at `src/lib/csp/remove-scroll-bar.tsx`, a component that renders nothing. The shell never scrolls the document, so there is no scrollbar to hide; the lock itself (wheel/touch cancelling) is JavaScript and stays.
3. **Vitest quirk**: externalized dependencies bypass Vite aliases and transforms (and `react-remove-scroll`'s `main` is CommonJS). So `vite.config.ts` inlines `sonner`, `react-remove-scroll`, `radix-ui` and `@radix-ui/*` for the test run and, in `mode === "test"`, points `react-remove-scroll` at its ES entry. If a CSP test passes when the fix is removed, check this first.

## Why
A nonce would need `umbral-security` and `umbral-admin` to agree on one per response and the SPA's embedded `index.html` to carry it: a server-side design for a problem three small client-side changes remove. CodeMirror is the one thing that would force it (it uses `style-mod`); no shipped field uses it, so it is left out of the shipped bundle until someone needs a code editor (gaps8 #60).

## Pitfalls
- Absolute assertions only: the Sonner call runs at import, before a test's "before" snapshot, so `before === after` passes even when it is broken. Assert `document.querySelectorAll("style")` has length 0.
- A transform for a dependency does nothing for the dev server's pre-bundled copy: dev has no CSP, so that is fine, but do not trust `npm run dev` for CSP.
- `data-scroll-locked` on `<body>` was set by the stubbed component, not by the lock: do not assert on it.

## See also
`admin-spa-shell.md` (CSS you can only prove in a browser), `plugins/umbral-security/src/lib.rs` (`production_hardened`), `documentation/docs/v0.0.1/admin/spa.mdx` (user-facing CSP section).
