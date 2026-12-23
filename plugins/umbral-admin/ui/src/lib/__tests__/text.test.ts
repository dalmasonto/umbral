import { describe, expect, it } from "vitest";
import { inProse } from "@/lib/text";

describe("a label in the middle of a sentence", () => {
  it("lowers an ordinary word's first letter and nothing else", () => {
    expect(inProse("Coupon products")).toBe("coupon products");
    expect(inProse("Posts")).toBe("posts");
    expect(inProse("Periodic tasks")).toBe("periodic tasks");
  });

  it("keeps an acronym or a proper noun as it is written, which toLowerCase() would have ruined", () => {
    expect(inProse("API tokens")).toBe("API tokens");
    expect(inProse("OAuth tokens")).toBe("OAuth tokens");
    expect(inProse("USD prices")).toBe("USD prices");
    expect(inProse("SMS")).toBe("SMS");
  });

  it("copes with the ends: a single letter, an empty label, a label that starts with a digit", () => {
    expect(inProse("A")).toBe("a");
    expect(inProse("")).toBe("");
    expect(inProse("2FA codes")).toBe("2FA codes");
  });
});
