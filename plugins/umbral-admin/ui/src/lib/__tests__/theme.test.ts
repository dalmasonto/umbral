import { afterEach, describe, expect, it, vi } from "vitest";
import {
  THEMES,
  THEME_STORAGE_KEY,
  appearanceOf,
  applyTheme,
  isThemeName,
  readStoredTheme,
  storeTheme,
  systemTheme,
} from "../theme";

function memoryStorage(initial?: string) {
  const data = new Map<string, string>();
  if (initial !== undefined) data.set(THEME_STORAGE_KEY, initial);
  return {
    getItem: (k: string) => data.get(k) ?? null,
    setItem: (k: string, v: string) => void data.set(k, v),
  };
}

afterEach(() => vi.restoreAllMocks());

describe("themes", () => {
  it("mirrors the design surface: light, dark, cobalt, amber, iris", () => {
    expect(THEMES.map((t) => t.name)).toEqual(["light", "dark", "cobalt", "amber", "iris"]);
  });

  it("knows which themes are dark (they also carry the .dark class)", () => {
    expect(THEMES.filter((t) => t.appearance === "dark").map((t) => t.name)).toEqual(["dark", "cobalt", "amber"]);
    expect(appearanceOf("iris")).toBe("light");
  });

  it("follows the operating system when nothing is saved", () => {
    expect(systemTheme(true)).toBe("dark");
    expect(systemTheme(false)).toBe("light");
  });

  it("rejects names that are not themes", () => {
    expect(isThemeName("cobalt")).toBe(true);
    expect(isThemeName("solarized")).toBe(false);
    expect(isThemeName(undefined)).toBe(false);
  });
});

describe("saved theme round trip", () => {
  it("reads back what storeTheme wrote, including the dark flag the init script relies on", () => {
    const storage = memoryStorage();
    storeTheme(storage, "cobalt");
    expect(JSON.parse(storage.getItem(THEME_STORAGE_KEY)!)).toEqual({ theme: "cobalt", dark: true });
    expect(readStoredTheme(storage)).toBe("cobalt");

    storeTheme(storage, "iris");
    expect(JSON.parse(storage.getItem(THEME_STORAGE_KEY)!)).toEqual({ theme: "iris", dark: false });
  });

  it("returns null when nothing is saved", () => {
    expect(readStoredTheme(memoryStorage())).toBeNull();
  });

  it("ignores, and reports, an unknown or unreadable saved value", () => {
    const warn = vi.spyOn(console, "warn").mockImplementation(() => {});
    expect(readStoredTheme(memoryStorage('{"theme":"solarized","dark":true}'))).toBeNull();
    expect(readStoredTheme(memoryStorage("{not json"))).toBeNull();
    expect(warn).toHaveBeenCalledTimes(2);
  });
});

describe("applyTheme", () => {
  it("sets data-theme and toggles .dark to match the appearance", () => {
    const root = document.createElement("html");
    applyTheme(root, "amber");
    expect(root.getAttribute("data-theme")).toBe("amber");
    expect(root.classList.contains("dark")).toBe(true);

    applyTheme(root, "iris");
    expect(root.getAttribute("data-theme")).toBe("iris");
    expect(root.classList.contains("dark")).toBe(false);
  });
});
