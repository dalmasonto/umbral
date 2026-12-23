/**
 * Theme. 0.0.14 ships Light, Dark and System; the design surface also drew Cobalt, Amber and Iris, which
 * are deferred past 0.0.14 (Builder, 2026-12-23). A developer's brand override still goes in `admin.css`.
 *
 * The user's CHOICE (`light | dark | system`) is what is stored; the APPEARANCE (`light | dark`) is what is
 * applied: `system` is resolved against the operating system's preference, and follows it live.
 * Applying sets `data-theme` on <html> and toggles `.dark` so `dark:` variants work.
 *
 * Persistence is `localStorage` under THEME_STORAGE_KEY as `{"theme": "<choice>"}`, read before first paint
 * by `public/theme-init.js` (keep the two in lockstep).
 */
export type ThemeChoice = "light" | "dark" | "system";
export type Appearance = "light" | "dark";

export const THEME_CHOICES = [
  { value: "light", label: "Light", icon: "sun" },
  { value: "dark", label: "Dark", icon: "moon" },
  { value: "system", label: "System", icon: "monitor" },
] as const satisfies readonly { value: ThemeChoice; label: string; icon: string }[];

export const THEME_STORAGE_KEY = "umbral-admin-theme";

export function isThemeChoice(value: unknown): value is ThemeChoice {
  return value === "light" || value === "dark" || value === "system";
}

export function resolveAppearance(choice: ThemeChoice, prefersDark: boolean): Appearance {
  if (choice === "system") return prefersDark ? "dark" : "light";
  return choice;
}

/**
 * The saved choice, or `null` when nothing valid is saved (the default is then `system`). An unreadable or
 * unknown value is ignored rather than bricking the UI over one bad string, but it is reported.
 */
export function readStoredTheme(storage: Pick<Storage, "getItem">): ThemeChoice | null {
  const raw = storage.getItem(THEME_STORAGE_KEY);
  if (raw === null) return null;
  try {
    const parsed: unknown = JSON.parse(raw);
    const choice = typeof parsed === "object" && parsed !== null ? (parsed as { theme?: unknown }).theme : undefined;
    if (isThemeChoice(choice)) return choice;
    console.warn(`umbral admin: ignoring unknown saved theme ${JSON.stringify(choice)}`);
  } catch (error) {
    console.warn("umbral admin: ignoring unreadable saved theme", error);
  }
  return null;
}

export function storeTheme(storage: Pick<Storage, "setItem">, choice: ThemeChoice): void {
  storage.setItem(THEME_STORAGE_KEY, JSON.stringify({ theme: choice }));
}

export function applyAppearance(root: HTMLElement, appearance: Appearance): void {
  root.setAttribute("data-theme", appearance);
  root.classList.toggle("dark", appearance === "dark");
}
