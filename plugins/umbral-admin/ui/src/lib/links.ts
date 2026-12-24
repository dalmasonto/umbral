/**
 * Every in-app URL is built here, so the UI never guesses a URL at a call site (a hard requirement: every
 * entity shown on screen is a link to where you can act on it).
 *
 * A record's primary surface is a wide right Sheet over its model's list, addressed by the URL
 * (`/models/post?record=7&mode=edit`) so back/forward, refresh and shared links work. The full-page record
 * route is the deep-link / "open in full page" target.
 *
 * Paths are relative to the router's basename (`<admin_base>/app`).
 */
import type { ModelTarget } from "@/lib/api-types";

export type SheetMode = "preview" | "edit" | "create" | "history";

export interface SheetState {
  mode: SheetMode;
  /** The record's primary key as a string; absent in `create` mode. */
  record?: string;
}

const enc = encodeURIComponent;

export const paths = {
  home: "/",
  login: "/login",
  model: (table: string) => `/models/${enc(table)}`,
  /** The model's list with a record open in the Sheet. */
  record: (table: string, id: string | number, mode: Exclude<SheetMode, "create"> = "preview") =>
    `/models/${enc(table)}?${sheetSearch({ mode, record: String(id) })}`,
  /** The model's list with the Sheet open on a blank form. */
  create: (table: string) => `/models/${enc(table)}?${sheetSearch({ mode: "create" })}`,
  /** The list of `table` filtered to the rows whose `field` points at `id`: where a reverse relation leads. */
  related: (table: string, field: string, id: string | number) => `/models/${enc(table)}?${new URLSearchParams({ [`filter_${field}[]`]: String(id) }).toString()}`,
  /** The full-page record route: the deep link, and the "open in full page" target. */
  recordPage: (table: string, id: string | number) => `/models/${enc(table)}/${enc(String(id))}`,
  /** The audit log; a model's or record's own history is the same page with filters (`audit-params.ts`). */
  audit: "/system/audit",
  /** The plugins this app loads and what each adds. */
  plugins: "/system/plugins",
  /** The Plugins screen with one plugin selected. */
  plugin: (name: string) => `/system/plugins?plugin=${encodeURIComponent(name)}`,
  /** The databases the app uses, their pools, extensions and migration status. */
  databases: "/system/databases",
  /** How the registered models link to each other. */
  schema: "/system/schema",
  /** The Schema screen with one model in focus. */
  schemaOf: (table: string) => `/system/schema?model=${encodeURIComponent(table)}`,
  /** The models backed by a SQL view. */
  databaseViews: "/system/views",
  view: (path: string) => `/views/${path.split("/").map(enc).join("/")}`,
} as const;

/** `record=7&mode=edit`. Preview is the default mode, so it is left out of the URL. */
export function sheetSearch(state: SheetState): string {
  const params = new URLSearchParams();
  if (state.record !== undefined) params.set("record", state.record);
  if (state.mode !== "preview") params.set("mode", state.mode);
  return params.toString();
}

/** The Sheet the URL asks for, or `null` when it asks for none (or for something malformed). */
export function parseSheetState(search: URLSearchParams): SheetState | null {
  const record = search.get("record");
  const mode = search.get("mode");
  if (mode === "create") return record === null ? { mode: "create" } : null;
  if (mode !== null && mode !== "edit" && mode !== "preview" && mode !== "history") return null;
  if (record === null || record === "") return null;
  return { mode: mode === "edit" ? "edit" : mode === "history" ? "history" : "preview", record };
}

/** A reference to something the UI can link to. Servers send `{table, id, label}` for records. */
export type EntityRef =
  /**
   * `target` comes from the server: `"audit"` leads to the audit log, since that table is not a generic model. `"none"`
   * has nowhere to lead: `EntityLink` draws its name as plain text, and `entityPath` is never asked for it. `note` is the server's sentence saying
   * where such a table's content lives (`target_note`); `EntityLink` draws it as given and never writes one itself.
   */
  | { kind: "model"; table: string; target?: ModelTarget | undefined; note?: string | undefined }
  | { kind: "record"; table: string; id: string | number; mode?: "preview" | "edit"; target?: ModelTarget | undefined }
  | { kind: "view"; path: string };

export function entityPath(ref: EntityRef): string {
  switch (ref.kind) {
    case "model":
      if (ref.target === "none") throw new Error(`"${ref.table}" has no page to link to; draw its name without a link`);
      return ref.target === "audit" ? paths.audit : paths.model(ref.table);
    case "record":
      if (ref.target === "none") throw new Error(`"${ref.table}" has no page to link to; draw the record without a link`);
      // A row of the audit trail is an entry of the audit log: that is where it can be read.
      return ref.target === "audit" ? `${paths.audit}?${new URLSearchParams({ entry: String(ref.id) })}` : paths.record(ref.table, ref.id, ref.mode);
    case "view":
      return paths.view(ref.path);
  }
}

/**
 * Where to go after signing in. `next` comes from the URL, so it is untrusted: only an in-app absolute path is
 * honoured. Anything that could leave the app (`//evil.com`, `https://…`, a backslash trick, control
 * characters) or bounce straight back to the login screen falls back to the home page.
 */
export function safeNext(raw: string | null | undefined): string {
  if (!raw || !raw.startsWith("/") || raw.startsWith("//") || raw.includes("\\")) return paths.home;
  if (/[\u0000-\u001f\u007f]/.test(raw)) return paths.home;
  const path = raw.split(/[?#]/)[0];
  return path === paths.login ? paths.home : raw;
}

/**
 * The URL with the record Sheet opened, switched or closed (`null`), keeping every other parameter, so the list
 * behind it keeps its search, filters, sort and page.
 */
export function withSheet(current: URLSearchParams, state: SheetState | null): URLSearchParams {
  const next = new URLSearchParams(current);
  next.delete("record");
  next.delete("mode");
  if (state) for (const [key, value] of new URLSearchParams(sheetSearch(state))) next.set(key, value);
  return next;
}
