import type { KeyboardEvent, MouseEvent, ReactNode } from "react";
import { Link } from "react-router";
import { Icon } from "@/components/icon";
import { Checkbox } from "@/components/ui/checkbox";
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from "@/components/ui/table";
import type { ListColumn } from "@/lib/api-types";
import { cn } from "@/lib/utils";
import { isSelected, type Selection } from "@/features/models/selection";
import type { Density } from "@/features/models/table-prefs";

export type SortState = { key: string | null; order: "asc" | "desc" };
export type Row = Record<string, unknown>;

export interface DataTableProps {
  /** The columns to show, already filtered by the user's column choices. */
  columns: ListColumn[];
  rows: Row[];
  pk: string;
  selection: Selection;
  sort: SortState;
  /** Asked for the next sort of a column; the table does not sort, the server does. */
  onSort: (key: string) => void;
  density: Density;
  /** The previous page is still showing while the next loads. */
  stale?: boolean;
  /** The row whose record is open in the Sheet, so it can be marked. */
  activeId?: string | undefined;
  caption: string;
  renderCell: (row: Row, column: ListColumn) => ReactNode;
  /** The trailing "⋯" menu of a row's actions. */
  renderRowActions?: (row: Row) => ReactNode;
  /** A link target for the first column, so opening a record works for the keyboard and middle-click too. */
  rowHref?: (row: Row) => string;
  rowLabel: (row: Row) => string;
  onOpen: (row: Row, mode: "preview" | "edit") => void;
  /** Called as the page's selection toggles, with the ids on this page (to complete a partial selection). */
  pageIds: string[];
  onToggleRow: (id: string) => void;
  onTogglePage: () => void;
}

const ALIGN = { left: "text-left", right: "text-right", center: "text-center" } as const;

/** Where a click is the control's own, and must not also open the row. */
const INTERACTIVE = "a, button, input, label, [role=checkbox], [role=menuitem], [data-no-row-open]";

/** A first column of these kinds is wrapped in a link; the others (relations, files, ...) contain links already. */
const LINKABLE_KINDS = new Set(["text", "number", "select", "date", "datetime-local", "textarea"]);

function SortIcon({ active, order }: { active: boolean; order: "asc" | "desc" }) {
  if (!active) return <Icon name="arrow-up-down" className="size-3 text-muted-foreground/60" />;
  return <Icon name={order === "asc" ? "arrow-up" : "arrow-down"} className="size-3" />;
}

export function DataTable(props: DataTableProps) {
  const { columns, rows, pk, selection, sort, density, stale, activeId, caption } = props;
  const pageSelected = props.pageIds.length > 0 && props.pageIds.every((id) => isSelected(selection, id));
  const someSelected = !pageSelected && props.pageIds.some((id) => isSelected(selection, id));
  const cellPad = density === "compact" ? "py-1.5" : "py-3";

  const openFromClick = (row: Row) => (event: MouseEvent) => {
    if ((event.target as HTMLElement).closest(INTERACTIVE)) return;
    props.onOpen(row, "preview");
  };
  const openFromKey = (row: Row) => (event: KeyboardEvent) => {
    // Only when the row itself has focus: a key pressed inside a control belongs to the control.
    if (event.target !== event.currentTarget) return;
    if (event.key === "Enter") {
      event.preventDefault();
      props.onOpen(row, "preview");
    } else if (event.key === "e" && !event.metaKey && !event.ctrlKey && !event.altKey) {
      event.preventDefault();
      props.onOpen(row, "edit");
    }
  };

  return (
    <div className={cn("overflow-x-auto transition-opacity", stale && "opacity-60")} aria-busy={stale || undefined}>
      <Table>
        <caption className="sr-only">{caption}</caption>
        <TableHeader>
          <TableRow className="hover:bg-transparent">
            <TableHead className="w-10">
              <Checkbox
                aria-label="Select all rows on this page"
                checked={pageSelected ? true : someSelected ? "indeterminate" : false}
                onCheckedChange={() => props.onTogglePage()}
              />
            </TableHead>
            {columns.map((column) => {
              const active = sort.key === column.key;
              return (
                <TableHead
                  key={column.key}
                  className={cn("whitespace-nowrap", ALIGN[column.align])}
                  aria-sort={active ? (sort.order === "asc" ? "ascending" : "descending") : column.sortable ? "none" : undefined}
                >
                  {column.sortable ? (
                    <button
                      type="button"
                      onClick={() => props.onSort(column.key)}
                      className={cn(
                        "inline-flex items-center gap-1 rounded-sm hover:text-foreground focus-visible:outline-2 focus-visible:outline-ring",
                        column.align === "right" && "flex-row-reverse",
                      )}
                    >
                      {column.label}
                      <SortIcon active={active} order={sort.order} />
                    </button>
                  ) : (
                    column.label
                  )}
                </TableHead>
              );
            })}
            {props.renderRowActions && (
              <TableHead className="w-10">
                <span className="sr-only">Actions</span>
              </TableHead>
            )}
          </TableRow>
        </TableHeader>
        <TableBody>
          {rows.map((row) => {
            const id = String(row[pk]);
            const selected = isSelected(selection, id);
            return (
              <TableRow
                key={id}
                tabIndex={0}
                data-state={selected ? "selected" : undefined}
                aria-current={activeId === id ? "true" : undefined}
                aria-label={props.rowLabel(row)}
                className={cn("cursor-pointer focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-ring", activeId === id && "bg-accent/60")}
                onClick={openFromClick(row)}
                onKeyDown={openFromKey(row)}
              >
                <TableCell className={cellPad}>
                  <Checkbox
                    aria-label={`Select ${props.rowLabel(row)}`}
                    checked={selected}
                    onCheckedChange={() => props.onToggleRow(id)}
                  />
                </TableCell>
                {columns.map((column, index) => {
                  const content = props.renderCell(row, column);
                  const href = props.rowHref?.(row);
                  const wrap = index === 0 && href !== undefined && LINKABLE_KINDS.has(column.kind) && row[column.key] != null;
                  return (
                    <TableCell key={column.key} className={cn(cellPad, ALIGN[column.align])}>
                      {wrap ? (
                        <Link to={href} className="font-medium underline-offset-4 hover:underline">
                          {content}
                        </Link>
                      ) : (
                        content
                      )}
                    </TableCell>
                  );
                })}
                {props.renderRowActions && <TableCell className={cn(cellPad, "text-right")}>{props.renderRowActions(row)}</TableCell>}
              </TableRow>
            );
          })}
        </TableBody>
      </Table>
    </div>
  );
}
