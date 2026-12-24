import { useRef, type KeyboardEvent, type MouseEvent, type ReactNode } from "react";
import { Link } from "react-router";
import { Icon } from "@/components/icon";
import { TEXT_LINK } from "@/components/entity-link";
import { Checkbox } from "@/components/ui/checkbox";
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from "@/components/ui/table";
import type { ListColumn } from "@/lib/api-types";
import { MD_UP, useMediaQuery } from "@/lib/use-media-query";
import { cn } from "@/lib/utils";
import { isSelected, type Selection } from "@/features/models/selection";
import { useScrollEdges } from "@/features/models/use-scroll-edges";
import type { Density } from "@/lib/api-types";

export type SortState = { key: string | null; order: "asc" | "desc" };
export type Row = Record<string, unknown>;

export interface DataTableProps {
  /** The columns to show, already filtered by the user's column choices. */
  columns: ListColumn[];
  rows: Row[];
  pk: string;
  selection: Selection;
  /**
   * Whether rows can be ticked. A list offers it only when there is something to do to several rows at once (`bulkActionsFor`): a read-only
   * model, or a person who may only view, would get tick boxes that lead to a bar offering "Clear". Defaults to true.
   */
  selectable?: boolean;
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

/** Below `md` a row is a card: the same checkbox and actions menu, the first column as its title, one choice as a badge, then a few details. */
function CardList(props: DataTableProps & { pageSelected: boolean; someSelected: boolean; onOpenRow: (row: Row) => (event: MouseEvent) => void; onKeyRow: (row: Row) => (event: KeyboardEvent) => void }) {
  const { columns, rows, pk, selection, stale, activeId, caption } = props;
  const selectable = props.selectable ?? true;
  const [first, ...others] = columns;
  const badge = others.find((column) => column.kind === "select");
  const details = others.filter((column) => column !== badge && column.kind !== "json").slice(0, 4);
  return (
    <div className={cn("transition-opacity", stale && "opacity-60")} aria-busy={stale || undefined}>
      {selectable && (
        <label className="flex items-center gap-2.5 bg-muted/40 px-3 py-2 text-xs font-medium text-muted-foreground">
          <Checkbox
            aria-label="Select all rows on this page"
            checked={props.pageSelected ? true : props.someSelected ? "indeterminate" : false}
            onCheckedChange={() => props.onTogglePage()}
          />
          {caption}
        </label>
      )}
      <ul aria-label={caption}>
        {rows.map((row) => {
          const id = String(row[pk]);
          const selected = isSelected(selection, id);
          const href = props.rowHref?.(row);
          const title = first ? props.renderCell(row, first) : null;
          const link = first && href !== undefined && LINKABLE_KINDS.has(first.kind) && row[first.key] != null;
          return (
            <li
              key={id}
              data-row
              data-row-id={id}
              tabIndex={0}
              data-state={selected ? "selected" : undefined}
              aria-current={activeId === id ? "true" : undefined}
              aria-label={props.rowLabel(row)}
              onClick={props.onOpenRow(row)}
              onKeyDown={props.onKeyRow(row)}
              className={cn(
                "cursor-pointer space-y-2 border-t border-border p-3 focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-ring",
                (selected || activeId === id) && "bg-muted/60",
              )}
            >
              <div className="flex items-center gap-2.5">
                {selectable && <Checkbox aria-label={`Select ${props.rowLabel(row)}`} checked={selected} onCheckedChange={() => props.onToggleRow(id)} />}
                <div className="min-w-0 flex-1 text-sm font-medium">
                  {link ? (
                    <Link to={href} data-row-name className={TEXT_LINK}>
                      {title}
                    </Link>
                  ) : (
                    title
                  )}
                </div>
                {badge && <div className="shrink-0">{props.renderCell(row, badge)}</div>}
                {props.renderRowActions?.(row)}
              </div>
              {details.length > 0 && (
                <dl className={cn("grid grid-cols-2 gap-x-3 gap-y-1 text-xs", selectable && "pl-6")}>
                  {details.map((column) => (
                    <div key={column.key} className="min-w-0">
                      <dt className="text-muted-foreground">{column.label}</dt>
                      <dd className="truncate text-sm">{props.renderCell(row, column)}</dd>
                    </div>
                  ))}
                </dl>
              )}
            </li>
          );
        })}
      </ul>
    </div>
  );
}

/**
 * What a pinned cell wears. It is opaque (the card colour) so the columns that scroll under it do not show through, and it
 * takes on its row's tint (hover, selected, open) by mixing that tint into the card colour, since the row's own tint is
 * translucent and a cell's background would otherwise hide it.
 */
const PINNED =
  "sticky z-10 bg-card group-hover/row:bg-[color-mix(in_oklab,var(--card),var(--muted)_50%)] group-data-[state=selected]/row:bg-muted group-aria-[current=true]/row:bg-[color-mix(in_oklab,var(--card),var(--accent)_60%)]";
/** The checkbox column is this wide, and the first column is pinned right after it. */
const CHECKBOX_WIDTH = "w-10 min-w-10 max-w-10";
/**
 * The actions column holds two 28px buttons (the pencil and the "⋯", `ROW_ACTION_BUTTON`) between two 8px paddings: 72px, in 80.
 * Any narrower and the last button hangs out of the pinned cell, past the table's edge, where a click lands on the page behind.
 */
export const ACTIONS_WIDTH = "w-20 min-w-20 max-w-20";

export function DataTable(props: DataTableProps) {
  const { columns, rows, pk, selection, sort, density, stale, activeId, caption } = props;
  const selectable = props.selectable ?? true;
  // The first column is pinned after the checkbox column (40px), or at the edge when there is none.
  const firstLeft = selectable ? "left-10" : "left-0";
  const wide = useMediaQuery(MD_UP);
  const pageSelected = props.pageIds.length > 0 && props.pageIds.every((id) => isSelected(selection, id));
  const someSelected = !pageSelected && props.pageIds.some((id) => isSelected(selection, id));
  const cellPad = density === "compact" ? "py-1.5" : "py-3";
  const tableRef = useRef<HTMLTableElement>(null);
  const edges = useScrollEdges(tableRef, '[data-slot="table-container"]');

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

  if (!wide) {
    return <CardList {...props} pageSelected={pageSelected} someSelected={someSelected} onOpenRow={openFromClick} onKeyRow={openFromKey} />;
  }

  return (
    <div className={cn("overflow-x-auto transition-opacity", stale && "opacity-60")} aria-busy={stale || undefined}>
      <Table ref={tableRef}>
        <caption className="sr-only">{caption}</caption>
        <TableHeader>
          <TableRow className="group/row hover:bg-transparent">
            {selectable && (
              <TableHead className={cn(CHECKBOX_WIDTH, "sticky left-0 z-10 bg-card")}>
                <Checkbox
                  aria-label="Select all rows on this page"
                  checked={pageSelected ? true : someSelected ? "indeterminate" : false}
                  onCheckedChange={() => props.onTogglePage()}
                />
              </TableHead>
            )}
            {columns.map((column, index) => {
              const active = sort.key === column.key;
              return (
                <TableHead
                  key={column.key}
                  className={cn("whitespace-nowrap", ALIGN[column.align], index === 0 && cn("sticky z-10 bg-card", firstLeft, edges.start && "border-r border-border"))}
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
              <TableHead className={cn(ACTIONS_WIDTH, "sticky right-0 z-10 bg-card", edges.end && "border-l border-border")}>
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
                data-row
                data-row-id={id}
                tabIndex={0}
                data-state={selected ? "selected" : undefined}
                aria-current={activeId === id ? "true" : undefined}
                aria-label={props.rowLabel(row)}
                className={cn("group/row cursor-pointer focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-ring", activeId === id && "bg-accent/60")}
                onClick={openFromClick(row)}
                onKeyDown={openFromKey(row)}
              >
                {selectable && (
                  <TableCell className={cn(cellPad, CHECKBOX_WIDTH, PINNED, "left-0")}>
                    <Checkbox
                      aria-label={`Select ${props.rowLabel(row)}`}
                      checked={selected}
                      onCheckedChange={() => props.onToggleRow(id)}
                    />
                  </TableCell>
                )}
                {columns.map((column, index) => {
                  const content = props.renderCell(row, column);
                  const href = props.rowHref?.(row);
                  const wrap = index === 0 && href !== undefined && LINKABLE_KINDS.has(column.kind) && row[column.key] != null;
                  return (
                    <TableCell key={column.key} className={cn(cellPad, ALIGN[column.align], index === 0 && cn(PINNED, firstLeft, edges.start && "border-r border-border"))}>
                      {wrap ? (
                        <Link to={href} data-row-name className={cn(TEXT_LINK, "font-medium")}>
                          {content}
                        </Link>
                      ) : (
                        content
                      )}
                    </TableCell>
                  );
                })}
                {props.renderRowActions && (
                  <TableCell className={cn(cellPad, "text-right", ACTIONS_WIDTH, PINNED, "right-0", edges.end && "border-l border-border")}>{props.renderRowActions(row)}</TableCell>
                )}
              </TableRow>
            );
          })}
        </TableBody>
      </Table>
    </div>
  );
}
