import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter } from "react-router";
import { useState } from "react";
import { describe, expect, it, vi } from "vitest";
import type { ColumnKind, TableColumn, WidgetPayload, WidgetSpec } from "@/lib/api-types";
import { formatDate } from "@/lib/format";
import { WidgetGrid, WidgetTile } from "@/features/widgets/widget-tile";
import { filterParams, initialFilterStates, type FilterStates } from "@/features/widgets/widget-filters";

// ApexCharts draws SVG with browser layout jsdom does not have. What this app owns is what it HANDS the library,
// so the library is replaced by a stand-in that exposes exactly that: the chart type, series and options.
vi.mock("react-apexcharts", () => ({
  default: (props: { type: string; series: unknown; options: unknown; height: number }) => (
    <div data-testid="apex" data-type={props.type} data-series={JSON.stringify(props.series)} data-options={JSON.stringify(props.options)} />
  ),
}));
vi.mock("apexcharts/dist/apexcharts.css", () => ({}));

const spec = (over: Partial<WidgetSpec> = {}): WidgetSpec => ({ key: "w", title: "Members", kind: "card", span: { cols: 3, rows: 1 }, filters: [], ...over });
const show = (ui: React.ReactElement) => render(<MemoryRouter>{ui}</MemoryRouter>);
const chart = async () => {
  const el = await screen.findByTestId("apex");
  return { type: el.dataset["type"], series: JSON.parse(el.dataset["series"] ?? "null"), options: JSON.parse(el.dataset["options"] ?? "null") };
};

describe("a tile's four states", () => {
  it("loading shows placeholders and says what is loading", () => {
    show(<WidgetTile spec={spec()} status="loading" />);
    expect(screen.getByRole("status")).toHaveAttribute("aria-busy", "true");
    expect(screen.getByText("Loading Members…")).toBeInTheDocument();
  });

  it("an error says so, and Try again asks for the data again", async () => {
    const retry = vi.fn();
    show(<WidgetTile spec={spec()} status="error" onRetry={retry} />);
    expect(screen.getByRole("alert")).toHaveTextContent("This widget could not load");
    await userEvent.click(screen.getByRole("button", { name: "Try again" }));
    expect(retry).toHaveBeenCalledTimes(1);
  });

  it("a payload with nothing in it says there is no data for the range, instead of drawing an empty chart", () => {
    show(<WidgetTile spec={spec({ kind: "line" })} status="ready" payload={{ kind: "line", x_type: "date", series: [{ name: "a", points: [] }] }} />);
    expect(screen.getByText("No data for this range")).toBeInTheDocument();
    expect(screen.queryByTestId("apex")).not.toBeInTheDocument();
  });
});

describe("a tile's header buttons", () => {
  const arrange = { position: 1, total: 3, onMove: () => {}, ring: false, onDismissRefusal: () => {}, buttonRef: () => {} };
  const period = { key: "period", kind: "period" as const, label: "Period", presets: [{ label: "7d", value: "7d" }], default: "30d" };
  const card: WidgetPayload = { kind: "card", value: "9" };

  it("with no filters, Export and Options both sit on the title's line, the same size", () => {
    show(<WidgetTile spec={spec()} status="ready" payload={card} exportHref="/x.csv" arrange={arrange} />);
    const exportLink = screen.getByRole("link", { name: "Export Members as CSV" });
    const options = screen.getByRole("button", { name: "Options for Members" });
    // Pulled up into the title's line, not centred below it: the old 32px export button left it about 6px low.
    expect(exportLink).toHaveClass("-my-2", "sm:-my-1", "sm:size-7");
    expect(options).toHaveClass("sm:size-7");
  });

  it("beside filters they take the filters' height and line instead", () => {
    show(<WidgetTile spec={spec({ filters: [period] })} status="ready" payload={card} exportHref="/x.csv" arrange={arrange} />);
    const exportLink = screen.getByRole("link", { name: "Export Members as CSV" });
    expect(exportLink).toHaveClass("size-8");
    expect(exportLink.className).not.toContain("-my-");
    expect(screen.getByRole("button", { name: "Options for Members" })).toHaveClass("sm:size-8");
  });
});

describe("a card", () => {
  const card: WidgetPayload = { kind: "card", value: "6,706", unit: "KES", icon: "users", subtitle: "Active members", delta_percent: 4.2, delta_label: "vs previous 30 days", sparkline: [1, 3, 2, 4] };

  it("shows the value with its unit, the subtitle, and a change in neutral ink with an arrow", () => {
    show(<WidgetTile spec={spec()} status="ready" payload={card} />);
    expect(screen.getByText("6,706")).toBeInTheDocument();
    expect(screen.getByText("KES")).toBeInTheDocument();
    expect(screen.getByText("Active members")).toBeInTheDocument();
    const delta = screen.getByLabelText("Up 4.2% vs previous 30 days");
    expect(delta).toHaveTextContent("+4.2%");
    // Whether up is good is not in the payload, so the change is never drawn in a success or danger colour.
    expect(delta.querySelector(".text-success, .text-destructive")).toBeNull();
  });

  it("reads the figure first and its unit after it, as '6,706 KES', with the unit quieter than the figure", () => {
    show(<WidgetTile spec={spec()} status="ready" payload={card} />);
    const value = screen.getByText("6,706");
    const unit = screen.getByText("KES");
    expect(value.compareDocumentPosition(unit) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    expect(unit).toHaveClass("text-sm", "font-medium", "text-muted-foreground");
    expect(value).toHaveClass("text-3xl", "font-semibold");
  });

  it("the value and its unit sit on one line, never wrapped apart", () => {
    show(<WidgetTile spec={spec()} status="ready" payload={card} />);
    expect(screen.getByText("6,706").parentElement).toHaveClass("whitespace-nowrap");
  });

  it("a fall and a flat reading are described as what they are", () => {
    const { rerender } = show(<WidgetTile spec={spec()} status="ready" payload={{ kind: "card", value: "9", delta_percent: -12.5 }} />);
    expect(screen.getByLabelText("Down 12.5%")).toHaveTextContent("-12.5%");
    rerender(<MemoryRouter><WidgetTile spec={spec()} status="ready" payload={{ kind: "card", value: "9", delta_percent: 0 }} /></MemoryRouter>);
    expect(screen.getByLabelText("No change 0%")).toBeInTheDocument();
  });

  it("shows the sparkline only on a tile wide enough to hold it beside the figure, instead of spilling past the card", async () => {
    show(<WidgetTile spec={spec()} status="ready" payload={card} />);
    await chart();
    // The tile is a container (`@container`): the sparkline is `hidden` until it is 320px wide. At 15rem it overflowed a 3-column
    // tile, whose inner width is about 223px against a figure, a unit and a 96px sparkline.
    const spark = screen.getByTestId("apex").parentElement!;
    expect(spark).toHaveClass("hidden", "@[20rem]:block", "w-24", "shrink-0");
    expect(spark.className).not.toContain("@[15rem]");
  });

  it("hands the trend to the sparkline chart", async () => {
    show(<WidgetTile spec={spec()} status="ready" payload={card} />);
    const c = await chart();
    expect(c.type).toBe("area");
    expect(c.series).toEqual([{ data: [1, 3, 2, 4] }]);
  });
});

describe("charts", () => {
  it("a line chart hands over its series in palette order, with a legend from two series up", async () => {
    show(
      <WidgetTile
        spec={spec({ kind: "line", title: "Signups", span: { cols: 6, rows: 1 } })}
        status="ready"
        payload={{ kind: "line", x_type: "category", series: [{ name: "Signups", points: [{ x: "Mon", y: 4 }] }, { name: "Renewals", points: [{ x: "Mon", y: 2 }] }] }}
      />,
    );
    const c = await chart();
    expect(c.type).toBe("line");
    expect(c.series.map((s: { name: string }) => s.name)).toEqual(["Signups", "Renewals"]);
    expect(screen.getByRole("img", { name: "Signups: line chart" })).toBeInTheDocument();
    expect(screen.getByText("Renewals")).toBeInTheDocument();
  });

  it("a date axis becomes a real time axis, so the library thins the labels and they never touch", async () => {
    show(
      <WidgetTile
        spec={spec({ kind: "bar", title: "Errors" })}
        status="ready"
        payload={{ kind: "bar", x_type: "datetime", series: [{ name: "5xx", points: [{ x: "2026-12-19T08:00:00Z", y: 16 }, { x: "2026-12-19T14:00:00Z", y: 8 }] }] }}
      />,
    );
    const c = await chart();
    expect(c.options.xaxis.type).toBe("datetime");
    expect(c.series[0].data[0]).toEqual({ x: Date.parse("2026-12-19T08:00:00Z"), y: 16 });
  });

  it("a donut and a radial gauge and a heatmap each reach the library as their own chart type", async () => {
    const donut = show(<WidgetTile spec={spec({ kind: "donut" })} status="ready" payload={{ kind: "donut", slices: [{ label: "Card", value: 62 }, { label: "M-Pesa", value: 38 }] }} />);
    expect((await chart()).type).toBe("donut");
    donut.unmount();
    const radialView = show(<WidgetTile spec={spec({ kind: "radial" })} status="ready" payload={{ kind: "radial", tracks: [{ label: "Goal", value: 73 }] }} />);
    expect((await chart()).type).toBe("radialBar");
    radialView.unmount();
    show(<WidgetTile spec={spec({ kind: "heatmap" })} status="ready" payload={{ kind: "heatmap", rows: [{ name: "Mon", cells: [{ x: "00", y: 1 }, { x: "06", y: 5 }] }] }} />);
    expect((await chart()).type).toBe("heatmap");
    expect(screen.getByText("Fewer")).toBeInTheDocument();
  });
});

describe("tiles drawn without a chart library", () => {
  it("progress bars are labelled, and each reports its own fill", () => {
    show(<WidgetTile spec={spec({ kind: "progress", title: "Seats" })} status="ready" payload={{ kind: "progress", items: [{ label: "Premium", display: "1,902 of 2,400", percent: 79.25 }, { label: "Team", display: "551 of 600", percent: 150 }] }} />);
    expect(screen.getByRole("progressbar", { name: "Premium" })).toHaveAttribute("aria-valuenow", "79");
    // A percent past 100 cannot overrun the track.
    expect(screen.getByRole("progressbar", { name: "Team" })).toHaveAttribute("aria-valuenow", "100");
    expect(screen.getByText("1,902 of 2,400")).toBeInTheDocument();
  });

  it("a table right-aligns numeric columns, shows null as a dash, and offers View all only for a local path", () => {
    const payload = { kind: "table" as const, columns: [{ key: "account", label: "Account", kind: "text" as const }, { key: "seats", label: "Seats", kind: "text" as const }], rows: [{ account: "Otieno", seats: 120 }, { account: "Peter", seats: null }], view_all_url: "/staff/invoices/" };
    const first = show(<WidgetTile spec={spec({ kind: "table", title: "Top accounts", span: { cols: 12, rows: 1 } })} status="ready" payload={payload} />);
    expect(screen.getByRole("columnheader", { name: "Seats" })).toHaveClass("text-right");
    expect(screen.getByText("—")).toBeInTheDocument();
    expect(screen.getByRole("link", { name: "View all" })).toHaveAttribute("href", "/staff/invoices/");
    first.unmount();

    show(<WidgetTile spec={spec({ kind: "table" })} status="ready" payload={{ ...payload, view_all_url: "javascript:alert(1)" }} />);
    expect(screen.queryByRole("link", { name: "View all" })).not.toBeInTheDocument();
  });

  describe("a table's columns, by what each holds (D8)", () => {
    const text = (key: string, label: string) => ({ key, label, kind: "text" as const });
    const table = (columns: TableColumn[], rows: Array<Record<string, unknown>>) => ({ kind: "table" as const, columns, rows, view_all_url: null });
    const tile = (payload: ReturnType<typeof table>, cols = 4) => show(<WidgetTile spec={spec({ kind: "table", title: "Recent", span: { cols, rows: 1 } })} status="ready" payload={payload} />);
    const heading = (name: string) => screen.getByRole("columnheader", { name });

    it("a text column has no width of its own: one line that may break anywhere, never under 4rem, the whole value on hover", () => {
      const title = "A post title long enough that it would wrap onto a second line in a narrow tile and make its row taller than the rest";
      const { container } = tile(table([text("title", "Title"), { key: "status", label: "Status", kind: "status" }], [{ title, status: "Published" }, { title: "CANCEL-005", status: "Draft" }]));

      const long = screen.getByText(title);
      expect(long).toHaveClass("line-clamp-1", "break-all", "min-w-16");
      expect(long).toHaveAttribute("title", title);
      // No width on the cell (a width is what made one column take the card and shove the next one out of it: D7), and none in characters or pixels.
      expect(long.closest("td")).not.toHaveClass("w-full", "max-w-0", "w-px");
      expect(container.querySelector("table [class*='max-w-']")).toBeNull();
      expect(screen.getByText("CANCEL-005")).toHaveAttribute("title", "CANCEL-005");
      expect(heading("Title")).not.toHaveClass("w-px");
    });

    it("two text columns are both cut by what each can spare, not given equal shares", () => {
      const { container } = tile(table([text("user", "User"), text("email", "Email")], [{ user: "wanjiru.k", email: "wanjiru@club.example" }]), 12);
      for (const value of ["wanjiru.k", "wanjiru@club.example"]) expect(screen.getByText(value)).toHaveClass("line-clamp-1", "break-all", "min-w-16");
      expect(container.querySelector("td[class*='w-1/'], td[class*='basis-']")).toBeNull();
    });

    it("a status and a date keep their content's width: never wrapped, never cut, and not right-aligned", () => {
      tile(table([text("name", "Name"), { key: "tier", label: "Tier", kind: "status" }, { key: "joined", label: "Joined", kind: "date" }], [{ name: "Ada", tier: "Premium", joined: "Dec 20, 2026" }]));
      for (const value of ["Premium", "Dec 20, 2026"]) {
        const cell = screen.getByText(value).closest("td")!;
        expect(cell).toHaveClass("w-px", "whitespace-nowrap");
        expect(cell).not.toHaveClass("text-right");
        expect(screen.getByText(value)).not.toHaveAttribute("title");
        expect(screen.getByText(value)).not.toHaveClass("line-clamp-1");
      }
      for (const name of ["Tier", "Joined"]) expect(heading(name)).toHaveClass("w-px", "whitespace-nowrap");
      expect(heading("Tier")).not.toHaveClass("text-right");
    });

    it("a date column holding a moment reads relative, with the full date in the viewer's zone as its title; anything else is as the server sent it (G2)", () => {
      const joined = new Date(Date.now() - 3 * 3600 * 1000).toISOString();
      tile(table([text("name", "Name"), { key: "joined", label: "Joined", kind: "date" }, { key: "on", label: "On", kind: "date" }, { key: "when", label: "When", kind: "date" }], [{ name: "Ada", joined, on: "2026-12-20", when: "2026-12-23 13:03 UTC" }]));
      const moment = screen.getByText("3 hours ago");
      expect(moment.tagName).toBe("TIME");
      expect(moment).toHaveAttribute("datetime", joined);
      expect(moment).toHaveAttribute("title", formatDate(new Date(joined), "datetime"));
      // Left aligned and as wide as it is, like every other kind that is not a number.
      expect(moment.closest("td")).toHaveClass("w-px", "whitespace-nowrap");
      expect(moment.closest("td")).not.toHaveClass("text-right");
      // A day on its own is a day, and a ready-made string is not a moment this screen can read: both stay as sent, with no guessed title.
      for (const sent of ["2026-12-20", "2026-12-23 13:03 UTC"]) {
        expect(screen.getByText(sent)).not.toHaveAttribute("title");
        expect(screen.getByText(sent).tagName).not.toBe("TIME");
      }
    });

    it("a number and an amount are right aligned in tabular figures, as wide as their content", () => {
      tile(table([text("name", "Name"), { key: "seats", label: "Seats", kind: "number" }, { key: "billed", label: "Billed, KES", kind: "money" }], [{ name: "Ada", seats: 120, billed: "412,000.00" }]));
      for (const [value, name] of [["120", "Seats"], ["412,000.00", "Billed, KES"]] as const) {
        expect(screen.getByText(value).closest("td")).toHaveClass("w-px", "whitespace-nowrap", "text-right", "tabular-nums");
        expect(heading(name)).toHaveClass("w-px", "whitespace-nowrap", "text-right");
      }
    });

    it("every heading is one line, so no column is narrower than its own heading", () => {
      tile(table([text("a", "Account"), { key: "b", label: "Tier", kind: "status" }, { key: "c", label: "Billed, KES", kind: "money" }], [{ a: "Ada", b: "Pro", c: "1" }]));
      for (const name of ["Account", "Tier", "Billed, KES"]) expect(heading(name)).toHaveClass("whitespace-nowrap");
    });

    it("a number is drawn as a number whatever its column says: a text column holding only numbers is a number column", () => {
      tile(table([text("name", "Name"), text("seats", "Seats")], [{ name: "Ada", seats: 120 }, { name: "Peter", seats: null }]));
      expect(heading("Seats")).toHaveClass("text-right", "w-px");
      expect(screen.getByText("120").closest("td")).toHaveClass("text-right", "tabular-nums", "w-px");
      expect(screen.getByText("—")).toBeInTheDocument();
    });

    it("a number among strings in a text column is that cell alone drawn as a number; the strings stay text", () => {
      tile(table([text("note", "Note")], [{ note: 42 }, { note: "Paid in full on delivery" }]));
      expect(screen.getByText("42")).toHaveClass("text-right", "tabular-nums", "whitespace-nowrap");
      expect(screen.getByText("42")).not.toHaveAttribute("title");
      expect(screen.getByText("Paid in full on delivery")).toHaveClass("line-clamp-1", "break-all");
      expect(heading("Note")).not.toHaveClass("text-right");
    });

    it("reads the value's type and does not guess its meaning: a string that looks like a number stays text", () => {
      tile(table([text("name", "Name"), text("total", "Total")], [{ name: "Ada", total: "412,000" }]));
      expect(screen.getByText("412,000")).toHaveClass("line-clamp-1");
      expect(heading("Total")).not.toHaveClass("text-right");
    });

    it("a kind this build does not know is text, as the wire promises more kinds may follow", () => {
      tile(table([text("name", "Name"), { key: "share", label: "Share", kind: "percent" as unknown as ColumnKind }], [{ name: "Ada", share: "12%" }]));
      expect(screen.getByText("12%")).toHaveClass("line-clamp-1", "break-all");
      expect(heading("Share")).toHaveAttribute("data-kind", "text");
    });

    it("pads 16px at the table's edges and 8px between columns, and a single column is 16px both sides", () => {
      const first = tile(table([text("a", "A"), { key: "b", label: "B", kind: "status" }, { key: "c", label: "C", kind: "number" }], [{ a: "x", b: "y", c: 1 }]));
      expect(heading("A")).toHaveClass("pl-4", "pr-2");
      expect(heading("B")).toHaveClass("px-2");
      expect(heading("C")).toHaveClass("pl-2", "pr-4");
      first.unmount();
      tile(table([text("a", "Only")], [{ a: "x" }]));
      expect(heading("Only")).toHaveClass("px-4");
    });

    it("keeps the sideways scroll inside the tile for when the floors alone are wider than it", () => {
      const { container } = tile(table([text("a", "A"), text("b", "B")], [{ a: "x", b: "y" }]));
      expect(container.querySelector("table")!.parentElement).toHaveClass("overflow-x-auto");
    });

    it("shows no value as a dash that is not a title, in a text column or any other", () => {
      tile(table([text("a", "A"), { key: "b", label: "B", kind: "status" }], [{ a: null, b: null }]));
      const dashes = screen.getAllByText("—");
      expect(dashes).toHaveLength(2);
      for (const dash of dashes) expect(dash).not.toHaveAttribute("title");
    });
  });

  it("a feed names who did what to what, links only local objects, and shows the time", () => {
    show(
      <WidgetTile
        spec={spec({ kind: "feed", title: "Activity" })}
        status="ready"
        payload={{
          kind: "feed",
          items: [
            { actor: "Dalmas Ogembo", verb: "updated", object: "MBR-01042", object_link: "/staff/membership/1/", at: "2026-12-22T10:00:00Z" },
            { actor: "Mary Nyaboga", verb: "created", object: "MBR-01036", object_link: "https://evil.example/", at: "not a date" },
          ],
        }}
      />,
    );
    expect(screen.getByRole("link", { name: "MBR-01042" })).toHaveAttribute("href", "/staff/membership/1/");
    expect(screen.queryByRole("link", { name: "MBR-01036" })).not.toBeInTheDocument();
    expect(screen.getByText("not a date")).toBeInTheDocument();
    expect(screen.getByText("DO")).toBeInTheDocument();
  });
});

describe("the grid", () => {
  it("every tile is a full row in a narrow grid, a small one pairs up from 40rem of the grid's own width, and each uses its span from 56rem", () => {
    show(
      <WidgetGrid>
        <WidgetTile spec={spec({ title: "Small", span: { cols: 3, rows: 1 } })} status="loading" />
        <WidgetTile spec={spec({ title: "Wide", span: { cols: 8, rows: 1 } })} status="loading" />
      </WidgetGrid>,
    );
    // The steps answer to the GRID's width (a container named `grid`), not the window's: a full row, half a row from 40rem for a tile of span
    // 4 or less, then the developer's span from 56rem (`@4xl`). jsdom has no layout, so the measured proof is `check:csp`.
    expect(screen.getByRole("region", { name: "Small" })).toHaveClass("col-span-12", "@min-[40rem]/grid:col-span-6", "@4xl/grid:col-span-3");
    const wide = screen.getByRole("region", { name: "Wide" });
    expect(wide).toHaveClass("col-span-12", "@4xl/grid:col-span-8");
    expect(wide).not.toHaveClass("@min-[40rem]/grid:col-span-6");
    // And none of them is a window breakpoint any more.
    expect(wide.className).not.toMatch(/(^|\s)(sm|md|lg|xl):col-span/);
    expect(screen.getByRole("region", { name: "Small" }).parentElement).toHaveClass("@container/grid");
  });
});

describe("a tile's filters", () => {
  function Harness({ specs }: { specs: WidgetSpec["filters"] }) {
    const [states, setStates] = useState<FilterStates>(() => initialFilterStates(specs));
    return (
      <>
        <WidgetTile spec={spec({ filters: specs })} status="ready" payload={{ kind: "card", value: "1" }} filterStates={states} onFilter={(key, next) => setStates((current) => ({ ...current, [key]: next }))} />
        <output data-testid="params">{JSON.stringify(filterParams(specs, states))}</output>
      </>
    );
  }
  const params = () => JSON.parse(screen.getByTestId("params").textContent ?? "{}");

  it("a period is a segmented control, and choosing one changes the request", async () => {
    show(<Harness specs={[{ key: "period", label: "Period", kind: "period", presets: [{ value: "7d", label: "7d" }, { value: "30d", label: "30d" }], default: "30d" }]} />);
    expect(params()).toEqual({ period: "30d" });
    await userEvent.click(screen.getByRole("radio", { name: "7d" }));
    expect(params()).toEqual({ period: "7d" });
    // Pressing the chosen one again keeps it: a period is never "none".
    await userEvent.click(screen.getByRole("radio", { name: "7d" }));
    expect(params()).toEqual({ period: "7d" });
  });

  it("a choice is a select, sent under its own key", async () => {
    show(<Harness specs={[{ key: "tier", label: "Tier", kind: "choice", options: [{ value: "all", label: "All tiers" }, { value: "premium", label: "Premium" }], default: "all" }]} />);
    await userEvent.click(screen.getByRole("combobox", { name: "Tier" }));
    await userEvent.click(await screen.findByRole("option", { name: "Premium" }));
    expect(params()).toEqual({ tier: "premium" });
  });

  describe("a date and time range", () => {
    const filters: WidgetSpec["filters"] = [{ key: "when", label: "When", kind: "datetime_range" }];
    const open = async () => {
      show(<Harness specs={filters} />);
      await userEvent.click(screen.getByRole("button", { name: "When" }));
      return screen.findByRole("dialog");
    };

    it("states the viewer's zone, and Apply stays off until a valid range is chosen", async () => {
      const dialog = await open();
      expect(within(dialog).getByText(/Times are in .+ \(UTC[+-]\d/)).toBeInTheDocument();
      expect(within(dialog).getByRole("button", { name: "Apply" })).toBeDisabled();
    });

    it("a preset fills the range and the time inputs, Apply sends both ends with their offset, and the trigger shows them", async () => {
      const dialog = await open();
      await userEvent.click(within(dialog).getByRole("button", { name: "Last 24 hours" }));
      expect(within(dialog).getByRole("button", { name: "Apply" })).toBeEnabled();
      await userEvent.click(within(dialog).getByRole("button", { name: "Apply" }));

      const sent = params();
      expect(sent.start).toMatch(/^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}[+-]\d{2}:\d{2}$/);
      expect(sent.end).toMatch(/^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}[+-]\d{2}:\d{2}$/);
      expect(new Date(sent.end).getTime()).toBeGreaterThan(new Date(sent.start).getTime());
      await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());
      expect(screen.getByRole("button", { name: "When" })).toHaveTextContent("–");
    });

    it("a range that ends before it starts is refused, with the reason", async () => {
      const dialog = await open();
      await userEvent.click(within(dialog).getByRole("button", { name: "Today" }));
      const end = within(dialog).getByLabelText("End time");
      const start = within(dialog).getByLabelText("Start time");
      // Today runs from midnight to now; making the end earlier than the start is backwards.
      await userEvent.clear(start);
      await userEvent.type(start, "23:00");
      await userEvent.clear(end);
      await userEvent.type(end, "01:00");
      expect(await within(dialog).findByRole("alert")).toHaveTextContent("The end must be after the start.");
      expect(within(dialog).getByRole("button", { name: "Apply" })).toBeDisabled();
    });

    it("Clear removes the range from the request, and Cancel changes nothing", async () => {
      let dialog = await open();
      await userEvent.click(within(dialog).getByRole("button", { name: "Last hour" }));
      await userEvent.click(within(dialog).getByRole("button", { name: "Apply" }));
      expect(Object.keys(params())).toEqual(["start", "end"]);

      await userEvent.click(screen.getByRole("button", { name: "When" }));
      dialog = await screen.findByRole("dialog");
      await userEvent.click(within(dialog).getByRole("button", { name: "Cancel" }));
      expect(Object.keys(params())).toEqual(["start", "end"]);

      await userEvent.click(screen.getByRole("button", { name: "When" }));
      dialog = await screen.findByRole("dialog");
      await userEvent.click(within(dialog).getByRole("button", { name: "Clear" }));
      expect(params()).toEqual({});
    });
  });

  it("a date range sends plain days", async () => {
    show(<Harness specs={[{ key: "range", label: "Date range", kind: "date_range" }]} />);
    await userEvent.click(screen.getByRole("button", { name: "Date range" }));
    const dialog = await screen.findByRole("dialog");
    await userEvent.click(within(dialog).getByRole("button", { name: "Last 7 days" }));
    await userEvent.click(within(dialog).getByRole("button", { name: "Apply" }));
    expect(params().start).toMatch(/^\d{4}-\d{2}-\d{2}$/);
    expect(params().end).toMatch(/^\d{4}-\d{2}-\d{2}$/);
  });
});

describe("what the \"At a glance\" section needs of a payload", () => {
  const glance = (over: Partial<WidgetSpec> = {}) => spec({ title: "Users", ...over });

  describe("a card's title", () => {
    it("is the card's link when the payload gives a local path, and its accessible name is the title", () => {
      show(<WidgetTile spec={glance()} status="ready" payload={{ kind: "card", value: "1,204", href: "/admin/models/auth_user" }} />);
      const link = screen.getByRole("link", { name: "Users" });
      expect(link).toHaveAttribute("href", "/admin/models/auth_user");
      expect(link.closest("h3")).not.toBeNull();
      // The title is the link, so the card has no footer link (a footer line doubled a small card's height).
      expect(screen.queryByRole("link", { name: /view all/i })).not.toBeInTheDocument();
    });

    it("is plain text when there is no link (a viewer who cannot open the target), and never a link to another site", () => {
      const first = show(<WidgetTile spec={glance()} status="ready" payload={{ kind: "card", value: "1,204" }} />);
      expect(screen.queryByRole("link", { name: "Users" })).not.toBeInTheDocument();
      expect(screen.getByRole("heading", { name: "Users" })).toBeInTheDocument();
      first.unmount();
      show(<WidgetTile spec={glance()} status="ready" payload={{ kind: "card", value: "1", href: "https://evil.example/" }} />);
      expect(screen.queryByRole("link", { name: "Users" })).not.toBeInTheDocument();
    });
  });

  describe("a card whose figure could not be had", () => {
    it("shows a muted dash and says it could not be read, with an alert, in place of the figure", () => {
      show(<WidgetTile spec={glance()} status="ready" payload={{ kind: "card", value: "—", state: "unreadable" }} />);
      expect(screen.getByLabelText("No value")).toHaveClass("text-muted-foreground");
      expect(screen.getByRole("alert")).toHaveTextContent("Could not be read");
    });

    it("says a session store cannot count, with no alert: it is a fact about the store, not a failure", () => {
      show(<WidgetTile spec={glance({ title: "Signed in now" })} status="ready" payload={{ kind: "card", value: "—", state: "uncountable" }} />);
      expect(screen.getByText("This session store cannot be counted")).toBeInTheDocument();
      expect(screen.queryByRole("alert")).not.toBeInTheDocument();
    });

    it("ignores the placeholder value and the sparkline: nothing of the dead figure is drawn", async () => {
      show(<WidgetTile spec={glance()} status="ready" payload={{ kind: "card", value: "0", state: "unreadable", sparkline: [1, 2, 3], delta_percent: 5, subtitle: "Last 30 days" }} />);
      expect(screen.queryByText("0")).not.toBeInTheDocument();
      expect(screen.queryByText("Last 30 days")).not.toBeInTheDocument();
      expect(screen.queryByTestId("apex")).not.toBeInTheDocument();
    });
  });

  describe("the footer link", () => {
    const table = { kind: "table" as const, columns: [{ key: "a", label: "User", kind: "text" as const }], rows: [{ a: "Ada" }] };

    it("uses the words the server gave it, and 'View all' when it gave none", () => {
      const first = show(<WidgetTile spec={glance({ kind: "table" })} status="ready" payload={{ ...table, view_all_url: "/admin/models/auth_user", view_all_label: "View all users" }} />);
      expect(screen.getByRole("link", { name: "View all users" })).toHaveAttribute("href", "/admin/models/auth_user");
      first.unmount();
      show(<WidgetTile spec={glance({ kind: "table" })} status="ready" payload={{ ...table, view_all_url: "/admin/models/auth_user", view_all_label: "  " }} />);
      expect(screen.getByRole("link", { name: "View all" })).toBeInTheDocument();
    });

    it("is offered by a bar and a radial too, not only a table and a feed", () => {
      const bar = show(<WidgetTile spec={glance({ kind: "bar", title: "Models by plugin" })} status="ready" payload={{ kind: "bar", x_type: "category", series: [{ name: "Models", points: [{ x: "blog", y: 3 }] }], view_all_url: "/admin/system/plugins", view_all_label: "Open plugins" }} />);
      expect(screen.getByRole("link", { name: "Open plugins" })).toHaveAttribute("href", "/admin/system/plugins");
      bar.unmount();
      show(<WidgetTile spec={glance({ kind: "radial", title: "Migrations" })} status="ready" payload={{ kind: "radial", tracks: [{ label: "Applied", value: 100 }], view_all_url: "/admin/system/databases", view_all_label: "Open databases" }} />);
      expect(screen.getByRole("link", { name: "Open databases" })).toBeInTheDocument();
    });
  });

  describe("charts", () => {
    const points = [{ x: "2026-12-01", y: 1 }, { x: "2026-12-02", y: 4 }, { x: "2026-12-03", y: 2 }];

    it("a line that asks for an area is drawn as an area with a fill; without the ask it is the line it was", async () => {
      const first = show(<WidgetTile spec={glance({ kind: "line", title: "Signups" })} status="ready" payload={{ kind: "line", x_type: "date", area: true, series: [{ name: "Signups", points }] }} />);
      const area = await chart();
      expect(area.type).toBe("area");
      expect(area.options.chart.type).toBe("area");
      expect(area.options.fill.opacity).toBeGreaterThan(0);
      first.unmount();
      show(<WidgetTile spec={glance({ kind: "line", title: "Signups" })} status="ready" payload={{ kind: "line", x_type: "date", series: [{ name: "Signups", points }] }} />);
      const line = await chart();
      expect(line.type).toBe("line");
      expect(line.options.fill).toBeUndefined();
    });

    it("a bar that asks to run sideways does, with its categories and never a time axis; without the ask it stands up", async () => {
      const series = [{ name: "Models", points: [{ x: "blog", y: 3 }, { x: "auth", y: 5 }] }];
      const first = show(<WidgetTile spec={glance({ kind: "bar", title: "Models by plugin" })} status="ready" payload={{ kind: "bar", x_type: "category", horizontal: true, series }} />);
      const sideways = await chart();
      expect(sideways.options.plotOptions.bar.horizontal).toBe(true);
      expect(sideways.options.xaxis.categories).toEqual(["blog", "auth"]);
      first.unmount();
      show(<WidgetTile spec={glance({ kind: "bar", title: "Models by plugin" })} status="ready" payload={{ kind: "bar", x_type: "category", series }} />);
      expect((await chart()).options.plotOptions.bar.horizontal).toBeUndefined();
    });

    it("a sideways bar of dates stays categories: a time axis is for columns", async () => {
      show(<WidgetTile spec={glance({ kind: "bar" })} status="ready" payload={{ kind: "bar", x_type: "date", horizontal: true, series: [{ name: "Orders", points }] }} />);
      const c = await chart();
      expect(c.options.xaxis.type).not.toBe("datetime");
      expect(c.options.xaxis.categories).toHaveLength(3);
    });
  });

  describe("a gauge's status line", () => {
    const gauge = (status: RadialStatus | null): WidgetPayload => ({ kind: "radial", tracks: [{ label: "Applied", value: 100 }], ...(status ? { status } : {}) });
    type RadialStatus = NonNullable<Extract<WidgetPayload, { kind: "radial" }>["status"]>;

    it("says what the gauge adds up to under it, with a mark for how serious it is", () => {
      const ok = show(<WidgetTile spec={glance({ kind: "radial", title: "Migrations" })} status="ready" payload={gauge({ tone: "ok", text: "All caught up" })} />);
      expect(screen.getByText("All caught up")).toBeInTheDocument();
      expect(ok.container.querySelector(".text-success")).not.toBeNull();
      ok.unmount();

      const warn = show(<WidgetTile spec={glance({ kind: "radial", title: "Migrations" })} status="ready" payload={gauge({ tone: "warning", text: "2 waiting" })} />);
      expect(screen.getByRole("status")).toHaveTextContent("2 waiting");
      expect(warn.container.querySelector(".text-warning")).not.toBeNull();
      warn.unmount();

      const bad = show(<WidgetTile spec={glance({ kind: "radial", title: "Migrations" })} status="ready" payload={gauge({ tone: "error", text: "1 missing on disk" })} />);
      expect(screen.getByRole("status")).toHaveTextContent("1 missing on disk");
      expect(bad.container.querySelector(".text-destructive")).not.toBeNull();
    });

    it("has no status line when the payload has none", () => {
      show(<WidgetTile spec={glance({ kind: "radial" })} status="ready" payload={gauge(null)} />);
      expect(screen.queryByRole("status")).not.toBeInTheDocument();
    });
  });

  it("a feed item with no actor says 'No user', in muted text, with no initials", () => {
    show(
      <WidgetTile
        spec={glance({ kind: "feed", title: "Recent changes" })}
        status="ready"
        payload={{ kind: "feed", items: [{ actor: "", verb: "updated", object: "MBR-01042", at: "2026-12-22T10:00:00Z" }, { actor: "Mary Nyaboga", verb: "created", object: "MBR-01036", at: "2026-12-22T09:00:00Z" }] }}
      />,
    );
    const nobody = screen.getByText("No user");
    expect(nobody).toHaveClass("text-muted-foreground");
    expect(nobody.parentElement).toHaveTextContent("No user updated MBR-01042");
    // The one with an actor still has hers.
    expect(screen.getByText("MN")).toBeInTheDocument();
    expect(screen.queryByText("?")).not.toBeInTheDocument();
  });
});
