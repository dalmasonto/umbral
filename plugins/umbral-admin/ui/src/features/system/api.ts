import { useQuery } from "@tanstack/react-query";
import { useApi } from "@/app/services";
import type { PluginsPayload } from "@/lib/api-types";

/** What the app loads and what each plugin adds. Superuser only: anyone else gets a 403 the screen draws as such. */
export function usePlugins() {
  const api = useApi();
  return useQuery({ queryKey: ["system", "plugins"], queryFn: () => api.get<PluginsPayload>("/system/plugins") });
}
