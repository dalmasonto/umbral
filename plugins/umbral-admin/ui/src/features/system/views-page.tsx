import { useSearchParams } from "react-router";
import { EntityLink } from "@/components/entity-link";
import { Icon } from "@/components/icon";
import { QueryBoundary } from "@/components/query-boundary";
import { Button } from "@/components/ui/button";
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from "@/components/ui/table";
import { useNav } from "@/app/nav";
import { useSchemaViews } from "@/features/system/api";
import { humanize } from "@/features/system/plugins-page";
import { cn } from "@/lib/utils";

/**
 * Models that read from a SQL view (or a materialized one). They are read-only here: their rows are browsed like any
 * other model's. A materialized view cannot be refreshed from this screen (that is a database write, deferred), so no
 * Refresh control is drawn.
 */
export function ViewsPage() {
  const query = useSchemaViews();
  const nav = useNav();
  const [search, setSearch] = useSearchParams();
  const labels = new Map((nav.data?.apps ?? []).map((app) => [app.plugin, app.label]));
  const pluginLabel = (name: string) => labels.get(name) ?? humanize(name);

  return (
    <div className="space-y-6">
      <header className="space-y-1">
        <h1 className="text-xl font-semibold tracking-tight">Database views</h1>
        <p className="max-w-2xl text-sm text-muted-foreground">Models that read from a SQL view. They are read-only: browse their rows like any other model.</p>
      </header>

      <QueryBoundary query={query} isEmpty={(data) => data.views.length === 0} empty={<p className="text-sm text-muted-foreground">No model in this app is backed by a database view.</p>}>
        {(data) => {
          const selected = data.views.find((view) => view.table === search.get("view")) ?? null;
          const select = (table: string) => setSearch((current) => { const next = new URLSearchParams(current); next.set("view", table); return next; });
          return (
            <div className="grid grid-cols-12 items-start gap-4">
              <div className="col-span-12 overflow-x-auto rounded-lg border border-border bg-card lg:col-span-7">
                <Table>
                  <caption className="sr-only">Database views</caption>
                  <TableHeader>
                    <TableRow className="hover:bg-transparent">
                      <TableHead>View</TableHead>
                      <TableHead>Kind</TableHead>
                      <TableHead>Plugin</TableHead>
                      <TableHead>Database</TableHead>
                      <TableHead className="text-right">Fields</TableHead>
                    </TableRow>
                  </TableHeader>
                  <TableBody>
                    {data.views.map((view) => (
                      <TableRow
                        key={view.table}
                        tabIndex={0}
                        aria-label={view.label}
                        aria-current={selected?.table === view.table ? "true" : undefined}
                        onClick={(event) => {
                          if (!(event.target as HTMLElement).closest("a")) select(view.table);
                        }}
                        onKeyDown={(event) => {
                          if (event.target === event.currentTarget && event.key === "Enter") {
                            event.preventDefault();
                            select(view.table);
                          }
                        }}
                        className={cn("cursor-pointer focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-ring", selected?.table === view.table && "bg-muted/60")}
                      >
                        <TableCell>
                          <EntityLink to={{ kind: "model", table: view.table, target: view.target, note: view.target_note }} className="font-medium">
                            {view.label}
                          </EntityLink>
                          <div className="font-mono text-xs text-muted-foreground">{view.table}</div>
                        </TableCell>
                        <TableCell>{view.materialized ? "Materialized" : "View"}</TableCell>
                        <TableCell>{pluginLabel(view.plugin)}</TableCell>
                        <TableCell className="font-mono text-xs">{view.database}</TableCell>
                        <TableCell className="text-right tabular-nums">{view.fields.length}</TableCell>
                      </TableRow>
                    ))}
                  </TableBody>
                </Table>
              </div>

              <div className="col-span-12 lg:sticky lg:top-20 lg:col-span-5">
                {selected ? (
                  <div className="rounded-lg border border-border bg-card" aria-live="polite">
                    <div className="space-y-1 border-b border-border p-4">
                      <h2 className="text-base font-semibold">{selected.label}</h2>
                      <p className="text-sm text-muted-foreground">
                        {selected.materialized ? "Materialized view. Its rows change only when it is refreshed." : "A view: its rows are computed each time they are read."}
                      </p>
                    </div>
                    <div className="p-4">
                      <div className="mb-2 text-xs font-medium text-muted-foreground">Definition, as declared on the model</div>
                      <pre className="overflow-x-auto rounded-md border border-border bg-muted/30 p-3 font-mono text-xs leading-5">{selected.definition}</pre>
                      <div className="mb-2 mt-4 text-xs font-medium text-muted-foreground">Fields</div>
                      <ul className="flex flex-wrap gap-1.5 text-xs">
                        {selected.fields.map((field) => (
                          <li key={field.name} className="rounded-md border border-border px-1.5 py-0.5 font-mono" title={`${field.type}${field.nullable ? ", may be empty" : ""}`}>
                            {field.name}
                          </li>
                        ))}
                      </ul>
                    </div>
                    <div className="flex flex-wrap gap-2 border-t border-border p-4">
                      <Button asChild>
                        <EntityLink to={{ kind: "model", table: selected.table, target: selected.target, note: selected.target_note }} className="no-underline">
                          <Icon name="table" className="size-3.5" />
                          Browse rows
                        </EntityLink>
                      </Button>
                    </div>
                  </div>
                ) : (
                  <p className="rounded-lg border border-dashed border-border p-6 text-sm text-muted-foreground">Choose a view to see its definition and fields.</p>
                )}
              </div>
            </div>
          );
        }}
      </QueryBoundary>
    </div>
  );
}
