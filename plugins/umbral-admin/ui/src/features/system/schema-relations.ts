import type { SchemaGraph } from "@/lib/api-types";

type Edge = SchemaGraph["edges"][number];
type Node = SchemaGraph["nodes"][number];

/** The relation as read from the model that owns the field (a many-to-one when it is a foreign key), or from the other end. */
const OUTGOING = { fk: "Many to one", o2o: "One to one", m2m: "Many to many" } as const;
const INCOMING = { fk: "One to many", o2o: "One to one", m2m: "Many to many" } as const;

export const outgoingKind = (edge: Edge) => OUTGOING[edge.kind];
export const incomingKind = (edge: Edge) => INCOMING[edge.kind];

const ON_DELETE: Record<NonNullable<Edge["on_delete"]>, string> = {
  cascade: "Its linking rows are deleted too",
  restrict: "Deleting it is blocked while rows link to it",
  set_null: "The link is cleared",
  no_action: "Nothing is done automatically, and the database may refuse",
};
/** What deleting the model at the far end does. A many-to-many link lives in its join table, which drops the link. */
export const onDeleteWords = (edge: Edge): string | null =>
  edge.kind === "m2m" ? "The link is removed" : edge.on_delete ? ON_DELETE[edge.on_delete] : null;

/**
 * The models you can open a schema view of (all of them, or one plugin's), in the order the server sent them. A model
 * whose reference leads to the audit log, or nowhere, is not one: it has no records page or schema view to open.
 */
export const modelsInScope = (graph: SchemaGraph, plugin: string | null): Node[] =>
  graph.nodes.filter((node) => (node.target ?? "model") === "model" && (!plugin || node.plugin === plugin));

/** The plugins that own a model you can open here, each once, in first-seen order. */
export const pluginsOf = (graph: SchemaGraph): string[] => [...new Set(modelsInScope(graph, null).map((node) => node.plugin))];

/** Relations whose owning model is in scope: what the "N relations" count and the table both mean. */
export function relationsInScope(graph: SchemaGraph, scope: Node[]): Edge[] {
  const tables = new Set(scope.map((node) => node.table));
  return graph.edges.filter((edge) => tables.has(edge.from));
}

/**
 * The model with the most relations (what it links to plus what links to it), the first of them in the order given when
 * they tie. It is where the Schema screen opens when the address names no model: the first model by name may have none
 * at all, and a screen whose first sentence is "This model has no relations" teaches nothing about the screen.
 */
export function mostRelated(graph: SchemaGraph, scope: Node[]): Node | undefined {
  let best: Node | undefined;
  let bestCount = -1;
  for (const node of scope) {
    const count = outgoingOf(graph, node.table).length + incomingOf(graph, node.table).length;
    if (count > bestCount) {
      best = node;
      bestCount = count;
    }
  }
  return best;
}

export const outgoingOf = (graph: SchemaGraph, table: string) => graph.edges.filter((edge) => edge.from === table);
/** What links TO this model, from other models (a model linking to itself is already its own outgoing row). */
export const incomingOf = (graph: SchemaGraph, table: string) => graph.edges.filter((edge) => edge.to === table && edge.from !== table);
