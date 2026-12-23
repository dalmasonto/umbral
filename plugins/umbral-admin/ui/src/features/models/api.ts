import { keepPreviousData, useQuery } from "@tanstack/react-query";
import { useApi } from "@/app/services";
import type { ListResponse, ModelSchema } from "@/lib/api-types";
import { toApiQuery, type ListParams } from "@/features/models/list-params";

const modelPath = (table: string) => `/models/${encodeURIComponent(table)}`;

export const modelKeys = {
  /** Everything about one model, so a write can drop it all at once. */
  all: (table: string) => ["model", table] as const,
  schema: (table: string) => ["model", table, "schema"] as const,
  list: (table: string, params: ListParams) => ["model", table, "list", params] as const,
};

/** The model's fields, list configuration and actions. It changes with a deploy, not with the data. */
export function useModelSchema(table: string) {
  const api = useApi();
  return useQuery({
    queryKey: modelKeys.schema(table),
    queryFn: () => api.get<ModelSchema>(`${modelPath(table)}/schema`),
    staleTime: 5 * 60_000,
  });
}

/**
 * One page of rows. The previous page stays on screen (dimmed, via `isPlaceholderData`) while the next one
 * loads, so paging and sorting do not flash the table empty.
 */
export function useModelList(table: string, params: ListParams) {
  const api = useApi();
  return useQuery({
    queryKey: modelKeys.list(table, params),
    queryFn: () => api.get<ListResponse>(modelPath(table), toApiQuery(params)),
    placeholderData: keepPreviousData,
  });
}
