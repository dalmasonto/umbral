import { describe, expect, it } from "vitest";
import { entityPath, parseSheetState, paths, sheetSearch } from "../links";

describe("path builders", () => {
  it("encode every dynamic segment", () => {
    expect(paths.model("blog post")).toBe("/models/blog%20post");
    expect(paths.recordPage("post", "a/b")).toBe("/models/post/a%2Fb");
    expect(paths.view("reports/sales q1")).toBe("/views/reports/sales%20q1");
  });

  it("opens a record in the Sheet over its list; preview is the default, edit and create are explicit", () => {
    expect(paths.record("post", 7)).toBe("/models/post?record=7");
    expect(paths.record("post", 7, "edit")).toBe("/models/post?record=7&mode=edit");
    expect(paths.create("post")).toBe("/models/post?mode=create");
  });

  it("keeps ids that need escaping intact through a round trip", () => {
    const url = new URL(paths.record("post", "a b&c=d"), "http://x");
    expect(parseSheetState(url.searchParams)).toEqual({ mode: "preview", record: "a b&c=d" });
  });
});

describe("entityPath", () => {
  it("maps each kind of reference to its URL", () => {
    expect(entityPath({ kind: "model", table: "post" })).toBe("/models/post");
    expect(entityPath({ kind: "record", table: "post", id: 7 })).toBe("/models/post?record=7");
    expect(entityPath({ kind: "record", table: "post", id: 7, mode: "edit" })).toBe("/models/post?record=7&mode=edit");
    expect(entityPath({ kind: "view", path: "reports/sales" })).toBe("/views/reports/sales");
  });
});

describe("the Sheet's URL state", () => {
  const parse = (search: string) => parseSheetState(new URLSearchParams(search));

  it("reads preview, edit and create", () => {
    expect(parse("record=7")).toEqual({ mode: "preview", record: "7" });
    expect(parse("record=7&mode=preview")).toEqual({ mode: "preview", record: "7" });
    expect(parse("record=7&mode=edit")).toEqual({ mode: "edit", record: "7" });
    expect(parse("mode=create")).toEqual({ mode: "create" });
  });

  it("is closed when the URL asks for no Sheet, or for something malformed", () => {
    expect(parse("")).toBeNull();
    expect(parse("page=2")).toBeNull();
    expect(parse("record=")).toBeNull();
    expect(parse("mode=edit")).toBeNull(); // edit without a record
    expect(parse("record=7&mode=banana")).toBeNull();
    expect(parse("record=7&mode=create")).toBeNull(); // create has no record
  });

  it("serializes back to the same state", () => {
    for (const state of [
      { mode: "preview", record: "7" },
      { mode: "edit", record: "7" },
      { mode: "create" },
    ] as const) {
      expect(parseSheetState(new URLSearchParams(sheetSearch(state)))).toEqual(state);
    }
  });
});
