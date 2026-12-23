import { describe, expect, it } from "vitest";
import { timeAxis } from "@/features/widgets/chart-time";
import { cartesian, type ChartTheme } from "@/features/widgets/chart-options";

const theme: ChartTheme = { series: ["#0000f1", "#f1a000", "#00f1a0", "#f1f100", "#f100f1"], ink: "#666666", grid: "#dddddd", surface: "#ffffff", foreground: "#111111", dark: false, fontFamily: "Inter" };

describe("a date axis is labelled by the series' own grain", () => {
  it("labels days with days, never with a time: 'Dec 17', not '17 Dec 00:00'", () => {
    const axis = timeAxis(["2026-12-15", "2026-12-16", "2026-12-17"], "date")!;
    expect(axis.label(axis.stamps[2]!)).toBe("Dec 17");
    expect(axis.label(axis.stamps[2]!)).not.toMatch(/\d:\d/);
    // A calendar date is drawn in UTC: the day is the one the server wrote, whatever zone the viewer is in.
    expect(axis.utc).toBe(true);
    expect(new Date(axis.stamps[2]!).toISOString()).toBe("2026-12-17T00:00:00.000Z");
  });

  it("treats a daily series sent as timestamps the same way, and reads the day the server wrote, not the viewer's", () => {
    // Midnight in the server's zone, written with its offset: it is the 17th there, and the 17th is what is drawn.
    const axis = timeAxis(["2026-12-16T00:00:00+03:00", "2026-12-17T00:00:00+03:00", "2026-12-18T00:00:00+03:00"], "datetime")!;
    expect(axis.label(axis.stamps[1]!)).toBe("Dec 17");
    expect(axis.utc).toBe(true);
  });

  it("shows a time only for a series finer than a day, in the viewer's zone", () => {
    const axis = timeAxis(["2026-12-19T08:00:00Z", "2026-12-19T14:00:00Z", "2026-12-19T20:00:00Z"], "datetime")!;
    expect(axis.utc).toBe(false);
    expect(axis.label(axis.stamps[1]!)).toMatch(/\d{1,2}:\d{2}/);
    // Within one day every label would repeat the same date: only the clock.
    expect(axis.label(axis.stamps[1]!)).not.toMatch(/Dec/);
    // The tooltip's header is the full form: date and time.
    expect(axis.tooltip(axis.stamps[1]!)).toMatch(/Dec \d+, 2026.*\d{1,2}:\d{2}/);
  });

  it("puts the date back on the labels once an hourly series runs over more than a day or two", () => {
    const axis = timeAxis(["2026-12-17T00:00:00Z", "2026-12-17T12:00:00Z", "2026-12-20T00:00:00Z"], "datetime")!;
    expect(axis.label(axis.stamps[1]!)).toMatch(/Dec \d+, \d{1,2}:\d{2}/);
  });

  it("labels a monthly series with months and a series across years with the year", () => {
    const monthly = timeAxis(["2026-09-01", "2026-10-01", "2026-11-01", "2026-12-01"], "date")!;
    expect(monthly.label(monthly.stamps[3]!)).toBe("Dec 2026");
    const across = timeAxis(["2025-12-30", "2025-12-31", "2026-01-01"], "date")!;
    expect(across.label(across.stamps[0]!)).toBe("Dec 30, 2025");
  });

  it("a lone point is a day when it is at midnight and a time when it is not", () => {
    expect(timeAxis(["2026-12-17T00:00:00Z"], "datetime")!.utc).toBe(true);
    expect(timeAxis(["2026-12-17T09:30:00Z"], "datetime")!.utc).toBe(false);
  });

  it("is not a time axis when an x is not a date, or the payload does not say so", () => {
    expect(timeAxis(["Mon", "Tue"], "date")).toBeNull();
    expect(timeAxis(["2026-12-17", "2026-12-18"], "category")).toBeNull();
    expect(timeAxis([], "date")).toBeNull();
  });
});

describe("the chart the axis is handed to", () => {
  it("draws day labels in UTC through the library's own formatter, and the tooltip's header in full", () => {
    const config = cartesian("bar", { kind: "bar", x_type: "date", series: [{ name: "Sales", points: [{ x: "2026-12-16", y: 1 }, { x: "2026-12-17", y: 2 }] }] }, theme);
    const xaxis = config.options.xaxis as { type: string; labels: { datetimeUTC: boolean; formatter: (value: string, stamp?: number) => string } };
    expect(xaxis.type).toBe("datetime");
    expect(xaxis.labels.datetimeUTC).toBe(true);
    expect(xaxis.labels.formatter("ignored", Date.UTC(2026, 11, 17))).toBe("Dec 17");
    const tooltipX = (config.options.tooltip as { x: { formatter: (stamp: number) => string } }).x;
    expect(tooltipX.formatter(Date.UTC(2026, 11, 17))).toBe("Dec 17, 2026");
  });

  it("a category axis is untouched: it has no formatter to get wrong", () => {
    const config = cartesian("bar", { kind: "bar", x_type: "category", series: [{ name: "Sales", points: [{ x: "Mon", y: 1 }] }] }, theme);
    expect((config.options.xaxis as { type?: string }).type).toBeUndefined();
    expect(config.options.tooltip).not.toHaveProperty("x");
  });
});
