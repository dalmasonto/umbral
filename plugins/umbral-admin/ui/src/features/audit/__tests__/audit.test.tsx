import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it } from "vitest";
import type { AuditEntry, AuditList, AuditRow } from "@/lib/api-types";
import { bootstrapPayload, superuserBootstrap, envelope, json, modelSchema, renderApp, schemaField, signedInServer } from "@/__tests__/harness";

/** The label the server gives a column: its name in sentence case, with an acronym kept (what the real `field_labels` carry). */
const labelOf = (field: string) => field.replace(/^id$/, "ID").replace(/^api_/, "API ").replaceAll("_", " ").replace(/^./, (c) => c.toUpperCase());
/** What the server calls a source tag in words (`source_label`): the tag built like a field label, with "API" kept. */
const sourceLabelOf = (tag: string) => (tag === "api" ? "API" : labelOf(tag));
const row = (over: Partial<AuditRow> = {}): AuditRow => {
  const fields = over.fields ?? ["tier", "seats", "api_token"];
  const source = over.source === undefined ? "admin" : over.source;
  return {
    id: 1,
    at: "2026-12-20T06:14:07Z",
    action: "update",
    actor: { id: 3, table: "auth_user", label: "Dalmas Ogembo" },
    model: { table: "membership", label: "Memberships" },
    record: { table: "membership", id: 1042, label: "MBR-01042", exists: true },
    scope: null,
    erased: false,
    after_unavailable: false,
    ...over,
    source,
    source_label: over.source_label !== undefined ? over.source_label : source === null ? null : sourceLabelOf(source),
    fields,
    field_labels: over.field_labels ?? fields.map(labelOf),
  };
};
const list = (rows: AuditRow[], over: Partial<AuditList> = {}): AuditList => ({
  enabled: true,
  rows,
  page: { page: 1, page_size: 25, total: rows.length, total_pages: 1 },
  ...over,
});
const entry = (over: Partial<AuditEntry> = {}): AuditEntry => ({
  // The entry's own source says its words too, so a test that changes `source` here changes `source_label` with it.
  ...row(over),
  changes: [
    { field: "tier", label: labelOf("tier"), before: "Pro", after: "Premium" },
    { field: "seats", label: labelOf("seats"), before: 10, after: 14 },
    { field: "api_token", label: labelOf("api_token"), redacted: true },
  ],
  ...over,
});

const superuser = superuserBootstrap();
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
  const viewing = (capabilities: { audit_log: boolean; system: boolean }) =>
    renderApp({ api: signedInServer({ "GET /staff/api/bootstrap": () => json(200, bootstrapPayload({ capabilities })) }), entries: ["/staff/app/"] });
  // The group is a heading button: its title, then how many screens it holds (jsdom may join the two without a space).
  const systemGroup = (count: number) => screen.getByRole("button", { name: new RegExp(`^System\\s?${count}$`) });
  const systemLinks = () => ["Audit log", "Schema", "Database views", "Databases", "Plugins"].filter((name) => screen.queryByRole("link", { name }));

  it("lists every System screen for someone who may open them all", async () => {
    renderApp({ api: server(), entries: ["/staff/app/"] });
    expect(await screen.findByRole("link", { name: "Audit log" })).toHaveAttribute("href", "/staff/app/system/audit");
    expect(systemGroup(5)).toHaveAttribute("aria-expanded", "true");
    expect(systemLinks()).toEqual(["Audit log", "Schema", "Database views", "Databases", "Plugins"]);
  });

  it("lists only the Audit log for staff who may read it but not the rest, in the same System group", async () => {
    viewing({ audit_log: true, system: false });
    await screen.findByRole("link", { name: "Posts" });
    expect(systemLinks()).toEqual(["Audit log"]);
    expect(systemGroup(1)).toHaveAttribute("aria-expanded", "true");
  });

  it("each screen follows its own capability, so the others are absent rather than disabled", async () => {
    viewing({ audit_log: false, system: true });
    await screen.findByRole("link", { name: "Posts" });
    expect(systemLinks()).toEqual(["Schema", "Database views", "Databases", "Plugins"]);
  });

  it("is absent altogether for staff who may open none of it", async () => {
    viewing({ audit_log: false, system: false });
    await screen.findByRole("link", { name: "Posts" });
    expect(systemLinks()).toEqual([]);
    expect(screen.queryByText("System", { selector: '[data-sidebar="group-label"]' })).not.toBeInTheDocument();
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

describe("an entry that points at an audit table", () => {
  it("follows each target the server names: the audit log for a trail row, plain text where there is no page", async () => {
    const rows = [
      row({
        id: 7,
        action: "delete",
        // The table's name is arbitrary: the server says where each reference leads, and the screen never reads the name.
        model: { table: "event_trail", label: "Audit log", target: "audit" },
        record: { table: "event_trail", id: 41, label: "update Memberships", exists: true, target: "audit" },
        actor: { id: 3, table: "auth_user", label: "Dalmas Ogembo" },
      }),
      row({
        id: 8,
        model: { table: "admin_events", label: "Admin history", target: "none" },
        record: { table: "admin_events", id: 5, label: "edited a post", exists: true, target: "none" },
      }),
    ];
    renderApp({ api: server(rows), entries: open });
    const table = await screen.findByRole("table", { name: "Audit log" });

    const trail = within(table).getByRole("row", { name: /delete Audit log/ });
    expect(within(trail).getByRole("link", { name: "Audit log" })).toHaveAttribute("href", "/staff/app/system/audit");
    // The row of the audit trail that was changed is an entry of the log.
    expect(within(trail).getByRole("link", { name: "update Memberships" })).toHaveAttribute("href", "/staff/app/system/audit?entry=41");

    const admin = within(table).getByRole("row", { name: /Admin history/ });
    expect(within(admin).getByText("Admin history")).toBeInTheDocument();
    expect(within(admin).getByText("edited a post")).toBeInTheDocument();
    expect(within(admin).queryByRole("link", { name: "Admin history" })).not.toBeInTheDocument();
    expect(within(admin).queryByRole("link", { name: "edited a post" })).not.toBeInTheDocument();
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

    // No actor is "No user", muted and not a link: not a dash (that reads as missing data) and not "System" (the UI cannot know).
    const nobody = within(within(table).getByRole("row", { name: /create Memberships/ }));
    expect(nobody.getByText("No user")).toHaveClass("text-muted-foreground");
    expect(nobody.queryByText("System")).not.toBeInTheDocument();
  });

  it("the model of an entry that has no screen is plain text with the server's own sentence, in the list and in the sheet", async () => {
    const model = { table: "admin_user_pref", label: "User preferences", target: "none" as const, target_note: "Each person's own settings, saved as they use the admin." };
    const record = { table: "admin_user_pref", id: 3, label: null, exists: true, target: "none" as const };
    const api = () => server([row({ model, record })], { "1": entry({ model, record }) });
    const list = renderApp({ api: api(), entries: open });
    const table = await screen.findByRole("table", { name: "Audit log" });
    const first = within(within(table).getByRole("row", { name: /User preferences/ }));
    expect(first.queryByRole("link", { name: "User preferences" })).not.toBeInTheDocument();
    expect(first.getByText("Each person's own settings, saved as they use the admin.")).toBeInTheDocument();
    list.unmount();

    renderApp({ api: api(), entries: ["/staff/app/system/audit?entry=1"] });
    const sheet = within(await screen.findByRole("dialog"));
    expect(await sheet.findByText("Each person's own settings, saved as they use the admin.")).toBeInTheDocument();
    expect(sheet.queryByRole("link", { name: "User preferences" })).not.toBeInTheDocument();
  });

  it("an entry with no user shows where it came from as its own chip, and no chip when that is not recorded", async () => {
    const rows = [
      row({ id: 5, action: "create", actor: null, source: "nightly_job", model: { table: "invite", label: "Invites" }, record: { table: "invite", id: 5, label: "a@x.test", exists: true } }),
      row({ id: 6, action: "delete", actor: null, source: null, model: { table: "ticket", label: "Tickets" }, record: { table: "ticket", id: 6, label: "T-6", exists: true } }),
    ];
    renderApp({ api: server(rows), entries: open });
    const table = await screen.findByRole("table", { name: "Audit log" });

    const fromJob = within(within(table).getByRole("row", { name: /create Invites/ }));
    expect(fromJob.getByText("No user")).toBeInTheDocument();
    // Who and how are two facts: the source is a chip of its own, not "No user · Nightly job". It reads in words (`source_label`), never as the stored tag.
    expect(fromJob.getByText("Nightly job")).toHaveAttribute("data-slot", "badge");
    expect(fromJob.queryByText("nightly_job")).not.toBeInTheDocument();
    expect(fromJob.queryByText(/No user\s*·/)).not.toBeInTheDocument();

    const unrecorded = within(within(table).getByRole("row", { name: /delete Tickets/ }));
    expect(unrecorded.getByText("No user")).toBeInTheDocument();
    expect(unrecorded.queryByText("Nightly job")).not.toBeInTheDocument();
    expect(unrecorded.queryByRole("link", { name: "No user" })).not.toBeInTheDocument();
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

  it("shows its fields, before and after, and who and when", async () => {
    const { router } = renderApp({ api: server(), entries: open });
    await detail();
    expect(router.state.location.search).toBe("?entry=1");

    const changes = screen.getByRole("table", { name: "" });
    expect(within(changes).getByText(labelOf("tier"))).toBeInTheDocument();
    expect(within(changes).getByText("Pro")).toBeInTheDocument();
    expect(within(changes).getByText("Premium")).toBeInTheDocument();
    expect(within(changes).getByText("14")).toBeInTheDocument();
    expect(screen.getByText("Through")).toBeInTheDocument();
    expect(screen.getByText("Admin")).toBeInTheDocument();
  });

  describe("in the wide right sheet the records open in", () => {
    const rowOfEntry = () => screen.getByRole("row", { name: /update Memberships/ });

    it("opens as a dialog headed by the model and the record, with the address in the URL, over a list that is still there", async () => {
      const { router } = renderApp({ api: server(), entries: open });
      await userEvent.click(await screen.findByRole("row", { name: /update Memberships/ }));
      const dialog = await screen.findByRole("dialog");

      expect(router.state.location.search).toBe("?entry=1");
      const heading = await within(dialog).findByRole("heading", { level: 2 });
      expect(heading).toHaveTextContent("Memberships");
      expect(heading).toHaveTextContent("MBR-01042");
      // The list is behind the sheet, not replaced by it and not squeezed beside it: its rows are still in the page.
      expect(document.querySelector('tr[aria-label^="update Memberships"]')).not.toBeNull();
      expect(screen.queryByRole("complementary")).not.toBeInTheDocument();
    });

    it.each([
      ["Esc", async () => userEvent.keyboard("{Escape}")],
      ["the Close button in the footer", async () => userEvent.click(within(await screen.findByRole("dialog")).getAllByRole("button", { name: "Close" }).at(-1)!)],
      ["the X in the corner", async () => userEvent.click(within(await screen.findByRole("dialog")).getAllByRole("button", { name: "Close" })[0]!)],
    ])("closes with %s, leaves the list as it was, and puts focus back on the row that was opened", async (_way, close) => {
      const { router } = renderApp({ api: server(), entries: [`${open[0]}?search=x`] });
      await userEvent.click(await screen.findByRole("row", { name: /update Memberships/ }));
      await screen.findByRole("dialog");
      await close();

      await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());
      expect(new URLSearchParams(router.state.location.search).get("entry")).toBeNull();
      await waitFor(() => expect(rowOfEntry()).toHaveFocus());
    });

    it("marks a record that no longer exists as Deleted, struck through and not a link, and offers no Open record", async () => {
      const gone = entry({ record: { table: "membership", id: 1042, label: "MBR-01042", exists: false } });
      renderApp({ api: server([row()], { "1": gone }), entries: ["/staff/app/system/audit?entry=1"] });
      const dialog = await screen.findByRole("dialog");
      const name = await within(dialog).findByText("MBR-01042");

      expect(name).toHaveClass("line-through");
      expect(name.closest("a")).toBeNull();
      expect(within(dialog).getByText("Deleted")).toBeInTheDocument();
      expect(within(dialog).queryByRole("link", { name: /Open record/ })).not.toBeInTheDocument();
    });

    it("a record with no name left shows its id, struck through, with Deleted beside it", async () => {
      const gone = entry({ record: { table: "membership", id: 99, label: null, exists: false } });
      renderApp({ api: server([row()], { "1": gone }), entries: ["/staff/app/system/audit?entry=1"] });
      const dialog = await screen.findByRole("dialog");

      expect(await within(dialog).findByText("#99")).toHaveClass("line-through");
      expect(within(dialog).getByText("Deleted")).toBeInTheDocument();
    });
  });

  it("an entry with no user reads 'No user' in By, and 'Through' says the source in words or, when there is none, a muted 'Not recorded'", async () => {
    const first = renderApp({
      api: server([row({ actor: null, source: "nightly_job" })], { "1": entry({ actor: null, source: "nightly_job" }) }),
      entries: open,
    });
    await detail();
    expect(screen.getByText("By").nextElementSibling).toHaveTextContent("No user");
    // The stored tag ("nightly_job") is what the Through filter takes; the sheet reads the words.
    expect(screen.getByText("Through").nextElementSibling).toHaveTextContent("Nightly job");
    expect(screen.getByText("Through").nextElementSibling).not.toHaveTextContent("nightly_job");
    first.unmount();

    renderApp({ api: server([row({ actor: null, source: null })], { "1": entry({ actor: null, source: null }) }), entries: open });
    await detail();
    expect(screen.getByText("Through").nextElementSibling).toHaveTextContent("Not recorded");
    expect(screen.getByText("Not recorded")).toHaveClass("text-muted-foreground");
  });

  it("a secret column is one muted cell across Before and After, never a dash in each", async () => {
    renderApp({ api: server(), entries: open });
    await detail();
    const note = screen.getByText("Hidden. This field's values are never recorded.");
    const cell = note.closest("td")!;
    expect(cell).toHaveAttribute("colspan", "2");
    expect(cell).toHaveClass("text-muted-foreground");
    // The lock says it is hidden by the model, which a dash in each column would not: that reads as "was empty, is empty".
    expect(cell.querySelector("svg.lucide-lock")).not.toBeNull();
    // The row is the field's name (its row header) and that one cell: no second and third cell reading "—".
    expect(cell.parentElement!.querySelectorAll('th[scope="row"]')).toHaveLength(1);
    expect(cell.parentElement!.querySelectorAll("td")).toHaveLength(1);
    expect(within(cell.parentElement!).queryByText("—")).not.toBeInTheDocument();
  });

  it("When names the second and the zone it is shown in (AU10)", async () => {
    renderApp({ api: server(), entries: open });
    await detail();
    // `row()` happened at 06:14:07 UTC. Whatever zone this machine is in, the seconds are there and a zone name closes the line.
    const when = within(await screen.findByRole("dialog")).getByText("When").parentElement!.querySelector("time")!;
    expect(when.textContent).toMatch(/:\d{2}:07\b/);
    expect(when.textContent).toMatch(/\s(UTC|GMT[+-]?[\d:]*|[A-Z]{2,5})$/);
    expect(when).toHaveAttribute("datetime", "2026-12-20T06:14:07.000Z");
  });

  it("an erased entry says its values were erased, and an entry with no fields says so", async () => {
    const erased = server([row()], { "1": entry({ erased: true, changes: [] }) });
    const first = renderApp({ api: erased, entries: ["/staff/app/system/audit?entry=1"] });
    expect(await screen.findByText("The values of this entry were erased for privacy.")).toBeInTheDocument();
    // One sentence and no table: the fields and their values are gone.
    expect(screen.queryByRole("table", { name: "" })).not.toBeInTheDocument();
    first.unmount();

    renderApp({ api: server([row()], { "1": entry({ changes: [], fields: [] }) }), entries: ["/staff/app/system/audit?entry=1"] });
    expect(await screen.findByText("What changed was not recorded.")).toBeInTheDocument();
    // The header says the same thing in two words, and no empty table is drawn under it.
    expect(screen.getByText("Not recorded", { selector: "span.text-sm" })).toBeInTheDocument();
    expect(screen.queryByRole("table", { name: "" })).not.toBeInTheDocument();
  });

  describe("the change table follows the kind of entry (AU5 to AU8)", () => {
    const at = ["/staff/app/system/audit?entry=1"];
    const headers = () => within(screen.getByRole("table", { name: "" })).getAllByRole("columnheader").map((th) => th.textContent);
    const created = (changes: AuditEntry["changes"]) => entry({ action: "create", fields: changes.map((c) => c.field), changes });
    const deleted = (changes: AuditEntry["changes"]) => entry({ action: "delete", record: { table: "membership", id: 1042, label: "MBR-01042", exists: false }, fields: changes.map((c) => c.field), changes });

    it("an update has Field, Before and After, with an emptied field a muted dash", async () => {
      renderApp({ api: server([row()], { "1": entry({ changes: [{ field: "tier", label: labelOf("tier"), before: "Pro", after: null }] }) }), entries: at });
      await screen.findByText("1 field changed");
      expect(headers()).toEqual(["Field", "Before", "After"]);
      expect(screen.getByText("—")).toHaveClass("text-muted-foreground");
    });

    it("a create has Field and Value, no row for a field left empty, and one line naming those, while the header still counts them", async () => {
      const changes: AuditEntry["changes"] = [
        { field: "number", label: labelOf("number"), before: null, after: "CANCEL-005" },
        { field: "coupon", label: labelOf("coupon"), before: null, after: null },
        { field: "invoice", label: labelOf("invoice"), before: null, after: null },
        { field: "payment_token", label: labelOf("payment_token"), redacted: true },
      ];
      renderApp({ api: server([row({ action: "create" })], { "1": created(changes) }), entries: at });
      expect(await screen.findByText("4 fields set")).toBeInTheDocument();
      expect(headers()).toEqual(["Field", "Value"]);

      const table = screen.getByRole("table", { name: "" });
      expect(within(table).getByText(labelOf("number"))).toBeInTheDocument();
      expect(within(table).getByText("CANCEL-005")).toBeInTheDocument();
      // The hidden field is a row of its own, one cell: it is not "empty", and it is not in the empty line.
      expect(within(table).getByText("Hidden. This field's values are never recorded.")).toBeInTheDocument();
      expect(within(table).queryByText(labelOf("coupon"))).not.toBeInTheDocument();
      expect(within(table).queryByText("—")).not.toBeInTheDocument();
      const line = screen.getByText("2 fields left empty:").closest("p")!;
      expect(line).toHaveTextContent("2 fields left empty: Coupon, Invoice.");
    });

    it("a delete has Field and Value, the values the record had, says the record is gone, and names the fields that were empty", async () => {
      const changes: AuditEntry["changes"] = [
        { field: "code", label: labelOf("code"), before: "INV-00318", after: null },
        { field: "email", label: labelOf("email"), before: "peter@riftvalley.example", after: null },
        { field: "accepted_at", label: labelOf("accepted_at"), before: null, after: null },
      ];
      renderApp({ api: server([row({ action: "delete" })], { "1": deleted(changes) }), entries: at });
      expect(await screen.findByText("3 fields removed")).toBeInTheDocument();
      expect(screen.getByText("This record no longer exists. These are the values it had when it was deleted.")).toBeInTheDocument();
      expect(headers()).toEqual(["Field", "Value"]);
      expect(screen.getByText("INV-00318")).toBeInTheDocument();
      expect(screen.getByText("peter@riftvalley.example")).toBeInTheDocument();
      expect(screen.getByText("1 field was empty:").closest("p")).toHaveTextContent("1 field was empty: Accepted at.");
    });

    it("says 'were' for several empty fields of a delete and 'was' for one", async () => {
      const two: AuditEntry["changes"] = [
        { field: "code", label: labelOf("code"), before: "INV-00318", after: null },
        { field: "accepted_at", label: labelOf("accepted_at"), before: null, after: null },
        { field: "note", label: labelOf("note"), before: null, after: null },
      ];
      renderApp({ api: server([row({ action: "delete" })], { "1": deleted(two) }), entries: at });
      expect((await screen.findByText("2 fields were empty:")).closest("p")).toHaveTextContent("2 fields were empty: Accepted at, Note.");
    });

    it("draws a value by the field's kind: a date as a date, a choice as its label, each with the stored value on hover", async () => {
      const schema = modelSchema({
        fields: [
          schemaField("id", "integer", "number", { primary_key: true }),
          schemaField("renews_on", "date", "date"),
          schemaField("tier", "text", "select", { choices: [{ value: "pro", label: "Professional" }, { value: "prem", label: "Premium" }] }),
        ],
      });
      const api = server([row()], { "1": entry({ changes: [{ field: "tier", label: labelOf("tier"), before: "pro", after: "prem" }, { field: "renews_on", label: labelOf("renews_on"), before: "2027-01-20", after: "2027-12-20" }] }) });
      api.handlers["GET /staff/api/models/membership/schema"] = () => json(200, schema);
      renderApp({ api, entries: at });

      const before = await screen.findByText("Professional");
      expect(before).toHaveAttribute("title", "pro");
      expect(screen.getByText("Premium")).toHaveAttribute("title", "prem");
      const date = await screen.findByText("Dec 20, 2027");
      expect(date.closest("time")).toHaveAttribute("title", "2027-12-20");
    });

    it("draws a linked record as a link to it, by name, with the stored id on hover; where the name cannot be had it is the stored id as text", async () => {
      const schema = modelSchema({
        fields: [schemaField("id", "integer", "number", { primary_key: true }), schemaField("owner", "integer", "fk", { relation: { kind: "fk", table: "auth_user" } })],
      });
      const api = server([row()], { "1": entry({ changes: [{ field: "owner", label: labelOf("owner"), before: 3, after: 8 }] }) });
      api.handlers["GET /staff/api/models/membership/schema"] = () => json(200, schema);
      // Only the new owner can be named: the old one's row is gone, which the server says by leaving it out.
      api.handlers["GET /staff/api/models/membership/owner/options/resolve"] = (request) => {
        const ids = new URL(request.url).searchParams.getAll("ids[]");
        return json(200, { items: ids.includes("8") ? [{ value: 8, label: "Amina Wanjiru" }] : [] });
      };
      renderApp({ api, entries: at });

      const named = await screen.findByRole("link", { name: "Amina Wanjiru" });
      expect(named).toHaveAttribute("href", "/staff/app/models/auth_user?record=8");
      expect(named).toHaveAttribute("title", "8");
      const gone = await screen.findByText("3");
      expect(gone.closest("a")).toBeNull();
      expect(gone).toHaveAttribute("title", "3");
    });
  });

  describe("whose new values were not recorded", () => {
    const unrecorded = (over: Partial<AuditEntry> = {}) => entry({ after_unavailable: true, changes: [{ field: "tier", label: labelOf("tier"), before: "Pro" }, { field: "seats", label: labelOf("seats"), before: 10 }, { field: "api_token", label: labelOf("api_token"), redacted: true }], ...over });
    const open1 = ["/staff/app/system/audit?entry=1"];

    it("says so once above the changes, and each change keeps its before with 'Not recorded' in place of the after", async () => {
      renderApp({ api: server([row({ after_unavailable: true })], { "1": unrecorded() }), entries: open1 });
      const note = await screen.findByText("The new values were not recorded for this change.");
      expect(screen.getAllByText("The new values were not recorded for this change.")).toHaveLength(1);
      // The warning mark is the warning token; the sentence itself is in ink.
      expect(note.querySelector("svg")).toHaveClass("text-warning");
      expect(note).not.toHaveClass("text-muted-foreground");

      const changes = screen.getByRole("table", { name: "" });
      const tier = within(changes).getByText(labelOf("tier")).closest("tr")!;
      expect(within(tier).getByText("Pro")).toBeInTheDocument();
      const unknown = within(tier).getByText("Not recorded");
      expect(unknown).toHaveClass("text-muted-foreground");
      // Unknown is not empty: no dash, no "null", no "empty" in that row.
      expect(within(tier).queryByText("—")).not.toBeInTheDocument();
      expect(within(tier).queryByText(/null|empty/i)).not.toBeInTheDocument();
      expect(within(within(changes).getByText(labelOf("seats")).closest("tr")!).getByText("Not recorded")).toBeInTheDocument();
      // A secret column is unchanged: its one muted cell, not "Not recorded".
      const secret = screen.getByText("Hidden. This field's values are never recorded.").closest("tr")!;
      expect(within(secret).queryByText("Not recorded")).not.toBeInTheDocument();
    });

    it("a create lists the fields that were set, each with 'Not recorded' and no before value", async () => {
      renderApp({
        api: server([row({ action: "create", after_unavailable: true })], { "1": unrecorded({ action: "create", changes: [{ field: "tier", label: labelOf("tier"), before: null }] }) }),
        entries: open1,
      });
      await screen.findByText("The new values were not recorded for this change.");
      const tier = within(screen.getByRole("table", { name: "" })).getByText(labelOf("tier")).closest("tr")!;
      expect(within(tier).getByText("Not recorded")).toBeInTheDocument();
    });

    it("an event with only the marker and no fields is the note alone, with no empty table under it", async () => {
      renderApp({ api: server([row({ after_unavailable: true, fields: [] })], { "1": unrecorded({ changes: [], fields: [] }) }), entries: open1 });
      expect(await screen.findByText("The new values were not recorded for this change.")).toBeInTheDocument();
      // The list's own table is named; the changes table is not, and there is none here.
      expect(screen.queryByRole("table", { name: "" })).not.toBeInTheDocument();
      expect(screen.queryByText("This entry has no field-level changes.")).not.toBeInTheDocument();
    });

    it("a real null after is a field that was emptied, not an unknown one", async () => {
      renderApp({
        api: server([row()], { "1": entry({ changes: [{ field: "tier", label: labelOf("tier"), before: "Pro", after: null }] }) }),
        entries: open1,
      });
      const tier = (await screen.findByText(labelOf("tier"))).closest("tr")!;
      expect(within(tier).getByText("—")).toBeInTheDocument();
      expect(within(tier).queryByText("Not recorded")).not.toBeInTheDocument();
      expect(screen.queryByText("The new values were not recorded for this change.")).not.toBeInTheDocument();
    });

    it("an erased entry shows no note, whatever else it carries", async () => {
      renderApp({ api: server([row()], { "1": entry({ erased: true, after_unavailable: false, changes: [] }) }), entries: open1 });
      expect(await screen.findByText("The values of this entry were erased for privacy.")).toBeInTheDocument();
      expect(screen.queryByText("The new values were not recorded for this change.")).not.toBeInTheDocument();
    });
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

describe("the date and time range", () => {
  it("the list says it runs newest first, in the When header", async () => {
    renderApp({ api: server(), entries: open });
    await screen.findByRole("table", { name: "Audit log" });
    const header = screen.getByRole("columnheader", { name: /When/ });
    expect(header).toHaveAttribute("aria-sort", "descending");
    expect(within(header).getByRole("img", { name: "newest first" })).toBeInTheDocument();
  });

  it("choosing a range puts both ends in the URL and the request, shows it as a filter, and removing it clears both", async () => {
    const api = server();
    const { router } = renderApp({ api, entries: open });
    await screen.findByRole("table", { name: "Audit log" });

    await userEvent.click(screen.getByRole("button", { name: "When" }));
    const dialog = await screen.findByRole("dialog");
    await userEvent.click(within(dialog).getByRole("button", { name: "Last 24 hours" }));
    await userEvent.click(within(dialog).getByRole("button", { name: "Apply" }));

    await waitFor(() => expect(router.state.location.search).toMatch(/start=.+&end=.+/));
    // The request follows the URL a moment later.
    await waitFor(() => expect(auditRequests(api).at(-1)!.get("start")).toMatch(/^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}[+-]\d{2}:\d{2}$/));
    const sent = auditRequests(api).at(-1)!;
    expect(new Date(sent.get("end")!).getTime()).toBeGreaterThan(new Date(sent.get("start")!).getTime());

    const chips = await screen.findByRole("group", { name: "Active filters" });
    await userEvent.click(within(chips).getByRole("button", { name: "Remove the When filter" }));
    await waitFor(() => expect(router.state.location.search).toBe(""));
    expect(screen.queryByRole("group", { name: "Active filters" })).not.toBeInTheDocument();
  });

  it("a range in the URL is sent as it is, and half a range is not a range", async () => {
    const start = "2026-12-18T08:00:00+03:00";
    const end = "2026-12-19T20:00:00+03:00";
    const first = server();
    const a = renderApp({ api: first, entries: [`/staff/app/system/audit?start=${encodeURIComponent(start)}&end=${encodeURIComponent(end)}`] });
    await screen.findByRole("table", { name: "Audit log" });
    expect([auditRequests(first)[0]!.get("start"), auditRequests(first)[0]!.get("end")]).toEqual([start, end]);
    a.unmount();

    const second = server();
    renderApp({ api: second, entries: [`/staff/app/system/audit?start=${encodeURIComponent(start)}`] });
    await screen.findByRole("table", { name: "Audit log" });
    expect(auditRequests(second)[0]!.has("start")).toBe(false);
  });

  it("how many entries there are stays visible beside the pager", async () => {
    renderApp({ api: server([row()], { "1": entry() }, { page: { page: 1, page_size: 25, total: 6706, total_pages: 269 } }), entries: open });
    expect(await screen.findByText(/of 6,706/)).toBeInTheDocument();
  });
});

describe("a date range the server refuses", () => {
  const refusing = () => {
    const api = server([row()]);
    api.handlers["GET /staff/api/audit"] = (request) => {
      const query = new URL(request.url).searchParams;
      return query.has("start")
        ? envelope(422, "validation_failed", "Fix the errors.", { fields: { start: ["Not an ISO-8601 instant with an offset."] } })
        : json(200, list([row()]));
    };
    return api;
  };
  const url = "/staff/app/system/audit?model=membership&start=garbage&end=2026-12-19T20:00:00%2B03:00";

  it("is shown as refused with its reason, never as the unfiltered list", async () => {
    renderApp({ api: refusing(), entries: [url] });
    expect(await screen.findByRole("alert")).toHaveTextContent("The date range was refused: Not an ISO-8601 instant with an offset.");
    // Not one row of the unfiltered list, while the URL still claims a filter.
    expect(screen.queryByRole("table", { name: "Audit log" })).not.toBeInTheDocument();
    expect(screen.getByText("No results")).toBeInTheDocument();
    // The When filter stays in the toolbar, in the refused tone, beside the filter that was not refused.
    const chips = screen.getByRole("group", { name: "Active filters" });
    // The label sits inside the chip; the refused tone is on the chip that holds it.
    expect(within(chips).getByText("When").parentElement).toHaveClass("text-destructive");
    expect(within(chips).getByText("Model")).toBeInTheDocument();
  });

  it("'Clear the date filter' removes only the range, and the other filters stay", async () => {
    const { router } = renderApp({ api: refusing(), entries: [url] });
    await userEvent.click(await screen.findByRole("button", { name: "Clear the date filter" }));
    await waitFor(() => expect(router.state.location.search).toBe("?model=membership"));
    expect(await screen.findByRole("table", { name: "Audit log" })).toBeInTheDocument();
    expect(screen.queryByText("No results")).not.toBeInTheDocument();
  });
});

describe("what the list and the sheet say was changed", () => {
  const fields = (n: number) => Array.from({ length: n }, (_, i) => `field_${i + 1}`);

  it("names up to three changed fields in the Changes column and counts the rest", async () => {
    renderApp({ api: server([row({ fields: ["name", "email", "plan", "seats", "tier"] })]), entries: open });
    const line = await screen.findByRole("row", { name: /update Memberships/ });
    expect(within(line).getByText("Name, Email, Plan +2")).toBeInTheDocument();
    // The whole list of names is still there on hover.
    expect(within(line).getByText("Name, Email, Plan +2")).toHaveAttribute("title", "Name, Email, Plan, Seats, Tier");
  });

  it("says how many fields a create set, not which, and 1 field in the singular", async () => {
    renderApp({
      api: server([row({ id: 1, action: "create", fields: fields(19) }), row({ id: 2, action: "create", fields: ["title"] }), row({ id: 3, action: "update", fields: [] })]),
      entries: open,
    });
    expect(await screen.findByText("19 fields set")).toBeInTheDocument();
    expect(screen.getByText("1 field set")).toBeInTheDocument();
    // An entry with no field names is a dash, never "0 fields".
    expect(screen.queryByText(/^0 fields/)).not.toBeInTheDocument();
  });

  it("shows the Changes column at an ordinary desktop width, not only on the widest screens", async () => {
    renderApp({ api: server(), entries: open });
    expect(await screen.findByRole("columnheader", { name: "Changes" })).toBeInTheDocument();
  });

  it("heads the sheet with the same words: a create sets fields, an update changes them", async () => {
    const created = entry({ id: 5, action: "create", changes: fields(19).map((field) => ({ field, label: labelOf(field), before: null, after: "x" })) });
    const api = server([row({ id: 5, action: "create", fields: fields(19) })], { "5": created });
    renderApp({ api, entries: ["/staff/app/system/audit?entry=5"] });
    // The list's Changes cell says the same words; the sheet's header is the one under test.
    expect(await within(await screen.findByRole("dialog")).findByText("19 fields set")).toBeInTheDocument();
    expect(screen.queryByText(/fields changed/)).not.toBeInTheDocument();

    renderApp({ api: server(), entries: ["/staff/app/system/audit?entry=1"] });
    expect(await screen.findByText("3 fields changed")).toBeInTheDocument();
  });
});

describe("values in the change table", () => {
  const MODEL_SCHEMA = "GET /staff/api/models/membership/schema";
  const stored = "2026-12-23T13:03:31.400834300Z";
  const withDates = (): AuditEntry =>
    entry({
      changes: [
        { field: "started_at", label: labelOf("started_at"), before: null, after: stored },
        { field: "birthday", label: labelOf("birthday"), before: "1990-05-01", after: "1990-06-02" },
        { field: "note", label: labelOf("note"), before: null, after: stored },
      ],
    });
  const schema = () =>
    json(
      200,
      modelSchema({
        table: "membership",
        fields: [schemaField("id", "integer", "number", { primary_key: true }), schemaField("started_at", "datetime", "datetime-local"), schemaField("birthday", "date", "date"), schemaField("note", "text", "text")],
      }),
    );

  it("formats a date and a date-time as the list does, keeps the stored text on hover, and leaves any other kind as stored", async () => {
    const api = server([row()], { "1": withDates() });
    api.handlers[MODEL_SCHEMA] = schema;
    renderApp({ api, entries: ["/staff/app/system/audit?entry=1"] });

    const started = await screen.findByText(/Dec 23, 2026/);
    expect(started.tagName).toBe("TIME");
    expect(started).toHaveAttribute("title", stored);
    expect(started).not.toHaveTextContent("T13:03");
    // A date is a day, whatever the viewer's zone.
    expect(screen.getByText("May 1, 1990")).toHaveAttribute("title", "1990-05-01");
    expect(screen.getByText("Jun 2, 1990")).toBeInTheDocument();
    // `note` is text that merely looks like a timestamp: it is what was stored.
    expect(screen.getByText(stored)).toBeInTheDocument();
  });

  it("shows the stored text when the model's schema cannot be read, and never waits on it", async () => {
    const api = server([row()], { "1": withDates() });
    api.handlers[MODEL_SCHEMA] = () => envelope(403, "forbidden", "You may not view this model.");
    renderApp({ api, entries: ["/staff/app/system/audit?entry=1"] });
    // Both timestamps are as stored; the table is there regardless.
    expect(await screen.findAllByText(stored)).toHaveLength(2);
    expect(screen.queryByText(/Dec 23, 2026/)).not.toBeInTheDocument();
  });
});

describe("searching and filtering the log", () => {
  it("sends what is typed in the search box as `q`, from page 1", async () => {
    const api = server();
    renderApp({ api, entries: ["/staff/app/system/audit?page=3"] });
    const box = await screen.findByRole("searchbox", { name: "Search the audit log" });
    await userEvent.type(box, "renamed{Enter}");
    await waitFor(() => expect(auditRequests(api).at(-1)?.get("q")).toBe("renamed"));
    expect(auditRequests(api).at(-1)?.get("page")).toBe("1");
    // And it stays: the search box must not send its stale paused text after Enter (it once wiped the search on the next render).
    await new Promise((resolve) => setTimeout(resolve, 500));
    expect(auditRequests(api).at(-1)?.get("q")).toBe("renamed");
  });

  it("shows a search that finds nothing as no results, with a way back", async () => {
    renderApp({ api: server([]), entries: ["/staff/app/system/audit?q=zzz"] });
    expect(await screen.findByText("No entries match")).toBeInTheDocument();
    expect(screen.getByText("Try another search, or remove a filter.")).toBeInTheDocument();
  });

  it("filters by action from the Filter menu, and counts the filter on the button", async () => {
    const api = server();
    renderApp({ api, entries: open });
    await userEvent.click(await screen.findByRole("button", { name: /^Filter/ }));
    await userEvent.click(screen.getByRole("combobox", { name: "Action" }));
    await userEvent.click(await screen.findByRole("option", { name: "Delete" }));
    await waitFor(() => expect(auditRequests(api).at(-1)?.get("action")).toBe("delete"));
    expect(screen.getByRole("button", { name: /^Filter\s?1$/ })).toBeInTheDocument();
  });
});
