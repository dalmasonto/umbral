/**
 * What the search dialog remembers about this browser: the last records and pages opened, and how often each model was
 * opened. It is a convenience kept in `localStorage`, never the source of truth: an entry that no longer leads anywhere
 * (a model that was removed, access that was lost) is dropped when the dialog reads it, and a value that cannot be read
 * is the same as having no history.
 */
const STORAGE_KEY = "umbral.admin.palette.v1";
export const RECENT_LIMIT = 5;

export interface RecentEntry {
  /** One entry per place: opening the same record again moves it to the top rather than adding a second. */
  key: string;
  kind: "record" | "page";
  title: string;
  /** For a record, its model's name; for a page, "Page". Drawn on the right of the row. */
  detail: string;
  /** Where it leads, relative to the admin's own base (a `paths.*` value). */
  to: string;
  icon: string | null;
}

export interface PaletteMemory {
  recent: RecentEntry[];
  /** How many times each model's list was opened, by table. */
  uses: Record<string, number>;
}

const EMPTY: PaletteMemory = { recent: [], uses: {} };

function isEntry(value: unknown): value is RecentEntry {
  if (typeof value !== "object" || value === null) return false;
  const entry = value as Record<string, unknown>;
  return (
    typeof entry["key"] === "string" &&
    (entry["kind"] === "record" || entry["kind"] === "page") &&
    typeof entry["title"] === "string" &&
    typeof entry["detail"] === "string" &&
    typeof entry["to"] === "string" &&
    (entry["icon"] === null || typeof entry["icon"] === "string")
  );
}

export function readMemory(storage: Storage = window.localStorage): PaletteMemory {
  let parsed: unknown;
  try {
    const raw = storage.getItem(STORAGE_KEY);
    if (raw === null) return EMPTY;
    parsed = JSON.parse(raw);
  } catch {
    // Storage that is blocked, full or holds something that is not JSON costs the person their history, nothing more.
    return EMPTY;
  }
  if (typeof parsed !== "object" || parsed === null) return EMPTY;
  const { recent, uses } = parsed as { recent?: unknown; uses?: unknown };
  return {
    recent: Array.isArray(recent) ? recent.filter(isEntry).slice(0, RECENT_LIMIT) : [],
    uses:
      typeof uses === "object" && uses !== null
        ? Object.fromEntries(Object.entries(uses).filter((pair): pair is [string, number] => typeof pair[1] === "number" && Number.isFinite(pair[1])))
        : {},
  };
}

function write(memory: PaletteMemory, storage: Storage): void {
  try {
    storage.setItem(STORAGE_KEY, JSON.stringify(memory));
  } catch {
    // Nothing to do when the browser refuses to store it: the dialog simply has no history next time.
  }
}

/** Opening something puts it first and keeps the last five. */
export function remember(entry: RecentEntry, storage: Storage = window.localStorage): void {
  const memory = readMemory(storage);
  write({ ...memory, recent: [entry, ...memory.recent.filter((existing) => existing.key !== entry.key)].slice(0, RECENT_LIMIT) }, storage);
}

/** A model's list was opened. */
export function rememberModelOpened(table: string, storage: Storage = window.localStorage): void {
  const memory = readMemory(storage);
  write({ ...memory, uses: { ...memory.uses, [table]: (memory.uses[table] ?? 0) + 1 } }, storage);
}
