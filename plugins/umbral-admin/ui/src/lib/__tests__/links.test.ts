import { describe, expect, it } from "vitest";
import { entityPath, parseSheetState, paths, safeNext, sheetSearch, withSheet } from "../links";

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

  it("follows the server's target for a model: its list, the audit log, or (for none) nowhere", () => {
    expect(entityPath({ kind: "model", table: "post", target: "model" })).toBe("/models/post");
    expect(entityPath({ kind: "model", table: "event_trail", target: "audit" })).toBe("/system/audit");
    // A reference with no page is drawn without a link, so asking for its URL is a bug, not a quiet "/models/x".
    expect(() => entityPath({ kind: "model", table: "event_log", target: "none" })).toThrow(/no page to link to/);
  });

  it("sends a record of the audit trail to its entry in the log, and a record with no page nowhere", () => {
    expect(entityPath({ kind: "record", table: "event_trail", id: 41, target: "audit" })).toBe("/system/audit?entry=41");
    expect(entityPath({ kind: "record", table: "post", id: 7, target: "model" })).toBe("/models/post?record=7");
    expect(() => entityPath({ kind: "record", table: "event_log", id: 5, target: "none" })).toThrow(/no page to link to/);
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

describe("safeNext (the post-login redirect comes from the URL, so it is untrusted)", () => {
  it("keeps an in-app path, with its query", () => {
    expect(safeNext("/models/post?record=7&mode=edit")).toBe("/models/post?record=7&mode=edit");
    expect(safeNext("/views/reports/sales")).toBe("/views/reports/sales");
  });

  it.each([
    ["nothing", null],
    ["an empty string", ""],
    ["an absolute URL", "https://evil.example/phish"],
    ["a protocol-relative URL", "//evil.example"],
    ["a backslash trick", "/\\evil.example"],
    ["a relative path", "models/post"],
    ["a control character", "/models/post\r\nSet-Cookie: x=1"],
    ["the login screen itself", "/login"],
    ["the login screen with its own next", "/login?next=/models/post"],
  ])("falls back to home for %s", (_name, raw) => {
    expect(safeNext(raw)).toBe("/");
  });
});

describe("withSheet", () => {
  it("opens a record over the list without disturbing the list's own parameters", () => {
    const next = withSheet(new URLSearchParams("search=ada&page=3&filter_status=active"), { mode: "edit", record: "7" });
    expect(next.get("record")).toBe("7");
    expect(next.get("mode")).toBe("edit");
    expect(next.get("search")).toBe("ada");
    expect(next.get("page")).toBe("3");
    expect(next.get("filter_status")).toBe("active");
  });

  it("switches the open record's mode, and closes it, leaving the list as it was", () => {
    const open = new URLSearchParams("page=3&record=7");
    expect(withSheet(open, { mode: "edit", record: "7" }).toString()).toBe("page=3&record=7&mode=edit");
    expect(withSheet(new URLSearchParams("page=3&record=7&mode=edit"), null).toString()).toBe("page=3");
  });

  it("opens the create form with no record", () => {
    expect(withSheet(new URLSearchParams("record=7"), { mode: "create" }).toString()).toBe("mode=create");
  });
});
