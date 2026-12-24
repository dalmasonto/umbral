/**
 * The ten widget payloads of the default dashboard section ("At a glance", #1716), as the server really writes them
 * (`dashboard.widget_*`, from `api_contracts_widgets`), served through the Dashboard's own router, client and cache and read back from the screen. Each
 * expectation is read FROM the fixture, so a regenerated fixture moves the test with it. The shape check is `contracts.test.ts`; this proves the screen
 * does the right thing with what the server really says.
 */
import { screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { body } from "@/__tests__/fixtures";
import { json, renderApp, signedInServer } from "@/__tests__/harness";
import type { WidgetData } from "@/lib/api-types";

vi.mock("react-apexcharts", () => ({
  default: (props: { type: string; series: unknown; options: unknown }) => (
    <div data-testid="apex" data-type={props.type} data-series={JSON.stringify(props.series)} data-options={JSON.stringify(props.options)} />
  ),
}));
vi.mock("apexcharts/dist/apexcharts.css", () => ({}));

const KEYS = ["card_href", "card_unreadable", "card_uncountable", "radial_ok", "radial_warning", "radial_error", "bar_horizontal", "line_area", "feed_no_actor", "table_label"] as const;
type Key = (typeof KEYS)[number];
const data = (key: Key) => body<WidgetData>(`dashboard.widget_${key}`);
const entry = (key: Key) => ({ key, title: data(key).title, kind: data(key).kind, default_span: { cols: 4, rows: 1 }, span: { cols: 4, rows: 1 }, filters: [], section: null });

function dashboard() {
  const handlers: Record<string, () => Response> = { "GET /staff/api/dashboard/catalog": () => json(200, KEYS.map(entry)) };
  for (const key of KEYS) handlers[`GET /staff/api/dashboard/widgets/${key}/data`] = () => json(200, data(key));
  return signedInServer(handlers);
}
/** The tile once its data has arrived: the region is there at once, with a skeleton in it until the answer comes. */
const tile = async (key: Key) => {
  const region = await screen.findByRole("region", { name: data(key).title });
  await waitFor(() => expect(region.querySelector("[aria-busy='true']")).toBeNull());
  return within(region);
};
const options = (element: HTMLElement) => JSON.parse(element.getAttribute("data-options") ?? "{}") as { plotOptions?: { bar?: { horizontal?: boolean } } };

describe("the default section's widgets, on the server's real payloads", () => {
  it("a card with a link: the title is the link, and the figure and the caption are the server's", async () => {
    renderApp({ api: dashboard() });
    const { payload } = data("card_href") as { payload: { href: string; value: string; subtitle: string } };
    const card = await tile("card_href");
    expect(card.getByRole("link", { name: /card_href/ })).toHaveAttribute("href", payload.href);
    expect(card.getByText(payload.value)).toBeInTheDocument();
    expect(card.getByText(payload.subtitle)).toBeInTheDocument();
  });

  it("a card the server could not read is a dash with 'Could not be read', announced as an alert, and keeps no link it was not given", async () => {
    renderApp({ api: dashboard() });
    const card = await tile("card_unreadable");
    expect(card.getByText("—")).toBeInTheDocument();
    expect(card.getByRole("alert")).toHaveTextContent("Could not be read");
    expect(card.queryByRole("link")).not.toBeInTheDocument();
  });

  it("a card that cannot be counted says why, with no alert (nothing failed), and its title is still the link the server gave it", async () => {
    renderApp({ api: dashboard() });
    const href = (data("card_uncountable").payload as { href: string }).href;
    const card = await tile("card_uncountable");
    expect(card.getByText("—")).toBeInTheDocument();
    expect(card.getByText("This session store cannot be counted")).toBeInTheDocument();
    expect(card.queryByRole("alert")).not.toBeInTheDocument();
    expect(card.getByRole("link", { name: /card_uncountable/ })).toHaveAttribute("href", href);
  });

  it("a gauge says in words what it adds up to, with the mark of how serious it is: all caught up, 2 waiting, could not be read", async () => {
    renderApp({ api: dashboard() });
    for (const [key, tone] of [["radial_ok", "ok"], ["radial_warning", "warning"], ["radial_error", "error"]] as const) {
      const status = (data(key).payload as { status: { text: string; tone: string } }).status;
      expect(status.tone).toBe(tone);
      const gauge = await tile(key);
      expect(gauge.getByText(status.text)).toBeInTheDocument();
    }
    // Only a problem is announced: the good news is not an interruption.
    expect((await tile("radial_ok")).queryByRole("status")).not.toBeInTheDocument();
    expect((await tile("radial_warning")).getByRole("status")).toHaveTextContent("2 waiting");
    expect((await tile("radial_error")).getByRole("status")).toHaveTextContent("Could not be read");
    // The footer link is the server's words and address, where it gave them.
    const ok = data("radial_ok").payload as { view_all_label: string; view_all_url: string };
    expect((await tile("radial_ok")).getByRole("link", { name: ok.view_all_label })).toHaveAttribute("href", ok.view_all_url);
  });

  it("a bar the server asked to run sideways is drawn sideways, and its footer link is the server's", async () => {
    renderApp({ api: dashboard() });
    const bar = await tile("bar_horizontal");
    const chart = await bar.findByTestId("apex");
    expect(chart).toHaveAttribute("data-type", "bar");
    expect(options(chart).plotOptions?.bar?.horizontal).toBe(true);
    const payload = data("bar_horizontal").payload as { view_all_label: string; view_all_url: string };
    expect(bar.getByRole("link", { name: payload.view_all_label })).toHaveAttribute("href", payload.view_all_url);
  });

  it("a line the server asked to fill is drawn as an area", async () => {
    renderApp({ api: dashboard() });
    expect(await (await tile("line_area")).findByTestId("apex")).toHaveAttribute("data-type", "area");
  });

  it("a feed item nobody did is 'No user', a local object is a link and an object with none is plain text", async () => {
    renderApp({ api: dashboard() });
    const feed = await tile("feed_no_actor");
    const items = (data("feed_no_actor").payload as { items: Array<{ actor: string; object: string; object_link: string | null }> }).items;
    const [nobody, ada] = items;
    expect(nobody!.actor).toBe("");
    expect(await feed.findByText("No user")).toBeInTheDocument();
    expect(feed.getByRole("link", { name: nobody!.object })).toHaveAttribute("href", nobody!.object_link!);
    expect(feed.getByText(ada!.actor)).toBeInTheDocument();
    expect(ada!.object_link).toBeNull();
    expect(feed.getByText(ada!.object)).toBeInTheDocument();
    expect(feed.queryByRole("link", { name: ada!.object })).not.toBeInTheDocument();
  });

  it("a table's columns are laid out by the kind the server gave each: a text column is cut, a date keeps its whole width and is shown as the server wrote it", async () => {
    renderApp({ api: dashboard() });
    const table = await tile("table_label");
    const payload = data("table_label").payload as unknown as { columns: Array<{ label: string; kind: string }>; rows: Array<{ username: string; joined: string }>; view_all_label: string; view_all_url: string };
    expect(payload.columns.map((column) => column.kind)).toEqual(["text", "date"]);
    expect(table.getByRole("columnheader", { name: "User" })).toHaveAttribute("data-kind", "text");
    expect(table.getByRole("columnheader", { name: "Joined" })).toHaveAttribute("data-kind", "date");
    const row = payload.rows[0]!;
    expect(table.getByText(row.username)).toHaveClass("line-clamp-1", "break-all", "min-w-16");
    const joined = table.getByText(row.joined);
    expect(joined.closest("td")).toHaveClass("w-px", "whitespace-nowrap");
    // A date is as the server wrote it and is not right aligned (only a number or an amount is).
    expect(joined.closest("td")).not.toHaveClass("text-right");
    expect(table.getByRole("link", { name: payload.view_all_label })).toHaveAttribute("href", payload.view_all_url);
  });
});
