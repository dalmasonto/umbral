/**
 * The page-level bootstrap the umbral-admin crate injects into `index.html` at serve time
 * (`<meta name="umbral-admin" content='{"adminBase":…}'>`; see `src/spa.rs`). The SPA never
 * hard-codes `/admin`: every URL it builds derives from these three values.
 */
export interface Bootstrap {
  /** Where the admin is mounted, e.g. `/admin` (no trailing slash). */
  adminBase: string;
  /** Where this SPA is mounted, e.g. `/admin` (no trailing slash; `""` when served at the root). */
  appBase: string;
  /** The JSON API root, e.g. `/admin/api` (no trailing slash). */
  apiBase: string;
  /** The configured site title, present before sign-in (gaps8 #120). */
  siteTitle?: string;
}

/** Thrown when the page was not served by umbral-admin (or the wiring is broken). Never swallowed. */
export class BootstrapError extends Error {
  constructor(message: string) {
    super(message);
    this.name = "BootstrapError";
  }
}

const FIELDS = ["adminBase", "appBase", "apiBase"] as const;

export function readBootstrap(doc: Document = document): Bootstrap {
  const meta = doc.querySelector<HTMLMetaElement>('meta[name="umbral-admin"]');
  if (!meta) {
    throw new BootstrapError(
      'index.html has no <meta name="umbral-admin"> bootstrap tag. The page must be served by the ' +
        "umbral-admin plugin (or by `npm run dev`, whose Vite plugin injects it).",
    );
  }
  let raw: unknown;
  try {
    raw = JSON.parse(meta.content);
  } catch (cause) {
    throw new BootstrapError(`the umbral-admin bootstrap tag is not valid JSON: ${String(cause)}`);
  }
  if (typeof raw !== "object" || raw === null) {
    throw new BootstrapError("the umbral-admin bootstrap tag must hold a JSON object");
  }
  const record = raw as Record<string, unknown>;
  const out = {} as Bootstrap;
  for (const field of FIELDS) {
    const value = record[field];
    if (typeof value !== "string") {
      throw new BootstrapError(`the umbral-admin bootstrap tag is missing the string field "${field}"`);
    }
    out[field] = value.replace(/\/+$/, "");
  }
  if (typeof record.siteTitle === "string" && record.siteTitle.length > 0) {
    out.siteTitle = record.siteTitle;
  }
  return out;
}
