import { describe, expect, it } from "vitest";
import type { WidgetFilterSpec } from "@/lib/api-types";
import {
  DATETIME_PRESETS,
  describeRange,
  filterParams,
  fromDay,
  initialFilterStates,
  rangeIsValid,
  toDay,
  toOffsetIso,
  zoneLabel,
} from "@/features/widgets/widget-filters";

const period: WidgetFilterSpec = { key: "period", label: "Period", kind: "period", presets: [{ value: "7d", label: "7d" }, { value: "30d", label: "30d" }], default: "30d" };
const choice: WidgetFilterSpec = { key: "plan", label: "Plan", kind: "choice", options: [{ value: "pro", label: "Pro" }], default: null };
const dates: WidgetFilterSpec = { key: "range", label: "Date range", kind: "date_range" };
const times: WidgetFilterSpec = { key: "when", label: "When", kind: "datetime_range" };

describe("starting values and the request they make", () => {
  it("starts from the active value, else the default, and sends the parameters the endpoint reads", () => {
    const states = initialFilterStates([period, choice, dates]);
    expect(states).toEqual({ period: { value: "30d" }, plan: {}, range: {} });
    expect(filterParams([period, choice, dates], states)).toEqual({ period: "30d" });

    const chosen = { ...states, plan: { value: "pro" }, range: { start: "2026-12-01", end: "2026-12-19" } };
    expect(filterParams([period, choice, dates], chosen)).toEqual({ period: "30d", plan: "pro", start: "2026-12-01", end: "2026-12-19" });
  });

  it("a date-and-time range sends its two instants as start and end, offset included", () => {
    const start = toOffsetIso(new Date(2026, 11, 18, 8));
    const end = toOffsetIso(new Date(2026, 11, 19, 20));
    expect(filterParams([times], { when: { start, end } })).toEqual({ start, end });
    expect(initialFilterStates([{ ...times, active_start: start, active_end: end }]).when).toEqual({ start, end });
  });

  it("an active value from the server beats the default, and a half-chosen range sends nothing", () => {
    expect(initialFilterStates([{ ...period, active: "7d" }]).period).toEqual({ value: "7d" });
    expect(filterParams([dates], { range: { start: "2026-12-01" } })).toEqual({});
  });
});

describe("instants carry the viewer's offset", () => {
  it("a moment round-trips exactly through its ISO string, in any zone", () => {
    const moment = new Date(2026, 11, 19, 8, 5, 9);
    const iso = toOffsetIso(moment);
    expect(iso).toMatch(/^2026-12-19T08:05:09[+-]\d{2}:\d{2}$/);
    expect(new Date(iso).getTime()).toBe(moment.getTime());
  });

  it("a day is the local calendar day, whatever the zone", () => {
    const day = new Date(2026, 0, 5);
    expect(toDay(day)).toBe("2026-01-05");
    expect(fromDay("2026-01-05")?.getTime()).toBe(day.getTime());
    expect(fromDay("nope")).toBeUndefined();
  });

  it("names the zone next to the offset", () => {
    expect(zoneLabel()).toMatch(/\(UTC[+-]\d+(:\d{2})?\)$/);
  });
});

describe("ranges", () => {
  it("are valid only when the end is after the start", () => {
    const a = new Date(2026, 11, 18, 8);
    const b = new Date(2026, 11, 19, 20);
    expect(rangeIsValid(a, b)).toBe(true);
    expect(rangeIsValid(b, a)).toBe(false);
    expect(rangeIsValid(a, a)).toBe(false);
    expect(rangeIsValid(a, undefined)).toBe(false);
  });

  it("the presets end now and start before it, so every one is a valid range", () => {
    const now = new Date(2026, 11, 22, 15, 30);
    for (const preset of DATETIME_PRESETS) {
      const { start, end } = preset.range(now);
      expect(rangeIsValid(start, end), preset.label).toBe(true);
    }
    expect(DATETIME_PRESETS.find((p) => p.label === "Last hour")!.range(now).start.getHours()).toBe(14);
  });

  it("are described for the button, and prompt when empty", () => {
    expect(describeRange("datetime_range", {})).toBe("Choose a date and time range");
    expect(describeRange("date_range", {})).toBe("Choose dates");
    expect(describeRange("date_range", { start: "2026-12-01", end: "2026-12-19" })).toContain("–");
    expect(describeRange("datetime_range", { start: toOffsetIso(new Date(2026, 11, 18, 8)), end: toOffsetIso(new Date(2026, 11, 19, 20)) })).toContain("–");
  });
});
