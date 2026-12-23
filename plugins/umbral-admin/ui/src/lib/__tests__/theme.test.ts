import { afterEach, describe, expect, it, vi } from "vitest";
import {
  THEME_CHOICES,
  THEME_STORAGE_KEY,
  applyAppearance,
  isThemeChoice,
  readStoredTheme,
  resolveAppearance,
  storeTheme,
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

describe("theme choices", () => {
  it("ships light, dark and system (Cobalt, Amber and Iris are deferred past 0.0.14)", () => {
    expect(THEME_CHOICES.map((c) => c.value)).toEqual(["light", "dark", "system"]);
  });

  it("accepts only those three", () => {
    expect(isThemeChoice("system")).toBe(true);
    expect(isThemeChoice("cobalt")).toBe(false);
    expect(isThemeChoice(undefined)).toBe(false);
  });

  it("resolves system against the operating system, and leaves an explicit choice alone", () => {
    expect(resolveAppearance("system", true)).toBe("dark");
    expect(resolveAppearance("system", false)).toBe("light");
    expect(resolveAppearance("light", true)).toBe("light");
    expect(resolveAppearance("dark", false)).toBe("dark");
  });
});

describe("saved theme round trip", () => {
  it("reads back what storeTheme wrote", () => {
    const storage = memoryStorage();
    storeTheme(storage, "dark");
    expect(JSON.parse(storage.getItem(THEME_STORAGE_KEY)!)).toEqual({ theme: "dark" });
    expect(readStoredTheme(storage)).toBe("dark");
  });

  it("returns null when nothing is saved (the caller defaults to system)", () => {
    expect(readStoredTheme(memoryStorage())).toBeNull();
  });

  it("ignores, and reports, an unknown, retired or unreadable saved value", () => {
    const warn = vi.spyOn(console, "warn").mockImplementation(() => {});
    expect(readStoredTheme(memoryStorage('{"theme":"cobalt"}'))).toBeNull();
    expect(readStoredTheme(memoryStorage("{not json"))).toBeNull();
    expect(warn).toHaveBeenCalledTimes(2);
  });
});

describe("applyAppearance", () => {
  it("sets data-theme and toggles .dark to match", () => {
    const root = document.createElement("html");
    applyAppearance(root, "dark");
    expect(root.getAttribute("data-theme")).toBe("dark");
    expect(root.classList.contains("dark")).toBe(true);

    applyAppearance(root, "light");
    expect(root.getAttribute("data-theme")).toBe("light");
    expect(root.classList.contains("dark")).toBe(false);
  });
});
