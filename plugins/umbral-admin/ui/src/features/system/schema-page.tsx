import type { ReactNode } from "react";
import { useSearchParams } from "react-router";
import { EntityLink, TextLink } from "@/components/entity-link";
import { Icon } from "@/components/icon";
import { QueryBoundary } from "@/components/query-boundary";
import { Button } from "@/components/ui/button";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select";
import { useNav } from "@/app/nav";
import { useBootstrapData } from "@/app/session";
import { useSchemaGraph, useSchemaModel } from "@/features/system/api";
import { NotFoundPage } from "@/features/not-found/not-found-page";
import { humanize } from "@/features/system/plugins-page";
import { SchemaMap } from "@/features/system/schema-map";
import { incomingKind, incomingOf, modelsInScope, mostRelated, onDeleteWords, outgoingKind, outgoingOf, pluginsOf, relationsInScope } from "@/features/system/schema-relations";
import type { ModelTarget, SchemaGraph } from "@/lib/api-types";
import { paths } from "@/lib/links";

const ALL = "__all__";
type Edge = SchemaGraph["edges"][number];
type Node = SchemaGraph["nodes"][number];

/**
 * The Schema screen: each model as the Rust struct umbral sees, the table `migrate` creates on each database and the
 * TypeScript type typegen writes, one row per field; its columns, its relations both ways and its keys. Everything comes
 * from the model registry and the migration engine. Nothing is read from the database, so there are no row counts.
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
  const schema = useSchemaModel(centre?.table);
  /** Opens a model on this screen, keeping the plugin filter. */
  const schemaHref = (table: string) => `?${new URLSearchParams({ ...(plugin ? { plugin } : {}), model: table })}`;

  const update = (change: Record<string, string | null>) =>
    setSearch((current) => {
      const next = new URLSearchParams(current);
      for (const [key, value] of Object.entries(change)) {
        if (value === null) next.delete(key);
        else next.set(key, value);
      }
      return next;
    });

  // The other end of a relation opens its own schema view, except a model the server says leads to the audit log (that
  // has only the log) or nowhere (named, with no link).
  const RelationName = ({ table, target, note, children }: { table: string; target: ModelTarget | undefined; note: string | undefined; children?: ReactNode }) => {
    const name = children ?? labelOf.get(table) ?? table;
    if (target === "audit" || target === "none") {
      return (
        <EntityLink to={{ kind: "model", table, target, note }} className="font-medium">
          {name}
        </EntityLink>
      );
    }
    return (
      <TextLink to={schemaHref(table)} className="font-medium text-foreground">
        {name}
      </TextLink>
    );
  };

  if (graph.nodes.length === 0) {
    return (
      <div className="rounded-lg border border-border bg-card px-6 py-12 text-center">
        <p className="text-sm font-medium text-foreground">No models yet</p>
        <p className="mx-auto mt-1 max-w-md text-sm text-muted-foreground">
          A model is a struct with <span className="font-mono text-xs text-foreground">#[derive(Model)]</span>, registered by a plugin. Add one, run{" "}
          <span className="font-mono text-xs text-foreground">makemigrations</span> and <span className="font-mono text-xs text-foreground">migrate</span>, and it appears here as Rust, SQL and TypeScript.
        </p>
      </div>
    );
  }

  const outgoing = centre ? outgoingOf(graph, centre.table) : [];
  const incoming = centre ? incomingOf(graph, centre.table) : [];
  const relationCount = outgoing.length + incoming.length;
  // With one model there is nothing to pick, so the menus are not drawn.
  const pickers = modelsInScope(graph, null).length > 1;

  return (
    <>
      {pickers && (
        <div className="flex flex-wrap items-center gap-2">
          <Select value={plugin ?? ALL} onValueChange={(value) => update({ plugin: value === ALL ? null : value, model: null })}>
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
          <Select value={centre?.table ?? ""} onValueChange={(value) => update({ model: value })}>
            <SelectTrigger size="sm" aria-label="Model" className="h-8 gap-1.5">
              <span className="text-muted-foreground">Model</span>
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
            <span className="tabular-nums text-foreground">{scope.length}</span> models, <span className="tabular-nums text-foreground">{relationsInScope(graph, scope).length}</span> relations
          </span>
        </div>
      )}

      {centre ? (
        <>
          <ModelHeading
            centre={centre}
            audited={schema.data?.model.audited ?? false}
            fields={schema.data?.fields.length}
            relations={relationCount}
            only={!pickers}
            plugin={
              capabilities.system ? (
                <TextLink to={paths.plugin(centre.plugin)} className="font-medium text-foreground">
                  {pluginLabel(centre.plugin)}
                </TextLink>
              ) : (
                <span className="font-medium text-foreground">{pluginLabel(centre.plugin)}</span>
              )
            }
            database={
              capabilities.system ? (
                <TextLink to={paths.databases} className="font-medium text-foreground">
                  {centre.database}
                </TextLink>
              ) : (
                <span className="font-medium text-foreground">{centre.database}</span>
              )
            }
          />
          <QueryBoundary query={schema} what="this model's schema">
            {(data) => <SchemaMap key={data.model.table} schema={data} href={schemaHref} />}
          </QueryBoundary>
          <Relations centre={centre} outgoing={outgoing} incoming={incoming} labelOf={labelOf} RelationName={RelationName} />
        </>
      ) : (
        <p className="text-sm text-muted-foreground">No model in this plugin.</p>
      )}
    </>
  );
}

function ModelHeading(props: { centre: Node; audited: boolean; fields: number | undefined; relations: number; only: boolean; plugin: ReactNode; database: ReactNode }) {
  const { centre, audited, fields, relations, only } = props;
  return (
    <div className="flex flex-wrap items-end justify-between gap-3">
      <div className="min-w-0">
        <div className="flex flex-wrap items-center gap-2">
          <h2 className="text-base font-medium text-foreground">{centre.label}</h2>
          {audited && (
            <span className="inline-flex items-center gap-1 rounded-md border border-border px-1.5 py-0.5 text-xs text-muted-foreground">
              <Icon name="history" className="size-3" />
              Audited
            </span>
          )}
        </div>
        <p className="mt-0.5 text-sm text-muted-foreground">
          {centre.view ? "View" : "Table"} <span className="font-mono text-xs text-foreground">{centre.table}</span> in the {props.plugin} plugin, on the {props.database} database.
          {fields !== undefined && (
            <>
              {" "}
              <span className="tabular-nums">{fields}</span> fields,
            </>
          )}{" "}
          {relations === 0 ? (
            "no relations."
          ) : (
            <>
              <span className="tabular-nums">{relations}</span> {relations === 1 ? "relation" : "relations"}.
            </>
          )}
          {only && " The only model in this app."}
        </p>
      </div>
      <Button asChild variant="outline">
        <EntityLink to={{ kind: "model", table: centre.table }} className="no-underline">
          <Icon name="table" className="size-3.5" />
          Open records
        </EntityLink>
      </Button>
    </div>
  );
}

function Relations(props: {
  centre: Node;
  outgoing: Edge[];
  incoming: Edge[];
  labelOf: Map<string, string>;
  RelationName: (p: { table: string; target: ModelTarget | undefined; note: string | undefined; children?: ReactNode }) => ReactNode;
}) {
  const { centre, outgoing, incoming, RelationName } = props;
  const count = outgoing.length + incoming.length;
  const card = (edge: Edge, table: string, target: ModelTarget | undefined, note: string | undefined) => (
    <div key={`${edge.from}.${edge.field}`} className="flex items-center justify-between gap-3 rounded-md border border-border px-3 py-2 text-sm">
      <RelationName table={table} target={target} note={note} />
      <span className="font-mono text-xs text-muted-foreground">{edge.field}</span>
    </div>
  );
  const arrows = (
    <>
      <Icon name="arrow-left" className="hidden size-4 text-muted-foreground md:block" aria-hidden />
      <Icon name="arrow-up" className="mx-auto size-4 text-muted-foreground md:hidden" aria-hidden />
    </>
  );
  return (
    <section aria-labelledby="schema-relations" className="space-y-3">
      <h2 id="schema-relations" className="text-sm font-medium text-foreground">
        Relations <span className="font-normal tabular-nums text-muted-foreground">{count}</span>
      </h2>
      {count === 0 ? (
        <p className="rounded-lg border border-border bg-card px-4 py-3 text-sm text-muted-foreground">
          {centre.label} does not point to another model you can see, and none points to it.
        </p>
      ) : (
        <div className="rounded-lg border border-border bg-card">
          <div className="flex flex-col items-stretch gap-3 p-4 md:flex-row md:items-center">
            <div className="min-w-0 flex-1 space-y-2">
              <div className="text-xs text-muted-foreground">{centre.label} points to</div>
              {outgoing.length ? outgoing.map((edge) => card(edge, edge.to, edge.to_target, edge.to_target_note)) : <p className="text-sm text-muted-foreground">Nothing</p>}
            </div>
            {arrows}
            <div className="shrink-0 rounded-md border border-border bg-muted px-4 py-3 text-center">
              <div className="text-sm font-medium text-foreground">{centre.label}</div>
              <div className="font-mono text-xs text-muted-foreground">{centre.table}</div>
            </div>
            {arrows}
            <div className="min-w-0 flex-1 space-y-2">
              <div className="text-xs text-muted-foreground">Point to {centre.label}</div>
              {incoming.length ? incoming.map((edge) => card(edge, edge.from, edge.from_target, edge.from_target_note)) : <p className="text-sm text-muted-foreground">Nothing</p>}
            </div>
          </div>
          <div className="overflow-x-auto border-t border-border">
            <table className="w-full text-left text-sm">
              <caption className="sr-only">Relations of {centre.label}</caption>
              <thead className="text-xs font-medium text-muted-foreground">
                <tr>
                  {["Direction", "Field", "Model", "Kind", "When the target is deleted"].map((title) => (
                    <th key={title} scope="col" className="h-9 whitespace-nowrap px-4 font-medium">
                      {title}
                    </th>
                  ))}
                </tr>
              </thead>
              <tbody>
                {outgoing.map((edge) => (
                  <tr key={`out:${edge.field}`} className="border-t border-border">
                    <td className="whitespace-nowrap px-4 py-2 text-muted-foreground">Points to</td>
                    <td className="px-4 py-2 font-mono text-xs text-foreground">{edge.field}</td>
                    <td className="px-4 py-2">
                      <RelationName table={edge.to} target={edge.to_target} note={edge.to_target_note} />
                    </td>
                    <td className="whitespace-nowrap px-4 py-2 text-foreground">{outgoingKind(edge)}</td>
                    <td className="px-4 py-2 text-foreground">{onDeleteWords(edge) ?? "—"}</td>
                  </tr>
                ))}
                {incoming.map((edge) => (
                  <tr key={`in:${edge.from}.${edge.field}`} className="border-t border-border">
                    <td className="whitespace-nowrap px-4 py-2 text-muted-foreground">Pointed to by</td>
                    <td className="px-4 py-2 font-mono text-xs text-foreground">{edge.field}</td>
                    <td className="px-4 py-2">
                      <RelationName table={edge.from} target={edge.from_target} note={edge.from_target_note} />
                    </td>
                    <td className="whitespace-nowrap px-4 py-2 text-foreground">{incomingKind(edge)}</td>
                    <td className="px-4 py-2 text-foreground">{onDeleteWords(edge) ?? "—"}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        </div>
      )}
    </section>
  );
}

function SchemaScreen({ graph }: { graph: SchemaGraph }) {
  const [search] = useSearchParams();
  const asked = search.get("model");
  // An address that names a model the app does not have is the Not found screen, as for an unknown model anywhere else;
  // never another model shown in its place. (A model that exists but has no schema view of its own, such as an audit
  // trail, still falls back to one that does: see `SchemaBody`.)
  if (asked && !graph.nodes.some((node) => node.table === asked)) return <NotFoundPage />;
  return (
    <div className="space-y-6">
      <header className="space-y-1">
        <h1 className="text-xl font-semibold tracking-tight">Schema</h1>
        <p className="max-w-2xl text-sm text-muted-foreground">What each model is in Rust, in the database and in TypeScript, and how the models link to each other.</p>
      </header>
      <SchemaBody graph={graph} />
    </div>
  );
}

export function SchemaPage() {
  const query = useSchemaGraph();
  return <QueryBoundary query={query}>{(graph) => <SchemaScreen graph={graph} />}</QueryBoundary>;
}
