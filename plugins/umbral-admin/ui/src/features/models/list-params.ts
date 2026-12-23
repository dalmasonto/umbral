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
/** The canonical spelling of a filter parameter: `filter_status[]=draft&filter_status[]=paid`. */
const LIST_SUFFIX = "[]";
const LIST_KEYS = new Set(["search", "sort", "order", "page", "page_size", "trash"]);
const isListKey = (key: string) => LIST_KEYS.has(key) || key.startsWith(FILTER_PREFIX);

function wholeNumber(raw: string | null, fallback: number): number {
  if (raw === null) return fallback;
  const value = Number(raw);
  return Number.isInteger(value) ? value : fallback;
}

/**
 * The filters in an address or a query, field → values. `filter_<field>[]=v` is the canonical form: one parameter per
 * value, each taken exactly as written, so a key that contains a comma is one key. A plain `filter_<field>=v` that
 * appears more than once is verbatim too; a single plain one keeps the old spelling `filter_<field>=a,b` as a list.
 */
function parseFilters(search: URLSearchParams): Record<string, string[]> {
  const verbatim = new Map<string, string[]>();
  const plain = new Map<string, string[]>();
  const add = (into: Map<string, string[]>, field: string, value: string) => into.set(field, [...(into.get(field) ?? []), value]);
  for (const [key, raw] of search) {
    if (!key.startsWith(FILTER_PREFIX)) continue;
    if (key.endsWith(LIST_SUFFIX)) add(verbatim, key.slice(FILTER_PREFIX.length, -LIST_SUFFIX.length), raw);
    else add(plain, key.slice(FILTER_PREFIX.length), raw);
  }
  for (const [field, values] of plain) {
    const taken = values.length === 1 ? (values[0] ?? "").split(",").map((value) => value.trim()) : values;
    verbatim.set(field, [...(verbatim.get(field) ?? []), ...taken]);
  }
  const filters: Record<string, string[]> = {};
  for (const [field, values] of verbatim) {
    // An empty filter is no filter.
    const kept = values.filter((value) => value !== "");
    if (field !== "" && kept.length > 0) filters[field] = kept;
  }
  return filters;
}

export function parseListParams(search: URLSearchParams, defaults: ListDefaults = {}): ListParams {
  const filters = parseFilters(search);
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
    for (const value of values) out.append(`${FILTER_PREFIX}${field}${LIST_SUFFIX}`, value);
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
    // One parameter per value, never joined: a value may contain a comma.
    if (values.length > 0) query[`${FILTER_PREFIX}${field}${LIST_SUFFIX}`] = values;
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

/**
 * The filters the server refused, from a 422's `fields`: field name → its messages. The server names the parameter it
 * refused (`filter_status[]`, or `filter_status`); both spellings are the filter on `status`.
 */
export function refusedFilters(fields: Record<string, string[]>): Record<string, string[]> {
  const refused: Record<string, string[]> = {};
  for (const [param, messages] of Object.entries(fields)) {
    if (!param.startsWith(FILTER_PREFIX)) continue;
    const name = param.slice(FILTER_PREFIX.length).replace(/\[\]$/, "");
    if (name !== "") refused[name] = [...(refused[name] ?? []), ...messages];
  }
  return refused;
}
