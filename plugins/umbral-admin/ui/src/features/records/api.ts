import { keepPreviousData, useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useApi } from "@/app/services";
import type { ApiClient } from "@/lib/api";
import { isFullRecord, type HistoryPage, type RecordDoc, type RecordId, type RecordWriteAnswer, type RelationOptions, type RelationResolved } from "@/lib/api-types";
import { modelKeys } from "@/features/models/api";

const modelPath = (table: string) => `/models/${encodeURIComponent(table)}`;
const recordPath = (table: string, id: RecordId) => `${modelPath(table)}/${encodeURIComponent(String(id))}`;

export const recordKeys = {
  one: (table: string, id: string) => [...modelKeys.all(table), "record", id] as const,
  /** Under the record's own key, so anything that refreshes the record refreshes what happened to it. */
  history: (table: string, id: string, page: number, pageSize: number) => [...modelKeys.all(table), "record", id, "history", page, pageSize] as const,
  resolved: (table: string, field: string, ids: string[]) => [...modelKeys.all(table), "resolved", field, ...ids] as const,
  options: (table: string, field: string, search: string) => [...modelKeys.all(table), "options", field, search] as const,
};

/** How one record is read. Shared, so every place that names a record (the Sheet, a filter chip) reads it the same way. */
export const recordQuery = (api: ApiClient, table: string, id: string) => ({
  queryKey: recordKeys.one(table, id),
  queryFn: () => api.get<RecordDoc>(recordPath(table, id)),
  staleTime: 0,
});

/** One record with its relations and what the viewer may do to it. Always read fresh: it is what an edit starts from. */
export function useRecord(table: string, id: string | undefined) {
  const api = useApi();
  return useQuery({ ...recordQuery(api, table, id ?? ""), enabled: id !== undefined });
}

/**
 * A record write that carries files: one text part `body` holding the record's JSON, and one part per file named by
 * its field. The browser sets the multipart boundary itself, so no content type is given.
 */
export function multipartBody(body: Record<string, unknown>, files: Record<string, File>): FormData {
  const form = new FormData();
  form.append("body", JSON.stringify(body));
  for (const [field, file] of Object.entries(files)) form.append(field, file, file.name);
  return form;
}

/**
 * Save: `PATCH` an existing record with only the fields that changed, `POST` a new one. Both answer with the
 * saved record (which replaces the cached copy) or, for a viewer who cannot view it, just its id; every list of
 * the model is refetched (a title, a sort
 * position or a filter match may have changed). Validation errors (422) are left to the caller to show on the
 * fields they belong to.
 */
export function useSaveRecord(table: string) {
  const api = useApi();
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: ({ id, body, files = {} }: { id: string | null; body: Record<string, unknown>; files?: Record<string, File> }) => {
      // Files make it a multipart request; without any it stays the JSON request every other write is.
      const payload = Object.keys(files).length > 0 ? multipartBody(body, files) : body;
      return id === null ? api.post<RecordWriteAnswer>(modelPath(table), payload) : api.patch<RecordWriteAnswer>(recordPath(table, id), payload);
    },
    onSuccess: (answer) => {
      // A viewer who may change but not view gets no record back: there is nothing to cache for them.
      if (isFullRecord(answer)) queryClient.setQueryData(recordKeys.one(table, String(answer.record[answer.pk])), answer);
      // A save is a new entry in the record's history.
      void queryClient.invalidateQueries({ queryKey: [...modelKeys.all(table), "record", isFullRecord(answer) ? String(answer.record[answer.pk]) : String(answer.id), "history"] });
      void queryClient.invalidateQueries({ queryKey: [...modelKeys.all(table), "list"] });
    },
  });
}

/**
 * The labels of records already chosen (a list's filter holds only their ids), in one request. An id with no row is left
 * out of the answer; a viewer who may not view the related model gets a 403, which the caller draws as restricted.
 */
export function useResolvedOptions(table: string, field: string, ids: string[]) {
  const api = useApi();
  return useQuery({
    queryKey: recordKeys.resolved(table, field, ids),
    queryFn: () => api.get<RelationResolved>(`${modelPath(table)}/${encodeURIComponent(field)}/options/resolve`, { "ids[]": ids }),
    enabled: ids.length > 0,
    staleTime: 30_000,
  });
}

/** A record's trail, newest first and paged: what was done to it, by whom, and when. */
export function useRecordHistory(table: string, id: string, page: number, pageSize: number) {
  const api = useApi();
  return useQuery({
    queryKey: recordKeys.history(table, id, page, pageSize),
    queryFn: () => api.get<HistoryPage>(`${recordPath(table, id)}/history`, { page, page_size: pageSize }),
    placeholderData: keepPreviousData,
  });
}

/** Delete answers 204. The record's own cache entry goes with it, and the lists are refetched. */
export function useDeleteRecord(table: string) {
  const api = useApi();
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (id: string) => api.delete<void>(recordPath(table, id)),
    onSuccess: (_void, id) => {
      queryClient.removeQueries({ queryKey: recordKeys.one(table, id) });
      void queryClient.invalidateQueries({ queryKey: modelKeys.all(table) });
    },
  });
}

/**
 * The choices of a relation field, searched on the server so a table of a million rows is never loaded to fill a
 * dropdown. The previous results stay while the next search loads.
 */
export function useRelationOptions(table: string, field: string, search: string, enabled: boolean) {
  const api = useApi();
  return useQuery({
    queryKey: recordKeys.options(table, field, search),
    queryFn: () => api.get<RelationOptions>(`${modelPath(table)}/${encodeURIComponent(field)}/options`, { search, page: 1, page_size: 20 }),
    enabled,
    placeholderData: keepPreviousData,
    staleTime: 30_000,
  });
}
