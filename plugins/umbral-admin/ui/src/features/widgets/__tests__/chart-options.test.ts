import { describe, expect, it } from "vitest";
import { cartesian, donut, heatmap, legendFor, radial, sparkline, type ChartTheme } from "@/features/widgets/chart-options";

const theme: ChartTheme = {
  series: ["#0000f1", "#f1a000", "#00f1a0", "#f1f100", "#f100f1"],
  ink: "#666666",
  grid: "#dddddd",
  surface: "#ffffff",
  foreground: "#111111",
  dark: false,
  fontFamily: "Inter",
};

describe("line and bar charts", () => {
  const payload = {
    kind: "line" as const,
    x_type: "date",
    series: [
      { name: "Signups", points: [{ x: "Mon", y: 4 }, { x: "Tue", y: 9 }] },
      { name: "Churn", points: [{ x: "Mon", y: 1 }, { x: "Tue", y: 2 }] },
    ],
  };

  it("takes the palette in order, one colour per series, on a shared axis", () => {
    const config = cartesian("line", payload, theme);
    expect(config.type).toBe("line");
    expect(config.options.colors).toEqual(["#0000f1", "#f1a000"]);
    expect(config.series).toEqual([{ name: "Signups", data: [4, 9] }, { name: "Churn", data: [1, 2] }]);
    expect(config.options.xaxis?.categories).toEqual(["Mon", "Tue"]);
    expect(config.options.chart?.animations?.enabled).toBe(false);
    expect(config.options.tooltip?.theme).toBe("light");
  });

  it("a dark page gets the dark tooltip", () => {
    expect(cartesian("bar", { ...payload, kind: "bar" }, { ...theme, dark: true }).options.tooltip?.theme).toBe("dark");
  });

  it("never draws a sixth series in a repeated colour: the extras fold into 'Other'", () => {
    const many = { ...payload, series: Array.from({ length: 8 }, (_, i) => ({ name: `s${i}`, points: [{ x: "Mon", y: i + 1 }] })) };
    const config = cartesian("line", many, theme);
    expect(config.series).toHaveLength(5);
    expect(new Set(config.options.colors).size).toBe(5);
    expect(legendFor(many, theme).at(-1)?.name).toBe("Other");
  });
});

describe("donut and radial", () => {
  it("a donut's legend and slices agree, in the palette's order, folded past five", () => {
    const slices = Array.from({ length: 7 }, (_, i) => ({ label: `s${i}`, value: 10 - i }));
    const config = donut({ kind: "donut", slices }, theme);
    expect(config.series).toHaveLength(5);
    expect(config.legend.map((l) => l.color)).toEqual(theme.series);
    expect(config.legend.at(-1)?.name).toBe("Other");
  });

  it("a slice may name its own hex colour; a token name or junk falls back to the palette", () => {
    const config = donut({ kind: "donut", slices: [{ label: "a", value: 1, color: "#123456" }, { label: "b", value: 1, color: "red-ish" }] }, theme);
    expect(config.options.colors).toEqual(["#123456", theme.series[1]]);
  });

  it("a radial track is clamped to 0–100 so an arc cannot overrun the ring", () => {
    const config = radial({ kind: "radial", tracks: [{ label: "a", value: 140 }, { label: "b", value: -5 }] }, theme);
    expect(config.series).toEqual([100, 0]);
  });
});

describe("heatmap", () => {
  const payload = {
    kind: "heatmap" as const,
    rows: [
      { name: "Mon", cells: [{ x: "00", y: 1 }, { x: "06", y: 9 }] },
      { name: "Tue", cells: [{ x: "00", y: 5 }, { x: "06", y: 20 }] },
    ],
  };

  it("is one hue in five steps, quiet at the low end and strongest at chart-1, covering the whole range", () => {
    const config = heatmap(payload, theme);
    expect(config.ramp).toHaveLength(5);
    expect(config.ramp.at(-1)).toBe(theme.series[0]);
    expect(new Set(config.ramp).size).toBe(5);
    const ranges = config.options.plotOptions?.heatmap?.colorScale?.ranges ?? [];
    expect(ranges[0]?.from).toBe(1);
    expect(ranges.at(-1)?.to).toBe(20);
    expect(config.options.xaxis?.categories).toEqual(["00", "06"]);
  });

  it("an all-equal grid does not divide by zero", () => {
    const flat = { kind: "heatmap" as const, rows: [{ name: "a", cells: [{ x: "x", y: 3 }, { x: "y", y: 3 }] }] };
    const ranges = heatmap(flat, theme).options.plotOptions?.heatmap?.colorScale?.ranges ?? [];
    expect(ranges.every((r) => Number.isFinite(r.from) && Number.isFinite(r.to))).toBe(true);
  });
});

describe("sparkline", () => {
  it("has no axes or tooltip and is one quiet colour", () => {
    const config = sparkline([1, 3, 2], theme);
    expect(config.options.chart?.sparkline?.enabled).toBe(true);
    expect(config.options.tooltip?.enabled).toBe(false);
    expect(config.options.colors).toEqual([theme.ink]);
    expect(config.series).toEqual([{ data: [1, 3, 2] }]);
  });
});

describe("a bar that runs sideways", () => {
  const payload = { kind: "bar" as const, x_type: "category", horizontal: true, series: [{ name: "Models", points: [{ x: "auth", y: 1200 }, { x: "blog", y: 3 }] }] };

  it("formats the figures on the horizontal axis and leaves the category names on the vertical one alone", () => {
    const { options } = cartesian("bar", payload, theme);
    // Its vertical axis holds the category names: a number formatter there prints every one of them as "NaN".
    expect((options.yaxis as { labels: { formatter?: unknown } }).labels.formatter).toBeUndefined();
    const formatter = (options.xaxis as { labels: { formatter: (value: string) => string } }).labels.formatter;
    expect(formatter("1200")).toBe("1.2k");
    expect(formatter("3")).toBe("3");
  });

  it("keeps the number formatter on the value axis of a column chart, as before", () => {
    const { options } = cartesian("bar", { ...payload, horizontal: false }, theme);
    const labels = (options.yaxis as { labels: { formatter: (value: number) => string } }).labels;
    expect(labels.formatter(1200)).toBe("1.2k");
  });
});
