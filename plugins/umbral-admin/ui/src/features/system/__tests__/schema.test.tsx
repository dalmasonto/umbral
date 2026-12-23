import { screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it } from "vitest";
import type { SchemaGraph, SchemaViews } from "@/lib/api-types";
import { bootstrapPayload, json, renderApp, signedInServer } from "@/__tests__/harness";
import { incomingOf, modelsInScope, outgoingKind, incomingKind, relationsInScope } from "@/features/system/schema-relations";

const node = (table: string, label: string, plugin: string, over: Partial<SchemaGraph["nodes"][number]> = {}) => ({ table, label, plugin, database: "default", view: false, primary_key: "id", ...over });
const graph: SchemaGraph = {
  nodes: [node("membership", "Memberships", "club"), node("account", "Accounts", "club"), node("tag", "Member tags", "club"), node("invoice", "Invoices", "club"), node("auth_user", "Users", "auth")],
  edges: [
    { from: "membership", field: "account", to: "account", kind: "fk", nullable: false, on_delete: "cascade" },
    { from: "membership", field: "tags", to: "tag", kind: "m2m", nullable: null, on_delete: null },
    { from: "invoice", field: "membership", to: "membership", kind: "fk", nullable: true, on_delete: "set_null" },
    { from: "account", field: "owner", to: "auth_user", kind: "o2o", nullable: false, on_delete: "restrict" },
  ],
};

describe("reading the graph", () => {
  it("names a relation by which end you read it from", () => {
    const [fk, m2m, , o2o] = graph.edges;
    expect([outgoingKind(fk!), incomingKind(fk!)]).toEqual(["Many to one", "One to many"]);
    expect([outgoingKind(m2m!), incomingKind(m2m!)]).toEqual(["Many to many", "Many to many"]);
    expect([outgoingKind(o2o!), incomingKind(o2o!)]).toEqual(["One to one", "One to one"]);
  });

  it("scopes to a plugin, counts the relations its models own, and finds what links to a model", () => {
    const club = modelsInScope(graph, "club");
    expect(club.map((n) => n.table)).toEqual(["membership", "account", "tag", "invoice"]);
    expect(relationsInScope(graph, club)).toHaveLength(4);
    expect(relationsInScope(graph, modelsInScope(graph, "auth"))).toHaveLength(0);
    expect(incomingOf(graph, "membership").map((e) => e.from)).toEqual(["invoice"]);
  });
});

const superuser = bootstrapPayload({ user: { ...bootstrapPayload().user, is_superuser: true } });
const server = (extra: Record<string, () => Response>) => signedInServer({ "GET /staff/api/bootstrap": () => json(200, superuser), ...extra });

beforeEach(() => window.localStorage.clear());

describe("the Schema screen", () => {
  const open = ["/staff/app/system/schema"];
  const api = () => server({ "GET /staff/api/schema/graph": () => json(200, graph) });

  it("centres on a model and lists what it links to and what links to it, each name a link", async () => {
    renderApp({ api: api(), entries: ["/staff/app/system/schema?model=membership"] });
    const table = await screen.findByRole("table", { name: "Relations of Memberships" });
    const account = within(table).getByRole("row", { name: /account/ });
    expect(within(account).getByRole("link", { name: "Accounts" })).toHaveAttribute("href", "/staff/app/system/schema?model=account");
    expect(within(account).getByText("Many to one")).toBeInTheDocument();
    expect(within(within(table).getByRole("row", { name: /tags/ })).getByText("Many to many")).toBeInTheDocument();
    const from = within(table).getByRole("row", { name: /Linked from/ });
    expect(within(from).getByRole("link", { name: "Invoices" })).toBeInTheDocument();
    expect(within(from).getByText("One to many")).toBeInTheDocument();
    expect(screen.getByRole("link", { name: /Open records/ })).toHaveAttribute("href", "/staff/app/models/membership");
  });

  it("following a link recentres on that model, and a field shows whether it is required and what deletion does", async () => {
    const { router } = renderApp({ api: api(), entries: ["/staff/app/system/schema?model=membership"] });
    await userEvent.click(await screen.findByRole("button", { name: "account" }));
    expect(await screen.findByText("Selected: account")).toBeInTheDocument();
    expect(screen.getByText("Yes")).toBeInTheDocument();
    expect(screen.getByText("Its linking rows are deleted too")).toBeInTheDocument();

    await userEvent.click(screen.getByRole("link", { name: "Accounts" }));
    expect(router.state.location.search).toBe("?model=account");
    expect(await screen.findByRole("table", { name: "Relations of Accounts" })).toBeInTheDocument();
  });

  it("states how many models and relations are in scope", async () => {
    renderApp({ api: api(), entries: open });
    await screen.findByRole("table", { name: /Relations of/ });
    expect(screen.getByText(/models,/).textContent).toMatch(/5\s*models,\s*4\s*relations/);
  });

  it("a model with no relations says so, rather than drawing an empty table", async () => {
    const lonely: SchemaGraph = { nodes: [node("note", "Notes", "club")], edges: [] };
    renderApp({ api: server({ "GET /staff/api/schema/graph": () => json(200, lonely) }), entries: open });
    expect(await screen.findByText("This model has no relations to other models you can see.")).toBeInTheDocument();
    expect(screen.queryByRole("table")).not.toBeInTheDocument();
  });
});

describe("the Database views screen", () => {
  const views: SchemaViews = {
    views: [
      { table: "club_revenue", label: "Monthly revenue", plugin: "club", database: "default", materialized: true, definition: "SELECT 1 AS month", fields: [{ name: "month", type: "date", nullable: false }, { name: "gross", type: "numeric", nullable: true }] },
      { table: "club_active", label: "Active members", plugin: "club", database: "default", materialized: false, definition: "SELECT * FROM member", fields: [{ name: "id", type: "integer", nullable: false }] },
    ],
  };

  it("lists each view with its kind, and a selected one shows its definition and fields, with no Refresh", async () => {
    renderApp({ api: server({ "GET /staff/api/schema/views": () => json(200, views) }), entries: ["/staff/app/system/views?view=club_revenue"] });
    const table = await screen.findByRole("table", { name: "Database views" });
    expect(within(within(table).getByRole("row", { name: "Monthly revenue" })).getByText("Materialized")).toBeInTheDocument();
    expect(within(within(table).getByRole("row", { name: "Active members" })).getByText("View")).toBeInTheDocument();

    expect(screen.getByText("SELECT 1 AS month")).toBeInTheDocument();
    expect(screen.getByRole("link", { name: /Browse rows/ })).toHaveAttribute("href", "/staff/app/models/club_revenue");
    // A refresh is a database write, deferred past 0.0.14: there is no control for it.
    expect(screen.queryByRole("button", { name: /Refresh/ })).not.toBeInTheDocument();
  });

  it("an app with no views says so", async () => {
    renderApp({ api: server({ "GET /staff/api/schema/views": () => json(200, { views: [] }) }), entries: ["/staff/app/system/views"] });
    expect(await screen.findByText("No model in this app is backed by a database view.")).toBeInTheDocument();
  });
});
