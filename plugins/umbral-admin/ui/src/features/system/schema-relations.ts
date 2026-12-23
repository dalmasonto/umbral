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
export const onDeleteWords = (edge: Edge): string | null => (edge.on_delete ? ON_DELETE[edge.on_delete] : null);

/** The models in scope (all of them, or one plugin's), in the order the server sent them. */
export const modelsInScope = (graph: SchemaGraph, plugin: string | null): Node[] => (plugin ? graph.nodes.filter((node) => node.plugin === plugin) : graph.nodes);

/** The plugins that own a model here, each once, in first-seen order. */
export const pluginsOf = (graph: SchemaGraph): string[] => [...new Set(graph.nodes.map((node) => node.plugin))];

/** Relations whose owning model is in scope: what the "N relations" count and the table both mean. */
export function relationsInScope(graph: SchemaGraph, scope: Node[]): Edge[] {
  const tables = new Set(scope.map((node) => node.table));
  return graph.edges.filter((edge) => tables.has(edge.from));
}

export const outgoingOf = (graph: SchemaGraph, table: string) => graph.edges.filter((edge) => edge.from === table);
/** What links TO this model, from other models (a model linking to itself is already its own outgoing row). */
export const incomingOf = (graph: SchemaGraph, table: string) => graph.edges.filter((edge) => edge.to === table && edge.from !== table);
