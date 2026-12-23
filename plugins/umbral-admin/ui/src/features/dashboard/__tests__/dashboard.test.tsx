import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { envelope, json, renderApp, signedInServer } from "@/__tests__/harness";
import { describeRange } from "@/features/widgets/widget-filters";
import type { WidgetCatalogEntry, WidgetData, WidgetFilterSpec } from "@/lib/api-types";

// ApexCharts needs browser layout jsdom does not have; none of these widgets draws a chart, but the module is replaced all the same.
vi.mock("react-apexcharts", () => ({ default: () => <div data-testid="apex" /> }));
vi.mock("apexcharts/dist/apexcharts.css", () => ({}));

const CATALOG = "GET /staff/api/dashboard/catalog";
const DATA = (key: string) => `GET /staff/api/dashboard/widgets/${key}/data`;

const WHEN: WidgetFilterSpec = { key: "when", label: "When", kind: "datetime_range" };
const PERIOD: WidgetFilterSpec = { key: "period", label: "Period", kind: "period", default: "30d", presets: [{ value: "7d", label: "7d" }, { value: "30d", label: "30d" }] };

const entry = (key: string, title: string, filters: WidgetFilterSpec[] = []): WidgetCatalogEntry => ({
  key,
  title,
  kind: "card",
  default_span: { cols: 4, rows: 1 },
  span: { cols: 4, rows: 1 },
  filters,
  section: null,
});
const answer = (key: string, title: string, value: string, over: Partial<WidgetData> = {}): WidgetData => ({
  key,
  kind: "card",
  title,
  payload: { kind: "card", value },
  exportable: false,
  filters: [],
  ...over,
});

const WINDOW_A = { active_start: "2026-12-01T00:00:00+03:00", active_end: "2026-12-08T00:00:00+03:00" };
const windowA = describeRange("datetime_range", { start: WINDOW_A.active_start, end: WINDOW_A.active_end });
const urlOf = (request: Request) => new URL(request.url);
const asked = (api: { requests: Request[] }, key: string) => api.requests.filter((request) => urlOf(request).pathname.endsWith(`/widgets/${key}/data`)).map(urlOf);

describe("the dashboard", () => {
  it("draws every widget the catalog lists, each from its own data", async () => {
    const api = signedInServer({
      [CATALOG]: () => json(200, [entry("members", "Members"), entry("revenue", "Revenue")]),
      [DATA("members")]: () => json(200, answer("members", "Members", "6,706")),
      [DATA("revenue")]: () => json(200, answer("revenue", "Revenue", "KES 1.2M")),
    });
    renderApp({ api });
    expect(await within(await screen.findByRole("region", { name: "Members" })).findByText("6,706")).toBeInTheDocument();
    expect(await within(screen.getByRole("region", { name: "Revenue" })).findByText("KES 1.2M")).toBeInTheDocument();
  });

  it("a server that does not send `section` at all gets one group with no heading, every tile drawn", async () => {
    // The catalog of a server that predates sections: the key is not null, it is not there.
    const bare = (key: string, title: string) => {
      const { section: _section, ...rest } = entry(key, title);
      return rest;
    };
    const api = signedInServer({
      [CATALOG]: () => json(200, [bare("members", "Members"), bare("revenue", "Revenue")]),
      [DATA("members")]: () => json(200, answer("members", "Members", "6,706")),
      [DATA("revenue")]: () => json(200, answer("revenue", "Revenue", "KES 1.2M")),
    });
    renderApp({ api });
    expect(await within(await screen.findByRole("region", { name: "Members" })).findByText("6,706")).toBeInTheDocument();
    expect(await within(screen.getByRole("region", { name: "Revenue" })).findByText("KES 1.2M")).toBeInTheDocument();
    // No section heading: the only level-2 headings in the page body would be a section's title.
    expect(within(screen.getByRole("main")).queryAllByRole("heading", { level: 2 })).toHaveLength(0);
    // One group: both tiles sit in the same grid.
    const grids = new Set([screen.getByRole("region", { name: "Members" }), screen.getByRole("region", { name: "Revenue" })].map((tile) => tile.parentElement));
    expect(grids.size).toBe(1);
  });

  it("a widget that fails says so with a retry, and the others carry on", async () => {
    let attempts = 0;
    const api = signedInServer({
      [CATALOG]: () => json(200, [entry("members", "Members"), entry("revenue", "Revenue")]),
      [DATA("members")]: () => (++attempts === 1 ? envelope(500, "internal", "boom") : json(200, answer("members", "Members", "6,706"))),
      [DATA("revenue")]: () => json(200, answer("revenue", "Revenue", "KES 1.2M")),
    });
    renderApp({ api });

    const members = await screen.findByRole("region", { name: "Members" });
    expect(await within(members).findByRole("alert")).toHaveTextContent("This widget could not load");
    expect(await within(screen.getByRole("region", { name: "Revenue" })).findByText("KES 1.2M")).toBeInTheDocument();

    await userEvent.click(within(members).getByRole("button", { name: "Try again" }));
    expect(await within(members).findByText("6,706")).toBeInTheDocument();
  });

  it("a catalog that cannot load is an error state with a retry, not an empty page", async () => {
    let attempts = 0;
    const api = signedInServer({
      [CATALOG]: () => (++attempts === 1 ? envelope(500, "internal", "boom") : json(200, [entry("members", "Members")])),
      [DATA("members")]: () => json(200, answer("members", "Members", "6,706")),
    });
    renderApp({ api });
    expect(await screen.findByRole("alert")).toHaveTextContent("The server returned an error.");
    await userEvent.click(screen.getByRole("button", { name: /try again/i }));
    expect(await screen.findByText("6,706")).toBeInTheDocument();
  });

  it("an empty catalog says there is nothing to show", async () => {
    const api = signedInServer({ [CATALOG]: () => json(200, []) });
    renderApp({ api });
    expect(await screen.findByText("No widgets to show")).toBeInTheDocument();
  });
});

describe("a widget's filters", () => {
  it("sends nothing it was not told to, so the server's own default and the viewer's last pick apply", async () => {
    const api = signedInServer({
      [CATALOG]: () => json(200, [entry("members", "Members", [PERIOD])]),
      [DATA("members")]: () => json(200, answer("members", "Members", "6,706", { filters: [{ ...PERIOD, active: "30d" }] })),
    });
    renderApp({ api });
    await screen.findByText("6,706");
    expect(asked(api, "members")[0]?.search).toBe("");
  });

  it("choosing a period asks for it, and the control shows what the server says is in force, not what was asked for", async () => {
    const api = signedInServer({
      [CATALOG]: () => json(200, [entry("members", "Members", [PERIOD])]),
      // The server answers 30d whatever it is asked: the control must follow the answer.
      [DATA("members")]: () => json(200, answer("members", "Members", "6,706", { filters: [{ ...PERIOD, active: "30d" }] })),
    });
    renderApp({ api });
    await screen.findByText("6,706");
    expect(screen.getByRole("radio", { name: "30d" })).toBeChecked();

    await userEvent.click(screen.getByRole("radio", { name: "7d" }));
    await waitFor(() => expect(asked(api, "members").at(-1)?.searchParams.get("period")).toBe("7d"));
    await waitFor(() => expect(screen.getByRole("radio", { name: "30d" })).toBeChecked());
    expect(screen.getByRole("radio", { name: "7d" })).not.toBeChecked();
  });

  it("a time window goes out as `start` and `end` with the viewer's offset, and the control names the window the server applied", async () => {
    const api = signedInServer({
      [CATALOG]: () => json(200, [entry("signups", "Sign-ups", [WHEN])]),
      [DATA("signups")]: (request) => {
        const sent = urlOf(request).searchParams;
        return json(200, answer("signups", "Sign-ups", "41", { filters: sent.has("start") ? [{ ...WHEN, ...WINDOW_A }] : [WHEN] }));
      },
    });
    renderApp({ api });
    await screen.findByText("41");
    // Nothing in force: the control says what it is.
    expect(screen.getByRole("button", { name: "When" })).toHaveTextContent("When");

    await userEvent.click(screen.getByRole("button", { name: "When" }));
    await userEvent.click(within(await screen.findByRole("dialog")).getByRole("button", { name: "Last 24 hours" }));
    await userEvent.click(within(screen.getByRole("dialog")).getByRole("button", { name: "Apply" }));

    await waitFor(() => expect(asked(api, "signups").length).toBe(2));
    const sent = asked(api, "signups")[1]!.searchParams;
    expect(sent.get("start")).toMatch(/^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}[+-]\d{2}:\d{2}$/);
    expect(sent.get("end")).toMatch(/^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}[+-]\d{2}:\d{2}$/);
    expect(sent.has("from")).toBe(false);
    expect(sent.has("to")).toBe(false);
    // The control shows the server's window (A), which is not the 24 hours that were asked for.
    await waitFor(() => expect(screen.getByRole("button", { name: "When" })).toHaveTextContent(windowA));
  });

  it("Clear sends the empty pair, which is how the server is told to forget a window", async () => {
    const api = signedInServer({
      [CATALOG]: () => json(200, [entry("signups", "Sign-ups", [WHEN])]),
      [DATA("signups")]: (request) => {
        const start = urlOf(request).searchParams.get("start");
        return json(200, answer("signups", "Sign-ups", "41", { filters: [start === null || start !== "" ? { ...WHEN, ...WINDOW_A } : WHEN] }));
      },
    });
    renderApp({ api });
    await screen.findByText("41");
    await waitFor(() => expect(screen.getByRole("button", { name: "When" })).toHaveTextContent(windowA));

    await userEvent.click(screen.getByRole("button", { name: "When" }));
    await userEvent.click(within(await screen.findByRole("dialog")).getByRole("button", { name: "Clear" }));

    await waitFor(() => expect(asked(api, "signups").length).toBe(2));
    const sent = asked(api, "signups")[1]!.searchParams;
    expect(sent.has("start")).toBe(true);
    expect(sent.get("start")).toBe("");
    expect(sent.get("end")).toBe("");
    await waitFor(() => expect(screen.getByRole("button", { name: "When" })).toHaveTextContent("When"));
  });
});

describe("a window the server refuses", () => {
  const refusal = "A bound needs an offset, for example 2026-12-01T08:00:00%2B03:00.";
  const refuse = () => envelope(422, "validation_failed", "Fix the errors.", { fields: { start: [refusal] } });

  it("with data already on screen, the tile keeps it, the control keeps the last confirmed window, and the reason is one line on the control", async () => {
    const api = signedInServer({
      [CATALOG]: () => json(200, [entry("signups", "Sign-ups", [WHEN])]),
      [DATA("signups")]: (request) => {
        const start = urlOf(request).searchParams.get("start");
        return start ? refuse() : json(200, answer("signups", "Sign-ups", "41", { filters: [{ ...WHEN, ...WINDOW_A }] }));
      },
    });
    renderApp({ api });
    const tile = await screen.findByRole("region", { name: "Sign-ups" });
    await within(tile).findByText("41");
    await waitFor(() => expect(within(tile).getByRole("button", { name: "When" })).toHaveTextContent(windowA));

    await userEvent.click(within(tile).getByRole("button", { name: "When" }));
    await userEvent.click(within(await screen.findByRole("dialog")).getByRole("button", { name: "Last hour" }));
    await userEvent.click(within(screen.getByRole("dialog")).getByRole("button", { name: "Apply" }));

    // The refusal is one inline line carrying the server's reason for that field.
    expect(await within(tile).findByRole("alert")).toHaveTextContent(refusal);
    expect(within(tile).getAllByRole("alert")).toHaveLength(1);
    // The data stays, the control still names the window the data belongs to (never the refused one), and the control is drawn refused.
    expect(within(tile).getByText("41")).toBeInTheDocument();
    const control = within(tile).getByRole("button", { name: "When" });
    expect(control).toHaveTextContent(windowA);
    expect(control).toHaveClass("text-destructive");
    // Not the generic failure, and not the reset-only state: this tile has data to keep.
    expect(within(tile).queryByText("This widget could not load")).not.toBeInTheDocument();
    expect(within(tile).queryByRole("button", { name: "Try again" })).not.toBeInTheDocument();
    expect(within(tile).queryByRole("button", { name: "Reset the range" })).not.toBeInTheDocument();
  });

  it("picking a window the server accepts afterwards clears the refusal and shows its window", async () => {
    const WINDOW_B = { active_start: "2026-11-01T00:00:00+03:00", active_end: "2026-11-02T00:00:00+03:00" };
    let refusing = true;
    const api = signedInServer({
      [CATALOG]: () => json(200, [entry("signups", "Sign-ups", [WHEN])]),
      [DATA("signups")]: (request) => {
        const start = urlOf(request).searchParams.get("start");
        if (!start) return json(200, answer("signups", "Sign-ups", "41", { filters: [{ ...WHEN, ...WINDOW_A }] }));
        if (refusing) return refuse();
        return json(200, answer("signups", "Sign-ups", "7", { filters: [{ ...WHEN, ...WINDOW_B }] }));
      },
    });
    renderApp({ api });
    const tile = await screen.findByRole("region", { name: "Sign-ups" });
    await within(tile).findByText("41");

    const pick = async (preset: string) => {
      await userEvent.click(within(tile).getByRole("button", { name: "When" }));
      await userEvent.click(within(await screen.findByRole("dialog")).getByRole("button", { name: preset }));
      await userEvent.click(within(screen.getByRole("dialog")).getByRole("button", { name: "Apply" }));
    };
    await pick("Last hour");
    await within(tile).findByRole("alert");

    refusing = false;
    await pick("Last 24 hours");
    expect(await within(tile).findByText("7")).toBeInTheDocument();
    await waitFor(() => expect(within(tile).queryByRole("alert")).not.toBeInTheDocument());
    expect(within(tile).getByRole("button", { name: "When" })).toHaveTextContent(describeRange("datetime_range", { start: WINDOW_B.active_start, end: WINDOW_B.active_end }));
  });

  it("with nothing earlier to show, there is no chart, the same line, and one action: Reset the range, which sends the empty pair", async () => {
    const api = signedInServer({
      [CATALOG]: () => json(200, [entry("signups", "Sign-ups", [WHEN])]),
      // Refused until the viewer asks for the default window (the empty pair).
      [DATA("signups")]: (request) => (urlOf(request).searchParams.get("start") === "" ? json(200, answer("signups", "Sign-ups", "41", { filters: [WHEN] })) : refuse()),
    });
    renderApp({ api });
    const tile = await screen.findByRole("region", { name: "Sign-ups" });

    expect(await within(tile).findByRole("alert")).toHaveTextContent(refusal);
    expect(within(tile).queryByText("41")).not.toBeInTheDocument();
    expect(within(tile).queryByTestId("apex")).not.toBeInTheDocument();
    // Not the generic failure: "Try again" would only repeat the refused request.
    expect(within(tile).queryByText("This widget could not load")).not.toBeInTheDocument();
    expect(within(tile).queryByRole("button", { name: "Try again" })).not.toBeInTheDocument();
    // The control never shows a window nobody confirmed.
    expect(within(tile).getByRole("button", { name: "When" })).toHaveTextContent("When");

    await userEvent.click(within(tile).getByRole("button", { name: "Reset the range" }));

    expect(await within(tile).findByText("41")).toBeInTheDocument();
    const reset = asked(api, "signups").at(-1)!.searchParams;
    expect(reset.has("start")).toBe(true);
    expect(reset.get("start")).toBe("");
    expect(reset.get("end")).toBe("");
    await waitFor(() => expect(within(tile).queryByRole("alert")).not.toBeInTheDocument());
    expect(within(tile).queryByRole("button", { name: "Reset the range" })).not.toBeInTheDocument();
  });
});

describe("exporting a widget", () => {
  it("a widget with rows links to its CSV under the filters on screen, and one without has no link", async () => {
    const api = signedInServer({
      [CATALOG]: () => json(200, [entry("members", "Members", [PERIOD]), entry("revenue", "Revenue")]),
      [DATA("members")]: () => json(200, answer("members", "Members", "6,706", { exportable: true, filters: [{ ...PERIOD, active: "30d" }] })),
      [DATA("revenue")]: () => json(200, answer("revenue", "Revenue", "KES 1.2M", { exportable: false })),
    });
    renderApp({ api });
    const members = await screen.findByRole("region", { name: "Members" });
    const link = await within(members).findByRole("link", { name: "Export Members as CSV" });
    expect(link).toHaveAttribute("href", "/staff/api/dashboard/widgets/members/export.csv");
    expect(link).toHaveAttribute("download");

    await userEvent.click(within(members).getByRole("radio", { name: "7d" }));
    await waitFor(() => expect(within(members).getByRole("link", { name: "Export Members as CSV" })).toHaveAttribute("href", "/staff/api/dashboard/widgets/members/export.csv?period=7d"));

    await within(screen.getByRole("region", { name: "Revenue" })).findByText("KES 1.2M");
    expect(screen.queryByRole("link", { name: "Export Revenue as CSV" })).not.toBeInTheDocument();
  });
});

describe("a date range's days are both included (Builder #16901)", () => {
  const DAYS: WidgetFilterSpec = { key: "range", label: "Date range", kind: "date_range" };

  it("one day is a valid pick: Apply is on for a single day, and it goes out as start=D&end=D", async () => {
    const api = signedInServer({
      [CATALOG]: () => json(200, [entry("signups", "Sign-ups", [DAYS])]),
      // The server answers with the same day in force, which is what an inclusive one-day window reports.
      [DATA("signups")]: (request) => {
        const sent = urlOf(request).searchParams;
        const day = sent.get("start");
        return json(200, answer("signups", "Sign-ups", "41", { filters: [day && day === sent.get("end") ? { ...DAYS, active_start: day, active_end: day } : DAYS] }));
      },
    });
    renderApp({ api });
    await screen.findByText("41");

    await userEvent.click(screen.getByRole("button", { name: "Date range" }));
    const dialog = await screen.findByRole("dialog");
    // One click on a day is a range of that one day; no second click is needed or asked for.
    const day = within(dialog)
      .getAllByRole("gridcell")
      .map((cell) => cell.querySelector("button"))
      .find((button): button is HTMLButtonElement => button !== null && !button.disabled);
    await userEvent.click(day!);
    const apply = within(dialog).getByRole("button", { name: "Apply" });
    expect(apply).toBeEnabled();
    await userEvent.click(apply);

    await waitFor(() => expect(asked(api, "signups").length).toBe(2));
    const sent = asked(api, "signups")[1]!.searchParams;
    expect(sent.get("start")).toMatch(/^\d{4}-\d{2}-\d{2}$/);
    // The same day twice, plain: no day added to the end, none taken from it.
    expect(sent.get("end")).toBe(sent.get("start"));
    // The control names that one day (as a range of one), not a refusal.
    await waitFor(() => expect(screen.getByRole("button", { name: "Date range" })).toHaveTextContent("–"));
    expect(within(screen.getByRole("region", { name: "Sign-ups" })).queryByRole("alert")).not.toBeInTheDocument();
  });
});
