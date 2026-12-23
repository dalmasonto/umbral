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

/** A list value is sent as one parameter per item (`key=a&key=b`), never joined into one string. */
export type Query = Record<string, string | number | boolean | null | undefined | readonly string[]>;

export interface ApiErrorInit {
  status: number;
  code: string;
  message: string;
  fields?: Record<string, string[]>;
  nonField?: string[];
  loginUrl?: string | undefined;
  csrf?: Csrf | undefined;
  retryAfter?: number | undefined;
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
  /** Seconds to wait before trying again (`rate_limited`, from the `Retry-After` header), when it was given. */
  readonly retryAfter: number | undefined;

  constructor(init: ApiErrorInit) {
    super(init.message, init.cause === undefined ? undefined : { cause: init.cause });
    this.name = "ApiError";
    this.status = init.status;
    this.code = init.code;
    this.fields = init.fields ?? {};
    this.nonField = init.nonField ?? [];
    this.loginUrl = init.loginUrl;
    this.csrf = init.csrf;
    this.retryAfter = init.retryAfter;
  }

  get isUnauthenticated(): boolean {
    return this.code === "unauthenticated";
  }
}

export function isApiError(value: unknown): value is ApiError {
  return value instanceof ApiError;
}

/** A file the server answered with, instead of JSON (an action's download). */
export interface DownloadedFile {
  blob: Blob;
  filename: string;
  contentType: string;
}

export type JsonOrFile<T> = { kind: "json"; data: T } | { kind: "file"; file: DownloadedFile };

export interface ApiClient {
  get<T>(path: string, query?: Query): Promise<T>;
  post<T>(path: string, body?: unknown): Promise<T>;
  /**
   * A write whose success may be a file: an action that downloads answers with the file itself. Only a response
   * marked `Content-Disposition: attachment` counts as one, so an HTML page from a proxy is still an error.
   */
  postForResult<T>(path: string, body?: unknown): Promise<JsonOrFile<T>>;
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
  /**
   * Fetches a fresh CSRF token (the session layer re-reads `/bootstrap`), or `null` when there is none.
   * When set, a write rejected with `csrf_failed` is retried once with the new token.
   */
  refreshCsrf?: () => Promise<Csrf | null>;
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

/** `Retry-After: 17` → 17. The HTTP-date form is not supported (the admin API sends seconds). */
function parseRetryAfter(header: string | null): number | undefined {
  return header !== null && /^\d+$/.test(header.trim()) ? Number(header.trim()) : undefined;
}

/** The envelope's `error` object, or `undefined` when the body is not one. */
function envelopeError(status: number, body: unknown, retryAfter?: number): ApiError | undefined {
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
    retryAfter,
  });
}

/** `csrf_failed`, or a 403 that carries no envelope (see `request`). */
function isRejectedToken(error: unknown): boolean {
  return isApiError(error) && (error.code === "csrf_failed" || (error.code === "bad_response" && error.status === 403));
}

/**
 * The file name in a `Content-Disposition` header (RFC 6266), or `null`. The UTF-8 form wins over the plain one.
 * Only the last path segment is kept: a name the server sends must never place a file anywhere but where the
 * browser saves downloads.
 */
export function filenameFromDisposition(header: string | null): string | null {
  if (header === null) return null;
  const encoded = /filename\*\s*=\s*UTF-8''([^;]+)/i.exec(header);
  let raw: string | undefined;
  if (encoded) {
    try {
      raw = decodeURIComponent(encoded[1]!.trim());
    } catch {
      raw = undefined; // malformed escapes: fall through to the plain form
    }
  }
  raw ??= /filename\s*=\s*(?:"((?:[^"\\]|\\.)*)"|([^;]+))/i.exec(header)?.slice(1).find((part) => part !== undefined)?.trim();
  if (!raw) return null;
  const name = raw.replace(/\\(.)/g, "$1").split(/[\\/]/).pop();
  return name ? name : null;
}

function buildUrl(apiBase: string, path: string, query: Query | undefined): string {
  if (!path.startsWith("/")) throw new Error(`API paths start with "/": got ${JSON.stringify(path)}`);
  const params = new URLSearchParams();
  for (const [key, value] of Object.entries(query ?? {})) {
    if (value === undefined || value === null) continue;
    if (typeof value === "object") for (const item of value) params.append(key, item);
    else params.set(key, String(value));
  }
  const qs = params.toString();
  return `${apiBase}${path}${qs ? `?${qs}` : ""}`;
}

export function createApiClient(options: ApiClientOptions): ApiClient {
  let csrf: Csrf | null = null;
  // Resolved per call, not captured: lets tests stub the global and avoids an unbound `window.fetch`.
  const doFetch: typeof fetch = options.fetch ?? ((input, init) => globalThis.fetch(input, init));

  /** One exchange with the server: the request as built here, the response as it came back. */
  async function exchange(method: "GET" | Verb, url: string, body: unknown): Promise<Response> {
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
    let payload: string | FormData | undefined;
    if (body instanceof FormData) {
      // A record write that carries files: the browser sets the multipart Content-Type itself, with the boundary it chose. Setting one
      // here would drop the boundary and the server could not read the parts.
      payload = body;
    } else if (body !== undefined) {
      headers.set("Content-Type", "application/json");
      payload = JSON.stringify(body);
    }
    try {
      return await doFetch(url, { method, headers, body: payload, credentials: "same-origin" });
    } catch (cause) {
      throw new ApiError({
        status: 0,
        code: "network_error",
        message: `Could not reach the server: ${cause instanceof Error ? cause.message : String(cause)}`,
        cause,
      });
    }
  }

  type Interpreted = { kind: "json"; data: unknown } | { kind: "empty" } | { kind: "file"; file: DownloadedFile };

  /** What a response means: JSON, nothing, a file (only when asked for, and only an attachment), or an ApiError. */
  async function interpret(response: Response, allowFile: boolean): Promise<Interpreted> {
    if (response.status === 204) return { kind: "empty" };

    const disposition = response.headers.get("Content-Disposition");
    if (allowFile && response.ok && disposition !== null && /^\s*attachment/i.test(disposition)) {
      return {
        kind: "file",
        file: {
          blob: await response.blob(),
          filename: filenameFromDisposition(disposition) ?? "download",
          contentType: response.headers.get("Content-Type") ?? "application/octet-stream",
        },
      };
    }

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
        envelopeError(response.status, parsed, parseRetryAfter(response.headers.get("Retry-After"))) ??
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
    return { kind: "json", data: parsed };
  }

  /**
   * A request, interpreted. A write whose token the server rejected is retried ONCE with a fresh token when the
   * caller can supply one: the token is rejected before any handler runs, so repeating the write is safe, and a
   * stale token (rotated session, expired cookie) is the commonest reason for it.
   *
   * The primary signal is the `csrf_failed` envelope. The safety net is a 403 with no envelope at all,
   * which is what `SecurityPlugin` sent before it answered JSON requests in JSON; if that retry fails too,
   * the error stays the accurate `bad_response`, never renamed, so a proxy's 403 is not blamed on CSRF.
   */
  async function request(method: "GET" | Verb, url: string, body: unknown, allowFile: boolean): Promise<Interpreted> {
    try {
      return await interpret(await exchange(method, url, body), allowFile);
    } catch (error) {
      if (method === "GET" || !options.refreshCsrf || !isRejectedToken(error)) throw error;
      let fresh: Csrf | null;
      try {
        fresh = await options.refreshCsrf();
      } catch (refreshError) {
        // The write's own failure is what the user needs to see; do not lose why the refresh failed.
        console.warn("umbral admin: could not refresh the CSRF token", refreshError);
        throw error;
      }
      if (!fresh) throw error;
      csrf = fresh;
      return interpret(await exchange(method, url, body), allowFile);
    }
  }

  async function json<T>(method: "GET" | Verb, url: string, body?: unknown): Promise<T> {
    const out = await request(method, url, body, false);
    // `interpret` only returns a file when one was asked for, which `json` never does.
    return (out.kind === "json" ? out.data : undefined) as T;
  }

  const write =
    (verb: Verb) =>
    <T>(path: string, body?: unknown) =>
      json<T>(verb, buildUrl(options.apiBase, path, undefined), body);

  return {
    get: (path, query) => json("GET", buildUrl(options.apiBase, path, query)),
    post: write("POST"),
    put: write("PUT"),
    patch: write("PATCH"),
    delete: write("DELETE"),
    async postForResult<T>(path: string, body?: unknown): Promise<JsonOrFile<T>> {
      const out = await request("POST", buildUrl(options.apiBase, path, undefined), body, true);
      if (out.kind === "file") return out;
      return { kind: "json", data: (out.kind === "json" ? out.data : undefined) as T };
    },
    setCsrf(next) {
      csrf = next;
    },
  };
}
