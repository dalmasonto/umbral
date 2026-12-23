import { render, screen, within } from "@testing-library/react";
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
