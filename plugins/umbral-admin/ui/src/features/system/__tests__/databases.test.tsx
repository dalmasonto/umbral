import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it } from "vitest";
import type { DatabaseInfo, DatabasesPayload, MigrationsPayload } from "@/lib/api-types";
import { superuserBootstrap, envelope, json, renderApp, signedInServer } from "@/__tests__/harness";

const db = (over: Partial<DatabaseInfo> = {}): DatabaseInfo => ({
  alias: "default",
  default: true,
  backend: "postgres",
  reachable: true,
  version: "16.4",
  pool: { size: 20, idle: 8, max: 20 },
  extensions: [{ name: "citext", version: "1.6" }, { name: "postgis", version: "3.4.2" }],
  models: 31,
  ...over,
});
const migrations = (over: Partial<MigrationsPayload> = {}): MigrationsPayload => ({
  pending: 2,
  has_critical_drift: false,
  plugins: [
    { plugin: "blog", counts: { applied: 14, pending: 2, out_of_order: 0, applied_but_missing: 0 }, entries: [{ name: "0014_a", status: "applied" }, { name: "0015_b", status: "pending" }, { name: "0016_c", status: "pending" }] },
    { plugin: "auth", counts: { applied: 6, pending: 0, out_of_order: 0, applied_but_missing: 0 }, entries: [{ name: "0001_initial", status: "applied" }] },
  ],
  orphaned: [],
  ...over,
});

const superuser = superuserBootstrap();
function server(databases: DatabaseInfo[], mig: MigrationsPayload | Response = migrations()) {
  return signedInServer({
    "GET /staff/api/bootstrap": () => json(200, superuser),
    "GET /staff/api/system/databases": () => json(200, { databases } satisfies DatabasesPayload),
    "GET /staff/api/system/migrations": () => (mig instanceof Response ? mig : json(200, mig)),
  });
}
const open = ["/staff/app/system/databases"];

beforeEach(() => window.localStorage.clear());

describe("a database card", () => {
  it("names the backend and version and shows connections in use as size less idle, of the most allowed", async () => {
    renderApp({ api: server([db()]), entries: open });
    const card = (await screen.findByRole("heading", { name: /^default/ })).closest("section")!;
    expect(within(card).getByText("PostgreSQL 16.4")).toBeInTheDocument();
    expect(within(card).getByText("12 of 20")).toBeInTheDocument();
    const meter = within(card).getByRole("progressbar", { name: "Connections in use" });
    expect(meter).toHaveAttribute("aria-valuenow", "12");
    expect(meter).toHaveAttribute("aria-valuemax", "20");
    expect(within(card).getByText("8 idle")).toBeInTheDocument();
    // No "waiting" figure: the pool does not report one.
    expect(within(card).queryByText(/waiting/)).not.toBeInTheDocument();
    expect(within(card).getByText("31")).toBeInTheDocument();
  });

  it("a database that did not answer says so and draws no figures, instead of zeros", async () => {
    renderApp({ api: server([db(), db({ alias: "archive", default: false, backend: "sqlite", reachable: false, version: null, pool: null, extensions: null, models: 2 })]), entries: open });
    const card = (await screen.findByRole("heading", { name: /^archive/ })).closest("section")!;
    expect(within(card).getByRole("alert")).toHaveTextContent("Could not reach this database.");
    expect(within(card).queryByRole("progressbar")).not.toBeInTheDocument();
    expect(within(card).queryByText(/of 0|\b0\b/)).not.toBeInTheDocument();
  });

  it("only a reachable PostgreSQL database gets an extensions table; SQLite and an unreachable one do not", async () => {
    renderApp({ api: server([db(), db({ alias: "archive", default: false, backend: "sqlite", extensions: [] })]), entries: open });
    expect(await screen.findByRole("heading", { name: /PostgreSQL extensions on default/ })).toBeInTheDocument();
    const table = screen.getByRole("table", { name: "Extensions on default" });
    expect(within(table).getByText("postgis")).toBeInTheDocument();
    expect(within(table).getByText("3.4.2")).toBeInTheDocument();
    expect(screen.queryByRole("table", { name: "Extensions on archive" })).not.toBeInTheDocument();
  });

  it("extensions that could not be read are not shown as 'none installed'", async () => {
    renderApp({ api: server([db({ extensions: null })]), entries: open });
    expect(await screen.findByText("The extensions could not be read.")).toBeInTheDocument();
    expect(screen.queryByText("No extensions are installed.")).not.toBeInTheDocument();
  });
});

describe("migrations", () => {
  it("pending ones are announced with the command that applies them, on the default database", async () => {
    renderApp({ api: server([db()]), entries: open });
    const message = await screen.findByText(/2 migrations are not applied/);
    expect(message).toHaveTextContent("2 migrations are not applied on default.");
    expect(within(message.closest("[role=status]") as HTMLElement).getByText("umbral migrate")).toBeInTheDocument();
  });

  it("each plugin shows what is applied and pending, the names not applied yet, and links to its plugin", async () => {
    renderApp({ api: server([db()]), entries: open });
    const table = await screen.findByRole("table", { name: "Migrations by plugin" });
    const blog = within(table).getByRole("row", { name: /Blog/ });
    expect(within(blog).getByText("0015_b, 0016_c")).toBeInTheDocument();
    expect(within(blog).getByText("Pending")).toBeInTheDocument();
    expect(within(blog).getByRole("link", { name: "Blog" })).toHaveAttribute("href", "/staff/app/system/plugins?plugin=blog");
    expect(within(within(table).getByRole("row", { name: /Auth/ })).getByText("Up to date")).toBeInTheDocument();
  });

  it("drift is a red alert of its own, and orphaned records are listed", async () => {
    const drifted = migrations({
      pending: 0,
      has_critical_drift: true,
      plugins: [{ plugin: "auth", counts: { applied: 3, pending: 0, out_of_order: 0, applied_but_missing: 1 }, entries: [{ name: "0003_gone", status: "applied_but_missing" }] }],
      orphaned: [{ plugin: "retired", name: "0001_initial", status: "applied" }],
    });
    renderApp({ api: server([db()], drifted), entries: open });
    expect(await screen.findByText("Migrations do not match the database.")).toBeInTheDocument();
    expect(screen.getByText("File missing")).toBeInTheDocument();
    expect(screen.getByText(/retired \/ 0001_initial/)).toBeInTheDocument();
    expect(screen.queryByText(/not applied on/)).not.toBeInTheDocument();
  });

  it("a failure to read the report is that section's error, and the database cards still show", async () => {
    renderApp({ api: server([db()], envelope(500, "internal", "The report failed.")), entries: open });
    expect(await screen.findByText("The server returned an error.")).toBeInTheDocument();
    expect(screen.queryByText("The report failed.")).not.toBeInTheDocument();
    expect(screen.getByRole("heading", { name: /^default/ })).toBeInTheDocument();
  });
});

describe("the page", () => {
  it("Refresh asks the server again", async () => {
    const api = server([db()]);
    renderApp({ api, entries: open });
    await screen.findByRole("heading", { name: /^default/ });
    const before = api.requests.filter((r) => r.url.endsWith("/system/databases")).length;
    await userEvent.click(screen.getByRole("button", { name: "Refresh" }));
    await waitFor(() => expect(api.requests.filter((r) => r.url.endsWith("/system/databases")).length).toBeGreaterThan(before));
  });

  it("anyone but a superuser is told they have no access", async () => {
    const api = signedInServer({ "GET /staff/api/bootstrap": () => json(200, superuser), "GET /staff/api/system/databases": () => envelope(403, "forbidden", "Only superusers.") });
    renderApp({ api, entries: open });
    expect(await screen.findByText("You don't have access to this")).toBeInTheDocument();
  });
});
