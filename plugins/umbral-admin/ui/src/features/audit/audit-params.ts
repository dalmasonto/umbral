import type { Query } from "@/lib/api";
import { paths } from "@/lib/links";

/**
 * The audit list's state lives in the URL, like a model list's: the exact-match filters the API takes (`model`, `row`,
 * `actor`, `action`, `source`), a date-and-time range (`start`, `end`: ISO-8601 with the viewer's offset, start
 * inclusive and end exclusive), the page, and which entry is open in the detail panel (`entry`).
 */
export const AUDIT_FILTERS = ["model", "row", "actor", "action", "source"] as const;
export type AuditFilterKey = (typeof AUDIT_FILTERS)[number];

export interface AuditRange {
  start?: string;
  end?: string;
}

export interface AuditParams {
  filters: Partial<Record<AuditFilterKey, string>>;
  /** Both ends or neither: half a range is not a range. */
  range: AuditRange;
  page: number;
  pageSize: number;
  entry: string | null;
  /** The search box (`q`): one term over models, actors and records, resolved by the server. */
  search: string;
}

const MAX_PAGE_SIZE = 200;
const DEFAULT_PAGE_SIZE = 25;

function whole(raw: string | null, fallback: number): number {
  const value = raw === null ? NaN : Number(raw);
  return Number.isInteger(value) ? value : fallback;
}

export function parseAuditParams(search: URLSearchParams): AuditParams {
  const filters: AuditParams["filters"] = {};
  for (const key of AUDIT_FILTERS) {
    const value = search.get(key);
    if (value) filters[key] = value;
  }
  const start = search.get("start");
  const end = search.get("end");
  return {
    filters,
    range: start && end ? { start, end } : {},
    page: Math.max(1, whole(search.get("page"), 1)),
    pageSize: Math.min(MAX_PAGE_SIZE, Math.max(1, whole(search.get("page_size"), DEFAULT_PAGE_SIZE))),
    entry: search.get("entry") || null,
    search: search.get("q")?.trim() ?? "",
  };
}

export function toAuditQuery(params: AuditParams): Query {
  return { ...params.filters, ...params.range, ...(params.search ? { q: params.search } : {}), page: params.page, page_size: params.pageSize };
}

/** The URL's parameters with a change applied. Changing a filter or the page size goes back to page 1 and closes the panel. */
export function withAuditChange(current: URLSearchParams, change: Partial<{ filters: AuditParams["filters"]; range: AuditRange; page: number; pageSize: number; entry: string | null; search: string }>): URLSearchParams {
  const next = new URLSearchParams(current);
  if (change.filters !== undefined) {
    for (const key of AUDIT_FILTERS) next.delete(key);
    for (const [key, value] of Object.entries(change.filters)) if (value) next.set(key, value);
    next.delete("page");
    next.delete("entry");
  }
  if (change.range !== undefined) {
    next.delete("start");
    next.delete("end");
    if (change.range.start && change.range.end) {
      next.set("start", change.range.start);
      next.set("end", change.range.end);
    }
    next.delete("page");
    next.delete("entry");
  }
  if (change.search !== undefined) {
    const term = change.search.trim();
    if (term) next.set("q", term);
    else next.delete("q");
    next.delete("page");
    next.delete("entry");
  }
  if (change.pageSize !== undefined) {
    if (change.pageSize === DEFAULT_PAGE_SIZE) next.delete("page_size");
    else next.set("page_size", String(change.pageSize));
    next.delete("page");
  }
  if (change.page !== undefined) {
    if (change.page <= 1) next.delete("page");
    else next.set("page", String(change.page));
  }
  if (change.entry !== undefined) {
    if (change.entry === null) next.delete("entry");
    else next.set("entry", change.entry);
  }
  return next;
}

/** The audit list filtered to one record: where "All changes to this record" goes. */
export const auditForRecord = (table: string, id: string | number) => `${paths.audit}?${new URLSearchParams({ model: table, row: String(id) }).toString()}`;

/** The audit list filtered to one model: where the list's History button goes. */
export const auditForModel = (table: string) => `${paths.audit}?${new URLSearchParams({ model: table }).toString()}`;
