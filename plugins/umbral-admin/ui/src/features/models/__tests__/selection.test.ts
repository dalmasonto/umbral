import { describe, expect, it } from "vitest";
import {
  EMPTY_SELECTION,
  bulkTarget,
  clearSelection,
  isSelected,
  selectAllMatching,
  selectionCount,
  togglePage,
  toggleRow,
} from "../selection";

const page = ["1", "2", "3"];
const ids = (selection: ReturnType<typeof toggleRow>) => (selection.kind === "ids" ? [...selection.ids].sort() : "all-matching");

describe("selecting rows", () => {
  it("toggles one row on and off", () => {
    const one = toggleRow(EMPTY_SELECTION, "2", page);
    expect(ids(one)).toEqual(["2"]);
    expect(ids(toggleRow(one, "2", page))).toEqual([]);
  });

  it("selects the whole page, and deselects it when it is already all selected", () => {
    const all = togglePage(EMPTY_SELECTION, page);
    expect(ids(all)).toEqual(["1", "2", "3"]);
    expect(ids(togglePage(all, page))).toEqual([]);
  });

  it("completes a partly selected page instead of clearing it", () => {
    const some = toggleRow(EMPTY_SELECTION, "1", page);
    expect(ids(togglePage(some, page))).toEqual(["1", "2", "3"]);
  });

  it("keeps rows selected on other pages when this page is toggled", () => {
    const other = toggleRow(EMPTY_SELECTION, "99", ["99"]);
    expect(ids(togglePage(other, page))).toEqual(["1", "2", "3", "99"]);
    expect(ids(togglePage(togglePage(other, page), page))).toEqual(["99"]);
  });
});

describe("select all N that match", () => {
  it("selects every row matching the filters, on every page", () => {
    const all = selectAllMatching();
    expect(isSelected(all, "anything")).toBe(true);
    expect(selectionCount(all, 2814)).toBe(2814);
  });

  it("unticking one row leaves 'all matching' and keeps the rest of THIS page selected", () => {
    // The server cannot be asked for "every match except these", so the selection becomes the page's rows.
    const next = toggleRow(selectAllMatching(), "2", page);
    expect(ids(next)).toEqual(["1", "3"]);
  });

  it("toggling the page while 'all matching' is on clears it", () => {
    expect(ids(togglePage(selectAllMatching(), page))).toEqual([]);
  });

  it("clearing selects nothing", () => {
    expect(clearSelection()).toEqual(EMPTY_SELECTION);
  });
});

describe("counting and targeting", () => {
  it("counts explicit ids, or the whole result set", () => {
    expect(selectionCount(togglePage(EMPTY_SELECTION, page), 2814)).toBe(3);
    expect(selectionCount(selectAllMatching(), 2814)).toBe(2814);
    expect(selectionCount(EMPTY_SELECTION, 2814)).toBe(0);
  });

  it("is sent to an action as ids, or as the filters it was made under", () => {
    expect(bulkTarget(togglePage(EMPTY_SELECTION, page), { filters: { status: ["active"] }, search: "ada", trash: false })).toEqual({
      ids: ["1", "2", "3"],
    });
    expect(bulkTarget(selectAllMatching(), { filters: { status: ["active"] }, search: "ada", trash: false })).toEqual({
      all_matching: { search: "ada", filters: { status: ["active"] }, trash: false },
    });
  });
});
