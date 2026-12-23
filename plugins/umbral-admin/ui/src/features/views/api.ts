import { useQuery } from "@tanstack/react-query";
import { useApi } from "@/app/services";
import type { CustomView } from "@/lib/api-types";

export const viewKey = (path: string) => ["view", path] as const;

/**
 * One custom view: its title and its tiles in sections. `path` is the slug the sidebar lists (`reports/sales`), slashes and
 * all, so each segment is encoded and the slashes stay.
 */
export function useCustomView(path: string) {
  const api = useApi();
  return useQuery({
    queryKey: viewKey(path),
    queryFn: () => api.get<CustomView>(`/views/${path.split("/").map(encodeURIComponent).join("/")}`),
  });
}
