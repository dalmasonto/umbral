import { describe, expect, it } from "vitest";
import { formatJson, inspectJson, summarize } from "@/features/records/fields/json-tools";

describe("inspectJson", () => {
  it("says what a valid document holds", () => {
    expect(inspectJson('{"a":1,"b":[1,2]}')).toMatchObject({ valid: true, summary: "2 keys" });
    expect(inspectJson("[1,2,3]")).toMatchObject({ valid: true, summary: "3 items" });
    expect(inspectJson("[1]")).toMatchObject({ summary: "1 item" });
    expect(inspectJson("true")).toMatchObject({ valid: true, summary: "boolean" });
    expect(inspectJson("null")).toMatchObject({ valid: true, summary: "null", value: null });
  });

  it("treats blank text as empty, which is not an error", () => {
    expect(inspectJson("  \n ")).toEqual({ valid: true, summary: "Empty", value: undefined });
  });

  it("reports where it stopped as a line and a column, whichever way the engine says it", () => {
    const status = inspectJson('{\n  "a": 1,\n  oops\n}');
    expect(status.valid).toBe(false);
    if (!status.valid) {
      expect(status.line).toBe(3);
      expect(status.column).toBeGreaterThanOrEqual(1);
      // The position is shown by us, once: it is not left inside the message as well.
      expect(status.message).not.toMatch(/position \d+|line \d+ column \d+/i);
      expect(status.message.length).toBeGreaterThan(0);
    }
  });
});

describe("formatJson", () => {
  it("re-indents valid JSON and leaves invalid text exactly as typed", () => {
    expect(formatJson('{"a":1,"b":{"c":[1,2]}}')).toBe('{\n  "a": 1,\n  "b": {\n    "c": [\n      1,\n      2\n    ]\n  }\n}');
    expect(formatJson("{oops")).toBe("{oops");
    expect(formatJson("")).toBe("");
  });

  it("summarize names objects, arrays and scalars", () => {
    expect(summarize({})).toBe("0 keys");
    expect(summarize("x")).toBe("string");
  });
});
