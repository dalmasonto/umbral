import { useSearchParams } from "react-router";
import { EntityLink, TextLink } from "@/components/entity-link";
import { Icon } from "@/components/icon";
import { QueryBoundary } from "@/components/query-boundary";
import { Button } from "@/components/ui/button";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select";
import { useNav } from "@/app/nav";
import { useBootstrapData } from "@/app/session";
import { useSchemaGraph } from "@/features/system/api";
import { humanize } from "@/features/system/plugins-page";
import { incomingKind, incomingOf, modelsInScope, mostRelated, onDeleteWords, outgoingKind, outgoingOf, pluginsOf, relationsInScope } from "@/features/system/schema-relations";
import type { ModelTarget, SchemaGraph } from "@/lib/api-types";
import { paths } from "@/lib/links";
import { cn } from "@/lib/utils";
import { inProse } from "@/lib/text";

const ALL = "__all__";

/**
 * How the registered models link to each other: pick a model and read what it links to and what links to it. It is the
 * relations table, which carries everything the graph would; the graph itself is deferred past 0.0.14. It shows what
 * the models DECLARE, not what the database contains.
 */
function SchemaBody({ graph }: { graph: SchemaGraph }) {
  const [search, setSearch] = useSearchParams();
  const nav = useNav();
  const { capabilities } = useBootstrapData();
  const labels = new Map((nav.data?.apps ?? []).map((app) => [app.plugin, app.label]));
  const pluginLabel = (name: string) => labels.get(name) ?? humanize(name);

  const plugin = search.get("plugin");
  const scope = modelsInScope(graph, plugin);
  const labelOf = new Map(graph.nodes.map((node) => [node.table, node.label]));
  // The model the address names, else the one with the most relations: never just the first by name, which may have none.
  const centre = scope.find((node) => node.table === search.get("model")) ?? mostRelated(graph, scope);
  // The other end of a relation opens its own schema view, except a model the server says leads to the audit log (that
  // has only the log) or nowhere (named, with no link).
  const RelationName = ({ table, target }: { table: string; target: ModelTarget | undefined }) => {
    const name = labelOf.get(table) ?? table;
    if (target === "audit" || target === "none") {
      return (
        <EntityLink to={{ kind: "model", table, target }} className="font-medium">
          {name}
        </EntityLink>
      );
    }
    return (
      <TextLink to={`?${new URLSearchParams({ ...(plugin ? { plugin } : {}), model: table })}`} className="font-medium">
        {name}
      </TextLink>
    );
  };
  const selectedField = search.get("field");
  const update = (change: Record<string, string | null>) =>
    setSearch((current) => {
      const next = new URLSearchParams(current);
      for (const [key, value] of Object.entries(change)) {
        if (value === null) next.delete(key);
        else next.set(key, value);
      }
      return next;
    });

  if (graph.nodes.length === 0) return <p className="text-sm text-muted-foreground">No models are registered for you to see.</p>;

  const outgoing = centre ? outgoingOf(graph, centre.table) : [];
  const incoming = centre ? incomingOf(graph, centre.table) : [];
  const chosen = outgoing.find((edge) => edge.field === selectedField) ?? null;
  const relations = relationsInScope(graph, scope).length;

  return (
    <>
      <div className="flex flex-wrap items-center gap-2">
        <Select value={plugin ?? ALL} onValueChange={(value) => update({ plugin: value === ALL ? null : value, model: null, field: null })}>
          <SelectTrigger size="sm" aria-label="Plugin" className="h-8 gap-1.5">
            <span className="text-muted-foreground">Plugin</span>
            <SelectValue />
          </SelectTrigger>
          <SelectContent>
            <SelectItem value={ALL}>All plugins</SelectItem>
            {pluginsOf(graph).map((name) => (
              <SelectItem key={name} value={name}>
                {pluginLabel(name)}
              </SelectItem>
            ))}
          </SelectContent>
        </Select>
        <Select value={centre?.table ?? ""} onValueChange={(value) => update({ model: value, field: null })}>
          <SelectTrigger size="sm" aria-label="Centre on" className="h-8 gap-1.5">
            <span className="text-muted-foreground">Centre on</span>
            <SelectValue />
          </SelectTrigger>
          <SelectContent>
            {scope.map((node) => (
              <SelectItem key={node.table} value={node.table}>
                {node.label}
              </SelectItem>
            ))}
          </SelectContent>
        </Select>
        <span className="text-sm text-muted-foreground">
          <span className="tabular-nums text-foreground">{scope.length}</span> models, <span className="tabular-nums text-foreground">{relations}</span> relations
        </span>
      </div>

      {centre ? (
        <div className="max-w-3xl rounded-lg border border-border bg-card">
          <div className="border-b border-border p-4">
            <h2 className="text-base font-semibold">{centre.label}</h2>
            <p className="mt-0.5 text-sm text-muted-foreground">
              Model <span className="font-mono text-xs">{centre.table}</span> in{" "}
              {/* The plugin's own page is a System screen: a link for someone who may open it, never a dead end. */}
              {capabilities.system ? (
                <TextLink to={paths.plugin(centre.plugin)} className="font-medium text-foreground">
                  {pluginLabel(centre.plugin)}
                </TextLink>
              ) : (
                <span className="font-medium text-foreground">{pluginLabel(centre.plugin)}</span>
              )}
              {centre.view && <>, backed by a database view</>}
            </p>
          </div>
          {outgoing.length === 0 && incoming.length === 0 ? (
            <p className="p-4 text-sm text-muted-foreground">This model has no relations to other models you can see.</p>
          ) : (
            <table className="w-full text-left text-sm">
              <caption className="sr-only">Relations of {centre.label}</caption>
              <thead className="text-xs font-medium text-muted-foreground">
                <tr>
                  <th scope="col" className="h-9 px-4 font-medium">Field</th>
                  <th scope="col" className="h-9 px-4 font-medium">Links to</th>
                  <th scope="col" className="h-9 px-4 font-medium">Kind</th>
                </tr>
              </thead>
              <tbody>
                {outgoing.map((edge) => (
                  <tr key={`out:${edge.field}`} className={cn("border-t border-border", selectedField === edge.field && "bg-muted/60")} aria-selected={selectedField === edge.field || undefined}>
                    <td className="px-4 py-2">
                      <button type="button" onClick={() => update({ field: edge.field })} className="font-mono text-xs underline decoration-1 underline-offset-4 decoration-muted-foreground/50 hover:decoration-foreground">
                        {edge.field}
                      </button>
                    </td>
                    <td className="px-4 py-2">
                      <RelationName table={edge.to} target={edge.to_target} />
                    </td>
                    <td className="px-4 py-2">{outgoingKind(edge)}</td>
                  </tr>
                ))}
                {incoming.map((edge) => (
                  <tr key={`in:${edge.from}.${edge.field}`} className="border-t border-border">
                    <td className="px-4 py-2 text-muted-foreground">Linked from</td>
                    <td className="px-4 py-2">
                      <RelationName table={edge.from} target={edge.from_target} />
                      <span className="ml-1.5 font-mono text-xs text-muted-foreground">{edge.field}</span>
                    </td>
                    <td className="px-4 py-2">{incomingKind(edge)}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          )}
          {chosen && chosen.kind !== "m2m" && (
            <dl className="space-y-2 border-t border-border p-4 text-sm">
              <div className="text-xs font-medium text-muted-foreground">Selected: {chosen.field}</div>
              <div className="flex items-baseline justify-between gap-3">
                <dt className="text-muted-foreground">Required</dt>
                <dd>{chosen.nullable === null ? "Unknown" : chosen.nullable ? "No" : "Yes"}</dd>
              </div>
              {onDeleteWords(chosen) && (
                <div className="flex items-baseline justify-between gap-3">
                  <dt className="text-muted-foreground">When the {inProse(labelOf.get(chosen.to) ?? chosen.to)} is deleted</dt>
                  <dd>{onDeleteWords(chosen)}</dd>
                </div>
              )}
            </dl>
          )}
          <div className="flex flex-wrap gap-2 border-t border-border p-4">
            <Button asChild variant="outline">
              <EntityLink to={{ kind: "model", table: centre.table }} className="no-underline">
                <Icon name="table" className="size-3.5" />
                Open records
              </EntityLink>
            </Button>
          </div>
        </div>
      ) : (
        <p className="text-sm text-muted-foreground">No model in this plugin.</p>
      )}
    </>
  );
}

export function SchemaPage() {
  const query = useSchemaGraph();
  return (
    <div className="space-y-6">
      <header className="space-y-1">
        <h1 className="text-xl font-semibold tracking-tight">Schema</h1>
        <p className="max-w-2xl text-sm text-muted-foreground">How your models link to each other. Choose a model to see what it links to and what links to it.</p>
      </header>
      <QueryBoundary query={query}>{(graph) => <SchemaBody graph={graph} />}</QueryBoundary>
    </div>
  );
}
