import { describe, expect, it } from "vitest";
import { applyMarkdownFormat } from "@/features/records/fields/markdown-tools";

describe("the markdown toolbar", () => {
  it("wraps the selection and keeps it selected, so a second press undoes it", () => {
    const once = applyMarkdownFormat("make this loud", 5, 9, "bold");
    expect(once).toEqual({ text: "make **this** loud", start: 7, end: 11 });
    const twice = applyMarkdownFormat(once.text, once.start, once.end, "bold");
    expect(twice).toEqual({ text: "make this loud", start: 5, end: 9 });
  });

  it("wraps nothing into a pair with the caret between them", () => {
    expect(applyMarkdownFormat("", 0, 0, "code")).toEqual({ text: "``", start: 1, end: 1 });
    expect(applyMarkdownFormat("a", 1, 1, "italic").text).toBe("a__");
  });

  it("turns the selection into a link and selects the address to type over", () => {
    const edit = applyMarkdownFormat("see docs here", 4, 8, "link");
    expect(edit.text).toBe("see [docs](https://) here");
    expect(edit.text.slice(edit.start, edit.end)).toBe("https://");
    expect(applyMarkdownFormat("", 0, 0, "link").text).toBe("[text](https://)");
  });

  it("prefixes every selected line for a list, and removes the prefix when they all have it", () => {
    const text = "one\ntwo\nthree";
    const on = applyMarkdownFormat(text, 0, 7, "list");
    expect(on.text).toBe("- one\n- two\nthree");
    const off = applyMarkdownFormat(on.text, on.start, on.end, "list");
    expect(off.text).toBe(text);
  });

  it("makes a heading of the line the caret is on, leaving the others alone", () => {
    expect(applyMarkdownFormat("a\nb\nc", 3, 3, "heading").text).toBe("a\n## b\nc");
  });
});
