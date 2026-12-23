import { keepPreviousData, useQuery } from "@tanstack/react-query";
import { useApi, usePage } from "@/app/services";
import type { WidgetCatalogEntry, WidgetData } from "@/lib/api-types";

export const catalogKey = ["dashboard", "catalog"] as const;

/**
 * The widgets this viewer may see, in the order they arranged them, each with the filters it declares and the size
 * in force (`span`; `default_span` is what it was registered with).
 */
export function useDashboardCatalog() {
  const api = useApi();
  return useQuery({ queryKey: catalogKey, queryFn: () => api.get<WidgetCatalogEntry[]>("/dashboard/catalog") });
}

/**
 * One widget's data under the filters that were asked for. A filter that is not sent falls back, on the server, to what
 * this person last picked and then to its default, so the controls are drawn from what the answer says is in force.
 */
export function useWidgetData(key: string, params: Record<string, string>) {
  const api = useApi();
  return useQuery({
    queryKey: ["dashboard", "widget", key, params],
    queryFn: () => api.get<WidgetData>(`/dashboard/widgets/${encodeURIComponent(key)}/data`, params),
    // A new filter keeps the last numbers on screen (marked stale) until the new ones arrive.
    placeholderData: keepPreviousData,
  });
}

/** Where a widget's rows download as CSV, under the same filters as the data on screen. A plain link: the browser sends the session. */
export function useExportHref(key: string, params: Record<string, string>): string {
  const { apiBase } = usePage();
  const query = new URLSearchParams(params).toString();
  return `${apiBase}/dashboard/widgets/${encodeURIComponent(key)}/export.csv${query ? `?${query}` : ""}`;
}
