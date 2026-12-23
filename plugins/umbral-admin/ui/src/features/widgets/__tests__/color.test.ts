import { describe, expect, it } from "vitest";
import { cssToHex, mixHex, parseOklch } from "@/lib/color";

const near = (actual: number[] | null, expected: number[], tolerance = 2) => {
  expect(actual).not.toBeNull();
  actual!.forEach((value, i) => expect(Math.abs(value - expected[i]!)).toBeLessThanOrEqual(tolerance));
};

describe("oklch tokens as hex", () => {
  it("converts the anchor colours", () => {
    expect(cssToHex("oklch(1 0 0)")).toBe("#ffffff");
    expect(cssToHex("oklch(0 0 0)")).toBe("#000000");
    near(parseOklch("oklch(0.62796 0.25768 29.23)"), [255, 0, 0]); // sRGB red
    near(parseOklch("oklch(0.45201 0.31321 264.05)"), [0, 0, 255]); // sRGB blue
    near(parseOklch("oklch(0.86644 0.294827 142.4953)"), [0, 255, 0]); // sRGB green
  });

  it("reads percentages, degrees and an alpha, which a computed style may carry", () => {
    expect(cssToHex("oklch(100% 0 0deg / 0.5)")).toBe("#ffffff");
  });

  it("an out-of-gamut colour is clamped into range instead of producing garbage", () => {
    const hex = cssToHex("oklch(0.7 0.4 150)");
    expect(hex).toMatch(/^#[0-9a-f]{6}$/);
  });

  it("passes hex and rgb through, and falls back (never throws) for anything else", () => {
    expect(cssToHex("#abc")).toBe("#aabbcc");
    expect(cssToHex("rgb(10, 20, 30)")).toBe("#0a141e");
    expect(cssToHex("var(--nope)")).toBe("#888888");
    expect(cssToHex("")).toBe("#888888");
  });

  it("mixes two colours by the given share", () => {
    expect(mixHex("#000000", "#ffffff", 0)).toBe("#000000");
    expect(mixHex("#000000", "#ffffff", 1)).toBe("#ffffff");
    expect(mixHex("#000000", "#ffffff", 0.5)).toBe("#808080");
  });
});
