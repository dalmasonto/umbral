import { useCallback, useEffect, useEffectEvent, useRef } from "react";
import { focusIsFree } from "@/components/use-focus-return";
import type { BulkTarget } from "@/features/models/selection";

/**
 * Which row of the list as it is now should have focus, once the rows an action removed are gone: the row that took the place of the first
 * one removed (the same position, the next record having moved up into it), else the row above it when that was the last one, else none
 * (`null`: nothing is left to focus). `before` is the page as it stood when the action was asked for, `after` as it stands now. A target
 * with no row on this page (the rows were on another page, or "everything that matches") counts from the top.
 */
export function focusIndexAfterRemoval(before: readonly string[], target: BulkTarget, after: readonly string[]): number | null {
  if (after.length === 0) return null;
  const first = "ids" in target ? before.findIndex((id) => target.ids.includes(id)) : -1;
  return Math.min(Math.max(first, 0), after.length - 1);
}

/**
 * What to focus for one row of the list under `root`, named by its position or by its record's id: the row's name link when it has one (a
 * first column of a kind that is not a link has none), else the row itself. Null when there is no such row.
 */
export function rowFocusTarget(root: ParentNode | null, row: number | string): HTMLElement | null {
  const rows = root ? [...root.querySelectorAll<HTMLElement>("[data-row]")] : [];
  const found = typeof row === "number" ? rows[row] : rows.find((element) => element.dataset["rowId"] === row);
  return found?.querySelector<HTMLElement>("[data-row-name]") ?? found ?? null;
}

/** Focus the `index`th row of the list under `root` (see `rowFocusTarget`); false when there is none. */
export function focusRowAt(root: ParentNode | null, index: number): boolean {
  const target = rowFocusTarget(root, index);
  target?.focus();
  return target !== null;
}

const sameIds = (a: readonly string[], b: readonly string[]) => a.length === b.length && a.every((id, index) => id === b[index]);

interface Expected {
  before: readonly string[];
  target: BulkTarget;
  scope: string;
}

/**
 * Keeps focus on the list after a delete. A person who deletes a row (from its menu, from the bulk bar, from the record's sheet) has
 * focus on the control that did it, and that control leaves with the row, so focus falls to the page and a keyboard user starts again
 * from the top. Call the returned function when the delete has succeeded, with the ids on the page as the action was asked for and what
 * it ran on: the next time the list is drawn with other rows, focus goes where `focusIndexAfterRemoval` says, unless a person has put it
 * somewhere themselves (`focusIsFree`). `place.row` focuses the row at an index, `place.empty` is what to focus when no row is left.
 * `scope` names the result set (search, filters, sort, tab): an expectation made in one is dropped in another, so it never fires on a
 * list the person has since left. `ids` is `undefined` while the list has no data, and nothing happens then.
 */
export function useFocusAfterRemoval({
  ids,
  scope,
  place,
}: {
  ids: readonly string[] | undefined;
  scope: string;
  place: { row: (index: number) => void; empty: () => void };
}) {
  const expected = useRef<Expected | null>(null);
  const placeFocus = useEffectEvent((index: number | null) => (index === null ? place.empty() : place.row(index)));

  useEffect(() => {
    const waiting = expected.current;
    if (!waiting || !ids) return;
    if (waiting.scope !== scope) {
      expected.current = null;
      return;
    }
    // The list has not been drawn again since the action: wait for the rows that no longer include the removed ones.
    if (sameIds(waiting.before, ids)) return;
    expected.current = null;
    if (focusIsFree(document.activeElement)) placeFocus(focusIndexAfterRemoval(waiting.before, waiting.target, ids));
  }, [ids, scope]);

  return useCallback((before: readonly string[], target: BulkTarget) => {
    expected.current = { before, target, scope };
  }, [scope]);
}
