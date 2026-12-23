/**
 * The SPA run on the server's REAL responses: the contract fixtures (`src/__contracts__`) are served through the app's
 * own router, client and query cache, and the screens are read back. The shape test (`contracts.test.ts`) proves the
 * types match; this proves the screens do the right thing with what the server really says.
 */
import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { json, renderApp, signedInServer } from "@/__tests__/harness";
import { body, fixture } from "@/__tests__/fixtures";
import { describeRange } from "@/features/widgets/widget-filters";
import type { WidgetCatalogEntry, WidgetData } from "@/lib/api-types";

vi.mock("react-apexcharts", () => ({ default: () => <div data-testid="apex" /> }));
vi.mock("apexcharts/dist/apexcharts.css", () => ({}));

const CATALOG = "GET /staff/api/dashboard/catalog";
const LAYOUT = "PUT /staff/api/dashboard/layout";
const DATA = (key: string) => `GET /staff/api/dashboard/widgets/${key}/data`;
const reply = (name: string) => {
  const { status, body: payload } = fixture(name);
  return new Response(JSON.stringify(payload), { status, headers: { "Content-Type": "application/json" } });
};

describe("the Overview on a saved layout", () => {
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

  it("draws each tile at the span in force, not the size it was registered with", async () => {
    renderApp({ api: overview() });
    // The fixture was generated with `daily` resized to 12 columns and `orders` to 6: each differs from its default.
    for (const entry of catalog) {
      const tile = await screen.findByRole("region", { name: entry.title });
      expect(tile).toHaveClass(`lg:col-span-${entry.span.cols}`);
      if (entry.span.cols !== entry.default_span.cols) expect(tile).not.toHaveClass(`lg:col-span-${entry.default_span.cols}`);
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
        { key: "daily", span: { cols: 12, rows: 1 } },
        { key: "deploys", span: { cols: 3, rows: 1 } },
      ]);
      expect(screen.queryByText(/Not moved/)).not.toBeInTheDocument();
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
    const record = body<{ record: { title: string; body: string; author: { label: string } }; reverse: Array<{ label: string; count: number }>; inlines: Array<{ rows: Array<{ text: string }> }> }>("record.detail");

    // Each is read back from the fixture, so the test cannot drift from what the server sends.
    expect(await within(sheet).findByText(record.record.body)).toBeInTheDocument();
    expect(within(sheet).getAllByText(record.record.title).length).toBeGreaterThan(0);
    expect(within(sheet).getByText(record.record.author.label)).toBeInTheDocument();
    for (const row of record.inlines[0]!.rows) expect(within(sheet).getByText(row.text)).toBeInTheDocument();
    expect(within(sheet).getAllByText(record.reverse[0]!.label, { exact: false }).length).toBeGreaterThan(0);
    const trail = body<{ entries: Array<{ summary: string }> }>("history").entries;
    for (const entry of trail) expect(await within(sheet).findByText(entry.summary)).toBeInTheDocument();
    expect(within(sheet).queryByRole("alert")).not.toBeInTheDocument();
  });
});
