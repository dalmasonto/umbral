/**
 * Themes. The names, labels and swatches mirror the design surface's theme list (`design_get_tokens`);
 * the colour values live in `styles/tokens.css`. A theme is selected by `data-theme` on <html>, and a
 * dark-appearance theme (dark, cobalt, amber) additionally gets the `.dark` class so `dark:` variants work.
 *
 * Persistence is `localStorage` under THEME_STORAGE_KEY as `{"theme": "...", "dark": true|false}`. The
 * `dark` flag is stored next to the name so `public/theme-init.js` (which runs before first paint,
 * to avoid a flash of the wrong theme) needs no copy of this list.
 */
export type Appearance = "light" | "dark";

export interface ThemeDef {
  readonly name: string;
  readonly label: string;
  readonly appearance: Appearance;
  /** For the theme picker: the theme's page background and primary colour. */
  readonly swatch: { readonly background: string; readonly primary: string };
}

export const THEMES = [
  { name: "light", label: "Light", appearance: "light", swatch: { background: "oklch(0.985 0.004 260)", primary: "oklch(0.49 0.135 162)" } },
  { name: "dark", label: "Dark", appearance: "dark", swatch: { background: "oklch(0.155 0.014 260)", primary: "oklch(0.74 0.15 162)" } },
  { name: "cobalt", label: "Cobalt", appearance: "dark", swatch: { background: "oklch(0.152 0.018 252)", primary: "oklch(0.68 0.175 252)" } },
  { name: "amber", label: "Amber", appearance: "dark", swatch: { background: "oklch(0.152 0.009 55)", primary: "oklch(0.78 0.155 72)" } },
  { name: "iris", label: "Iris", appearance: "light", swatch: { background: "oklch(0.986 0.006 285)", primary: "oklch(0.5 0.19 285)" } },
] as const satisfies readonly ThemeDef[];

export type ThemeName = (typeof THEMES)[number]["name"];

export const THEME_STORAGE_KEY = "umbral-admin-theme";

export function isThemeName(value: unknown): value is ThemeName {
  return THEMES.some((t) => t.name === value);
}

export function appearanceOf(name: ThemeName): Appearance {
  return THEMES.find((t) => t.name === name)!.appearance;
}

/** The theme to use when the user has not chosen one: follow the operating system. */
export function systemTheme(prefersDark: boolean): ThemeName {
  return prefersDark ? "dark" : "light";
}

/**
 * The saved theme, or `null` when nothing valid is saved. An unreadable or unknown value falls back to
 * the system theme rather than bricking the UI over a bad cookie-sized string, but it is reported.
 */
export function readStoredTheme(storage: Pick<Storage, "getItem">): ThemeName | null {
  const raw = storage.getItem(THEME_STORAGE_KEY);
  if (raw === null) return null;
  try {
    const parsed: unknown = JSON.parse(raw);
    const name = typeof parsed === "object" && parsed !== null ? (parsed as { theme?: unknown }).theme : undefined;
    if (isThemeName(name)) return name;
    console.warn(`umbral admin: ignoring unknown saved theme ${JSON.stringify(name)}`);
  } catch (error) {
    console.warn("umbral admin: ignoring unreadable saved theme", error);
  }
  return null;
}

export function storeTheme(storage: Pick<Storage, "setItem">, name: ThemeName): void {
  storage.setItem(THEME_STORAGE_KEY, JSON.stringify({ theme: name, dark: appearanceOf(name) === "dark" }));
}

export function applyTheme(root: HTMLElement, name: ThemeName): void {
  root.setAttribute("data-theme", name);
  root.classList.toggle("dark", appearanceOf(name) === "dark");
}
