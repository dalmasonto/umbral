import { fileURLToPath, URL } from "node:url";
import tailwindcss from "@tailwindcss/vite";
import react from "@vitejs/plugin-react";
import { defineConfig, loadEnv, type Plugin } from "vite";

/** The marker `index.html` carries; the Rust plugin (src/spa.rs) replaces it at serve time. */
const BOOTSTRAP_MARKER = "<!--umbral-admin:bootstrap-->";

/**
 * Dev only. In production the umbral-admin crate rewrites the marker with a `<base href>` and a
 * `<meta name="umbral-admin">` carrying the configured admin base. This plugin does the same job
 * for `npm run dev`, so the SPA has exactly ONE bootstrap code path (read the meta tag) and no
 * "if dev" fallback branch that could mask a broken production wiring.
 */
function umbralBootstrap(adminBase: string): Plugin {
  return {
    name: "umbral-admin-bootstrap",
    apply: "serve",
    transformIndexHtml: (html) =>
      html.replace(
        BOOTSTRAP_MARKER,
        `<base href="/" />\n    <meta name="umbral-admin" content="${JSON.stringify({
          adminBase,
          appBase: "/",
          apiBase: `${adminBase}/api`,
          siteTitle: "umbral admin",
        }).replaceAll('"', "&quot;")}" />`,
      ),
  };
}

/**
 * Sonner appends an inline `<style>` with its whole stylesheet (`__insertCSS(...)`) the moment it is imported, which the production
 * policy blocks. The same CSS is `sonner/dist/styles.css`, which `components/ui/sonner.tsx` already imports, so the call is cut out. It
 * fails the build if the call is not there to cut: a Sonner that changed how it injects its styles must be looked at, not skipped.
 */
export function sonnerWithoutInlineStyle(): Plugin {
  const INSERT = /^__insertCSS\((?:"(?:[^"\\\n]|\\.)*"|'(?:[^'\\\n]|\\.)*'|`(?:[^`\\]|\\.)*`)\);?[ \t]*$/m;
  return {
    name: "umbral-sonner-without-inline-style",
    enforce: "pre",
    transform(code, id) {
      if (!/[\\/]node_modules[\\/]sonner[\\/]dist[\\/]index\.m?js$/.test(id.split("?")[0] ?? "")) return null;
      if (!INSERT.test(code)) {
        throw new Error("umbral-sonner-without-inline-style: sonner no longer calls __insertCSS(\"...\") at the top level of its entry; check how this version injects its styles before shipping it under a strict Content-Security-Policy.");
      }
      return { code: code.replace(INSERT, ""), map: null };
    },
  };
}

export default defineConfig(({ mode }) => {
  const env = loadEnv(mode, process.cwd(), "UMBRAL_");
  // `UMBRAL_ADMIN_BASE` must match the running app's `AdminPlugin::at(..)` (default "/admin").
  const adminBase = (env.UMBRAL_ADMIN_BASE ?? "/admin").replace(/\/+$/, "");
  // `UMBRAL_ADMIN_TARGET` is the Rust app the dev server proxies API/auth/static calls to.
  const target = env.UMBRAL_ADMIN_TARGET ?? "http://127.0.0.1:8000";
  // changeOrigin stays false on purpose: the browser's Origin (localhost:5173) must keep matching
  // the Host the Rust app sees, or its CSRF origin check rejects every mutation.
  const proxy = { target, changeOrigin: false };

  return {
    // Relative asset URLs: the server injects `<base href>` (see index.html), so the bundle works
    // at any mount prefix, including a configurable `<admin_base>/`.
    base: "./",
    plugins: [react(), tailwindcss(), umbralBootstrap(adminBase), sonnerWithoutInlineStyle()],
    resolve: {
      alias: [
        { find: "@", replacement: fileURLToPath(new URL("./src", import.meta.url)) },
        // See src/lib/csp/remove-scroll-bar.tsx. Exact match only: `react-remove-scroll-bar/constants` stays the real one.
        { find: /^react-remove-scroll-bar$/, replacement: fileURLToPath(new URL("./src/lib/csp/remove-scroll-bar.tsx", import.meta.url)) },
        // The build reads react-remove-scroll's ES-module entry (its `module` field), which is where that alias reaches. Node's own
        // resolution, which the test run uses, reads its CommonJS `main` and would `require` the real thing; so the tests are pointed at the same ES entry.
        ...(mode === "test" ? [{ find: /^react-remove-scroll$/, replacement: fileURLToPath(new URL("./node_modules/react-remove-scroll/dist/es2015/index.js", import.meta.url)) }] : []),
      ],
    },
    server: {
      port: 5173,
      proxy: {
        [`${adminBase}/api`]: proxy,
        [`${adminBase}/login`]: proxy,
        [`${adminBase}/logout`]: proxy,
        "/static": proxy,
      },
    },
    build: {
      outDir: "dist",
      emptyOutDir: true,
      // dist/ is committed and embedded in the crate: no sourcemaps, no copies of the sources.
      sourcemap: false,
      // No `data:` URIs: the production CSP (`default-src 'self'`) blocks them for fonts/images.
      assetsInlineLimit: 0,
    },
    test: {
      environment: "jsdom",
      include: ["src/**/*.test.{ts,tsx}"],
      setupFiles: ["src/__tests__/setup.ts"],
      // These tests drive whole screens through real popovers and calendars, in parallel workers: a few seconds each
      // is ordinary, and vitest's five-second default fails them for being slow, not for being wrong.
      testTimeout: 20_000,
      // Sonner and react-remove-scroll go through the same transforms and aliases as the build (see sonnerWithoutInlineStyle and the remove-scroll-bar alias), so the tests run the modules that ship.
      server: { deps: { inline: ["sonner", "react-remove-scroll", /@radix-ui\//, "radix-ui"] } },
    },
  };
});
