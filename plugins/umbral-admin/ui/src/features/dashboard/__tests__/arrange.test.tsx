import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { envelope, json, renderApp, signedInServer } from "@/__tests__/harness";
import type { WidgetCatalogEntry, WidgetData } from "@/lib/api-types";

vi.mock("react-apexcharts", () => ({ default: () => <div data-testid="apex" /> }));
vi.mock("apexcharts/dist/apexcharts.css", () => ({}));

const CATALOG = "GET /staff/api/dashboard/catalog";
const LAYOUT = "PUT /staff/api/dashboard/layout";
const DATA = (key: string) => `GET /staff/api/dashboard/widgets/${key}/data`;

type Span = { cols: number; rows: number };
const tile = (key: string, title: string, span: Span = { cols: 4, rows: 1 }, defaultSpan: Span = { cols: 4, rows: 1 }, section: WidgetCatalogEntry["section"] = null): WidgetCatalogEntry => ({
  key,
  title,
  kind: "card",
  default_span: defaultSpan,
  span,
  filters: [],
  section,
});
const data = (key: string, title: string): WidgetData => ({ key, kind: "card", title, payload: { kind: "card", value: title.toUpperCase() }, exportable: false, filters: [] });

const ALPHA = tile("alpha", "Alpha");
// Bravo was saved wider than it was registered: the PUT must send the size in force, not the default.
const BRAVO = tile("bravo", "Bravo", { cols: 6, rows: 2 }, { cols: 4, rows: 1 });
const CHARLIE = tile("charlie", "Charlie");

/**
 * A scripted server for the dashboard: the catalog is whatever `catalog.entries` says now, a layout PUT is answered by
 * `put`, and every PUT body is kept for the test to read.
 */
function dashboard(put: (body: Array<{ key: string; span: Span }>) => Response | Promise<Response>, entries = [ALPHA, BRAVO, CHARLIE]) {
  const catalog = { entries, reads: 0, next: null as (() => Response) | null };
  const bodies: Array<Array<{ key: string; span: Span }>> = [];
  const api = signedInServer({
    [CATALOG]: () => {
      catalog.reads += 1;
      return catalog.next ? catalog.next() : json(200, catalog.entries);
    },
    [LAYOUT]: async (request) => {
      const body = (await request.json()) as Array<{ key: string; span: Span }>;
      bodies.push(body);
      return put(body);
    },
    ...Object.fromEntries(entries.map((entry) => [DATA(entry.key), () => json(200, data(entry.key, entry.title))])),
  });
  return { api, catalog, bodies };
}

const titles = () => screen.getAllByRole("region").map((region) => region.getAttribute("aria-label")).filter((name) => ["Alpha", "Bravo", "Charlie"].includes(name ?? ""));
const ok = () => json(200, { ok: true });

async function move(title: string, item: "Move earlier" | "Move later") {
  await userEvent.click(screen.getByRole("button", { name: `Options for ${title}` }));
  await userEvent.click(await screen.findByRole("menuitem", { name: item }));
}

async function ready() {
  await screen.findByRole("region", { name: "Alpha" });
  await waitFor(() => expect(screen.getAllByText(/^(ALPHA|BRAVO|CHARLIE)$/)).toHaveLength(3));
}

describe("a tile's size", () => {
  it("is drawn from the span in force, not from the size it was registered with", async () => {
    const { api } = dashboard(ok);
    renderApp({ api });
    await ready();
    expect(screen.getByRole("region", { name: "Bravo" })).toHaveClass("@4xl/grid:col-span-6");
    expect(screen.getByRole("region", { name: "Alpha" })).toHaveClass("@4xl/grid:col-span-4");
  });
});

describe("moving a tile", () => {
  it("moves it at once, saves the whole order with each tile's span in force, returns focus to its button and says so", async () => {
    // The save is held back, so what is on screen is the optimistic order and nothing else.
    let release: (response: Response) => void = () => undefined;
    const held = new Promise<Response>((resolve) => (release = resolve));
    const { api, bodies } = dashboard(() => held);
    renderApp({ api });
    await ready();
    expect(titles()).toEqual(["Alpha", "Bravo", "Charlie"]);

    await userEvent.click(screen.getByRole("button", { name: "Options for Bravo" }));
    expect(await screen.findByText("Position 2 of 3")).toBeInTheDocument();
    await userEvent.click(screen.getByRole("menuitem", { name: "Move earlier" }));

    expect(titles()).toEqual(["Bravo", "Alpha", "Charlie"]);
    await waitFor(() => expect(bodies).toHaveLength(1));
    // Every tile, in the new order, each with the size it has now: leaving one out would drop it to the end.
    expect(bodies[0]).toEqual([
      { key: "bravo", span: { cols: 6, rows: 2 } },
      { key: "alpha", span: { cols: 4, rows: 1 } },
      { key: "charlie", span: { cols: 4, rows: 1 } },
    ]);
    await waitFor(() => expect(screen.getByRole("button", { name: "Options for Bravo" })).toHaveFocus());
    expect(screen.getByRole("status", { name: "" })).toHaveTextContent("Bravo moved earlier. Position 1 of 3.");
    expect(screen.getByRole("region", { name: "Bravo" })).toHaveClass("ring-2");
    // No toast, and nothing says "saved": a move is not an event.
    expect(screen.queryByText(/saved/i)).not.toBeInTheDocument();

    release(ok());
    // The ring is for a moment (1.5 s), then it goes.
    await waitFor(() => expect(screen.getByRole("region", { name: "Bravo" })).not.toHaveClass("ring-2"), { timeout: 3500 });
    expect(titles()).toEqual(["Bravo", "Alpha", "Charlie"]);
  });

  it("can be repeated from the same button, and a later move reads the order the earlier one made", async () => {
    const { api, bodies } = dashboard(ok);
    renderApp({ api });
    await ready();

    await move("Charlie", "Move earlier");
    await waitFor(() => expect(screen.getByRole("button", { name: "Options for Charlie" })).toHaveFocus());
    await move("Charlie", "Move earlier");

    expect(titles()).toEqual(["Charlie", "Alpha", "Bravo"]);
    await waitFor(() => expect(bodies).toHaveLength(2));
    expect(bodies[1]!.map((entry) => entry.key)).toEqual(["charlie", "alpha", "bravo"]);
    expect(screen.getByRole("status", { name: "" })).toHaveTextContent("Charlie moved earlier. Position 1 of 3.");
  });

  it("moves a tile later, and says its new place", async () => {
    const { api, bodies } = dashboard(ok);
    renderApp({ api });
    await ready();
    await move("Alpha", "Move later");
    expect(titles()).toEqual(["Bravo", "Alpha", "Charlie"]);
    await waitFor(() => expect(bodies).toHaveLength(1));
    expect(screen.getByRole("status", { name: "" })).toHaveTextContent("Alpha moved later. Position 2 of 3.");
  });

  it("the first tile cannot move earlier and the last cannot move later, and choosing them sends nothing", async () => {
    const { api, bodies } = dashboard(ok);
    renderApp({ api });
    await ready();

    await userEvent.click(screen.getByRole("button", { name: "Options for Alpha" }));
    expect(await screen.findByText("Position 1 of 3")).toBeInTheDocument();
    expect(screen.getByRole("menuitem", { name: "Move earlier" })).toHaveAttribute("aria-disabled", "true");
    expect(screen.getByRole("menuitem", { name: "Move later" })).not.toHaveAttribute("aria-disabled", "true");
    await userEvent.click(screen.getByRole("menuitem", { name: "Move earlier" }));
    await userEvent.keyboard("{Escape}");

    await userEvent.click(screen.getByRole("button", { name: "Options for Charlie" }));
    expect(await screen.findByText("Position 3 of 3")).toBeInTheDocument();
    expect(screen.getByRole("menuitem", { name: "Move later" })).toHaveAttribute("aria-disabled", "true");
    expect(screen.getByRole("menuitem", { name: "Move earlier" })).not.toHaveAttribute("aria-disabled", "true");
    await userEvent.click(screen.getByRole("menuitem", { name: "Move later" }));
    // A disabled choice does nothing, so the menu is still open; closing it is what makes the page readable again.
    await userEvent.keyboard("{Escape}");

    expect(bodies).toHaveLength(0);
    expect(titles()).toEqual(["Alpha", "Bravo", "Charlie"]);
  });

  it("while a save is in flight only the latest order waits behind it, so the order that ends up saved is the last one made", async () => {
    let release: (response: Response) => void = () => undefined;
    const first = new Promise<Response>((resolve) => (release = resolve));
    let call = 0;
    const { api, bodies } = dashboard(() => (++call === 1 ? first : ok()));
    renderApp({ api });
    await ready();

    await move("Charlie", "Move earlier"); // Alpha, Charlie, Bravo   (in flight)
    await move("Charlie", "Move earlier"); // Charlie, Alpha, Bravo   (waits)
    await move("Bravo", "Move earlier"); //   Charlie, Bravo, Alpha   (replaces the one that waits)
    expect(titles()).toEqual(["Charlie", "Bravo", "Alpha"]);
    expect(bodies).toHaveLength(1);

    release(ok());
    await waitFor(() => expect(bodies).toHaveLength(2));
    expect(bodies[1]!.map((entry) => entry.key)).toEqual(["charlie", "bravo", "alpha"]);
    await new Promise((resolve) => setTimeout(resolve, 50));
    expect(bodies).toHaveLength(2);
  });
});

describe("a move the server refuses", () => {
  it("is put back, the reason is a line in the tile that was moved, and the catalog is read again", async () => {
    // Alpha has since been removed: the order that was sent names a widget the server no longer lists.
    const { api, catalog } = dashboard(() => envelope(422, "validation_failed", "Fix the errors.", { fields: { "layout[1]": ["Unknown widget."] } }));
    renderApp({ api });
    await ready();
    expect(catalog.reads).toBe(1);

    catalog.next = () => json(200, [BRAVO, CHARLIE]);
    await move("Bravo", "Move earlier"); // sent: Bravo, Alpha, Charlie, so layout[1] is Alpha

    const moved = screen.getByRole("region", { name: "Bravo" });
    // A problem with another tile starts with that tile's title.
    expect(await within(moved).findByRole("alert")).toHaveTextContent("Not moved. Alpha: Unknown widget.");
    // The catalog is read again, which is what puts the tiles back: Alpha is gone, as the server says.
    await waitFor(() => expect(catalog.reads).toBe(2));
    await waitFor(() => expect(screen.queryByRole("region", { name: "Alpha" })).not.toBeInTheDocument());
    expect(titles()).toEqual(["Bravo", "Charlie"]);
    // The line is in the tile that was moved and nowhere else.
    expect(within(screen.getByRole("region", { name: "Charlie" })).queryByRole("alert")).not.toBeInTheDocument();
  });

  it("a problem with the moved tile's own entry is said as it is, with no title in front", async () => {
    const { api } = dashboard(() => envelope(422, "validation_failed", "Fix the errors.", { fields: { "layout[0]": ["`span.cols` must be a whole number from 1 to 12."] } }));
    renderApp({ api });
    await ready();
    await move("Bravo", "Move earlier");
    const alert = await within(screen.getByRole("region", { name: "Bravo" })).findByRole("alert");
    expect(alert).toHaveTextContent("Not moved. `span.cols` must be a whole number from 1 to 12.");
    expect(alert).not.toHaveTextContent("Bravo:");
    // Back where the server has it.
    await waitFor(() => expect(titles()).toEqual(["Alpha", "Bravo", "Charlie"]));
  });

  it("the line can be dismissed, and it clears on the next move that saves", async () => {
    let refuse = true;
    const { api } = dashboard(() => (refuse ? envelope(422, "validation_failed", "Fix the errors.", { fields: { "layout[0]": ["Unknown widget."] } }) : ok()));
    renderApp({ api });
    await ready();

    await move("Bravo", "Move earlier");
    const moved = screen.getByRole("region", { name: "Bravo" });
    await within(moved).findByRole("alert");
    await userEvent.click(within(moved).getByRole("button", { name: "Dismiss" }));
    expect(within(moved).queryByRole("alert")).not.toBeInTheDocument();

    await move("Bravo", "Move earlier");
    await within(screen.getByRole("region", { name: "Bravo" })).findByRole("alert");
    refuse = false;
    await move("Charlie", "Move earlier");
    await waitFor(() => expect(screen.queryByText(/Not moved\./)).not.toBeInTheDocument());
  });

  it("when the catalog cannot be read again the tiles stay as they were put back, not an error page", async () => {
    const { api, catalog } = dashboard(() => envelope(422, "validation_failed", "Fix the errors.", { fields: { "layout[0]": ["Unknown widget."] } }));
    renderApp({ api });
    await ready();

    catalog.next = () => envelope(500, "internal", "boom");
    await move("Bravo", "Move earlier");
    await within(screen.getByRole("region", { name: "Bravo" })).findByRole("alert");
    await waitFor(() => expect(catalog.reads).toBe(2));
    expect(titles()).toEqual(["Alpha", "Bravo", "Charlie"]);
    expect(screen.queryByText("The server returned an error.")).not.toBeInTheDocument();
  });
});

describe("a move the server does not answer", () => {
  it("puts the tiles back and says so, without reading anything again", async () => {
    const { api, catalog } = dashboard(() => {
      throw new TypeError("Failed to fetch");
    });
    renderApp({ api });
    await ready();

    await move("Bravo", "Move earlier");
    const moved = screen.getByRole("region", { name: "Bravo" });
    expect(await within(moved).findByRole("alert")).toHaveTextContent("Not moved. The server did not answer.");
    expect(titles()).toEqual(["Alpha", "Bravo", "Charlie"]);
    expect(catalog.reads).toBe(1);
  });

  it("a server error is the same: all that is known is that the move did not happen, and the server's own words are not shown", async () => {
    const { api } = dashboard(() => envelope(500, "internal", "database is on fire"));
    renderApp({ api });
    await ready();
    await move("Charlie", "Move earlier");
    const alert = await within(screen.getByRole("region", { name: "Charlie" })).findByRole("alert");
    expect(alert).toHaveTextContent("Not moved. The server did not answer.");
    expect(alert).not.toHaveTextContent("database is on fire");
    expect(titles()).toEqual(["Alpha", "Bravo", "Charlie"]);
  });
});
