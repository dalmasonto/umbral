import { screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { SchemaGraph, SchemaModel, SchemaViews } from "@/lib/api-types";
import { superuserBootstrap, json, renderApp, signedInServer } from "@/__tests__/harness";
import { fixture } from "@/__tests__/fixtures";
import { sqlColumnLines, sqlText, splitTarget } from "@/features/system/schema-text";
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
/** A model's schema as the server sends it: the shape of `GET /schema/models/{table}`. */
export const membershipSchema: SchemaModel = {
  model: { name: "Membership", label: "Memberships", table: "membership", plugin: "club", database: "default", audited: true, soft_delete: false, view: false, hidden_columns: 0 },
  backends: ["postgres", "sqlite"],
  active_backend: "postgres",
  open: {
    rust: ["#[derive(Model)]", '#[umbral(table = "membership", audited)]', "pub struct Membership {"],
    sql: { postgres: 'CREATE TABLE "membership" (', sqlite: 'CREATE TABLE "membership" (' },
    ts: "export interface Membership {",
  },
  close: { rust: "}", sql: { postgres: ");", sqlite: ");" }, ts: "}" },
  fields: [
    { name: "id", rust: { attrs: [], type: "i64", target: null }, sql: { postgres: '"id" bigserial PRIMARY KEY', sqlite: '"id" integer PRIMARY KEY AUTOINCREMENT' }, sql_note: null, ts: "number", sql_type: { postgres: "bigserial", sqlite: "integer" }, nullable: false, key: "primary", default: "Auto", notes: [] },
    { name: "account", rust: { attrs: [], type: "ForeignKey<Account>", target: { table: "account", label: "Accounts" } }, sql: { postgres: '"account" bigint NOT NULL REFERENCES "account" ("id") ON DELETE CASCADE', sqlite: '"account" bigint NOT NULL REFERENCES "account" ("id") ON DELETE CASCADE' }, sql_note: null, ts: "number", sql_type: { postgres: "bigint", sqlite: "bigint" }, nullable: false, key: "foreign", default: null, notes: ["Deleting the account deletes its memberships"] },
    { name: "tier", rust: { attrs: ['#[umbral(choices, default = "free")]'], type: "Tier", target: null }, sql: { postgres: `"tier" text NOT NULL DEFAULT 'free'`, sqlite: `"tier" text NOT NULL DEFAULT 'free'` }, sql_note: null, ts: '"free" | "pro"', sql_type: { postgres: "text", sqlite: "text" }, nullable: false, key: null, default: "free", notes: ["One of Free, Pro"] },
    { name: "tags", rust: { attrs: [], type: "M2M<MemberTag>", target: { table: "tag", label: "Member tags" } }, sql: null, sql_note: 'no column: join table "membership_tags"', ts: "number[]", sql_type: null, nullable: false, key: null, default: null, notes: ["Many to many. Lives in its own join table"] },
    { name: "notes", rust: { attrs: [], type: "Option<String>", target: null }, sql: { postgres: '"notes" text', sqlite: '"notes" text' }, sql_note: null, ts: "string | null", sql_type: { postgres: "text", sqlite: "text" }, nullable: true, key: null, default: null, notes: [] },
    { name: "joined_at", rust: { attrs: [], type: "DateTime<Utc>", target: null }, sql: { postgres: '"joined_at" timestamptz NOT NULL', sqlite: '"joined_at" timestamp_with_timezone_text NOT NULL' }, sql_note: null, ts: "string", sql_type: { postgres: "timestamptz", sqlite: "timestamp_with_timezone_text" }, nullable: false, key: null, default: null, notes: [] },
  ],
  constraints: [
    { column: "id", kind: "primary", target: null, detail: "Primary key" },
    { column: "account", kind: "foreign", target: { table: "account", label: "Accounts" }, detail: "Foreign key to" },
    { column: "tier", kind: "check", target: null, detail: "Must be one of free, pro" },
  ],
};
/** Any other model's schema: the same shape with one key column, enough for the screen to draw. */
const bareSchema = (table: string, label: string): SchemaModel => ({
  ...membershipSchema,
  model: { ...membershipSchema.model, name: label, label, table, audited: false },
  fields: [membershipSchema.fields[0]!],
  constraints: [membershipSchema.constraints[0]!],
});
const schemas = (labels: Record<string, string>) =>
  Object.fromEntries(Object.entries(labels).map(([table, label]) => [`GET /staff/api/schema/models/${table}`, () => json(200, table === "membership" ? membershipSchema : bareSchema(table, label))]));
const server = (extra: Record<string, () => Response>) =>
  signedInServer({
    "GET /staff/api/bootstrap": () => json(200, superuser),
    ...schemas({ membership: "Memberships", account: "Accounts", tag: "Member tags", invoice: "Invoices", auth_user: "Users", note: "Notes", aaa_note: "Aaa notes" }),
    ...extra,
  });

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
    const from = within(table).getByRole("row", { name: /Pointed to by/ });
    expect(within(from).getByRole("link", { name: "Invoices" })).toBeInTheDocument();
    expect(within(from).getByText("One to many")).toBeInTheDocument();
    expect(screen.getByRole("link", { name: /Open records/ })).toHaveAttribute("href", "/staff/app/models/membership");
  });

  it("says what deleting the other end does, and following a link recentres on that model", async () => {
    const { router } = renderApp({ api: api(), entries: ["/staff/app/system/schema?model=membership"] });
    await screen.findByRole("region", { name: "Type mapping" });
    const table = screen.getByRole("table", { name: "Relations of Memberships" });
    expect(within(within(table).getByRole("row", { name: /^Points to account/ })).getByText("Its linking rows are deleted too")).toBeInTheDocument();
    expect(within(within(table).getByRole("row", { name: /tags/ })).getByText("The link is removed")).toBeInTheDocument();

    await userEvent.click(within(table).getByRole("link", { name: "Accounts" }));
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
    expect(screen.queryByText(/does not point to another model/)).not.toBeInTheDocument();
  });

  it("the model the address names still wins over the most related one", async () => {
    renderApp({ api: api(), entries: ["/staff/app/system/schema?model=tag"] });
    expect(await screen.findByRole("heading", { name: /Member tags/ })).toBeInTheDocument();
  });

  it("a model with no relations says so, rather than drawing an empty table, and the only model draws no menus", async () => {
    const lonely: SchemaGraph = { nodes: [node("note", "Notes", "club")], edges: [] };
    renderApp({ api: server({ "GET /staff/api/schema/graph": () => json(200, lonely) }), entries: open });
    expect(await screen.findByText("Notes does not point to another model you can see, and none points to it.")).toBeInTheDocument();
    expect(screen.queryByRole("table", { name: /Relations of/ })).not.toBeInTheDocument();
    expect(screen.getByText(/The only model in this app/)).toBeInTheDocument();
    expect(screen.queryByRole("combobox", { name: "Model" })).not.toBeInTheDocument();
  });

  it("an app with no models says how to add one", async () => {
    renderApp({ api: server({ "GET /staff/api/schema/graph": () => json(200, { nodes: [], edges: [] }) }), entries: open });
    expect(await screen.findByText("No models yet")).toBeInTheDocument();
  });
});

describe("a model whose reference leads to the audit log", () => {
  // The table's name is arbitrary on purpose: the server says where a reference leads, and the screen never reads the name.
  const withTrail: SchemaGraph = {
    nodes: [
      ...graph.nodes,
      node("event_trail", "Audit log", "trail", { target: "audit" }),
      node("admin_events", "Admin history", "admin", { target: "none" }),
      node("user_prefs", "User preferences", "admin", { target: "none" }),
      node("orphan_trail", "Orphan trail", "admin", { target: "none" }),
      node("note", "Notes", "club", { target: "model" }),
    ],
    edges: [
      ...graph.edges,
      { from: "membership", field: "last_event", to: "event_trail", to_target: "audit", kind: "fk", nullable: true, on_delete: "set_null" },
      { from: "membership", field: "last_edit", to: "admin_events", to_target: "none", to_target_note: "Read through each record's History.", kind: "fk", nullable: true, on_delete: "set_null" },
      { from: "membership", field: "last_pref", to: "user_prefs", to_target: "none", to_target_note: "Each person's own settings, saved as they use the admin.", kind: "fk", nullable: true, on_delete: "set_null" },
      { from: "membership", field: "last_orphan", to: "orphan_trail", to_target: "none", kind: "fk", nullable: true, on_delete: "set_null" },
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

  it("each such model says its own sentence, and one the server gave none for is named with no caption", async () => {
    renderApp({ api: api(), entries: ["/staff/app/system/schema?model=membership"] });
    const table = await screen.findByRole("table", { name: "Relations of Memberships" });
    const history = within(table).getByRole("row", { name: /last_edit/ });
    const prefs = within(table).getByRole("row", { name: /last_pref/ });
    const orphan = within(table).getByRole("row", { name: /last_orphan/ });
    expect(within(prefs).getByText("Each person's own settings, saved as they use the admin.")).toBeInTheDocument();
    expect(within(prefs).queryByText(/Read through each record/)).not.toBeInTheDocument();
    expect(within(history).queryByText(/Each person's own settings/)).not.toBeInTheDocument();
    expect(within(orphan).getByText("Orphan trail")).toBeInTheDocument();
    expect(within(orphan).queryByText(/\.$/)).not.toBeInTheDocument();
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

  it("a view that has no screen is plain text with the server's own sentence, in the list and beside Browse rows", async () => {
    const trail: SchemaViews = { views: [{ ...views.views[1]!, table: "club_trail", label: "Club trail", target: "none", target_note: "Read through each record's History." }] };
    renderApp({ api: server({ "GET /staff/api/schema/views": () => json(200, trail) }), entries: ["/staff/app/system/views?view=club_trail"] });
    const table = await screen.findByRole("table", { name: "Database views" });
    const row = within(table).getByRole("row", { name: /Club trail/ });
    expect(within(row).queryByRole("link")).not.toBeInTheDocument();
    expect(within(row).getByText("Read through each record's History.")).toBeInTheDocument();
  });

  it("an app with no views says so", async () => {
    renderApp({ api: server({ "GET /staff/api/schema/views": () => json(200, { views: [] }) }), entries: ["/staff/app/system/views"] });
    expect(await screen.findByText("No model in this app is backed by a database view.")).toBeInTheDocument();
  });
});

describe("a model as Rust, SQL and TypeScript", () => {
  const api = () => server({ "GET /staff/api/schema/graph": () => json(200, graph) });
  const openMembership = async () => {
    renderApp({ api: api(), entries: ["/staff/app/system/schema?model=membership"] });
    return screen.findByRole("region", { name: "Type mapping" });
  };

  it("draws one row per field across the three texts, and says it is audited", async () => {
    const mapping = await openMembership();
    expect(within(mapping).getByText(/#\[umbral\(choices, default = "free"\)\]/)).toBeInTheDocument();
    expect(within(mapping).getByText(`"tier" text NOT NULL DEFAULT 'free',`)).toBeInTheDocument();
    expect(within(mapping).getByText('"free" | "pro"', { exact: false })).toBeInTheDocument();
    // The last column carries no comma; a many-to-many has no column, only a comment naming its join table.
    expect(within(mapping).getByText('"joined_at" timestamptz NOT NULL')).toBeInTheDocument();
    expect(within(mapping).getByText('-- no column: join table "membership_tags"')).toBeInTheDocument();
    expect(screen.getByText("Audited")).toBeInTheDocument();
    // The heading counts the fields the schema lists and the relations both ways (account, tags, and invoice to it).
    expect(screen.getByRole("heading", { name: /Memberships/ }).closest("div")?.parentElement?.textContent).toMatch(/6\s*fields,\s*3\s*relations\./);
  });

  it("names the linked model inside a Rust type as a link that opens it here", async () => {
    const mapping = await openMembership();
    expect(within(mapping).getByRole("link", { name: "Account" })).toHaveAttribute("href", "/staff/app/system/schema?model=account");
    expect(within(mapping).getByRole("link", { name: "MemberTag" })).toHaveAttribute("href", "/staff/app/system/schema?model=tag");
  });

  it("opens on the app's database, and the switch shows the other for comparison, with the Columns table following it", async () => {
    const mapping = await openMembership();
    const columns = screen.getByRole("table", { name: "Columns of Memberships" });
    expect(within(mapping).getAllByText("Used by this app").length).toBeGreaterThan(0);
    expect(within(columns).getByRole("columnheader", { name: "PostgreSQL type" })).toBeInTheDocument();

    await userEvent.click(within(mapping).getAllByRole("button", { name: "SQLite" })[0]!);
    expect(within(mapping).getAllByText("For comparison").length).toBeGreaterThan(0);
    expect(within(mapping).getByText('"id" integer PRIMARY KEY AUTOINCREMENT,')).toBeInTheDocument();
    expect(within(columns).getByRole("columnheader", { name: "SQLite type" })).toBeInTheDocument();
    // A type name is split into parts with break opportunities between them, so read the cell's text, not one text node.
    const joined = within(columns).getByRole("row", { name: /^joined_at/ });
    expect([...joined.querySelectorAll("td")].map((cell) => cell.textContent)).toContain("timestamp_with_timezone_text");
  });

  it("lists the columns as facts, with a dash where there is no column, key or default", async () => {
    await openMembership();
    const columns = screen.getByRole("table", { name: "Columns of Memberships" });
    const tags = within(columns).getByRole("row", { name: /^tags/ });
    expect(within(tags).getByText("No column")).toBeInTheDocument();
    expect(within(tags).getByText("Many to many. Lives in its own join table")).toBeInTheDocument();
    const notes = within(columns).getByRole("row", { name: /^notes/ });
    expect(within(notes).getByText("Yes")).toBeInTheDocument();
    expect(within(within(columns).getByRole("row", { name: /^id/ })).getByText("Primary key")).toBeInTheDocument();
  });

  it("lists keys and constraints, a foreign key naming its model as a link", async () => {
    await openMembership();
    const list = screen.getByRole("list", { name: "Keys and constraints of Memberships" });
    expect(within(list).getByText("Must be one of free, pro")).toBeInTheDocument();
    expect(within(list).getByRole("link", { name: "Accounts" })).toHaveAttribute("href", "/staff/app/system/schema?model=account");
  });

  it("each Copy button copies the whole text: the struct, the CREATE TABLE for the database shown, the interface", async () => {
    const writeText = vi.fn().mockResolvedValue(undefined);
    Object.defineProperty(navigator, "clipboard", { value: { writeText }, configurable: true });
    const mapping = await openMembership();
    await userEvent.click(within(mapping).getByRole("button", { name: "Copy the CREATE TABLE statement" }));
    expect(writeText).toHaveBeenLastCalledWith(
      ['CREATE TABLE "membership" (', '  "id" bigserial PRIMARY KEY,', '  "account" bigint NOT NULL REFERENCES "account" ("id") ON DELETE CASCADE,', `  "tier" text NOT NULL DEFAULT 'free',`, '  "notes" text,', '  "joined_at" timestamptz NOT NULL', ");"].join("\n"),
    );
    await userEvent.click(within(mapping).getByRole("button", { name: "Copy the TypeScript type" }));
    expect(writeText).toHaveBeenLastCalledWith(
      ["export interface Membership {", "  id: number;", "  account: number;", '  tier: "free" | "pro";', "  tags: number[];", "  notes: string | null;", "  joined_at: string;", "}"].join("\n"),
    );
    await userEvent.click(within(mapping).getByRole("button", { name: "Copy the Rust struct" }));
    expect(writeText.mock.lastCall?.[0]).toContain('    #[umbral(choices, default = "free")]\n    pub tier: Tier,');
    expect(writeText.mock.lastCall?.[0]).toMatch(/^#\[derive\(Model\)\]\n/);
  });
});

describe("the CREATE TABLE text", () => {
  it("draws the statements after the table verbatim, and skips a column one database cannot store, fixing the commas", () => {
    const decimalField = { ...membershipSchema.fields[5]!, name: "price", sql: { postgres: '"price" numeric(10, 2) NOT NULL', sqlite: null }, sql_type: { postgres: "numeric(10, 2)", sqlite: null }, sql_note: "SQLite cannot store this column." };
    const m: SchemaModel = {
      ...membershipSchema,
      fields: [...membershipSchema.fields, decimalField],
      close: { ...membershipSchema.close, sql: { postgres: ');\nCREATE INDEX IF NOT EXISTS "idx_m_account" ON "membership" ("account");', sqlite: null } },
      open: { ...membershipSchema.open, sql: { postgres: 'CREATE TABLE "membership" (', sqlite: null } },
    };
    expect(sqlText(m, "postgres")!.endsWith('  "joined_at" timestamptz NOT NULL,\n  "price" numeric(10, 2) NOT NULL\n);\nCREATE INDEX IF NOT EXISTS "idx_m_account" ON "membership" ("account");')).toBe(true);
    expect(sqlText(m, "sqlite")).toBeNull();
    // On SQLite the decimal column is absent, so joined_at is the last column there and has no comma.
    expect(sqlColumnLines(m, "sqlite").get("joined_at")).toBe('"joined_at" timestamp_with_timezone_text NOT NULL');
    expect(sqlColumnLines(m, "postgres").get("joined_at")).toBe('"joined_at" timestamptz NOT NULL,');
  });

  it("breaks a long type name only between its parts, never inside a word", async () => {
    renderApp({ api: server({ "GET /staff/api/schema/graph": () => json(200, graph) }), entries: ["/staff/app/system/schema?model=membership"] });
    const columns = await screen.findByRole("table", { name: "Columns of Memberships" });
    const cell = [...within(columns).getByRole("row", { name: /^account/ }).querySelectorAll("td")].find((td) => td.textContent === "ForeignKey<Account>")!;
    // One break opportunity, after the "<": "ForeignKey<" | "Account>".
    expect(cell.querySelectorAll("wbr")).toHaveLength(1);
    expect([...cell.querySelectorAll("span")].map((s) => s.textContent)).toEqual(["ForeignKey<", "Account>"]);
  });

  it("splits a Rust type around the model it names, and leaves a plain type alone", () => {
    expect(splitTarget("ForeignKey<Account>")).toEqual(["ForeignKey<", "Account", ">"]);
    expect(splitTarget("Option<ForeignKey<Account>>")).toEqual(["Option<ForeignKey<", "Account", ">>"]);
    expect(splitTarget("i64")).toBeNull();
  });
});

describe("the server's real schema response (contract fixture schema.model_ctpost)", () => {
  const real = (fixture("schema.model_ctpost") as { body: SchemaModel }).body;
  const ctGraph: SchemaGraph = {
    nodes: [node("ctpost", "Ct posts", "app"), node("ctauthor", "Ct authors", "app"), node("ctvault", "Ct vaults", "app"), node("cttag", "Ct tags", "app")],
    edges: [{ from: "ctpost", field: "author", to: "ctauthor", kind: "fk", nullable: false, on_delete: "cascade" }],
  };
  const api = () =>
    server({
      "GET /staff/api/schema/graph": () => json(200, ctGraph),
      "GET /staff/api/schema/models/ctpost": () => json(200, real),
    });

  it("assembles exactly the statements migrate runs, indexes after the table", () => {
    expect(sqlText(real, "sqlite")).toBe(
      [
        'CREATE TABLE "ctpost" (',
        '  "id" integer NOT NULL PRIMARY KEY AUTOINCREMENT,',
        '  "title" text NOT NULL,',
        '  "author" text NOT NULL REFERENCES "ctauthor"("slug"),',
        '  "vault" bigint REFERENCES "ctvault"("id")',
        ");",
        'CREATE INDEX IF NOT EXISTS "idx_ctpost_author" ON "ctpost" ("author");',
        'CREATE INDEX IF NOT EXISTS "idx_ctpost_vault" ON "ctpost" ("vault");',
      ].join("\n"),
    );
  });

  it("draws it: SQLite first as the app's database, the inner model of an optional key as the link, and the left-out column said", async () => {
    renderApp({ api: api(), entries: ["/staff/app/system/schema?model=ctpost"] });
    const mapping = await screen.findByRole("region", { name: "Type mapping" });
    // The switch is drawn for the wide and the narrow layout; CSS shows one. Both say SQLite is on.
    for (const sqlite of within(mapping).getAllByRole("button", { name: "SQLite" })) expect(sqlite).toHaveAttribute("aria-pressed", "true");
    expect(within(mapping).getByRole("link", { name: "CtVault" })).toHaveAttribute("href", "/staff/app/system/schema?model=ctvault");
    expect(within(mapping).getByText('-- Stored in the join table "ctpost_tags", not in a column here.')).toBeInTheDocument();
    expect(within(mapping).getByText(/1 secret or private column is left out/)).toBeInTheDocument();
    expect(within(mapping).getByText(/CREATE INDEX IF NOT EXISTS "idx_ctpost_vault"/)).toBeInTheDocument();
  });
});
