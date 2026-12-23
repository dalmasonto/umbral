import { useQuery } from "@tanstack/react-query";
import { useApi } from "@/app/services";
import type { SearchHit, SearchResponse } from "@/lib/api-types";
import { useDebounced } from "@/lib/use-debounced";

/** The server answers a query shorter than this with nothing, so it is not asked (characters, not bytes). */
export const MIN_SEARCH_CHARS = 2;
/** How long typing must pause before the server is asked: one request per word, not one per keystroke. */
const PAUSE_MS = 200;

export const searchKeys = { records: (q: string) => ["search", "records", q] as const };

/** Where the record search is, so the dialog can hold the Records group's place and say what happened. */
export type RecordSearch = { state: "idle" } | { state: "pending" } | { state: "error" } | { state: "done"; results: SearchHit[] };

/**
 * Records matching `typed`, from `GET /search?q=` (the models the viewer may view, eight at most). Idle until two characters
 * are typed; `pending` from the first keystroke past that until the answer for exactly what is on screen has arrived, so a
 * slower answer for an older query is never shown under a newer one.
 */
export function useRecordSearch(typed: string, enabled: boolean): RecordSearch {
  const api = useApi();
  const settled = useDebounced(typed, PAUSE_MS);
  const long = (text: string) => [...text].length >= MIN_SEARCH_CHARS;
  const query = useQuery({
    queryKey: searchKeys.records(settled),
    queryFn: () => api.get<SearchResponse>("/search", { q: settled }),
    enabled: enabled && long(settled),
  });
  if (!enabled || !long(typed)) return { state: "idle" };
  if (settled !== typed) return { state: "pending" };
  if (query.isError) return { state: "error" };
  if (query.data) return { state: "done", results: query.data.results };
  return { state: "pending" };
}
