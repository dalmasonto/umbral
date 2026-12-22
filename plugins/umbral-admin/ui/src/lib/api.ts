/**
 * The admin's JSON API client. Every screen talks to `<admin_base>/api/*` through this, and nothing else
 * calls `fetch`. Contract (Codex, #1692): paths are relative to the API base, the session cookie rides
 * along, writes carry the CSRF token in the header the server names, and every failure is the envelope
 *
 *   { "error": { "code", "message", "fields"?, "non_field"?, "login_url"?, "csrf"? } }
 *
 * Whatever goes wrong becomes an {@link ApiError}: a network failure, a proxy's HTML 502, a 200 that is
 * not JSON. Nothing is swallowed, so the UI can always say what happened.
 */

export interface Csrf {
  token: string;
  /** The header the server expects the token in (e.g. `X-CSRF-Token`). */
  header: string;
}

export type Query = Record<string, string | number | boolean | null | undefined>;

export interface ApiErrorInit {
  status: number;
  code: string;
  message: string;
  fields?: Record<string, string[]>;
  nonField?: string[];
  loginUrl?: string | undefined;
  csrf?: Csrf | undefined;
  cause?: unknown;
}

export class ApiError extends Error {
  /** HTTP status, or 0 when no response was received (network failure, or refused client-side). */
  readonly status: number;
  /** The envelope's snake_case code, or one of the client's own: `network_error`, `bad_response`, `csrf_missing`. */
  readonly code: string;
  /** Per-column messages (`validation_failed`). */
  readonly fields: Record<string, string[]>;
  /** Messages about the record as a whole (`validation_failed`). */
  readonly nonField: string[];
  /** Where the server wants unauthenticated users sent (`unauthenticated`). */
  readonly loginUrl: string | undefined;
  /** A CSRF token the server handed out with the error, so a login can follow a 401 (`unauthenticated`). */
  readonly csrf: Csrf | undefined;

  constructor(init: ApiErrorInit) {
    super(init.message, init.cause === undefined ? undefined : { cause: init.cause });
    this.name = "ApiError";
    this.status = init.status;
    this.code = init.code;
    this.fields = init.fields ?? {};
    this.nonField = init.nonField ?? [];
    this.loginUrl = init.loginUrl;
    this.csrf = init.csrf;
  }

  get isUnauthenticated(): boolean {
    return this.code === "unauthenticated";
  }
}

export function isApiError(value: unknown): value is ApiError {
  return value instanceof ApiError;
}

export interface ApiClient {
  get<T>(path: string, query?: Query): Promise<T>;
  post<T>(path: string, body?: unknown): Promise<T>;
  put<T>(path: string, body?: unknown): Promise<T>;
  patch<T>(path: string, body?: unknown): Promise<T>;
  delete<T>(path: string, body?: unknown): Promise<T>;
  /** Set (or clear) the token sent on every write. Learned from `GET /bootstrap` or a login 401. */
  setCsrf(csrf: Csrf | null): void;
}

export interface ApiClientOptions {
  /** e.g. `/admin/api`, from the page bootstrap. No trailing slash. */
  apiBase: string;
  /** Injected in tests; defaults to the global `fetch`. */
  fetch?: typeof fetch;
}

type Verb = "POST" | "PUT" | "PATCH" | "DELETE";

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function stringArray(value: unknown): string[] {
  return Array.isArray(value) ? value.filter((v): v is string => typeof v === "string") : [];
}

function parseCsrf(value: unknown): Csrf | undefined {
  if (!isRecord(value)) return undefined;
  const { token, header } = value;
  return typeof token === "string" && typeof header === "string" ? { token, header } : undefined;
}

/** The envelope's `error` object, or `undefined` when the body is not one. */
function envelopeError(status: number, body: unknown): ApiError | undefined {
  if (!isRecord(body) || !isRecord(body.error)) return undefined;
  const { code, message, fields, non_field, login_url, csrf } = body.error;
  if (typeof code !== "string" || typeof message !== "string") return undefined;
  const fieldMessages: Record<string, string[]> = {};
  if (isRecord(fields)) {
    for (const [name, messages] of Object.entries(fields)) fieldMessages[name] = stringArray(messages);
  }
  return new ApiError({
    status,
    code,
    message,
    fields: fieldMessages,
    nonField: stringArray(non_field),
    loginUrl: typeof login_url === "string" ? login_url : undefined,
    csrf: parseCsrf(csrf),
  });
}

function buildUrl(apiBase: string, path: string, query: Query | undefined): string {
  if (!path.startsWith("/")) throw new Error(`API paths start with "/": got ${JSON.stringify(path)}`);
  const params = new URLSearchParams();
  for (const [key, value] of Object.entries(query ?? {})) {
    if (value !== undefined && value !== null) params.set(key, String(value));
  }
  const qs = params.toString();
  return `${apiBase}${path}${qs ? `?${qs}` : ""}`;
}

export function createApiClient(options: ApiClientOptions): ApiClient {
  let csrf: Csrf | null = null;
  // Resolved per call, not captured: lets tests stub the global and avoids an unbound `window.fetch`.
  const doFetch: typeof fetch = options.fetch ?? ((input, init) => globalThis.fetch(input, init));

  async function request<T>(method: "GET" | Verb, url: string, body?: unknown): Promise<T> {
    const headers = new Headers({ Accept: "application/json" });
    if (method !== "GET") {
      if (!csrf) {
        throw new ApiError({
          status: 0,
          code: "csrf_missing",
          message: "No CSRF token is known yet: load /bootstrap (or fail a login) before writing.",
        });
      }
      headers.set(csrf.header, csrf.token);
    }
    let payload: string | undefined;
    if (body !== undefined) {
      headers.set("Content-Type", "application/json");
      payload = JSON.stringify(body);
    }

    let response: Response;
    try {
      response = await doFetch(url, { method, headers, body: payload, credentials: "same-origin" });
    } catch (cause) {
      throw new ApiError({
        status: 0,
        code: "network_error",
        message: `Could not reach the server: ${cause instanceof Error ? cause.message : String(cause)}`,
        cause,
      });
    }

    if (response.status === 204) return undefined as T;

    const text = await response.text();
    let parsed: unknown;
    let parseFailed = false;
    try {
      parsed = text === "" ? undefined : JSON.parse(text);
    } catch {
      parseFailed = true;
    }

    if (!response.ok) {
      throw (
        envelopeError(response.status, parsed) ??
        new ApiError({
          status: response.status,
          code: "bad_response",
          message: `The server answered ${response.status} ${response.statusText}`.trim() +
            " without an error envelope (is something between the browser and the admin?).",
        })
      );
    }
    if (parseFailed || parsed === undefined) {
      throw new ApiError({
        status: response.status,
        code: "bad_response",
        message: `The server answered ${response.status} with something that is not JSON.`,
      });
    }
    return parsed as T;
  }

  const write =
    (verb: Verb) =>
    <T>(path: string, body?: unknown) =>
      request<T>(verb, buildUrl(options.apiBase, path, undefined), body);

  return {
    get: (path, query) => request("GET", buildUrl(options.apiBase, path, query)),
    post: write("POST"),
    put: write("PUT"),
    patch: write("PATCH"),
    delete: write("DELETE"),
    setCsrf(next) {
      csrf = next;
    },
  };
}
