/**
 * The SPA run on the server's REAL responses: the contract fixtures (`src/__contracts__`) are served through the app's
 * own router, client and query cache, and the screens are read back. The shape test (`contracts.test.ts`) proves the
 * types match; this proves the screens do the right thing with what the server really says.
 */
import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { json, renderApp, signedInServer, superuserBootstrap } from "@/__tests__/harness";
import { body, fixture } from "@/__tests__/fixtures";
import { describeRange } from "@/features/widgets/widget-filters";
import type { PasswordOutcome, RecordDoc, WidgetCatalogEntry, WidgetData } from "@/lib/api-types";

vi.mock("react-apexcharts", () => ({ default: () => <div data-testid="apex" /> }));
vi.mock("apexcharts/dist/apexcharts.css", () => ({}));

const CATALOG = "GET /staff/api/dashboard/catalog";
const LAYOUT = "PUT /staff/api/dashboard/layout";
const DATA = (key: string) => `GET /staff/api/dashboard/widgets/${key}/data`;
const reply = (name: string) => {
  const { status, body: payload } = fixture(name);
  return new Response(JSON.stringify(payload), { status, headers: { "Content-Type": "application/json" } });
};

describe("the Dashboard on a saved layout", () => {
  const catalog = body<WidgetCatalogEntry[]>("dashboard.catalog_arranged");

  function overview(over: Record<string, () => Response> = {}) {
    return signedInServer({
      [CATALOG]: () => reply("dashboard.catalog_arranged"),
      [DATA("daily")]: () => reply("dashboard.days"),
      [DATA("orders")]: () => reply("dashboard.data"),
      [DATA("deploys")]: () => reply("dashboard.window"),
      ...over,
    });
  }

  it("draws the developer's section headings, each tile under its own section, and the subtitle on the heading's line", async () => {
    renderApp({ api: overview() });
    const sections = new Map(catalog.flatMap((entry) => (entry.section ? [[entry.section.index, entry.section] as const] : [])));
    expect(sections.size).toBe(2);
    for (const section of sections.values()) {
      const heading = await screen.findByRole("heading", { level: 2, name: section.title });
      if (section.subtitle) expect(within(heading.parentElement!).getByText(section.subtitle)).toBeInTheDocument();
      else expect(heading.parentElement!.children).toHaveLength(1);
      const region = screen.getByRole("region", { name: section.title });
      for (const entry of catalog.filter((candidate) => candidate.section?.index === section.index)) {
        expect(await within(region).findByRole("region", { name: entry.title })).toBeInTheDocument();
      }
    }
  });

  it("draws no headings when the app declares one section, and groups by position, never by a shared title", async () => {
    const one = catalog.map((entry) => ({ ...entry, section: { index: 0, title: "Everything", subtitle: null } }));
    const first = renderApp({ api: overview({ [CATALOG]: () => json(200, one) }) });
    await screen.findByRole("region", { name: "Orders" });
    expect(within(await screen.findByRole("main")).queryByRole("heading", { level: 2 })).not.toBeInTheDocument();
    first.unmount();

    // Two declared sections with the same title are two headings, not one.
    const twins = catalog.map((entry, i) => ({ ...entry, section: { index: i === 0 ? 0 : 3, title: "Stats", subtitle: null } }));
    renderApp({ api: overview({ [CATALOG]: () => json(200, twins) }) });
    expect(await within(await screen.findByRole("main")).findAllByRole("heading", { level: 2, name: "Stats" })).toHaveLength(2);
  });

  it("draws each tile at the span in force, not the size it was registered with", async () => {
    renderApp({ api: overview() });
    // The fixture was generated with `daily` resized to 12 columns and `orders` to 6: each differs from its default.
    for (const entry of catalog) {
      const tile = await screen.findByRole("region", { name: entry.title });
      expect(tile).toHaveClass(`@4xl/grid:col-span-${entry.span.cols}`);
      if (entry.span.cols !== entry.default_span.cols) expect(tile).not.toHaveClass(`@4xl/grid:col-span-${entry.default_span.cols}`);
    }
  });

  it("draws every control from what the server reports in force: a period, a choice, a day range, a time window", async () => {
    renderApp({ api: overview() });
    const orders = await screen.findByRole("region", { name: "Orders" });
    await waitFor(() => expect(within(orders).getByRole("radio", { name: "7d" })).toBeChecked());
    expect(within(orders).getByRole("combobox", { name: "Status" })).toHaveTextContent("Paid");

    const daily = screen.getByRole("region", { name: "Daily" });
    await waitFor(() => expect(within(daily).getByRole("button", { name: "Date range" })).toHaveTextContent(describeRange("date_range", { start: "2026-01-01", end: "2026-01-31" })));

    const deploys = screen.getByRole("region", { name: "Deploys" });
    await waitFor(() =>
      expect(within(deploys).getByRole("button", { name: "Date and time range" })).toHaveTextContent(
        describeRange("datetime_range", { start: "2026-03-01T08:00:00+03:00", end: "2026-03-01T17:30:00+03:00" }),
      ),
    );
    // A widget with rows to export links to its CSV; the data answer said so.
    expect(within(orders).getByRole("link", { name: "Export Orders as CSV" })).toBeInTheDocument();
  });

  it("a one-day range, answered by the server as the same day twice, reads as that day and is not refused", async () => {
    renderApp({ api: overview({ [DATA("daily")]: () => reply("dashboard.days_one_day") }) });
    const daily = await screen.findByRole("region", { name: "Daily" });
    await waitFor(() => expect(within(daily).getByRole("button", { name: "Date range" })).toHaveTextContent(describeRange("date_range", { start: "2026-01-31", end: "2026-01-31" })));
    expect(within(daily).queryByRole("alert")).not.toBeInTheDocument();
  });

  it("a window the server refuses is shown with the server's own words, once, with the one way out", async () => {
    renderApp({ api: overview({ [DATA("deploys")]: () => reply("dashboard.window_refused") }) });
    const deploys = await screen.findByRole("region", { name: "Deploys" });
    const reasons = (fixture("dashboard.window_refused").body as { error: { fields: Record<string, string[]> } }).error.fields;
    // Both ends carry the same sentence on the real server: it is said once, not twice in a row.
    expect(reasons["start"]).toEqual(reasons["end"]);
    const alert = await within(deploys).findByRole("alert");
    expect(alert).toHaveTextContent(reasons["start"]![0]!);
    expect(alert.textContent!.split(reasons["start"]![0]!).length - 1).toBe(1);
    expect(within(deploys).getByRole("button", { name: "Reset the range" })).toBeInTheDocument();
    expect(within(deploys).queryByRole("button", { name: "Try again" })).not.toBeInTheDocument();
  });

  it("a day the server refuses shows its reason on the tile that has data", async () => {
    let refuse = false;
    const api = overview({ [DATA("daily")]: () => (refuse ? reply("dashboard.days_refused") : reply("dashboard.days")) });
    renderApp({ api });
    const daily = await screen.findByRole("region", { name: "Daily" });
    await waitFor(() => expect(within(daily).getByRole("button", { name: "Date range" })).toHaveTextContent("Jan"));

    refuse = true;
    await userEvent.click(within(daily).getByRole("button", { name: "Date range" }));
    await userEvent.click(within(await screen.findByRole("dialog")).getByRole("button", { name: "Last 7 days" }));
    await userEvent.click(within(screen.getByRole("dialog")).getByRole("button", { name: "Apply" }));

    const reason = (fixture("dashboard.days_refused").body as { error: { fields: { start: string[] } } }).error.fields.start[0]!;
    expect(await within(daily).findByRole("alert")).toHaveTextContent(reason);
    // The tile keeps what it had, and the control still names the window that data belongs to.
    expect(within(daily).getByRole("button", { name: "Date range" })).toHaveTextContent(describeRange("date_range", { start: "2026-01-01", end: "2026-01-31" }));
  });

  describe("arranging", () => {
    it("a move is saved under the real contract, and the server's `{ ok: true }` is all that comes back", async () => {
      const sent: unknown[] = [];
      const api = overview({
        [LAYOUT]: () => reply("dashboard.layout_saved"),
      });
      const original = api.handlers[LAYOUT]!;
      api.handlers[LAYOUT] = async (request) => {
        sent.push(await request.clone().json());
        return original(request);
      };
      renderApp({ api });
      await screen.findByRole("region", { name: "Orders" });
      await userEvent.click(screen.getByRole("button", { name: "Options for Orders" }));
      await userEvent.click(await screen.findByRole("menuitem", { name: "Move earlier" }));

      await waitFor(() => expect(sent).toHaveLength(1));
      // The whole order, each tile with the size in force: exactly what the server's validator accepts.
      expect(sent[0]).toEqual([
        { key: "orders", span: { cols: 6, rows: 2 } },
        { key: "deploys", span: { cols: 12, rows: 1 } },
        { key: "daily", span: { cols: 8, rows: 1 } },
      ]);
      expect(screen.queryByText(/Not moved/)).not.toBeInTheDocument();
    });

    it("a tile moves within its own section: Position and the first and last are the section's, and the announcement names it", async () => {
      renderApp({ api: overview() });
      await screen.findByRole("region", { name: "Orders" });
      // The arranged catalog is deploys, orders (Key figures), then daily (Trends, alone in its section).
      await userEvent.click(screen.getByRole("button", { name: "Options for Orders" }));
      expect(await screen.findByText("Position 2 of 2")).toBeInTheDocument();
      expect(screen.getByRole("menuitem", { name: "Move later" })).toHaveAttribute("aria-disabled", "true");
      expect(screen.getByRole("menuitem", { name: "Move earlier" })).not.toHaveAttribute("aria-disabled", "true");
      await userEvent.keyboard("{Escape}");

      // Daily is the only tile of Trends: nothing to move to, though Orders sits right before it in the list.
      await userEvent.click(screen.getByRole("button", { name: "Options for Daily" }));
      expect(await screen.findByText("Position 1 of 1")).toBeInTheDocument();
      expect(screen.getByRole("menuitem", { name: "Move earlier" })).toHaveAttribute("aria-disabled", "true");
      expect(screen.getByRole("menuitem", { name: "Move later" })).toHaveAttribute("aria-disabled", "true");
      await userEvent.keyboard("{Escape}");

      await userEvent.click(screen.getByRole("button", { name: "Options for Orders" }));
      await userEvent.click(await screen.findByRole("menuitem", { name: "Move earlier" }));
      expect(await screen.findByText("Orders moved earlier. Position 1 of 2 in Key figures.")).toBeInTheDocument();
    });

    it("shows the server's sentence when a layout that leaves a section is refused, on the tile that moved", async () => {
      const api = overview({ [LAYOUT]: () => reply("dashboard.layout_section_refused") });
      renderApp({ api });
      await screen.findByRole("region", { name: "Orders" });
      await userEvent.click(screen.getByRole("button", { name: "Options for Orders" }));
      await userEvent.click(await screen.findByRole("menuitem", { name: "Move earlier" }));
      const fields = (fixture("dashboard.layout_section_refused").body as { error: { fields: Record<string, string[]> } }).error.fields;
      // `layout[1]` is the second tile of the order that was sent: deploys, which went second when orders moved first.
      expect(await screen.findByText(fields["layout[1]"]![0]!, { exact: false })).toBeInTheDocument();
    });

    it("a refused layout shows the server's reason for the moved tile as it is, and the catalog is read again", async () => {
      let reads = 0;
      const api = overview({
        [CATALOG]: () => {
          reads += 1;
          return reply("dashboard.catalog_arranged");
        },
        [LAYOUT]: () => reply("dashboard.layout_refused"),
      });
      renderApp({ api });
      await screen.findByRole("region", { name: "Orders" });

      await userEvent.click(screen.getByRole("button", { name: "Options for Orders" }));
      await userEvent.click(await screen.findByRole("menuitem", { name: "Move earlier" }));

      const fields = (fixture("dashboard.layout_refused").body as { error: { fields: Record<string, string[]> } }).error.fields;
      // Orders went first, so `layout[0]` is Orders itself: its reason has no title in front of it.
      const alert = await within(screen.getByRole("region", { name: "Orders" })).findByRole("alert");
      expect(alert).toHaveTextContent(`Not moved. ${fields["layout[0]"]![0]}`);
      await waitFor(() => expect(reads).toBe(2));
    });
  });
});

describe("a failure the server really words", () => {
  it("a 403 on a save is shown as the server said it, not as a missing answer", async () => {
    const api = signedInServer({
      [CATALOG]: () => reply("dashboard.catalog"),
      [LAYOUT]: () => reply("error.forbidden"),
      ...Object.fromEntries(["daily", "orders", "deploys"].map((key) => [DATA(key), () => json(200, body<WidgetData>("dashboard.data"))])),
    });
    renderApp({ api });
    const first = body<WidgetCatalogEntry[]>("dashboard.catalog");
    await screen.findByRole("region", { name: first[1]!.title });
    await userEvent.click(screen.getByRole("button", { name: `Options for ${first[1]!.title}` }));
    await userEvent.click(await screen.findByRole("menuitem", { name: "Move earlier" }));
    const message = (fixture("error.forbidden").body as { error: { message: string } }).error.message;
    expect(await within(screen.getByRole("region", { name: first[1]!.title })).findByRole("alert")).toHaveTextContent(`Not moved. ${message}`);
  });
});


describe("the model screens on the server's real schema, list and record", () => {
  const rows = body<{ rows: Array<{ id: number; title: string }> }>("list.page_1").rows;

  function models() {
    return signedInServer({
      "GET /staff/api/bootstrap": () => reply("bootstrap.signed_in"),
      "GET /staff/api/nav": () => reply("nav"),
      "GET /staff/api/models/cpost/schema": () => reply("schema.cpost"),
      "GET /staff/api/models/cpost": () => reply("list.page_1"),
      "GET /staff/api/models/cpost/1": () => reply("record.detail"),
      "GET /staff/api/models/cpost/1/history": () => reply("history"),
      "GET /staff/api/models/cpost/author/options": () => reply("options"),
      "GET /staff/api/models/cpost/tags/options": () => reply("options"),
      "GET /staff/api/models/cpost/tags/options/resolve": () => reply("options.resolve"),
      "GET /staff/api/models/cpost/author/options/resolve": () => reply("options.resolve"),
    });
  }

  it("lists the rows the server sent, under the columns it described, with its filters", async () => {
    renderApp({ api: models(), entries: ["/staff/app/models/cpost"] });
    for (const row of rows) expect(await screen.findByText(row.title)).toBeInTheDocument();
    const columns = body<{ columns: Array<{ label: string }> }>("list.page_1").columns;
    for (const column of columns) expect(screen.getAllByText(column.label).length).toBeGreaterThan(0);
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
  });

  it("opens a record from the server's real document: its values, related rows, child rows and history", async () => {
    renderApp({ api: models(), entries: ["/staff/app/models/cpost?record=1"] });
    const sheet = await screen.findByRole("dialog");
    const record = body<{ record: { title: string; body: string; author: { label: string } }; reverse: Array<{ label: string; count: number; table: string; field: string }>; inlines: Array<{ label: string; model: string; fk_field: string; rows: Array<{ text: string }> }> }>("record.detail");

    // Each is read back from the fixture, so the test cannot drift from what the server sends.
    expect(await within(sheet).findByText(record.record.body)).toBeInTheDocument();
    expect(within(sheet).getAllByText(record.record.title).length).toBeGreaterThan(0);
    expect(within(sheet).getByText(record.record.author.label)).toBeInTheDocument();
    for (const row of record.inlines[0]!.rows) expect(within(sheet).getByText(row.text)).toBeInTheDocument();
    // A reverse relation that is also an inline is drawn as that inline's table, under the inline's own label: the
    // reverse list does not carry it a second time. (The fixture's one reverse relation is such an inline.)
    const reverse = record.reverse[0]!;
    const inline = record.inlines.find((spec) => spec.model === reverse.table && spec.fk_field === reverse.field)!;
    expect(within(sheet).getByRole("table", { name: inline.label })).toBeInTheDocument();
    const trail = body<{ entries: Array<{ summary: string }> }>("history").entries;
    for (const entry of trail) expect(await within(sheet).findByText(entry.summary)).toBeInTheDocument();
    expect(within(sheet).queryByRole("alert")).not.toBeInTheDocument();
  });
});

describe("a link in a file or image field, on the server's real answers", () => {
  type Column = Record<string, { kind?: string; url?: string; host?: string; value?: string }>;
  const avatar = (name: string) => body<{ record: Column }>(name).record["avatar"]!;
  const badge = (name: string) => body<{ record: Column }>(name).record["badge"]!;

  function profiles(doc: string, id: number, over: Record<string, () => Response> = {}) {
    return signedInServer({
      "GET /staff/api/models/cprofile/schema": () => reply("schema.file_field"),
      [`GET /staff/api/models/cprofile/${id}`]: () => reply(doc),
      [`GET /staff/api/models/cprofile/${id}/history`]: () => reply("history"),
      ...over,
    });
  }

  it("a link the server sent is the preview's row: the site, 'Link to another site' and Open, which opens it in a new tab and tells the other site nothing", async () => {
    renderApp({ api: profiles("record.file_link", 2), entries: ["/staff/app/models/cprofile?record=2"] });
    const sheet = await screen.findByRole("dialog");
    const url = avatar("record.file_link").url!;
    await within(sheet).findByRole("heading", { name: "Grace" });
    // Both columns are links, each its own row: the avatar's link and the badge's link, each opened by its own Open.
    const opens = within(sheet).getAllByRole("link", { name: /Open/ }).filter((anchor) => anchor.getAttribute("href") === url || anchor.getAttribute("href") === badge("record.file_link").url);
    expect(opens).toHaveLength(2);
    for (const anchor of opens) {
      expect(anchor).toHaveAttribute("target", "_blank");
      expect(anchor.getAttribute("rel")).toContain("noopener");
    }
    expect(within(sheet).getAllByText("Link to another site")).toHaveLength(2);
    // The admin loads nothing from other sites: no picture, in an image column.
    expect(sheet.querySelector("img")).toBeNull();
    expect(within(sheet).queryByRole("alert")).not.toBeInTheDocument();
  });

  it("a value that is neither a file nor a link is shown as the server stored it, never a link, and the record still opens", async () => {
    renderApp({ api: profiles("record.file_invalid", 3), entries: ["/staff/app/models/cprofile?record=3&mode=edit"] });
    const sheet = await screen.findByRole("dialog");
    expect(await within(sheet).findAllByText("Not a valid file or link.")).toHaveLength(2);
    for (const value of [avatar("record.file_invalid").value!, badge("record.file_invalid").value!]) {
      expect(sheet.querySelector(`[title='${value}']`)!.textContent).toBe(value);
    }
    expect(within(sheet).queryByRole("link", { name: /img\.example\.com|static/ })).not.toBeInTheDocument();
    expect(sheet.querySelector("img")).toBeNull();
  });

  it("a link the server refuses is shown in its own sentence under the row, and the link stays", async () => {
    const refused = body<{ error: { fields: { avatar: string[] } } }>("record.link_refused").error.fields.avatar[0]!;
    const api = profiles("record.file_link", 2, { "PATCH /staff/api/models/cprofile/2": () => reply("record.link_refused") });
    renderApp({ api, entries: ["/staff/app/models/cprofile?record=2&mode=edit"] });
    const sheet = await screen.findByRole("dialog");
    await within(sheet).findByDisplayValue("Grace");
    const row = within(sheet).getByRole("group", { name: /^Avatar/ });
    await userEvent.click(within(row).getByRole("button", { name: "Replace" }));
    await userEvent.click(await screen.findByRole("menuitem", { name: "Paste a link" }));
    const box = within(row).getByLabelText("Link to the file");
    await userEvent.clear(box);
    await userEvent.type(box, "https://img.example.com/other.png{Enter}");
    await userEvent.click(within(sheet).getByRole("button", { name: "Save" }));

    expect(await within(sheet).findByText(refused)).toBeInTheDocument();
    expect(within(sheet).getByRole("group", { name: /^Avatar/ })).toHaveClass("border-destructive");
    expect(within(sheet).getByRole("button", { name: "Change link" })).toBeInTheDocument();
  });

  it("an inline row's file column is that field's list cell: a link is the site, a stored file its picture, a value that is neither muted text", async () => {
    const doc = body<{ inlines: Array<Record<string, unknown> & { rows: Array<{ caption: string; file: { kind?: string; url?: string; host?: string; value?: string; filename?: string } }> }> }>("record.inline_files");
    const spec = { ...doc.inlines[0]! } as Record<string, unknown>;
    delete spec["rows"];
    const schema = { ...body<Record<string, unknown>>("schema.file_field"), table: "cfolder", label: "Docs", label_singular: "Doc", fields: [], inlines: [spec] };
    const api = signedInServer({
      "GET /staff/api/models/cfolder/schema": () => json(200, schema),
      "GET /staff/api/models/cfolder/1": () => reply("record.inline_files"),
      "GET /staff/api/models/cfolder/1/history": () => reply("history"),
    });
    renderApp({ api, entries: ["/staff/app/models/cfolder?record=1"] });
    const sheet = await screen.findByRole("dialog");
    const table = await within(sheet).findByRole("table", { name: "CFolder files" });
    const [linked, kept, legacy] = doc.inlines[0]!.rows;

    const anchor = within(table).getByRole("link", { name: linked!.file.host! });
    expect(anchor).toHaveAttribute("href", linked!.file.url);
    expect(anchor).toHaveAttribute("target", "_blank");
    expect(anchor.getAttribute("rel")).toContain("noopener");
    expect(anchor.querySelector("svg.lucide-external-link")).not.toBeNull();

    // A stored image is its 24px thumbnail in the list cell, not the preview's 56px card.
    expect(within(table).getByRole("img", { name: kept!.file.filename! }).closest("a")).toHaveClass("size-6");
    const text = within(table).getByText(legacy!.file.value!);
    expect(text).toHaveClass("text-muted-foreground", "truncate");
    expect(within(table).queryByRole("link", { name: legacy!.file.value! })).not.toBeInTheDocument();
    expect(within(table).queryByRole("button", { name: /Download|Open|Paste/ })).not.toBeInTheDocument();
  });

  it("a model the server says is audited offers 'Open in audit log' on a record's history, from the schema alone", async () => {
    const audited = body<{ table: string; audited: boolean }>("schema.audited_model");
    expect(audited.audited).toBe(true);
    const record = body<Record<string, unknown>>("record.detail");
    const api = signedInServer({
      "GET /staff/api/bootstrap": () => json(200, { ...body<Record<string, unknown>>("bootstrap.signed_in"), capabilities: { audit_log: true, system: false } }),
      "GET /staff/api/models/ctnote/schema": () => reply("schema.audited_model"),
      "GET /staff/api/models/ctnote/1": () => json(200, { ...record, table: audited.table }),
      "GET /staff/api/models/ctnote/1/history": () => reply("history"),
    });
    renderApp({ api, entries: ["/staff/app/models/ctnote?record=1"] });
    const sheet = await screen.findByRole("dialog");
    expect(await within(sheet).findByRole("link", { name: "Open in audit log" })).toHaveAttribute("href", `/staff/app/system/audit?model=${audited.table}&row=1`);
  });
});

describe("the audit log on the server's real events", () => {
  const rows = body<{ rows: Array<{ id: number }> }>("audit.list").rows;
  const entries: Record<string, string> = {
    "1": "audit.detail_created",
    "2": "audit.detail",
    "3": "audit.detail_unattributed",
    "4": "audit.detail_after_unavailable",
    "5": "audit.detail_withheld",
    "6": "audit.detail_erased",
  };

  function audit(list = "audit.list") {
    const api = signedInServer({
      "GET /staff/api/bootstrap": () => json(200, superuserBootstrap()),
      "GET /staff/api/audit": () => reply(list),
      ...Object.fromEntries(Object.entries(entries).map(([id, name]) => [`GET /staff/api/audit/${id}`, () => reply(name)])),
    });
    return api;
  }

  it("the fixtures' ids are the ones this file serves", () => {
    for (const [id, name] of Object.entries(entries)) expect(String((fixture(name).body as { id: number }).id), name).toBe(id);
    expect(rows.map((row) => String(row.id)).sort()).toEqual(Object.keys(entries));
  });

  it("an event whose new values were not recorded shows the note once, the unknown as 'Not recorded' and a secret as withheld", async () => {
    renderApp({ api: audit(), entries: ["/staff/app/system/audit?entry=4"] });
    expect(await screen.findByText("The new values were not recorded for this change.")).toBeInTheDocument();
    const detail = fixture("audit.detail_after_unavailable").body as { changes: Array<Record<string, unknown>> };
    const shown = detail.changes.filter((change) => !("redacted" in change));
    const table = screen.getByRole("table", { name: "" });
    for (const change of shown) {
      const row = within(table).getByText(String(change["label"])).closest("tr")!;
      expect(within(row).getByText("Not recorded")).toBeInTheDocument();
    }
    for (const change of detail.changes.filter((c) => "redacted" in c)) {
      expect(within(within(table).getByText(String(change["label"])).closest("tr")!).getByText("Hidden. This field's values are never recorded.")).toBeInTheDocument();
    }
  });

  it("an event nobody signed in for reads 'No user'", async () => {
    renderApp({ api: audit(), entries: ["/staff/app/system/audit?entry=3"] });
    expect(await screen.findByText("By")).toBeInTheDocument();
    expect(screen.getByText("By").nextElementSibling).toHaveTextContent("No user");
  });

  it("'Through' reads the source in words (AU11): the server's `source_label`, never the stored tag, and 'Not recorded' beside a null source", async () => {
    const through = async (entry: number) => {
      const view = renderApp({ api: audit(), entries: [`/staff/app/system/audit?entry=${entry}`] });
      const dd = (await screen.findByText("Through")).nextElementSibling!;
      return { dd, view };
    };
    const admin = fixture("audit.detail").body as { source: string; source_label: string };
    // The fixture is only worth reading if the tag and the words differ.
    expect(admin.source_label).not.toBe(admin.source);
    const first = await through(2);
    expect(first.dd).toHaveTextContent(admin.source_label);
    expect(first.dd.textContent).not.toContain(admin.source);
    first.view.unmount();

    const unattributed = fixture("audit.detail_unattributed").body as { source: string | null; source_label: string | null };
    expect(unattributed.source_label).toBeNull();
    const second = await through(3);
    expect(second.dd).toHaveTextContent("Not recorded");
  });

  it("the changes of an event come in the order the model declares its columns, not alphabetically (AU9): in the sheet and in the list's Changes cell", async () => {
    const detail = fixture("audit.detail_after_unavailable").body as { changes: Array<{ label: string }>; field_labels: string[] };
    const labels = detail.changes.map((change) => change.label);
    // The fixture is only worth reading if the model's order is not the alphabetical one.
    expect(labels).not.toEqual([...labels].sort());
    expect(detail.field_labels).toEqual(labels);

    renderApp({ api: audit(), entries: ["/staff/app/system/audit?entry=4"] });
    const sheet = await screen.findByRole("dialog");
    const table = await within(sheet).findByRole("table", { name: "" });
    const rowsInOrder = labels.map((label) => within(table).getByText(label).closest("tr")!);
    for (let i = 1; i < rowsInOrder.length; i++) {
      expect(rowsInOrder[i - 1]!.compareDocumentPosition(rowsInOrder[i]!) & Node.DOCUMENT_POSITION_FOLLOWING, `"${labels[i]}" follows "${labels[i - 1]}"`).toBeTruthy();
    }
    // The list names the same fields in the same order: in the cell and in its title.
    expect(screen.getAllByText(labels.join(", ")).length).toBeGreaterThan(0);
    expect(screen.getAllByTitle(labels.join(", ")).length).toBeGreaterThan(0);
  });

  it("an erased event says so and shows no note", async () => {
    renderApp({ api: audit(), entries: ["/staff/app/system/audit?entry=6"] });
    expect(await screen.findByText("The values of this entry were erased for privacy.")).toBeInTheDocument();
    expect(screen.queryByText("The new values were not recorded for this change.")).not.toBeInTheDocument();
  });

  it("an ordinary update shows its before and after values", async () => {
    renderApp({ api: audit(), entries: ["/staff/app/system/audit?entry=2"] });
    const change = (fixture("audit.detail").body as { changes: Array<{ field: string; label: string; before: string; after: string }> }).changes[0]!;
    // The list's Changes cell names the field too; the sheet's change table is the one under test.
    const row = (await within(await screen.findByRole("dialog")).findByText(change.label)).closest("tr")!;
    expect(within(row).getByText(change.before)).toBeInTheDocument();
    expect(within(row).getByText(change.after)).toBeInTheDocument();
  });

  it("lists the events the server sent", async () => {
    renderApp({ api: audit(), entries: ["/staff/app/system/audit"] });
    await screen.findAllByRole("row");
    await waitFor(() => expect(screen.getAllByRole("row").length).toBeGreaterThan(rows.length));
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
  });

  it("a request the server refuses on several parameters at once is shown as refused with every reason, not as an empty list", async () => {
    renderApp({ api: audit("audit.refused"), entries: ["/staff/app/system/audit?actor=1&no_actor=true"] });
    const fields = (fixture("audit.refused").body as { error: { fields: Record<string, string[]> } }).error.fields;
    // `start` is a range the URL does not carry here, so `actor` and `no_actor` are what the page can name.
    expect((await screen.findAllByRole("alert")).length).toBeGreaterThan(0);
    for (const name of ["actor", "no_actor"]) expect(screen.getByText(fields[name]![0]!, { exact: false })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Clear filters" })).toBeInTheDocument();
    // Nothing is shown in place of what the server refused.
    expect(screen.queryByRole("table", { name: "" })).not.toBeInTheDocument();
  });
});

describe("the System screens on the server's real answers", () => {
  function system(over: Record<string, () => Response> = {}) {
    return signedInServer({
      "GET /staff/api/bootstrap": () => json(200, superuserBootstrap()),
      "GET /staff/api/system/plugins": () => reply("system.plugins"),
      "GET /staff/api/system/databases": () => reply("system.databases"),
      "GET /staff/api/system/migrations": () => reply("system.migrations"),
      "GET /staff/api/schema/graph": () => reply("schema.graph"),
      "GET /staff/api/schema/views": () => reply("schema.views"),
      ...over,
    });
  }

  it("Plugins lists each plugin the server reports, in its load order, named by the title the server sends", async () => {
    renderApp({ api: system(), entries: ["/staff/app/system/plugins"] });
    const plugins = body<{ plugins: Array<{ name: string; title: string }> }>("system.plugins").plugins;
    // A row is named by `title` (the registry's own spelling), read from the fixture so a regenerated one moves the test with it.
    for (const { title } of plugins) expect(await screen.findByRole("row", { name: title })).toBeInTheDocument();
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
  });

  it("a table with no screen says its own sentence: the server's `target_note`, each beside its own name, and no model carries one", async () => {
    const plugins = body<{ plugins: Array<{ name: string; title: string; models: Array<{ table: string; label: string; target?: string; target_note?: string }> }> }>("system.plugins").plugins;
    const withNone = plugins.find((plugin) => plugin.models.filter((model) => model.target === "none").length >= 2)!;
    const none = withNone.models.filter((model) => model.target === "none");
    // The fixture is only worth reading if two tables with no screen say different things.
    expect(new Set(none.map((model) => model.target_note)).size).toBe(none.length);
    renderApp({ api: system(), entries: [`/staff/app/system/plugins?plugin=${withNone.name}`] });
    const models = (await screen.findByRole("heading", { name: /^Models/ })).closest("section")!;
    for (const model of none) {
      const item = within(models).getByText(model.label).closest("li")!;
      expect(within(item).queryByRole("link")).not.toBeInTheDocument();
      expect(within(item).getByText(model.target_note!)).toBeInTheDocument();
      for (const other of none.filter((o) => o !== model)) expect(within(item).queryByText(other.target_note!)).not.toBeInTheDocument();
    }
  });

  it("Databases shows the database the server reports, its version as the server wrote it, and its pool", async () => {
    renderApp({ api: system(), entries: ["/staff/app/system/databases"] });
    const database = body<{ databases: Array<{ alias: string; version: string; backend: string }> }>("system.databases").databases[0]!;
    expect((await screen.findAllByText(database.alias, { exact: false })).length).toBeGreaterThan(0);
    expect(screen.getAllByText(database.version, { exact: false }).length).toBeGreaterThan(0);
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
  });

  it("Schema draws the nodes and relations the server reports", async () => {
    renderApp({ api: system(), entries: ["/staff/app/system/schema"] });
    const graph = body<{ nodes: Array<{ table: string; label: string }>; edges: Array<{ from: string; to: string }> }>("schema.graph");
    // The screen opens on the model with the most relations (the first one on a tie), counted here from the fixture
    // and not through the screen's own helper, so a screen that opened on the first node by name would fail this.
    const relationsOf = (table: string) => graph.edges.filter((edge) => edge.from === table || edge.to === table);
    const centre = graph.nodes.reduce((best, node) => (relationsOf(node.table).length > relationsOf(best.table).length ? node : best));
    expect(await screen.findByRole("heading", { level: 2, name: centre.label })).toBeInTheDocument();
    const labelOf = new Map(graph.nodes.map((node) => [node.table, node.label]));
    for (const edge of relationsOf(centre.table)) {
      const other = labelOf.get(edge.from === centre.table ? edge.to : edge.from)!;
      expect(screen.getAllByText(other, { exact: false }).length).toBeGreaterThan(0);
    }
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
  });

  it("Database views lists the view the server reports with its definition", async () => {
    renderApp({ api: system(), entries: ["/staff/app/system/views"] });
    const view = body<{ views: Array<{ label: string }> }>("schema.views").views[0]!;
    expect((await screen.findAllByText(view.label, { exact: false })).length).toBeGreaterThan(0);
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
  });

  it("a viewer who may not open them gets the server's refusal drawn as one", async () => {
    renderApp({ api: system({ "GET /staff/api/system/plugins": () => reply("system.forbidden") }), entries: ["/staff/app/system/plugins"] });
    expect(await screen.findByText("You don't have access to this")).toBeInTheDocument();
  });
});

describe("the search dialog on the server's real search answers", () => {
  const SEARCH = "GET /staff/api/search";
  const searched = body<{ results: Array<{ table: string; id: string; label: string; model_label: string }> }>("search.results").results;

  const open = async () => {
    await screen.findByRole("heading", { name: "Dashboard" });
    await userEvent.keyboard("{Control>}k{/Control}");
    return screen.findByRole("dialog");
  };

  it("shows the record the server found, named by its model, and opens it in its model's sheet", async () => {
    const api = signedInServer({ [SEARCH]: () => reply("search.results"), [CATALOG]: () => json(200, []) });
    const { router } = renderApp({ api, entries: ["/staff/app/"] });
    const dialog = await open();
    await userEvent.type(within(dialog).getByPlaceholderText(/search records/i), "launch");

    const [record] = searched;
    const row = await within(dialog).findByRole("option", { name: new RegExp(record!.label) });
    expect(row).toHaveTextContent(record!.model_label);
    expect(api.requests.filter((r) => new URL(r.url).pathname === "/staff/api/search").map((r) => new URL(r.url).searchParams.get("q"))).toEqual(["launch"]);

    await userEvent.click(row);
    // The id is a string on the wire, whatever the key's type: it goes into the address as it is.
    await waitFor(() => expect(router.state.location.pathname).toBe(`/staff/app/models/${record!.table}`));
    expect(new URLSearchParams(router.state.location.search).get("record")).toBe(record!.id);
  });

  it("an answer with no records is 'nothing found' and not an error", async () => {
    const api = signedInServer({ [SEARCH]: () => reply("search.too_short"), [CATALOG]: () => json(200, []) });
    renderApp({ api, entries: ["/staff/app/"] });
    const dialog = await open();
    await userEvent.type(within(dialog).getByPlaceholderText(/search records/i), "zq");

    expect(await within(dialog).findByText(/No model, page or record matches/)).toBeInTheDocument();
    expect(within(dialog).queryByText("Records could not be searched.")).not.toBeInTheDocument();
    expect(within(dialog).queryByText("Records")).not.toBeInTheDocument();
  });
});

describe("a custom view on the server's real answers", () => {
  const VIEW = "GET /staff/api/views/reports/sales";
  const sales = body<{ title: string; subtitle: string; sections: Array<{ title: string; subtitle: string | null; widgets: Array<{ key: string; title: string }> }> }>("views.sales");
  const card = (key: string, title: string) => json(200, { key, kind: "card", title, payload: { kind: "card", value: title.toUpperCase() }, exportable: false, filters: [] });
  const data = Object.fromEntries(sales.sections.flatMap((section) => section.widgets).map((widget) => [DATA(widget.key), () => card(widget.key, widget.title)]));

  it("draws the page's title and subtitle, each section under its own heading, and every tile from the dashboard's data endpoint", async () => {
    const api = signedInServer({ [VIEW]: () => reply("views.sales"), ...data });
    renderApp({ api, entries: ["/staff/app/views/reports/sales"] });

    expect(await screen.findByRole("heading", { level: 1, name: sales.title })).toBeInTheDocument();
    expect(screen.getByText(sales.subtitle)).toBeInTheDocument();
    for (const section of sales.sections) {
      const heading = screen.getByRole("heading", { level: 2, name: section.title });
      // The subtitle follows the title on the same line.
      if (section.subtitle) expect(within(heading.parentElement!).getByText(section.subtitle)).toBeInTheDocument();
      const region = screen.getByRole("region", { name: section.title });
      for (const widget of section.widgets) expect(await within(region).findByRole("region", { name: widget.title })).toBeInTheDocument();
    }
    // A view is not rearranged: a drag on one used to overwrite the dashboard's saved layout.
    expect(screen.queryByRole("button", { name: /^Options for/ })).not.toBeInTheDocument();
  });

  it("reads Dashboard, then the group, then the view in the trail, the group being a label and not a link", async () => {
    renderApp({ api: signedInServer({ [VIEW]: () => reply("views.sales"), ...data }), entries: ["/staff/app/views/reports/sales"] });
    await screen.findByRole("heading", { level: 1, name: sales.title });
    const trail = screen.getByRole("navigation", { name: "breadcrumb" });
    expect(within(trail).getByRole("link", { name: "Dashboard" })).toBeInTheDocument();
    expect(within(trail).getByText("Reports")).not.toHaveAttribute("href");
    expect(within(trail).queryByRole("link", { name: "Reports" })).not.toBeInTheDocument();
    expect(within(trail).getByText("Sales report")).toHaveAttribute("aria-current", "page");
  });

  it("says a page the viewer may not open is not open to them, in the server's words", async () => {
    renderApp({ api: signedInServer({ "GET /staff/api/views/ops/locked": () => reply("views.forbidden") }), entries: ["/staff/app/views/ops/locked"] });
    expect(await screen.findByText("You don't have access to this")).toBeInTheDocument();
    expect(screen.getByText(body<{ error: { message: string } }>("views.forbidden").error.message)).toBeInTheDocument();
  });

  it("says a page that does not exist is not found, in the admin's own words and not the server's", async () => {
    renderApp({ api: signedInServer({ "GET /staff/api/views/no/such/view": () => reply("views.not_found") }), entries: ["/staff/app/views/no/such/view"] });
    expect(await screen.findByRole("heading", { level: 1, name: "Not found" })).toBeInTheDocument();
    expect(screen.getByText("There is nothing at this address.")).toBeInTheDocument();
    // The fixture's sentence names the view in backticks ("There is no view `no/such/view`."): the screen does not carry it.
    expect(screen.queryByText(body<{ error: { message: string } }>("views.not_found").error.message)).not.toBeInTheDocument();
  });

  it("with one section there is no heading, and two sections with the same title stay two", async () => {
    const entry = (key: string) => ({ key, title: key, kind: "card", default_span: { cols: 3, rows: 1 }, span: { cols: 3, rows: 1 }, filters: [] });
    const one = { ...sales, sections: [{ index: 0, title: "Only", subtitle: null, widgets: [entry("alpha")] }] };
    const first = renderApp({ api: signedInServer({ [VIEW]: () => json(200, one), [DATA("alpha")]: () => card("alpha", "Alpha") }), entries: ["/staff/app/views/reports/sales"] });
    await screen.findByRole("region", { name: "alpha" });
    // (Inside the page: the closed search dialog keeps a visually hidden heading of its own.)
    expect(within(screen.getByRole("main")).queryByRole("heading", { level: 2 })).not.toBeInTheDocument();
    first.unmount();

    const twins = { ...sales, sections: [{ index: 0, title: "Stats", subtitle: null, widgets: [entry("alpha")] }, { index: 2, title: "Stats", subtitle: null, widgets: [entry("beta")] }] };
    renderApp({ api: signedInServer({ [VIEW]: () => json(200, twins), [DATA("alpha")]: () => card("alpha", "Alpha"), [DATA("beta")]: () => card("beta", "Beta") }), entries: ["/staff/app/views/reports/sales"] });
    // Grouped by the declared position, not by equal titles: two sections that share a name never merge into one heading.
    expect(await within(await screen.findByRole("main")).findAllByRole("heading", { level: 2, name: "Stats" })).toHaveLength(2);
  });
});

describe("a password on the server's real answers", () => {
  // `cpassword` is the fixtures' model with a write-only password entry (`schema.password_field`); `record.password_*` are what a write to it answers.
  const edit = ["/staff/app/models/cpassword?record=1&mode=edit"];
  const create = ["/staff/app/models/cpassword?mode=create"];
  const { password: outcome, ...stored } = body<RecordDoc & { password?: PasswordOutcome }>("record.password_updated");
  const refusal = (name: string) => (body<{ error: { fields: Record<string, string[]> } }>(name).error.fields);

  /** The model as the server describes it; a read has no `password` outcome (that is on a write's answer only), so the stored doc is the update's answer without it. */
  function passwordModel(writes: Record<string, () => Response>) {
    const listing = body<Record<string, unknown>>("list.page_1");
    return signedInServer({
      "GET /staff/api/models/cpassword/schema": () => reply("schema.password_field"),
      "GET /staff/api/models/cpassword": () => json(200, { ...listing, rows: [], row_actions: {}, facets: [], searchable: false, page: { page: 1, page_size: 10, total: 0, total_pages: 1 } }),
      "GET /staff/api/models/cpassword/1": () => json(200, stored),
      "GET /staff/api/models/cpassword/1/history": () => json(200, { ...body<Record<string, unknown>>("history"), entries: [] }),
      ...writes,
    });
  }
  const sent = async (api: ReturnType<typeof passwordModel>, method: string) => api.requests.filter((request) => request.method === method).map((request) => request.json());

  async function changePassword(typed: string) {
    await userEvent.click(await screen.findByRole("button", { name: "Change password" }));
    await userEvent.type(await screen.findByLabelText(/^Password/), typed);
    await userEvent.click(screen.getByRole("button", { name: "Save" }));
  }

  it("a changed password is sent alone and the notice claims only what the server says it did", async () => {
    expect(outcome, "the fixture is a model that is not the user model: it answers `changed` and no counts").toEqual({ changed: true });
    const api = passwordModel({ "PATCH /staff/api/models/cpassword/1": () => reply("record.password_updated") });
    renderApp({ api, entries: edit });
    await changePassword("correct horse battery");

    expect(await screen.findByText("Password changed.")).toBeInTheDocument();
    expect(screen.queryByText(/sessions?|tokens?/i)).not.toBeInTheDocument();
    expect(await Promise.all(await sent(api, "PATCH"))).toEqual([{ password: "correct horse battery" }]);
  });

  it("a password the policy refuses is explained, in the server's words, under the input, which stays open with what was typed", async () => {
    const api = passwordModel({ "PATCH /staff/api/models/cpassword/1": () => reply("record.password_weak") });
    renderApp({ api, entries: edit });
    await userEvent.click(await screen.findByRole("button", { name: "Change password" }));
    const input = await screen.findByLabelText(/^Password/);
    await userEvent.type(input, "short");
    await userEvent.click(screen.getByRole("button", { name: "Save" }));

    const [sentence] = refusal("record.password_weak")["password"]!;
    const alert = await screen.findByText(sentence!);
    expect(alert).toHaveAttribute("role", "alert");
    expect(input).toHaveAttribute("aria-invalid", "true");
    expect(input).toHaveValue("short");
    expect(screen.queryByText(/Password changed/)).not.toBeInTheDocument();
  });

  it("a refusal keyed on a field this form has no input for is still shown, not swallowed", async () => {
    // The server's check of a confirmation (`password_confirm`) answers under that key; this form has one password input and no such field,
    // so the sentence has nowhere to sit under an input and is shown as an alert that names the key it is about.
    const api = passwordModel({ "PATCH /staff/api/models/cpassword/1": () => reply("record.password_mismatch") });
    renderApp({ api, entries: edit });
    await changePassword("correct horse battery");

    const [sentence] = refusal("record.password_mismatch")["password_confirm"]!;
    expect(await screen.findByRole("alert")).toHaveTextContent(`password_confirm: ${sentence}`);
    expect(screen.queryByText(/Password changed/)).not.toBeInTheDocument();
  });

  it("a new record made with a password is created from the server's document and reports only the creation", async () => {
    const api = passwordModel({ "POST /staff/api/models/cpassword": () => reply("record.password_created") });
    renderApp({ api, entries: create });
    await userEvent.type(await screen.findByLabelText(/^Login/), "ada");
    await userEvent.type(screen.getByLabelText(/^Password/), "correct horse battery");
    await userEvent.click(screen.getByRole("button", { name: "Create" }));

    // The model's singular label as the server wrote it ("CPassword"), not a lower-cased copy.
    expect(await screen.findByText(`Created the ${body<{ label_singular: string }>("schema.password_field").label_singular}.`)).toBeInTheDocument();
    expect(screen.queryByText(/Password changed/)).not.toBeInTheDocument();
    expect(await Promise.all(await sent(api, "POST"))).toEqual([{ login: "ada", password: "correct horse battery" }]);
  });
});
