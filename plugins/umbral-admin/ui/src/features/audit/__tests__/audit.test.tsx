import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it } from "vitest";
import type { AuditEntry, AuditList, AuditRow } from "@/lib/api-types";
import { bootstrapPayload, envelope, json, renderApp, signedInServer } from "@/__tests__/harness";

const row = (over: Partial<AuditRow> = {}): AuditRow => ({
  id: 1,
  at: "2026-12-20T06:14:07Z",
  action: "update",
  actor: { id: 3, table: "auth_user", label: "Dalmas Ogembo" },
  model: { table: "membership", label: "Memberships" },
  record: { table: "membership", id: 1042, label: "MBR-01042", exists: true },
  source: "admin",
  scope: null,
  erased: false,
  fields: ["tier", "seats", "api_token"],
  ...over,
});
const list = (rows: AuditRow[], over: Partial<AuditList> = {}): AuditList => ({
  enabled: true,
  rows,
  page: { page: 1, page_size: 25, total: rows.length, total_pages: 1 },
  ...over,
});
const entry = (over: Partial<AuditEntry> = {}): AuditEntry => ({
  ...row(),
  changes: [
    { field: "tier", before: "Pro", after: "Premium" },
    { field: "seats", before: 10, after: 14 },
    { field: "api_token", redacted: true },
  ],
  ...over,
});

const superuser = bootstrapPayload({ user: { ...bootstrapPayload().user, is_superuser: true } });
function server(rows: AuditRow[] = [row()], entries: Record<string, AuditEntry | Response> = { "1": entry() }, listOver: Partial<AuditList> = {}) {
  const api = signedInServer({
    "GET /staff/api/bootstrap": () => json(200, superuser),
    "GET /staff/api/audit": () => json(200, list(rows, listOver)),
  });
  for (const [id, value] of Object.entries(entries)) {
    api.handlers[`GET /staff/api/audit/${id}`] = () => (value instanceof Response ? value : json(200, value));
  }
  return api;
}
const open = ["/staff/app/system/audit"];
const auditRequests = (api: ReturnType<typeof server>) => api.requests.filter((r) => new URL(r.url).pathname === "/staff/api/audit").map((r) => new URL(r.url).searchParams);

beforeEach(() => window.localStorage.clear());

describe("the System group", () => {
  it("links the audit log for a superuser, and not for other staff", async () => {
    const first = renderApp({ api: server(), entries: ["/staff/app/"] });
    expect(await screen.findByRole("link", { name: "Audit log" })).toHaveAttribute("href", "/staff/app/system/audit");
    first.unmount();

    renderApp({ api: signedInServer(), entries: ["/staff/app/"] });
    await screen.findByRole("link", { name: "Posts" });
    expect(screen.queryByRole("link", { name: "Audit log" })).not.toBeInTheDocument();
  });

  it("'System' in the breadcrumb is a label, not a link to a page that does not exist", async () => {
    renderApp({ api: server(), entries: open });
    await screen.findByRole("heading", { name: "Audit log" });
    const crumbs = screen.getByRole("navigation", { name: "breadcrumb" });
    expect(within(crumbs).getByText("System")).toBeInTheDocument();
    expect(within(crumbs).queryByRole("link", { name: "System" })).not.toBeInTheDocument();
    expect(within(crumbs).getByText("Audit log", { selector: '[aria-current="page"]' })).toBeInTheDocument();
  });
});

describe("the audit list", () => {
  it("shows who did what to which record, with every name a link and a deleted record struck through", async () => {
    const rows = [
      row(),
      row({ id: 2, action: "delete", record: { table: "invite", id: 9, label: "peter@example.com", exists: false }, model: { table: "invite", label: "Invites" } }),
      row({ id: 3, action: "create", actor: null }),
    ];
    renderApp({ api: server(rows), entries: open });
    const table = await screen.findByRole("table", { name: "Audit log" });

    const first = within(table).getByRole("row", { name: /update Memberships MBR-01042/ });
    expect(within(first).getByRole("link", { name: "Dalmas Ogembo" })).toHaveAttribute("href", "/staff/app/models/auth_user?record=3");
    expect(within(first).getByRole("link", { name: "Memberships" })).toHaveAttribute("href", "/staff/app/models/membership");
    expect(within(first).getByRole("link", { name: "MBR-01042" })).toHaveAttribute("href", "/staff/app/models/membership?record=1042");
    expect(within(first).getByText("update")).toBeInTheDocument();

    const deleted = within(table).getByRole("row", { name: /delete Invites/ });
    expect(within(deleted).queryByRole("link", { name: "peter@example.com" })).not.toBeInTheDocument();
    expect(within(deleted).getByTitle("This record was deleted")).toHaveClass("line-through");

    expect(within(within(table).getByRole("row", { name: /create Memberships/ })).getByText("System")).toBeInTheDocument();
  });

  it("an app that audits nothing says how to start, not that something failed", async () => {
    renderApp({ api: server([], {}, { enabled: false }), entries: open });
    expect(await screen.findByText("Nothing is being audited")).toBeInTheDocument();
    expect(screen.getByText(/#\[umbral\(audited\)\]/)).toBeInTheDocument();
  });

  it("filters come from the URL, are sent to the server, shown as chips, and removed one at a time or all at once", async () => {
    const api = server([row()]);
    const { router } = renderApp({ api, entries: ["/staff/app/system/audit?model=membership&row=1042"] });
    await screen.findByRole("table", { name: "Audit log" });
    const sent = auditRequests(api)[0]!;
    expect([sent.get("model"), sent.get("row"), sent.get("page_size")]).toEqual(["membership", "1042", "25"]);

    const chips = screen.getByRole("group", { name: "Active filters" });
    await userEvent.click(within(chips).getByRole("button", { name: "Remove the Record filter" }));
    await waitFor(() => expect(router.state.location.search).toBe("?model=membership"));
    await userEvent.click(within(await screen.findByRole("group", { name: "Active filters" })).getByRole("button", { name: "Clear" }));
    await waitFor(() => expect(router.state.location.search).toBe(""));
  });

  it("no matches under a filter offers to clear it", async () => {
    renderApp({ api: server([]), entries: ["/staff/app/system/audit?actor=99"] });
    expect(await screen.findByText("No entries match")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Clear filters" })).toBeInTheDocument();
  });
});

describe("one entry", () => {
  const detail = async () => {
    await userEvent.click(await screen.findByRole("row", { name: /update Memberships/ }));
    return screen.findByText("3 fields changed");
  };

  it("opens beside the list with its fields, before and after, and who and when", async () => {
    const { router } = renderApp({ api: server(), entries: open });
    await detail();
    expect(router.state.location.search).toBe("?entry=1");

    const changes = screen.getByRole("table", { name: "" });
    expect(within(changes).getByText("tier")).toBeInTheDocument();
    expect(within(changes).getByText("Pro")).toBeInTheDocument();
    expect(within(changes).getByText("Premium")).toBeInTheDocument();
    expect(within(changes).getByText("14")).toBeInTheDocument();
    expect(screen.getByText("Through")).toBeInTheDocument();
    expect(screen.getByText("admin")).toBeInTheDocument();
  });

  it("a secret column is one muted cell across Before and After, never a dash in each", async () => {
    renderApp({ api: server(), entries: open });
    await detail();
    const note = screen.getByText("Changed. Value not recorded.");
    const cell = note.closest("td")!;
    expect(cell).toHaveAttribute("colspan", "2");
    expect(cell).toHaveClass("text-muted-foreground");
    // The row is the field's name and that one cell: no second and third cell reading "—".
    expect(cell.parentElement!.querySelectorAll("td")).toHaveLength(2);
    expect(within(cell.parentElement!).queryByText("—")).not.toBeInTheDocument();
  });

  it("an erased entry says its values were erased, and an entry with no fields says so", async () => {
    const erased = server([row()], { "1": entry({ erased: true, changes: [] }) });
    const first = renderApp({ api: erased, entries: ["/staff/app/system/audit?entry=1"] });
    expect(await screen.findByText("Values erased.")).toBeInTheDocument();
    first.unmount();

    renderApp({ api: server([row()], { "1": entry({ changes: [], fields: [] }) }), entries: ["/staff/app/system/audit?entry=1"] });
    expect(await screen.findByText("This entry has no field-level changes.")).toBeInTheDocument();
  });

  it("links to the record, and to every change to that record; a deleted record offers only the history", async () => {
    renderApp({ api: server(), entries: ["/staff/app/system/audit?entry=1"] });
    expect(await screen.findByRole("link", { name: /Open record/ })).toHaveAttribute("href", "/staff/app/models/membership?record=1042");
    expect(screen.getByRole("link", { name: /All changes to this record/ })).toHaveAttribute("href", "/staff/app/system/audit?model=membership&row=1042");
  });

  it("a deleted record cannot be opened", async () => {
    const gone = entry({ record: { table: "membership", id: 1042, label: "MBR-01042", exists: false } });
    renderApp({ api: server([row()], { "1": gone }), entries: ["/staff/app/system/audit?entry=1"] });
    await screen.findByText("3 fields changed");
    expect(screen.queryByRole("link", { name: /Open record/ })).not.toBeInTheDocument();
    expect(screen.getByRole("link", { name: /All changes to this record/ })).toBeInTheDocument();
  });

  it("an entry the viewer may not see is the same not-found as a missing one", async () => {
    renderApp({ api: server([row()], { "1": envelope(404, "not_found", "No such entry.") }), entries: ["/staff/app/system/audit?entry=1"] });
    expect(await screen.findByText("Not found")).toBeInTheDocument();
  });
});
