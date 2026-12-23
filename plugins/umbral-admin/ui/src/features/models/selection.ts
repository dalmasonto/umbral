/**
 * Which rows are selected for a bulk action. Two shapes, because the table only ever holds one page:
 *
 * - `ids`: these rows (possibly from several pages, as the user ticked them).
 * - `all-matching`: EVERY row the current search and filters match, on every page ("Select all 2,814 that match").
 *
 * The server can run an action over `{ids}` or over `{all_matching: <the filters>}`, but not over "all matching
 * except these", so unticking a row while `all-matching` is on cannot keep the rest of the result set selected.
 * It falls back to the rows of the current page, minus that one.
 */
export type Selection = { kind: "ids"; ids: ReadonlySet<string> } | { kind: "all-matching" };

export const EMPTY_SELECTION: Selection = { kind: "ids", ids: new Set() };

export const clearSelection = (): Selection => EMPTY_SELECTION;
export const selectAllMatching = (): Selection => ({ kind: "all-matching" });

export function isSelected(selection: Selection, id: string): boolean {
  return selection.kind === "all-matching" || selection.ids.has(id);
}

/** How many rows the selection stands for; `total` is the size of the whole result set. */
export function selectionCount(selection: Selection, total: number): number {
  return selection.kind === "all-matching" ? total : selection.ids.size;
}

export function toggleRow(selection: Selection, id: string, pageIds: readonly string[]): Selection {
  if (selection.kind === "all-matching") {
    return { kind: "ids", ids: new Set(pageIds.filter((other) => other !== id)) };
  }
  const ids = new Set(selection.ids);
  if (ids.has(id)) ids.delete(id);
  else ids.add(id);
  return { kind: "ids", ids };
}

/** The header checkbox: tick every row of this page, or untick them all if they are all ticked already. */
export function togglePage(selection: Selection, pageIds: readonly string[]): Selection {
  if (selection.kind === "all-matching") return EMPTY_SELECTION;
  const ids = new Set(selection.ids);
  if (pageIds.length > 0 && pageIds.every((id) => ids.has(id))) {
    for (const id of pageIds) ids.delete(id);
  } else {
    for (const id of pageIds) ids.add(id);
  }
  return { kind: "ids", ids };
}

export interface MatchQuery {
  search: string;
  filters: Record<string, string[]>;
  trash: boolean;
}

/** What an action is told to run over. */
export type BulkTarget = { ids: string[] } | { all_matching: MatchQuery };

export function bulkTarget(selection: Selection, query: MatchQuery): BulkTarget {
  return selection.kind === "all-matching" ? { all_matching: query } : { ids: [...selection.ids] };
}
