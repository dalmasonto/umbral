import { screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it } from "vitest";
import type { SchemaGraph, SchemaViews } from "@/lib/api-types";
import { superuserBootstrap, json, renderApp, signedInServer } from "@/__tests__/harness";
import { incomingOf, modelsInScope, mostRelated, outgoingKind, incomingKind, relationsInScope } from "@/features/system/schema-relations";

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

const superuser = superuserBootstrap();
const server = (extra: Record<string, () => Response>) => signedInServer({ "GET /staff/api/bootstrap": () => json(200, superuser), ...extra });

beforeEach(() => window.localStorage.clear());

describe("the model the Schema screen opens on", () => {
  it("counts what a model links to and what links to it, and ties go to the first in order", () => {
    // membership: owns 2 (account, tags) + 1 incoming (invoice) = 3; account: 1 + 1 = 2.
    expect(mostRelated(graph, graph.nodes)?.table).toBe("membership");
    // A scope without it: account (2) beats tag (1) and invoice (1).
    expect(mostRelated(graph, graph.nodes.filter((n) => n.table !== "membership"))?.table).toBe("account");
    // Nothing related anywhere: the first of them.
    expect(mostRelated({ nodes: graph.nodes, edges: [] }, graph.nodes)?.table).toBe("membership");
    expect(mostRelated(graph, [])).toBeUndefined();
  });
});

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

  it("names the model's plugin as a link to that plugin's page, as the model's list does", async () => {
    const { router } = renderApp({ api: api(), entries: ["/staff/app/system/schema?model=membership"] });
    await screen.findByRole("table", { name: "Relations of Memberships" });
    const link = screen.getByRole("link", { name: "Club" });
    expect(link).toHaveAttribute("href", "/staff/app/system/plugins?plugin=club");
    await userEvent.click(link);
    expect(router.state.location.pathname).toBe("/staff/app/system/plugins");
    expect(router.state.location.search).toBe("?plugin=club");
  });

  it("opens on the model with the most relations when the address names none, not the first by name", async () => {
    // The first model by name has no relations at all: it used to be the one shown, and its first sentence was "no relations".
    const bare: SchemaGraph = { ...graph, nodes: [node("aaa_note", "Aaa notes", "club"), ...graph.nodes] };
    renderApp({ api: server({ "GET /staff/api/schema/graph": () => json(200, bare) }), entries: open });
    expect(await screen.findByRole("table", { name: "Relations of Memberships" })).toBeInTheDocument();
    expect(screen.queryByText("This model has no relations to other models you can see.")).not.toBeInTheDocument();
  });

  it("the model the address names still wins over the most related one", async () => {
    renderApp({ api: api(), entries: ["/staff/app/system/schema?model=tag"] });
    expect(await screen.findByRole("heading", { name: /Member tags/ })).toBeInTheDocument();
  });

  it("a model with no relations says so, rather than drawing an empty table", async () => {
    const lonely: SchemaGraph = { nodes: [node("note", "Notes", "club")], edges: [] };
    renderApp({ api: server({ "GET /staff/api/schema/graph": () => json(200, lonely) }), entries: open });
    expect(await screen.findByText("This model has no relations to other models you can see.")).toBeInTheDocument();
    expect(screen.queryByRole("table")).not.toBeInTheDocument();
  });
});

describe("a model whose reference leads to the audit log", () => {
  // The table's name is arbitrary on purpose: the server says where a reference leads, and the screen never reads the name.
  const withTrail: SchemaGraph = {
    nodes: [
      ...graph.nodes,
      node("event_trail", "Audit log", "trail", { target: "audit" }),
      node("admin_events", "Admin history", "admin", { target: "none" }),
      node("note", "Notes", "club", { target: "model" }),
    ],
    edges: [
      ...graph.edges,
      { from: "membership", field: "last_event", to: "event_trail", to_target: "audit", kind: "fk", nullable: true, on_delete: "set_null" },
      { from: "membership", field: "last_edit", to: "admin_events", to_target: "none", kind: "fk", nullable: true, on_delete: "set_null" },
    ],
  };
  const api = () => server({ "GET /staff/api/schema/graph": () => json(200, withTrail) });

  it("is named in a relation as a link to the audit log, not to a schema view of it", async () => {
    renderApp({ api: api(), entries: ["/staff/app/system/schema?model=membership"] });
    const table = await screen.findByRole("table", { name: "Relations of Memberships" });
    const row = within(table).getByRole("row", { name: /last_event/ });
    expect(within(row).getByRole("link", { name: "Audit log" })).toHaveAttribute("href", "/staff/app/system/audit");
    // Another model, same table: still a schema link.
    expect(within(within(table).getByRole("row", { name: /account/ })).getByRole("link", { name: "Accounts" })).toHaveAttribute("href", "/staff/app/system/schema?model=account");
  });

  it("a model with no screen is named in plain text with its caption, with nothing to follow", async () => {
    renderApp({ api: api(), entries: ["/staff/app/system/schema?model=membership"] });
    const table = await screen.findByRole("table", { name: "Relations of Memberships" });
    const row = within(table).getByRole("row", { name: /last_edit/ });
    expect(within(row).getByText("Admin history")).toBeInTheDocument();
    expect(within(row).queryByRole("link")).not.toBeInTheDocument();
    expect(within(row).getByText("Read through each record's History.")).toBeInTheDocument();
  });

  it("is never the centre: it is not offered, and asking for it in the address shows another model, with no way to open its records", async () => {
    renderApp({ api: api(), entries: ["/staff/app/system/schema?model=event_trail"] });
    expect(await screen.findByRole("table", { name: "Relations of Memberships" })).toBeInTheDocument();
    expect(screen.getByRole("link", { name: /Open records/ })).toHaveAttribute("href", "/staff/app/models/membership");
    expect(document.querySelector('a[href$="/models/event_trail"]')).toBeNull();

    await userEvent.click(screen.getByRole("combobox", { name: "Plugin" }));
    // The plugin that owns only the trail has no model to show, so it is not a choice.
    expect(screen.queryByRole("option", { name: "Trail" })).not.toBeInTheDocument();
    expect(screen.queryByRole("option", { name: "Admin" })).not.toBeInTheDocument();
    expect(screen.getByRole("option", { name: "Club" })).toBeInTheDocument();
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
