import { afterEach, describe, expect, it, vi } from "vitest";
import type { ActionResult, ModelAction, RunActionResponse } from "@/lib/api-types";
import type { JsonOrFile } from "@/lib/api";
import { applyActionOutcome, bulkActionsFor, countOf, defaultQuestion, needsConfirm, rowActionsFor, safeRedirect, type ResultEffects } from "../actions";

const action = (key: string, over: Partial<ModelAction> = {}): ModelAction => ({
  key,
  label: key.charAt(0).toUpperCase() + key.slice(1),
  icon: null,
  variant: "default",
  scope: "both",
  confirm: null,
  requires_confirm: false,
  permission: null,
  builtin: false,
  ...over,
});

const catalog = [
  action("view", { scope: "row", builtin: true }),
  action("edit", { scope: "row", builtin: true }),
  action("delete", { scope: "both", builtin: true, variant: "danger" }),
  action("archive", { scope: "both" }),
  action("export", { scope: "bulk" }),
  action("send_reminder", { scope: "row" }),
];

describe("which actions a row or a selection offers", () => {
  it("a row offers what the server listed for exactly that row, and never a bulk-only action", () => {
    const keys = rowActionsFor(catalog, ["view", "edit", "archive", "export"]).map((a) => a.key);
    expect(keys).toEqual(["view", "edit", "archive"]); // `export` is bulk-only; `delete` was not allowed for this row
  });

  it("a row the server listed nothing for offers nothing", () => {
    expect(rowActionsFor(catalog, undefined)).toEqual([]);
    expect(rowActionsFor(catalog, [])).toEqual([]);
  });

  it("a selection offers bulk and both-scoped actions, without the ones that only open a single record", () => {
    expect(bulkActionsFor(catalog).map((a) => a.key)).toEqual(["delete", "archive", "export"]);
  });
});

describe("asking first", () => {
  it("asks when the server says so, when the action has its own question, and ALWAYS before a danger one", () => {
    expect(needsConfirm(action("archive"))).toBe(false);
    expect(needsConfirm(action("archive", { confirm: "Archive these?" }))).toBe(true);
    expect(needsConfirm(action("archive", { requires_confirm: true }))).toBe(true);
    expect(needsConfirm(action("delete", { variant: "danger" }))).toBe(true);
    // Whatever else is missing or wrong: a danger action with no text and no flag still asks.
    expect(needsConfirm(action("purge", { variant: "danger", confirm: null, requires_confirm: false }))).toBe(true);
  });

  it("when the action brought no question, asks one short question: the label, and how many for a selection", () => {
    expect(defaultQuestion(action("delete", { label: "Delete" }), 1, "memberships")).toBe("Delete?");
    expect(defaultQuestion(action("delete", { label: "Delete" }), 2814, "memberships")).toBe("Delete for 2,814 memberships?");
  });

  it("never writes '1 posts': one row is a record, since English is not singularized here", () => {
    expect(countOf(1, "posts")).toBe("1 record");
    expect(countOf(0, "posts")).toBe("0 posts");
    expect(countOf(2, "posts")).toBe("2 posts");
  });
});

describe("redirects", () => {
  it("follows a path on this site", () => {
    expect(safeRedirect("/staff/orders/41")).toBe("/staff/orders/41");
    expect(safeRedirect("/staff/app/models/post?record=7")).toBe("/staff/app/models/post?record=7");
  });

  it.each([
    ["an absolute URL", "https://evil.example/x"],
    ["a protocol-relative URL", "//evil.example/x"],
    ["a script URL", "javascript:alert(1)"],
    ["a relative path", "orders/41"],
    ["a backslash trick", "/\\evil.example"],
    ["a control character", "/ok\r\nSet-Cookie: x=1"],
    ["nothing", ""],
  ])("refuses %s", (_name, url) => {
    expect(safeRedirect(url)).toBeNull();
  });
});

describe("carrying out what an action answered", () => {
  const ctx = { action: action("archive", { label: "Archive" }), noun: "posts" };
  const effects = () => {
    const toast = vi.fn<ResultEffects["toast"]>();
    const openRecord = vi.fn<ResultEffects["openRecord"]>();
    const redirect = vi.fn<ResultEffects["redirect"]>();
    const saveFile = vi.fn<ResultEffects["saveFile"]>();
    return { toast, openRecord, redirect, saveFile } satisfies ResultEffects;
  };
  const json = (result: ActionResult, matched = 8): JsonOrFile<RunActionResponse> => ({ kind: "json", data: { result, matched } });
  afterEach(() => vi.restoreAllMocks());

  it("a toast is shown at its level", () => {
    const e = effects();
    applyActionOutcome(json({ kind: "toast", level: "warning", message: "3 skipped." }), ctx, e);
    expect(e.toast).toHaveBeenCalledWith("warning", "3 skipped.");
  });

  it("a refresh still says that the action ran, and on how many rows", () => {
    const e = effects();
    applyActionOutcome(json({ kind: "refresh" }, 8), ctx, e);
    expect(e.toast).toHaveBeenCalledWith("success", "Archive ran on 8 posts.");
    applyActionOutcome(json({ kind: "refresh" }, 1), ctx, e);
    expect(e.toast).toHaveBeenLastCalledWith("success", "Archive ran on 1 record.");
  });

  it("open_record opens that record, whatever type its key is", () => {
    const e = effects();
    applyActionOutcome(json({ kind: "open_record", table: "invoice", id: "0f8fad5b-d9cb-469f-a165-70867728950e" }), ctx, e);
    expect(e.openRecord).toHaveBeenCalledWith("invoice", "0f8fad5b-d9cb-469f-a165-70867728950e");
  });

  it("follows a redirect on this site, and never one to another site", () => {
    const e = effects();
    applyActionOutcome(json({ kind: "redirect", url: "/staff/orders/41" }), ctx, e);
    expect(e.redirect).toHaveBeenCalledWith("/staff/orders/41");

    applyActionOutcome(json({ kind: "redirect", url: "https://evil.example/phish" }), ctx, e);
    applyActionOutcome(json({ kind: "redirect", url: "//evil.example" }), ctx, e);
    expect(e.redirect).toHaveBeenCalledTimes(1);
    expect(e.toast).toHaveBeenCalledTimes(2);
    expect(e.toast.mock.calls.every(([level]) => level === "error")).toBe(true);
  });

  it("a file answer is saved, and the user is told what was saved", () => {
    const e = effects();
    const file = { blob: new Blob(["a,b"]), filename: "export.csv", contentType: "text/csv" };
    applyActionOutcome({ kind: "file", file }, ctx, e);
    expect(e.saveFile).toHaveBeenCalledWith(file);
    expect(e.toast).toHaveBeenCalledWith("success", "Archive: downloaded export.csv.");
  });

  it("an unknown result kind is reported and the action is still acknowledged", () => {
    const warn = vi.spyOn(console, "warn").mockImplementation(() => {});
    const e = effects();
    applyActionOutcome(json({ kind: "teleport" } as never), ctx, e);
    expect(warn).toHaveBeenCalledWith(expect.stringContaining("teleport"));
    expect(e.toast).toHaveBeenCalledWith("success", "Archive ran.");
  });
});
