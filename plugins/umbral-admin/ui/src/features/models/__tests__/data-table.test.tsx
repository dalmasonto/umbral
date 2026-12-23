import { act, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useState } from "react";
import { MemoryRouter } from "react-router";
import { describe, expect, it, vi } from "vitest";
import type { ListColumn } from "@/lib/api-types";
import { DataTable, type Row, type SortState } from "../data-table";
import { EMPTY_SELECTION, selectAllMatching, togglePage, toggleRow, type Selection } from "../selection";

const columns: ListColumn[] = [
  { key: "title", label: "Title", type: "text", kind: "text", sortable: true, align: "left", width: null },
  { key: "seats", label: "Seats", type: "integer", kind: "number", sortable: true, align: "right", width: null },
  { key: "notes", label: "Notes", type: "text", kind: "text", sortable: false, align: "left", width: null },
];
const rows: Row[] = [
  { id: 1, title: "Alpha", seats: 14, notes: "a" },
  { id: 2, title: "Beta", seats: 28, notes: "b" },
  { id: 3, title: "Gamma", seats: 6, notes: "c" },
];
const pageIds = rows.map((r) => String(r.id));

function Harness({
  initial = EMPTY_SELECTION,
  sort = { key: null, order: "asc" },
  onOpen = () => {},
  onSort = () => {},
  withActions = false,
  activeId,
  stale,
}: {
  initial?: Selection;
  sort?: SortState;
  onOpen?: (row: Row, mode: "preview" | "edit") => void;
  onSort?: (key: string) => void;
  withActions?: boolean;
  activeId?: string;
  stale?: boolean;
}) {
  const [selection, setSelection] = useState<Selection>(initial);
  return (
    <MemoryRouter basename="/staff/app" initialEntries={["/staff/app/"]}>
      <DataTable
        columns={columns}
        rows={rows}
        pk="id"
        selection={selection}
        sort={sort}
        onSort={onSort}
        density="comfortable"
        caption="Memberships"
        activeId={activeId}
        stale={stale}
        renderCell={(row, column) => String(row[column.key])}
        renderRowActions={withActions ? (row) => <button>Menu for {String(row.title)}</button> : undefined}
        rowHref={(row) => `/models/membership?record=${String(row.id)}`}
        rowLabel={(row) => String(row.title)}
        onOpen={onOpen}
        pageIds={pageIds}
        onToggleRow={(id) => setSelection((s) => toggleRow(s, id, pageIds))}
        onTogglePage={() => setSelection((s) => togglePage(s, pageIds))}
      />
    </MemoryRouter>
  );
}

describe("selection", () => {
  it("ticks a row, and the header checkbox becomes indeterminate", async () => {
    render(<Harness />);
    await userEvent.click(screen.getByRole("checkbox", { name: "Select Beta" }));
    expect(screen.getByRole("checkbox", { name: "Select Beta" })).toBeChecked();
    expect(screen.getByRole("checkbox", { name: "Select all rows on this page" })).toHaveAttribute("aria-checked", "mixed");
  });

  it("the header checkbox ticks the whole page, then unticks it", async () => {
    render(<Harness />);
    const header = screen.getByRole("checkbox", { name: "Select all rows on this page" });
    await userEvent.click(header);
    for (const title of ["Alpha", "Beta", "Gamma"]) expect(screen.getByRole("checkbox", { name: `Select ${title}` })).toBeChecked();
    expect(header).toBeChecked();
    await userEvent.click(header);
    expect(screen.getByRole("checkbox", { name: "Select Alpha" })).not.toBeChecked();
  });

  it("with 'all matching' on, every row shows ticked", () => {
    render(<Harness initial={selectAllMatching()} />);
    expect(screen.getByRole("checkbox", { name: "Select Gamma" })).toBeChecked();
  });

  it("ticking a row does not open it", async () => {
    const onOpen = vi.fn();
    render(<Harness onOpen={onOpen} />);
    await userEvent.click(screen.getByRole("checkbox", { name: "Select Alpha" }));
    expect(onOpen).not.toHaveBeenCalled();
  });
});

describe("sorting", () => {
  it("only sortable columns have a sort button, and every column says how it is sorted", () => {
    render(<Harness sort={{ key: "seats", order: "desc" }} />);
    expect(screen.getByRole("button", { name: "Title" })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Notes" })).not.toBeInTheDocument();
    expect(screen.getByRole("columnheader", { name: "Seats" })).toHaveAttribute("aria-sort", "descending");
    expect(screen.getByRole("columnheader", { name: "Title" })).toHaveAttribute("aria-sort", "none");
    expect(screen.getByRole("columnheader", { name: "Notes" })).not.toHaveAttribute("aria-sort");
  });

  it("asks for a sort when a header is clicked", async () => {
    const onSort = vi.fn();
    render(<Harness onSort={onSort} />);
    await userEvent.click(screen.getByRole("button", { name: "Title" }));
    expect(onSort).toHaveBeenCalledWith("title");
  });
});

describe("opening a record", () => {
  it("a click on the row opens the preview", async () => {
    const onOpen = vi.fn();
    render(<Harness onOpen={onOpen} />);
    await userEvent.click(screen.getByText("14"));
    expect(onOpen).toHaveBeenCalledWith(rows[0], "preview");
  });

  it("Enter on a focused row opens the preview, and e opens edit", async () => {
    const onOpen = vi.fn();
    render(<Harness onOpen={onOpen} />);
    screen.getByRole("row", { name: "Beta" }).focus();
    await userEvent.keyboard("{Enter}");
    expect(onOpen).toHaveBeenLastCalledWith(rows[1], "preview");
    await userEvent.keyboard("e");
    expect(onOpen).toHaveBeenLastCalledWith(rows[1], "edit");
  });

  it("a key pressed inside a control belongs to that control, not the row", async () => {
    const onOpen = vi.fn();
    render(<Harness onOpen={onOpen} withActions />);
    await userEvent.click(screen.getByRole("button", { name: "Menu for Beta" }));
    await userEvent.keyboard("e");
    expect(onOpen).not.toHaveBeenCalled();
  });

  it("the first column is a real link to the record, which does not also open the row twice", async () => {
    const onOpen = vi.fn();
    render(<Harness onOpen={onOpen} />);
    const link = screen.getByRole("link", { name: "Alpha" });
    expect(link).toHaveAttribute("href", "/staff/app/models/membership?record=1");
    await userEvent.click(link);
    expect(onOpen).not.toHaveBeenCalled(); // the link navigates; the row does not also fire
  });

  it("marks the row whose record is open", () => {
    render(<Harness activeId="2" />);
    expect(screen.getByRole("row", { name: "Beta" })).toHaveAttribute("aria-current", "true");
    expect(screen.getByRole("row", { name: "Alpha" })).not.toHaveAttribute("aria-current");
  });
});

describe("structure", () => {
  it("has a caption for assistive tech, right-aligns a numeric column and exposes the actions column", () => {
    render(<Harness withActions />);
    expect(screen.getByRole("table", { name: "Memberships" })).toBeInTheDocument();
    expect(screen.getByRole("columnheader", { name: "Seats" })).toHaveClass("text-right");
    expect(within(screen.getByRole("row", { name: "Alpha" })).getByRole("button", { name: "Menu for Alpha" })).toBeInTheDocument();
    expect(screen.getByRole("columnheader", { name: "Actions" })).toBeInTheDocument();
  });

  it("is marked busy while the next page loads", () => {
    const { container } = render(<Harness stale />);
    expect(container.querySelector("[aria-busy='true']")).toBeInTheDocument();
  });
});

describe("pinned columns", () => {
  const cellsOf = (name: string) => within(screen.getByRole("row", { name })).getAllByRole("cell");
  const headerCells = () => screen.getAllByRole("columnheader");
  /** A scroller that fits nothing, then scrolled: jsdom has no layout, so the geometry is stated. */
  function scrollTo(scroller: HTMLElement, { scrollLeft, clientWidth, scrollWidth }: { scrollLeft: number; clientWidth: number; scrollWidth: number }) {
    Object.defineProperty(scroller, "scrollLeft", { configurable: true, value: scrollLeft });
    Object.defineProperty(scroller, "clientWidth", { configurable: true, value: clientWidth });
    Object.defineProperty(scroller, "scrollWidth", { configurable: true, value: scrollWidth });
    act(() => void scroller.dispatchEvent(new Event("scroll")));
  }

  it("pins the checkbox and the first column left and the actions right, in the header and in every row", () => {
    render(<Harness withActions />);
    const body = cellsOf("Alpha");
    // checkbox, Title, Seats, Notes, actions
    expect(body[0]).toHaveClass("sticky", "left-0");
    expect(body[1]).toHaveClass("sticky", "left-10");
    expect(body[2]).not.toHaveClass("sticky");
    expect(body[3]).not.toHaveClass("sticky");
    expect(body[4]).toHaveClass("sticky", "right-0");
    const head = headerCells();
    expect(head[0]).toHaveClass("sticky", "left-0");
    expect(head[1]).toHaveClass("sticky", "left-10");
    expect(head[4]).toHaveClass("sticky", "right-0");
    // Opaque, so what scrolls under a pinned cell does not show through it.
    for (const cell of [body[0]!, body[1]!, body[4]!, head[0]!, head[1]!, head[4]!]) expect(cell).toHaveClass("bg-card");
  });

  it("without row actions there is nothing to pin on the right", () => {
    render(<Harness />);
    expect(cellsOf("Alpha").some((cell) => cell.classList.contains("right-0"))).toBe(false);
  });

  it("draws a divider only where content is tucked under a pinned column, and not on a table that fits", () => {
    render(<Harness withActions />);
    const scroller = screen.getByRole("table").closest<HTMLElement>('[data-slot="table-container"]')!;
    const left = () => cellsOf("Alpha")[1]!;
    const right = () => cellsOf("Alpha")[4]!;

    // Fits: no divider on either side.
    scrollTo(scroller, { scrollLeft: 0, clientWidth: 900, scrollWidth: 900 });
    expect(left()).not.toHaveClass("border-r");
    expect(right()).not.toHaveClass("border-l");

    // Wider than the card, at the start: more to the right, so a divider before the actions; nothing hidden on the left yet.
    scrollTo(scroller, { scrollLeft: 0, clientWidth: 900, scrollWidth: 1700 });
    expect(left()).not.toHaveClass("border-r");
    expect(right()).toHaveClass("border-l", "border-border");

    // Scrolled into the middle: both.
    scrollTo(scroller, { scrollLeft: 300, clientWidth: 900, scrollWidth: 1700 });
    expect(left()).toHaveClass("border-r", "border-border");
    expect(right()).toHaveClass("border-l");

    // At the far end: content hides under the first column, nothing more on the right.
    scrollTo(scroller, { scrollLeft: 800, clientWidth: 900, scrollWidth: 1700 });
    expect(left()).toHaveClass("border-r");
    expect(right()).not.toHaveClass("border-l");
  });

  it("a pinned cell takes on its row's tint, so a hovered or selected row is not striped by its pinned cells", () => {
    render(<Harness withActions />);
    const first = cellsOf("Alpha")[1]!;
    expect(first.className).toContain("group-hover/row:bg-");
    expect(first.className).toContain("group-data-[state=selected]/row:bg-muted");
    expect(screen.getByRole("row", { name: "Alpha" })).toHaveClass("group/row");
  });
});
