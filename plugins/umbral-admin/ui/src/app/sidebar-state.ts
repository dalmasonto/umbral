/**
 * Which sidebar groups the person last left open or closed, kept in this browser. The group holding the page they are on
 * is always open (so the current page is never hidden); this only remembers the rest, so a deliberate choice survives a
 * reload. A value that cannot be read is the same as no choice.
 */
const STORAGE_KEY = "umbral.admin.sidebar.v1";

export function readOpenGroups(storage: Storage = window.localStorage): Record<string, boolean> {
  try {
    const parsed: unknown = JSON.parse(storage.getItem(STORAGE_KEY) ?? "{}");
    if (typeof parsed !== "object" || parsed === null) return {};
    return Object.fromEntries(Object.entries(parsed).filter((pair): pair is [string, boolean] => typeof pair[1] === "boolean"));
  } catch {
    // Blocked or corrupt storage costs the person their choices, nothing more.
    return {};
  }
}

export function rememberGroup(key: string, open: boolean, storage: Storage = window.localStorage): void {
  try {
    storage.setItem(STORAGE_KEY, JSON.stringify({ ...readOpenGroups(storage), [key]: open }));
  } catch {
    // The browser refused to store it: the group simply opens by default next time.
  }
}
