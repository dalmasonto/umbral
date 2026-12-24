import { useQuery } from "@tanstack/react-query";
import { useApi } from "@/app/services";
import type { DatabasesPayload, MigrationsPayload, PluginsPayload, SchemaGraph, SchemaModel, SchemaViews } from "@/lib/api-types";

/** What the app loads and what each plugin adds. Superuser only: anyone else gets a 403 the screen draws as such. */
export function usePlugins() {
  const api = useApi();
  return useQuery({ queryKey: ["system", "plugins"], queryFn: () => api.get<PluginsPayload>("/system/plugins") });
}

/** Each configured database: reachable or not, its version, its connection pool and its extensions. Superuser only. */
export function useDatabases() {
  const api = useApi();
  return useQuery({ queryKey: ["system", "databases"], queryFn: () => api.get<DatabasesPayload>("/system/databases") });
}

/** The migration drift report: what is applied, pending, out of order or applied but missing from disk. Superuser only. */
export function useMigrations() {
  const api = useApi();
  return useQuery({ queryKey: ["system", "migrations"], queryFn: () => api.get<MigrationsPayload>("/system/migrations") });
}

/** How the registered models link to each other, as the model registry declares it (not what the database holds). */
export function useSchemaGraph() {
  const api = useApi();
  return useQuery({ queryKey: ["schema", "graph"], queryFn: () => api.get<SchemaGraph>("/schema/graph") });
}

/** One model as Rust, SQL and TypeScript, with its columns and constraints. Off until a model is chosen. */
export function useSchemaModel(table: string | undefined) {
  const api = useApi();
  return useQuery({
    queryKey: ["schema", "model", table],
    queryFn: () => api.get<SchemaModel>(`/schema/models/${encodeURIComponent(table ?? "")}`),
    enabled: Boolean(table),
  });
}

/** The models backed by a SQL view, with their definitions. */
export function useSchemaViews() {
  const api = useApi();
  return useQuery({ queryKey: ["schema", "views"], queryFn: () => api.get<SchemaViews>("/schema/views") });
}
