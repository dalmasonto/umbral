import { describe, expect, it } from "vitest";
import { alignSeries, compact, foldSeries, foldSlices, isEmptyPayload } from "@/features/widgets/chart-data";

describe("never more colours than the palette has", () => {
  it("keeps up to five slices as they are", () => {
    const five = ["a", "b", "c", "d", "e"].map((label, i) => ({ label, value: i + 1 }));
    expect(foldSlices(five)).toEqual(five);
  });

  it("folds the rest into one 'Other', largest first, instead of cycling a colour", () => {
    const slices = [3, 10, 1, 7, 5, 2, 4].map((value, i) => ({ label: `s${i}`, value }));
    const folded = foldSlices(slices);
    expect(folded).toHaveLength(5);
    expect(folded.map((s) => s.value)).toEqual([10, 7, 5, 4, 3 + 1 + 2]);
    expect(folded.at(-1)?.label).toBe("Other");
    expect(folded.reduce((sum, s) => sum + s.value, 0)).toBe(slices.reduce((sum, s) => sum + s.value, 0));
  });
});

describe("series on a shared axis", () => {
  const series = [
    { name: "Signups", points: [{ x: "Mon", y: 4 }, { x: "Tue", y: 9 }] },
    { name: "Churn", points: [{ x: "Tue", y: 1 }, { x: "Wed", y: 2 }] },
  ];

  it("aligns every series to the union of x values, a missing point being 0", () => {
    expect(alignSeries(series)).toEqual({
      categories: ["Mon", "Tue", "Wed"],
      series: [
        { name: "Signups", data: [4, 9, 0] },
        { name: "Churn", data: [0, 1, 2] },
      ],
    });
  });

  it("folds extra series into 'Other', summed per x", () => {
    const many = Array.from({ length: 7 }, (_, i) => ({ name: `s${i}`, points: [{ x: "Mon", y: i + 1 }] }));
    const folded = foldSeries(alignSeries(many));
    expect(folded.series).toHaveLength(5);
    expect(folded.series.at(-1)).toEqual({ name: "Other", data: [3 + 2 + 1] });
  });
});

describe("compact axis labels", () => {
  it("shortens thousands and millions and drops a trailing .0", () => {
    expect([0, 12, 999, 1000, 1200, 15000, 2_000_000, 3_400_000, -1500].map(compact)).toEqual(["0", "12", "999", "1k", "1.2k", "15k", "2M", "3.4M", "-1.5k"]);
  });
});

describe("whether a tile has anything to draw", () => {
  it("a chart with no points, a donut of zeroes, and a table with no rows are empty; a card never is", () => {
    expect(isEmptyPayload({ kind: "line", series: [{ name: "a", points: [] }] })).toBe(true);
    expect(isEmptyPayload({ kind: "line", series: [] })).toBe(true);
    expect(isEmptyPayload({ kind: "donut", slices: [{ label: "a", value: 0 }] })).toBe(true);
    expect(isEmptyPayload({ kind: "table", rows: [] })).toBe(true);
    expect(isEmptyPayload({ kind: "bar", series: [{ name: "a", points: [{ x: "x", y: 1 }] }] })).toBe(false);
    expect(isEmptyPayload({ kind: "card", value: "0" })).toBe(false);
  });
});
