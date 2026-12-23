/**
 * Per-table display preferences: which columns are hidden, and how dense the rows are. They live in
 * `localStorage` for now: the admin's prefs endpoint does not carry per-table preferences yet, so a user's
 * choices follow the browser, not the account.
 */
export type Density = "compact" | "comfortable";

export interface TablePrefs {
  hidden: string[];
  density: Density;
}

/** Compact is the default: the rows are what the page is for, and a list of sixty rows should not need three screens. */
export const DEFAULT_PREFS: TablePrefs = { hidden: [], density: "compact" };

const key = (table: string) => `umbral-admin:table:${table}`;

export function readTablePrefs(storage: Pick<Storage, "getItem">, table: string): TablePrefs {
  const raw = storage.getItem(key(table));
  if (raw === null) return DEFAULT_PREFS;
  try {
    const parsed: unknown = JSON.parse(raw);
    if (typeof parsed === "object" && parsed !== null) {
      const { hidden, density } = parsed as { hidden?: unknown; density?: unknown };
      return {
        hidden: Array.isArray(hidden) ? hidden.filter((name): name is string => typeof name === "string") : [],
        density: density === "comfortable" ? "comfortable" : DEFAULT_PREFS.density,
      };
    }
  } catch (error) {
    console.warn(`umbral admin: ignoring unreadable column preferences for "${table}"`, error);
  }
  return DEFAULT_PREFS;
}

export function writeTablePrefs(storage: Pick<Storage, "setItem">, table: string, prefs: TablePrefs): void {
  storage.setItem(key(table), JSON.stringify(prefs));
}
