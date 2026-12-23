import { describe, expect, it } from "vitest";
import { DASHBOARD, findTargets, goToTargets, highlight, matchLabel, paletteTargets, usableRecents, type PaletteTarget } from "@/app/palette-model";
import type { PaletteMemory } from "@/app/palette-store";
import type { NavPayload } from "@/lib/api-types";

const perms = { view: true, add: true, change: true, delete: true };
const model = (table: string, label: string) => ({ table, label, icon: null, perms });
const nav: NavPayload = {
  apps: [
    { plugin: "club", label: "Club", models: [model("membership", "Memberships"), model("invoice", "Invoices"), model("invite", "Invites"), model("account", "Accounts")] },
    { plugin: "tasks", label: "Tasks", models: [model("periodic", "Periodic tasks"), model("task", "Tasks")] },
  ],
  views: [{ label: "Reports", views: [{ path: "reports/sales", label: "Sales report", icon: null }] }],
};
const targets = paletteTargets(nav, { audit_log: true, system: false });
const titles = (list: PaletteTarget[]) => list.map((target) => target.title);

describe("what matches a query", () => {
  it("is the start of a word in the label: 'inv' finds Invites and Invoices, and 'prod' does not find Periodic tasks", () => {
    expect(matchLabel("Invoices", "inv")).toEqual([[0, 3]]);
    expect(matchLabel("Periodic tasks", "tas")).toEqual([[9, 12]]);
    expect(matchLabel("Periodic tasks", "prod")).toBeNull();
    // Fuzzy matching would find it through the letters p-r-o-d scattered across the label.
    expect(matchLabel("Periodic tasks", "pds")).toBeNull();
  });

  it("needs every word of the query to start some word of the label, in any order", () => {
    expect(matchLabel("Periodic tasks", "task per")).toEqual([[0, 3], [9, 13]]);
    expect(matchLabel("Periodic tasks", "per zzz")).toBeNull();
    // One word of the label cannot satisfy two words of the query.
    expect(matchLabel("Tasks", "tas tas")).toBeNull();
  });

  it("ignores case, and finds nothing in the middle of a word", () => {
    expect(matchLabel("Invoices", "INV")).toEqual([[0, 3]]);
    expect(matchLabel("Invoices", "voi")).toBeNull();
  });

  it("cuts a label into the matched and the plain runs, so the matched letters can be drawn semibold", () => {
    expect(highlight("Periodic tasks", [[9, 12]])).toEqual([
      { text: "Periodic ", matched: false },
      { text: "tas", matched: true },
      { text: "ks", matched: false },
    ]);
    expect(highlight("Tasks", [])).toEqual([{ text: "Tasks", matched: false }]);
  });
});

describe("what is found, and in what order", () => {
  it("a label that starts with the query comes before one that only has a word that does", () => {
    // "tas": "Tasks" starts with it, "Periodic tasks" only has a word that does.
    expect(titles(findTargets(targets, "tas", {}).map((hit) => hit.target))).toEqual(["Tasks", "Periodic tasks"]);
  });

  it("then the places opened most, then the order they were given in", () => {
    expect(titles(findTargets(targets, "inv", {}).map((hit) => hit.target))).toEqual(["Invoices", "Invites"]);
    expect(titles(findTargets(targets, "inv", { invite: 9 }).map((hit) => hit.target))).toEqual(["Invites", "Invoices"]);
  });

  it("finds views and System pages as well as models, and a System page only when the viewer may open it", () => {
    expect(titles(findTargets(targets, "sales", {}).map((hit) => hit.target))).toEqual(["Sales report"]);
    expect(titles(findTargets(targets, "audit", {}).map((hit) => hit.target))).toEqual(["Audit log"]);
    // `system: false` in these capabilities: Plugins is not on offer.
    expect(findTargets(targets, "plugins", {})).toEqual([]);
  });

  it("is capped, so a one-letter query does not list everything", () => {
    expect(findTargets(targets, "inv", {}, 1)).toHaveLength(1);
  });
});

describe("what is offered before anything is typed", () => {
  it("is the Dashboard and five models, the most opened first, never the whole list", () => {
    const many: NavPayload = { apps: [{ plugin: "p", label: "P", models: Array.from({ length: 9 }, (_, i) => model(`m${i}`, `Model ${i}`)) }], views: [] };
    const everything = paletteTargets(many, { audit_log: false, system: false });
    const quiet = goToTargets(everything, {});
    expect(titles(quiet)).toEqual(["Dashboard", "Model 0", "Model 1", "Model 2", "Model 3", "Model 4"]);
    const used = goToTargets(everything, { m7: 5, m3: 2 });
    expect(titles(used)).toEqual(["Dashboard", "Model 7", "Model 3", "Model 0", "Model 1", "Model 2"]);
    expect(everything.length).toBeGreaterThan(used.length);
  });
});

describe("what was opened before", () => {
  const memory: PaletteMemory = {
    recent: [
      { key: "record:invoice:7", kind: "record", title: "INV-2291", detail: "Invoice", to: "/models/invoice?mode=preview&record=7", icon: "file-text" },
      { key: "record:gone:1", kind: "record", title: "A record of a model that was removed", detail: "Gone", to: "/models/gone?mode=preview&record=1", icon: null },
      { key: "page:/system/audit", kind: "page", title: "Audit log", detail: "Page", to: "/system/audit", icon: "history" },
      { key: "page:/system/plugins", kind: "page", title: "Plugins", detail: "Page", to: "/system/plugins", icon: "package" },
    ],
    uses: {},
  };

  it("drops what no longer leads anywhere: a model that was removed, a page the viewer may no longer open", () => {
    expect(usableRecents(memory, targets).map((entry) => entry.title)).toEqual(["INV-2291", "Audit log"]);
  });

  it("the Dashboard is always on offer", () => {
    expect(targets[0]).toEqual(DASHBOARD);
  });
});
