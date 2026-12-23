/**
 * What the search dialog shows, as pure functions of its inputs, so the rules (what matches, what comes first, what is
 * offered before anything is typed) are tested without a browser. The dialog itself (`palette.tsx`) only draws them.
 */
import type { NavPayload, Capabilities } from "@/lib/api-types";
import { paths } from "@/lib/links";
import type { PaletteMemory, RecentEntry } from "@/app/palette-store";

export interface PaletteTarget {
  key: string;
  kind: "model" | "view" | "page";
  title: string;
  /** Drawn on the right: the plugin for a model, "Page" for anything else. Never a table name. */
  detail: string;
  icon: string | null;
  to: string;
  /** For a model: its table, which usage counts and "Search in" are keyed by. */
  table?: string;
}

/** The System screens, shown when the viewer may open them (the same rule the sidebar follows). */
export const SYSTEM_PAGES: Array<{ to: string; label: string; icon: string; needs: keyof Capabilities }> = [
  { to: paths.audit, label: "Audit log", icon: "history", needs: "audit_log" },
  { to: paths.schema, label: "Schema", icon: "workflow", needs: "system" },
  { to: paths.databaseViews, label: "Database views", icon: "layers", needs: "system" },
  { to: paths.databases, label: "Databases", icon: "database", needs: "system" },
  { to: paths.plugins, label: "Plugins", icon: "package", needs: "system" },
];

export const DASHBOARD: PaletteTarget = { key: "page:home", kind: "page", title: "Dashboard", detail: "Page", icon: "layout-dashboard", to: paths.home };

/** Every place the dialog can take someone: the Dashboard, each model they may open, each custom view, each System screen. */
export function paletteTargets(nav: NavPayload, capabilities: Capabilities): PaletteTarget[] {
  const models = nav.apps.flatMap((app) =>
    app.models.map((model): PaletteTarget => ({ key: `model:${model.table}`, kind: "model", title: model.label, detail: app.label, icon: model.icon, to: paths.model(model.table), table: model.table })),
  );
  const views = nav.views.flatMap((group) =>
    group.views.map((view): PaletteTarget => ({ key: `view:${view.path}`, kind: "view", title: view.label, detail: "Page", icon: view.icon, to: paths.view(view.path) })),
  );
  const system = SYSTEM_PAGES.filter((page) => capabilities[page.needs]).map((page): PaletteTarget => ({ key: `page:${page.to}`, kind: "page", title: page.label, detail: "Page", icon: page.icon, to: page.to }));
  return [DASHBOARD, ...models, ...views, ...system];
}

/** `[start, end)` of each word in a label: "Periodic tasks" is [0, 8) and [9, 14). */
function wordRanges(label: string): Array<[number, number]> {
  const out: Array<[number, number]> = [];
  for (const match of label.matchAll(/[\p{L}\p{N}]+/gu)) out.push([match.index, match.index + match[0].length]);
  return out;
}

/**
 * Where a query matches a label, or `null` when it does not. The start of a word in the label is what matches: "inv"
 * finds "Invites" and "Invoices", and "prod" does not find "Periodic tasks" (no fuzzy matching). Every word of the
 * query must start some word of the label; the matched letters are returned so they can be drawn semibold.
 */
export function matchLabel(label: string, query: string): Array<[number, number]> | null {
  const wanted = query.toLowerCase().split(/\s+/).filter(Boolean);
  if (wanted.length === 0) return [];
  const words = wordRanges(label);
  const lower = label.toLowerCase();
  const taken = new Set<number>();
  const hits: Array<[number, number]> = [];
  for (const need of wanted) {
    const at = words.findIndex(([start], index) => !taken.has(index) && lower.startsWith(need, start));
    if (at < 0) return null;
    taken.add(at);
    const start = words[at]![0];
    hits.push([start, start + need.length]);
  }
  return hits.sort((a, b) => a[0] - b[0]);
}

/** A label cut into the runs that are matched and the runs that are not. */
export function highlight(label: string, ranges: Array<[number, number]>): Array<{ text: string; matched: boolean }> {
  const out: Array<{ text: string; matched: boolean }> = [];
  let at = 0;
  for (const [start, end] of ranges) {
    if (start > at) out.push({ text: label.slice(at, start), matched: false });
    out.push({ text: label.slice(start, end), matched: true });
    at = end;
  }
  if (at < label.length) out.push({ text: label.slice(at), matched: false });
  return out;
}

export interface Hit {
  target: PaletteTarget;
  ranges: Array<[number, number]>;
}

/**
 * The models and pages a query finds, best first: a label that STARTS with the query before one that only has a word
 * that does, then the places opened most, then the order they were given in.
 */
export function findTargets(targets: PaletteTarget[], query: string, uses: Record<string, number>, limit = 8): Hit[] {
  const term = query.trim().toLowerCase();
  const hits: Array<Hit & { rank: number; used: number; order: number }> = [];
  targets.forEach((target, order) => {
    const ranges = matchLabel(target.title, query);
    if (ranges === null) return;
    hits.push({ target, ranges, rank: target.title.toLowerCase().startsWith(term) ? 0 : 1, used: target.table ? (uses[target.table] ?? 0) : 0, order });
  });
  hits.sort((a, b) => a.rank - b.rank || b.used - a.used || a.order - b.order);
  return hits.slice(0, limit).map(({ target, ranges }) => ({ target, ranges }));
}

/** Before anything is typed: the Dashboard, then up to five models, the most opened first (nav order when none was opened). */
export function goToTargets(targets: PaletteTarget[], uses: Record<string, number>, limit = 5): PaletteTarget[] {
  const models = targets.filter((target) => target.kind === "model");
  const ranked = models.map((target, order) => ({ target, order, used: uses[target.table ?? ""] ?? 0 })).sort((a, b) => b.used - a.used || a.order - b.order);
  return [DASHBOARD, ...ranked.slice(0, limit).map(({ target }) => target)];
}

/**
 * The remembered records and pages that still lead somewhere. A record of a model the viewer can no longer open, or a
 * page that is no longer on offer, is dropped rather than shown as a dead row.
 */
export function usableRecents(memory: PaletteMemory, targets: PaletteTarget[]): RecentEntry[] {
  const tables = new Set(targets.flatMap((target) => (target.table ? [target.table] : [])));
  const pages = new Set(targets.filter((target) => target.kind !== "model").map((target) => target.to));
  return memory.recent.filter((entry) => {
    if (entry.kind === "page") return pages.has(entry.to);
    const table = /^\/models\/([^/?]+)/.exec(entry.to)?.[1];
    return table !== undefined && tables.has(decodeURIComponent(table));
  });
}
