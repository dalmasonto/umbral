import { afterEach, describe, expect, it } from "vitest";
import { focusIsFree } from "@/components/use-focus-return";
import { focusIndexAfterRemoval, focusRowAt, rowFocusTarget } from "@/features/models/use-focus-after-removal";

const PAGE = ["a", "b", "c", "d", "e"];

describe("which row takes focus once rows were deleted", () => {
  it("is the row that took the deleted row's place: the same position, the next record having moved up", () => {
    // `c` was deleted: `d` is now third.
    expect(focusIndexAfterRemoval(PAGE, { ids: ["c"] }, ["a", "b", "d", "e"])).toBe(2);
    // The first row: the new first row.
    expect(focusIndexAfterRemoval(PAGE, { ids: ["a"] }, ["b", "c", "d", "e"])).toBe(0);
  });

  it("is the row above when the deleted row was the last one", () => {
    expect(focusIndexAfterRemoval(PAGE, { ids: ["e"] }, ["a", "b", "c", "d"])).toBe(3);
  });

  it("is the row above the first of several deleted rows that were the last ones", () => {
    expect(focusIndexAfterRemoval(PAGE, { ids: ["d", "e"] }, ["a", "b", "c"])).toBe(2);
  });

  it("counts from the first deleted row, wherever the others were", () => {
    // `b` and `d` deleted: `c` took `b`'s place.
    expect(focusIndexAfterRemoval(PAGE, { ids: ["d", "b"] }, ["a", "c", "e"])).toBe(1);
  });

  it("is a row that came up from the next page when the page was full", () => {
    // `c` deleted, and `f` from the next page joined at the bottom: the row at the same position is still `d`.
    expect(focusIndexAfterRemoval(PAGE, { ids: ["c"] }, ["a", "b", "d", "e", "f"])).toBe(2);
  });

  it("is nothing when no row is left", () => {
    expect(focusIndexAfterRemoval(["a"], { ids: ["a"] }, [])).toBeNull();
    expect(focusIndexAfterRemoval(PAGE, { all_matching: { search: "", filters: {}, trash: false } }, [])).toBeNull();
  });

  it("is the top of the list when the deleted rows were on another page, or were everything that matched", () => {
    expect(focusIndexAfterRemoval(PAGE, { ids: ["zz"] }, ["a", "b", "c", "d", "e"])).toBe(0);
    expect(focusIndexAfterRemoval(PAGE, { all_matching: { search: "x", filters: {}, trash: false } }, ["q", "r"])).toBe(0);
  });
});

describe("when focus may be taken", () => {
  afterEach(() => {
    document.body.innerHTML = "";
  });
  const mount = (html: string) => {
    document.body.innerHTML = html;
    return document.body.firstElementChild as HTMLElement;
  };

  it("is free on the page itself, or when nothing has it", () => {
    expect(focusIsFree(document.body)).toBe(true);
    expect(focusIsFree(null)).toBe(true);
  });

  it("is free inside a dialog or sheet that is leaving, and not inside one that is open", () => {
    const leaving = mount('<div role="alertdialog" data-state="closed"><button>Delete</button></div>');
    expect(focusIsFree(leaving.querySelector("button"))).toBe(true);
    const sheet = mount('<div role="dialog" data-state="closed"><button>Delete</button></div>');
    expect(focusIsFree(sheet.querySelector("button"))).toBe(true);
    const open = mount('<div role="alertdialog" data-state="open"><button>Delete</button></div>');
    expect(focusIsFree(open.querySelector("button"))).toBe(false);
  });

  it("is not free on a control a person chose, and a closed thing that is not a dialog does not free it", () => {
    const search = mount('<input aria-label="Search" />');
    expect(focusIsFree(search)).toBe(false);
    const collapsed = mount('<div data-state="closed"><button>More</button></div>');
    expect(focusIsFree(collapsed.querySelector("button"))).toBe(false);
  });
});

describe("focusing a row of the list", () => {
  afterEach(() => {
    document.body.innerHTML = "";
  });

  it("goes to the row's name link, and to the row itself when its first column is not a link", () => {
    document.body.innerHTML =
      '<div id="list"><table><tbody>' +
      '<tr data-row tabindex="0"><td><a data-row-name href="/a">A</a> <a href="/other">Other</a></td></tr>' +
      '<tr data-row tabindex="0" id="plain"><td>No link here <a href="/other">Other</a></td></tr>' +
      "</tbody></table></div>";
    const root = document.getElementById("list")!;
    expect(focusRowAt(root, 0)).toBe(true);
    expect(document.activeElement?.getAttribute("href")).toBe("/a");
    expect(focusRowAt(root, 1)).toBe(true);
    expect(document.activeElement).toBe(document.getElementById("plain"));
  });

  it("finds a row by its record's id as well as by its position", () => {
    document.body.innerHTML =
      '<div id="list"><table><tbody>' +
      '<tr data-row data-row-id="7" tabindex="0"><td><a data-row-name href="/seven">Seven</a></td></tr>' +
      '<tr data-row data-row-id="9" tabindex="0" id="nine"><td>Nine, no link</td></tr>' +
      "</tbody></table></div>";
    const root = document.getElementById("list")!;
    expect(rowFocusTarget(root, "7")?.getAttribute("href")).toBe("/seven");
    expect(rowFocusTarget(root, "9")).toBe(document.getElementById("nine"));
    expect(rowFocusTarget(root, "8")).toBeNull();
  });

  it("says so when there is no such row", () => {
    document.body.innerHTML = '<div id="list"></div>';
    expect(focusRowAt(document.getElementById("list"), 0)).toBe(false);
    expect(focusRowAt(null, 0)).toBe(false);
  });
});
