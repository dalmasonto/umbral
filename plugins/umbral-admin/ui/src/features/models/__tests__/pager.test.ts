import { describe, expect, it } from "vitest";
import { pageRange, pageWindow } from "../pager";

describe("pageWindow", () => {
  it("shows every page when there are few", () => {
    expect(pageWindow(1, 1)).toEqual([1]);
    expect(pageWindow(3, 7)).toEqual([1, 2, 3, 4, 5, 6, 7]);
  });

  it("keeps the first and last pages and a window around the current one", () => {
    expect(pageWindow(1, 100)).toEqual([1, 2, 3, 4, 5, "…", 100]);
    expect(pageWindow(4, 100)).toEqual([1, 2, 3, 4, 5, "…", 100]);
    expect(pageWindow(50, 100)).toEqual([1, "…", 49, 50, 51, "…", 100]);
    expect(pageWindow(97, 100)).toEqual([1, "…", 96, 97, 98, 99, 100]);
    expect(pageWindow(100, 100)).toEqual([1, "…", 96, 97, 98, 99, 100]);
  });
});

describe("pageRange", () => {
  it("says which rows are showing", () => {
    expect(pageRange(1, 25, 6706)).toEqual({ from: 1, to: 25 });
    expect(pageRange(3, 25, 6706)).toEqual({ from: 51, to: 75 });
    expect(pageRange(269, 25, 6706)).toEqual({ from: 6701, to: 6706 }); // the last page is short
  });

  it("is empty when there is nothing", () => {
    expect(pageRange(1, 25, 0)).toEqual({ from: 0, to: 0 });
  });
});
