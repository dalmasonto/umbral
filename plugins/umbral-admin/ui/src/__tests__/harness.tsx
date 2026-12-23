/**
 * Test harness: the REAL router, providers, API client and query cache, with only the network replaced by a
 * scripted server. Tests drive the app through its screens, as a user would, and read back what it did.
 * (Under `__tests__`, so it is not an input to the embedded-dist staleness hash.)
 */
import { render } from "@testing-library/react";
import { RouterProvider, createMemoryRouter } from "react-router";
import { AppProviders, createServices } from "@/app/services";
import { routes } from "@/app/routes";
import type { Bootstrap } from "@/lib/bootstrap";
import type { BootstrapPayload, ModelPerms, NavPayload } from "@/lib/api-types";

/** A deployment whose admin is mounted at `/staff`, so nothing can pass by hard-coding `/admin`. */
export const PAGE: Bootstrap = { adminBase: "/staff", appBase: "/staff/app", apiBase: "/staff/api" };

type Handler = (request: Request) => Response | Promise<Response>;

/** A fake server keyed by `"METHOD /full/path"`. A request nobody handles is an error, never a silent 404. */
export function mockApi(handlers: Record<string, Handler>) {
  const requests: Request[] = [];
  const fetchImpl: typeof fetch = async (input, init) => {
    const request = new Request(new URL(String(input), "http://admin.test"), init);
    requests.push(request);
    const key = `${request.method} ${new URL(request.url).pathname}`;
    const handler = handlers[key];
    if (!handler) throw new Error(`mock API: no handler for ${key}`);
    return handler(request);
  };
  return { fetchImpl, requests, handlers };
}

export const json = (status: number, body: unknown, headers: Record<string, string> = {}) =>
  new Response(JSON.stringify(body), { status, headers: { "Content-Type": "application/json", ...headers } });

export const envelope = (status: number, code: string, message: string, extra: Record<string, unknown> = {}, headers = {}) =>
  json(status, { error: { code, message, ...extra } }, headers);

/** What `GET /bootstrap` answers a signed-out browser: 401, plus the CSRF token the login POST will need. */
export const unauthenticated = () =>
  envelope(401, "unauthenticated", "Sign in to continue.", {
    login_url: "/staff/login",
    csrf: { token: "anon-token", header: "X-CSRF-Token" },
  });

export function bootstrapPayload(overrides: Partial<BootstrapPayload> = {}): BootstrapPayload {
  return {
    admin_base: "/staff",
    api_base: "/staff/api",
    user: {
      id: 1,
      username: "alice",
      email: "alice@example.com",
      is_staff: true,
      is_superuser: false,
      avatar: { url: null, monogram: "AL" },
    },
    perms: { enforced: false, all: true, codenames: [] },
    csrf: { token: "session-token", header: "X-CSRF-Token" },
    prefs: { theme: "system", density: "comfortable", sidebar_collapsed: false },
    branding: { site_title: "umbral admin", site_description: "", brand_color: "", version_label: "umbral v0.0.14" },
    ...overrides,
  };
}

export function renderApp({
  api,
  entries = ["/staff/app/"],
}: {
  api: ReturnType<typeof mockApi>;
  entries?: string[];
}) {
  const services = createServices(PAGE, { fetch: api.fetchImpl, retry: false });
  const router = createMemoryRouter(routes, { initialEntries: entries, basename: "/staff/app" });
  const view = render(
    <AppProviders services={services}>
      <RouterProvider router={router} />
    </AppProviders>,
  );
  return { router, services, ...view };
}

const FULL_ACCESS: ModelPerms = { view: true, add: true, change: true, delete: true };

export function navPayload(overrides: Partial<NavPayload> = {}): NavPayload {
  return {
    apps: [
      {
        plugin: "blog",
        label: "Blog",
        models: [
          { table: "post", label: "Posts", icon: "file-text", perms: FULL_ACCESS },
          { table: "comment", label: "Comments", icon: "message-square", perms: FULL_ACCESS },
        ],
      },
    ],
    views: [{ label: "Reports", views: [{ path: "reports/sales", label: "Sales report", icon: "bar-chart" }] }],
    ...overrides,
  };
}

/** A signed-in server: bootstrap and nav answer, plus whatever the test adds. */
export function signedInServer(extra: Record<string, Handler> = {}, nav: NavPayload = navPayload()) {
  return mockApi({
    "GET /staff/api/bootstrap": () => json(200, bootstrapPayload()),
    "GET /staff/api/nav": () => json(200, nav),
    ...extra,
  });
}
