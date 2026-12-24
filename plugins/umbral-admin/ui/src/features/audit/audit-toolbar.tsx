import { useState, type ReactNode } from "react";
import { useNav } from "@/app/nav";
import { Icon } from "@/components/icon";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Popover, PopoverContent, PopoverTrigger } from "@/components/ui/popover";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select";
import type { AuditParams } from "@/features/audit/audit-params";
import { SearchBox } from "@/features/models/list-toolbar";

/** The actions the framework records. `create`, `update` and `delete` are the ORM's own (`umbral::orm::audit`). */
const ACTIONS = [
  { value: "create", label: "Create" },
  { value: "update", label: "Update" },
  { value: "delete", label: "Delete" },
];
const ANY = "__any";
const HEADING = "text-xs font-medium text-muted-foreground";

/** The models this viewer may open, by the sidebar's label: the only models whose history the server will show them. */
export function useModelLabels(): { table: string; label: string }[] {
  const nav = useNav();
  return (nav.data?.apps ?? []).flatMap((app) => app.models.map((model) => ({ table: model.table, label: model.label })));
}

/**
 * The audit log's toolbar: the search box (the server matches the term against model names, the people who made the
 * change and the records' own searchable fields) and a Filter popover for the exact filters the API takes: model,
 * action and the source a change came through. The date range sits beside it. Every choice is in the URL.
 */
export function AuditToolbar({ params, onSearch, onFilters, children }: {
  params: AuditParams;
  onSearch: (search: string) => void;
  onFilters: (filters: AuditParams["filters"]) => void;
  /** What sits after Filter on the same line: the When range. */
  children?: ReactNode;
}) {
  const models = useModelLabels();
  const [through, setThrough] = useState(params.filters.source ?? "");
  const set = (key: keyof AuditParams["filters"], value: string | undefined) => onFilters({ ...params.filters, [key]: value || undefined });
  const count = (["model", "action", "source", "actor", "row"] as const).filter((key) => params.filters[key]).length;
  return (
    <div className="flex flex-wrap items-center gap-2">
      <SearchBox value={params.search} onSearch={onSearch} placeholder="Search actor, model or record" label="Search the audit log" />
      <Popover>
        <PopoverTrigger asChild>
          <Button type="button" variant="outline" size="sm" className="h-8">
            <Icon name="filter" className="size-4" />
            Filter
            {count > 0 && (
              <Badge variant="secondary" className="ml-0.5 h-5 min-w-5 justify-center px-1 tabular-nums">
                {count}
              </Badge>
            )}
          </Button>
        </PopoverTrigger>
        <PopoverContent align="start" className="w-72 space-y-4">
          <div className="space-y-1.5">
            <p className={HEADING} id="audit-filter-model">Model</p>
            <Select value={params.filters.model ?? ANY} onValueChange={(value) => set("model", value === ANY ? undefined : value)}>
              <SelectTrigger size="sm" className="w-full" aria-labelledby="audit-filter-model">
                <SelectValue />
              </SelectTrigger>
              <SelectContent>
                <SelectItem value={ANY}>Any model</SelectItem>
                {models.map((model) => (
                  <SelectItem key={model.table} value={model.table}>
                    {model.label}
                  </SelectItem>
                ))}
              </SelectContent>
            </Select>
          </div>
          <div className="space-y-1.5">
            <p className={HEADING} id="audit-filter-action">Action</p>
            <Select value={params.filters.action ?? ANY} onValueChange={(value) => set("action", value === ANY ? undefined : value)}>
              <SelectTrigger size="sm" className="w-full" aria-labelledby="audit-filter-action">
                <SelectValue />
              </SelectTrigger>
              <SelectContent>
                <SelectItem value={ANY}>Any action</SelectItem>
                {ACTIONS.map((action) => (
                  <SelectItem key={action.value} value={action.value}>
                    {action.label}
                  </SelectItem>
                ))}
              </SelectContent>
            </Select>
          </div>
          <form
            className="space-y-1.5"
            onSubmit={(event) => {
              event.preventDefault();
              set("source", through.trim());
            }}
          >
            <label className={HEADING} htmlFor="audit-filter-source">
              Through
            </label>
            <div className="flex gap-2">
              <Input id="audit-filter-source" className="h-8" placeholder="admin, api, a job's name…" value={through} onChange={(event) => setThrough(event.target.value)} />
              <Button type="submit" size="sm" variant="secondary" className="h-8">
                Apply
              </Button>
            </div>
          </form>
        </PopoverContent>
      </Popover>
      {children}
    </div>
  );
}
