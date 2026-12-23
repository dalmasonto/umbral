import { afterEach, describe, expect, it, vi } from "vitest";
import { DEFAULT_PREFS, readTablePrefs, writeTablePrefs } from "../table-prefs";

function storage(initial?: Record<string, string>) {
  const data = new Map(Object.entries(initial ?? {}));
  return { getItem: (k: string) => data.get(k) ?? null, setItem: (k: string, v: string) => void data.set(k, v) };
}

afterEach(() => vi.restoreAllMocks());

describe("table preferences", () => {
  it("default to every column shown, compact rows", () => {
    expect(readTablePrefs(storage(), "post")).toEqual(DEFAULT_PREFS);
    expect(DEFAULT_PREFS).toEqual({ hidden: [], density: "compact" });
  });

  it("keep a table's comfortable rows once someone chose them", () => {
    const s = storage();
    writeTablePrefs(s, "post", { hidden: [], density: "comfortable" });
    expect(readTablePrefs(s, "post").density).toBe("comfortable");
  });

  it("round trip, kept apart per table", () => {
    const s = storage();
    writeTablePrefs(s, "post", { hidden: ["body", "slug"], density: "compact" });
    expect(readTablePrefs(s, "post")).toEqual({ hidden: ["body", "slug"], density: "compact" });
    expect(readTablePrefs(s, "comment")).toEqual(DEFAULT_PREFS);
  });

  it("ignore, and report, an unreadable value; keep what is valid in a partly valid one", () => {
    const warn = vi.spyOn(console, "warn").mockImplementation(() => {});
    expect(readTablePrefs(storage({ "umbral-admin:table:post": "{nope" }), "post")).toEqual(DEFAULT_PREFS);
    expect(warn).toHaveBeenCalledTimes(1);
    expect(readTablePrefs(storage({ "umbral-admin:table:post": '{"hidden":["a",3],"density":"huge"}' }), "post")).toEqual({
      hidden: ["a"],
      density: "compact",
    });
  });
});
