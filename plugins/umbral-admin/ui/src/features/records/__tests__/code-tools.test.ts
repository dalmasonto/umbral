import { describe, expect, it } from "vitest";
import { indentEdit, locate } from "@/features/records/fields/code-tools";

describe("Tab in a code box", () => {
  it("inserts one indent at the caret", () => {
    expect(indentEdit("ab", 1, 1, false)).toEqual({ text: "a  b", start: 3, end: 3 });
  });

  it("indents every line a selection touches, and keeps them selected so Tab can be pressed again", () => {
    const text = "one\ntwo\nthree";
    const once = indentEdit(text, 0, 7, false);
    expect(once.text).toBe("  one\n  two\nthree");
    expect(once.text.slice(once.start, once.end)).toBe("one\n  two");
    const twice = indentEdit(once.text, once.start, once.end, false);
    expect(twice.text).toBe("    one\n    two\nthree");
  });

  it("Shift+Tab takes one indent off, and a line with none is left alone", () => {
    expect(indentEdit("  a\nb", 0, 5, true).text).toBe("a\nb");
    expect(indentEdit("a", 1, 1, true).text).toBe("a");
  });

  it("a selection that ends at the start of the next line does not drag that line in", () => {
    expect(indentEdit("a\nb\n", 0, 2, false).text).toBe("  a\nb\n");
  });
});

describe("locate", () => {
  it("is 1-based, by line and by column", () => {
    expect(locate("ab\ncd", 0)).toEqual({ line: 1, column: 1 });
    expect(locate("ab\ncd", 4)).toEqual({ line: 2, column: 2 });
  });
});
