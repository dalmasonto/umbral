/**
 * A model list's state lives in the URL, so a view is shareable and back/forward works: search, filters, sort,
 * page and trash. The names match the API's query (`search`, `filter_<field>`, `sort`, `order`, `page`,
 * `page_size`, `trash`), so what the address bar says is what the server is asked.
 *
 * The record Sheet keeps its own parameters (`record`, `mode`) in the same query string. Nothing here touches
 * them, so filtering never closes an open record.
 */
import type { Query } from "@/lib/api";

export const DEFAULT_PAGE_SIZE = 25;
/** The API accepts 1..200. */
export const MAX_PAGE_SIZE = 200;

export interface ListParams {
  search: string;
  /** Field → the values it may have (any of). */
  filters: Record<string, string[]>;
  sort: string | null;
  order: "asc" | "desc";
  page: number;
  pageSize: number;
  trash: boolean;
}

export interface ListDefaults {
  /** The model's own page size (`schema.list.per_page`), used when the URL has none. */
  pageSize?: number;
}

const FILTER_PREFIX = "filter_";
const LIST_KEYS = new Set(["search", "sort", "order", "page", "page_size", "trash"]);
const isListKey = (key: string) => LIST_KEYS.has(key) || key.startsWith(FILTER_PREFIX);

function wholeNumber(raw: string | null, fallback: number): number {
  if (raw === null) return fallback;
  const value = Number(raw);
  return Number.isInteger(value) ? value : fallback;
}

export function parseListParams(search: URLSearchParams, defaults: ListDefaults = {}): ListParams {
  const filters: Record<string, string[]> = {};
  for (const [key, raw] of search) {
    if (!key.startsWith(FILTER_PREFIX)) continue;
    const values = raw
      .split(",")
      .map((value) => value.trim())
      .filter(Boolean);
    // An empty filter is no filter.
    if (values.length > 0) filters[key.slice(FILTER_PREFIX.length)] = values;
  }
  const defaultPageSize = defaults.pageSize ?? DEFAULT_PAGE_SIZE;
  return {
    search: search.get("search") ?? "",
    filters,
    sort: search.get("sort") || null,
    order: search.get("order") === "desc" ? "desc" : "asc",
    page: Math.max(1, wholeNumber(search.get("page"), 1)),
    pageSize: Math.min(MAX_PAGE_SIZE, Math.max(1, wholeNumber(search.get("page_size"), defaultPageSize))),
    trash: search.get("trash") === "1",
  };
}

/** The URL form of a state, leaving out every default so addresses stay short. */
export function listSearch(params: ListParams, defaults: ListDefaults = {}): URLSearchParams {
  const out = new URLSearchParams();
  if (params.search) out.set("search", params.search);
  for (const [field, values] of Object.entries(params.filters)) {
    if (values.length > 0) out.set(`${FILTER_PREFIX}${field}`, values.join(","));
  }
  if (params.sort !== null) {
    out.set("sort", params.sort);
    // An order without a sort means nothing.
    if (params.order !== "asc") out.set("order", params.order);
  }
  if (params.page > 1) out.set("page", String(params.page));
  if (params.pageSize !== (defaults.pageSize ?? DEFAULT_PAGE_SIZE)) out.set("page_size", String(params.pageSize));
  if (params.trash) out.set("trash", "1");
  return out;
}

/** The query the list endpoint is called with. */
export function toApiQuery(params: ListParams): Query {
  const query: Query = {};
  if (params.search) query.search = params.search;
  for (const [field, values] of Object.entries(params.filters)) {
    if (values.length > 0) query[`${FILTER_PREFIX}${field}`] = values.join(",");
  }
  if (params.sort !== null) {
    query.sort = params.sort;
    query.order = params.order;
  }
  query.page = params.page;
  query.page_size = params.pageSize;
  if (params.trash) query.trash = 1;
  return query;
}

/** What decides WHICH rows there are. Changing any of them starts again from page 1. */
const RESULT_SET_KEYS: ReadonlyArray<keyof ListParams> = ["search", "filters", "sort", "order", "trash", "pageSize"];

/**
 * The URL with one part of the list state changed. Parameters this module does not own (the Sheet's
 * `record` and `mode`, anything else) are kept as they are.
 */
export function withListChange(current: URLSearchParams, change: Partial<ListParams>, defaults: ListDefaults = {}): URLSearchParams {
  const params: ListParams = { ...parseListParams(current, defaults), ...change };
  if (!("page" in change) && RESULT_SET_KEYS.some((key) => key in change)) params.page = 1;

  const next = new URLSearchParams(current);
  for (const key of [...next.keys()]) if (isListKey(key)) next.delete(key);
  for (const [key, value] of listSearch(params, defaults)) next.append(key, value);
  return next;
}
