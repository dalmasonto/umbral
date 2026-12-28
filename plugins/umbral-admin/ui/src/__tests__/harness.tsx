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
import type { BootstrapPayload, FieldKind, ListResponse, ModelPerms, ModelSchema, NavPayload, Prefs, RecordDoc, SchemaField } from "@/lib/api-types";

/** A deployment whose admin is mounted at `/staff`, so nothing can pass by hard-coding `/admin`. */
export const PAGE: Bootstrap = { adminBase: "/staff", appBase: "/staff", apiBase: "/staff/api" };

type Handler = (request: Request) => Response | Promise<Response>;

/** A fake server keyed by `"METHOD /full/path"`. A request nobody handles is an error, never a silent 404. */
export function mockApi(handlers: Record<string, Handler>) {
  const requests: Request[] = [];
  const fetchImpl: typeof fetch = async (input, init) => {
    const request = new Request(new URL(String(input), "http://admin.test"), init);
    // The handler gets its own copy, so reading the body to answer never uses up the one a test reads afterwards.
    const forHandler = request.clone();
    requests.push(request);
    const key = `${request.method} ${new URL(request.url).pathname}`;
    const handler = handlers[key];
    if (!handler) throw new Error(`mock API: no handler for ${key}`);
    return handler(forHandler);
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
    capabilities: { audit_log: false, system: false },
    csrf: { token: "session-token", header: "X-CSRF-Token" },
    prefs: { theme: "system", density: "compact", sidebar_collapsed: false, hidden_columns: {} },
    branding: { site_title: "umbral admin", site_description: "", brand_color: "", version_label: "umbral v0.0.14" },
    ...overrides,
  };
}

/** A superuser: may open every System screen and read the audit log. */
export function superuserBootstrap(overrides: Partial<BootstrapPayload> = {}): BootstrapPayload {
  const base = bootstrapPayload();
  return { ...base, user: { ...base.user, is_superuser: true }, capabilities: { audit_log: true, system: true }, ...overrides };
}

export function renderApp({
  api,
  entries = ["/staff/"],
  page = PAGE,
}: {
  api: ReturnType<typeof mockApi>;
  entries?: string[];
  page?: Bootstrap;
}) {
  const services = createServices(page, { fetch: api.fetchImpl, retry: false });
  const router = createMemoryRouter(routes, { initialEntries: entries, basename: page.appBase || "/" });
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

/**
 * The account's preferences, kept the way the server keeps them: the bootstrap shows what is stored and `PATCH /prefs` changes it (a named
 * table's hidden columns are replaced, everything else is left alone), so a test can change one, load the page again and read it back. `patches`
 * is every body the client sent; `refuse` answers instead of saving (a test of a refused or failed save), and a refused change is not stored.
 */
export function accountPrefs(initial: Partial<Prefs> = {}) {
  const state = { prefs: { ...bootstrapPayload().prefs, ...initial } as Prefs, patches: [] as Array<Record<string, unknown>>, refuse: undefined as (() => Response) | undefined, gate: null as Promise<void> | null };
  const handlers: Record<string, Handler> = {
    "PATCH /staff/api/prefs": async (request) => {
      const change = (await request.json()) as Record<string, unknown> & { hidden_columns?: Record<string, string[]> };
      state.patches.push(change);
      if (state.gate) await state.gate;
      if (state.refuse) return state.refuse();
      const { hidden_columns, ...rest } = change;
      state.prefs = { ...state.prefs, ...rest, hidden_columns: { ...state.prefs.hidden_columns, ...hidden_columns } };
      return json(200, state.prefs);
    },
  };
  return {
    handlers,
    get prefs() {
      return state.prefs;
    },
    set prefs(next: Prefs) {
      state.prefs = next;
    },
    patches: state.patches,
    refuseWith(answer: (() => Response) | undefined) {
      state.refuse = answer;
    },
    /** From now on `PATCH /prefs` does not answer until the returned function is called (a test of what shows while a save is out). */
    hold() {
      let release!: () => void;
      state.gate = new Promise<void>((resolve) => (release = resolve));
      return () => {
        state.gate = null;
        release();
      };
    },
  };
}

/**
 * A signed-in server: bootstrap and nav answer, and so does the record search (it finds nothing: the palette asks for any
 * query of two characters, so a test about models and pages is not about records), and the account keeps its preferences
 * (`api.account`), plus whatever the test adds.
 */
export function signedInServer(extra: Record<string, Handler> = {}, nav: NavPayload = navPayload()) {
  const account = accountPrefs();
  const api = mockApi({
    "GET /staff/api/bootstrap": () => json(200, bootstrapPayload({ prefs: account.prefs })),
    "GET /staff/api/nav": () => json(200, nav),
    "GET /staff/api/search": () => json(200, { results: [], truncated: false }),
    ...account.handlers,
    ...extra,
  });
  return Object.assign(api, { account });
}

export function schemaField(name: string, type: string, kind: FieldKind, extra: Partial<SchemaField> = {}): SchemaField {
  return {
    name,
    label: name.charAt(0).toUpperCase() + name.slice(1).replaceAll("_", " "),
    type,
    kind,
    widget: null,
    nullable: false,
    readonly: false,
    in_form: true,
    required: false,
    max_length: null,
    help: null,
    default: null,
    choices: [],
    multi: false,
    relation: null,
    sortable: true,
    searchable: false,
    filterable: false,
    primary_key: false,
    unique: false,
    // As the server sends it: true for a file or image field that has not turned links off, false for every other kind.
    takes_link: kind === "file" || kind === "image",
    ...extra,
  };
}

/** The `post` model of the `blog` plugin: the shapes the backend pinned in the room (message 16295). */
export function modelSchema(overrides: Partial<ModelSchema> = {}): ModelSchema {
  return {
    table: "post",
    plugin: "blog",
    label: "Posts",
    icon: "file-text",
    pk: "id",
    soft_delete: false,
    searchable: true,
    perms: FULL_ACCESS,
    password_field: null,
    audited: false,
    fields: [
      schemaField("id", "integer", "number", { primary_key: true, readonly: true }),
      schemaField("title", "text", "text", { required: true, searchable: true }),
      schemaField("status", "text", "select", {
        filterable: true,
        choices: [
          { value: "draft", label: "Draft" },
          { value: "published", label: "Published" },
        ],
      }),
      schemaField("views", "integer", "number"),
      schemaField("author", "fk", "fk", { relation: { kind: "fk", table: "authors" } }),
      schemaField("published_at", "datetime", "datetime-local", { nullable: true }),
    ],
    list: { display: ["title", "status", "views", "author", "published_at"], filters: ["status"], search_fields: ["title"], ordering: [], per_page: 25, inline_edit: [], column_widths: {} },
    actions: [],
    badges: { status: { published: { tone: "success", icon: "circle-check" }, draft: { tone: "warning" } } },
    ...overrides,
  };
}

export function listPayload(overrides: Partial<ListResponse> = {}): ListResponse {
  const column = (key: string, label: string, kind: FieldKind, type: string, align: "left" | "right" = "left") => ({
    key,
    label,
    kind,
    type,
    sortable: true,
    align,
    width: null,
  });
  return {
    columns: [
      column("title", "Title", "text", "text"),
      column("status", "Status", "select", "text"),
      column("views", "Views", "number", "integer", "right"),
      column("author", "Author", "fk", "fk"),
      column("published_at", "Published", "datetime-local", "datetime"),
    ],
    rows: [
      { id: 1, title: "Hello world", status: "published", views: 1200, author: { id: 7, table: "authors", label: "Ada" }, published_at: "2026-12-20T10:00:00Z" },
      { id: 2, title: "Second post", status: "draft", views: 0, author: { id: 8, table: "authors", label: null }, published_at: null },
    ],
    facets: [
      {
        field: "status",
        label: "Status",
        type: "text",
        // What the server sends: the distinct stored values, as text. Their labels are the schema's choices.
        values: ["draft", "published"],
      },
    ],
    page: { page: 1, page_size: 25, total: 2, total_pages: 1 },
    row_actions: { "1": ["view", "edit", "delete"], "2": ["view", "edit"] },
    searchable: true,
    trash: false,
    soft_delete: false,
    ...overrides,
  };
}

/** The query strings of every list request the app made for `post`, in order. */
export function listRequests(api: ReturnType<typeof mockApi>): URLSearchParams[] {
  return api.requests
    .filter((r) => r.method === "GET" && new URL(r.url).pathname === "/staff/api/models/post")
    .map((r) => new URL(r.url).searchParams);
}

/** A signed-in server that also serves the `post` model. `list` answers each list request. */
export function postServer(list: (query: URLSearchParams) => Response | Promise<Response> = () => json(200, listPayload()), schema = modelSchema()) {
  return signedInServer({
    "GET /staff/api/models/post/schema": () => json(200, schema),
    "GET /staff/api/models/post": (request) => list(new URL(request.url).searchParams),
    // A record nobody ever wrote to: an empty trail, not an error. A test about history overrides this.
    "GET /staff/api/models/post/1/history": () =>
      json(200, { table: "post", id: "1", entries: [], page: { page: 1, page_size: 5, total: 0, total_pages: 1 } }),
  });
}

/** `post` #1 as `GET /models/post/1` answers it: the same row as the list's first, with its relations and what the viewer may do. */
export function recordDoc(overrides: Partial<RecordDoc> = {}): RecordDoc {
  return {
    table: "post",
    pk: "id",
    soft_delete: false,
    label: "Hello world",
    link: { id: 1, table: "post", label: "Hello world" },
    record: {
      id: 1,
      title: "Hello world",
      status: "published",
      views: 1200,
      author: { id: 7, table: "authors", label: "Ada" },
      published_at: "2026-12-20T10:00:00Z",
    },
    m2m: {},
    reverse: [{ table: "comment", field: "post", label: "Comments", count: 2 }],
    perms: FULL_ACCESS,
    row_actions: ["view", "edit", "delete"],
    ...overrides,
  };
}

/** Make the window narrow (a phone) for the rest of a test: `min-width` queries stop matching, `max-width` ones match. */
export function setNarrowViewport() {
  const original = window.matchMedia;
  window.matchMedia = (query: string) => ({ ...original(query), matches: /\(max-width/.test(query) } as MediaQueryList);
  return () => {
    window.matchMedia = original;
  };
}
