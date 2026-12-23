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
        }).replaceAll('"', "&quot;")}" />`,
      ),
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
    // at any mount prefix, including the configurable `<admin_base>/app/`.
    base: "./",
    plugins: [react(), tailwindcss(), umbralBootstrap(adminBase)],
    resolve: { alias: { "@": fileURLToPath(new URL("./src", import.meta.url)) } },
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
    },
  };
});
