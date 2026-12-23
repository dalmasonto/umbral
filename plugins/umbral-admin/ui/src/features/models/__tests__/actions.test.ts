import { afterEach, describe, expect, it, vi } from "vitest";
import type { ActionResult, ModelAction, RunActionResponse } from "@/lib/api-types";
import type { JsonOrFile } from "@/lib/api";
import { applyActionOutcome, bulkActionsFor, countOf, defaultWording, scopeOf, needsConfirm, rowActionsFor, safeRedirect, type ResultEffects } from "../actions";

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

  const scope = (over: Partial<Parameters<typeof defaultWording>[1]> = {}) => ({ count: 1, noun: "memberships", subject: "MBR-01042", everything: false, softDelete: false, ...over });

  it("a danger action with no wording of its own asks with the action alone, and the scope in the body", () => {
    const suspend = action("suspend", { label: "Suspend", variant: "danger" });
    expect(defaultWording(suspend, scope())).toEqual({ title: "Suspend?", body: "This applies to MBR-01042." });
    expect(defaultWording(suspend, scope({ count: 8, subject: undefined }))).toEqual({ title: "Suspend?", body: "This applies to 8 memberships." });
    expect(defaultWording(suspend, scope({ count: 2814, everything: true }))).toEqual({ title: "Suspend?", body: "This applies to all 2,814 memberships that match." });
  });

  it("never claims a danger action cannot be undone: that is for the action's own wording, or the built-in Delete", () => {
    expect(defaultWording(action("suspend", { label: "Suspend", variant: "danger" }), scope()).body).not.toMatch(/undone|restored|Trash/);
  });

  it("the built-in Delete says what it does to this model: gone for good, or moved to the Trash", () => {
    const del = action("delete", { label: "Delete", variant: "danger", builtin: true });
    expect(defaultWording(del, scope({ count: 8, subject: undefined }))).toEqual({ title: "Delete 8 memberships?", body: "This can't be undone." });
    expect(defaultWording(del, scope({ count: 8, subject: undefined, softDelete: true }))).toEqual({ title: "Delete 8 memberships?", body: "They move to Trash and can be restored." });
    expect(defaultWording(del, scope({ softDelete: true }))).toEqual({ title: "Delete MBR-01042?", body: "It moves to Trash and can be restored." });
    expect(defaultWording(del, scope({ count: 2814, everything: true }))).toEqual({ title: "Delete all 2,814 memberships that match?", body: "This can't be undone." });
    // With no name for the one record, the question is just the action.
    expect(defaultWording(del, scope({ subject: undefined })).title).toBe("Delete?");
  });

  it("names the scope: one record by its name, several by a count, everything that matches as such", () => {
    expect(scopeOf(1, "posts", "Hello", false)).toBe("Hello");
    expect(scopeOf(1, "posts", undefined, false)).toBe("this record");
    expect(scopeOf(8, "posts", undefined, false)).toBe("8 posts");
    expect(scopeOf(2814, "posts", undefined, true)).toBe("all 2,814 posts that match");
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
