import { describe, expect, it } from "vitest";
import { formatBytes, formatDate, formatExact, formatNumber, formatRelative, parseTemporal } from "../format";

const en = { locale: "en-US", timeZone: "UTC" } as const;

describe("formatNumber", () => {
  it("groups digits by locale", () => {
    expect(formatNumber(6706, en)).toBe("6,706");
    expect(formatNumber(1234567.5, en)).toBe("1,234,567.5");
    expect(formatNumber(6706, { locale: "de-DE" })).toBe("6.706");
  });

  it("formats big integers sent as strings exactly (no float round trip)", () => {
    expect(formatNumber("9007199254740993", en)).toBe("9,007,199,254,740,993"); // 2^53 + 1
    expect(formatNumber("-1234", en)).toBe("-1,234");
  });

  it("keeps a decimal string's digits exactly, including trailing zeros", () => {
    expect(formatNumber("12345.50", en)).toBe("12,345.50");
    expect(formatNumber("0.10", en)).toBe("0.10");
    expect(formatNumber("-1234.5600", en)).toBe("-1,234.5600");
    expect(formatNumber("12345.50", { locale: "de-DE" })).toBe("12.345,50");
  });

  it("returns anything that is not a number as it is", () => {
    expect(formatNumber("n/a", en)).toBe("n/a");
    expect(formatNumber(Number.NaN, en)).toBe("NaN");
  });
});

describe("formatBytes", () => {
  it("uses 1024-based units", () => {
    expect(formatBytes(0)).toBe("0 B");
    expect(formatBytes(512)).toBe("512 B");
    expect(formatBytes(1536)).toBe("1.5 KB");
    expect(formatBytes(5 * 1024 * 1024)).toBe("5 MB");
    expect(formatBytes(3.2 * 1024 ** 3)).toBe("3.2 GB");
  });
});

describe("parseTemporal", () => {
  it("reads an RFC 3339 datetime as the instant it names", () => {
    expect(parseTemporal("2026-12-23T11:05:00Z", "datetime")?.toISOString()).toBe("2026-12-23T11:05:00.000Z");
    expect(parseTemporal("2026-12-23T14:05:00+03:00", "datetime")?.toISOString()).toBe("2026-12-23T11:05:00.000Z");
  });

  it("reads a datetime with no zone as UTC, as the server stores it, not as the viewer's local time", () => {
    expect(parseTemporal("2026-12-23T11:05:00", "datetime")?.toISOString()).toBe("2026-12-23T11:05:00.000Z");
  });

  it("reads a date as that calendar day", () => {
    expect(parseTemporal("2026-12-23", "date")?.toISOString()).toBe("2026-12-23T00:00:00.000Z");
  });

  it("is null for anything that is not a date", () => {
    expect(parseTemporal("soon", "datetime")).toBeNull();
    expect(parseTemporal(42, "datetime")).toBeNull();
    expect(parseTemporal("2026-13-45", "date")).toBeNull();
  });
});

describe("formatDate", () => {
  it("shows a datetime in the viewer's zone", () => {
    const at = new Date("2026-12-23T11:05:00Z");
    expect(formatDate(at, "datetime", { ...en, timeZone: "UTC" })).toBe("Dec 23, 2026, 11:05 AM");
    expect(formatDate(at, "datetime", { ...en, timeZone: "Africa/Nairobi" })).toBe("Dec 23, 2026, 2:05 PM");
  });

  it("never shifts a date by a day, whatever zone the viewer is in", () => {
    const day = parseTemporal("2026-12-23", "date")!;
    expect(formatDate(day, "date", { ...en, timeZone: "Pacific/Honolulu" })).toBe("Dec 23, 2026");
    expect(formatDate(day, "date", { ...en, timeZone: "Pacific/Kiritimati" })).toBe("Dec 23, 2026");
  });
});

describe("formatRelative", () => {
  const now = new Date("2026-12-23T12:00:00Z");
  const ago = (ms: number) => formatRelative(new Date(now.getTime() - ms), now, "en-US");
  const SECOND = 1000;
  const MINUTE = 60 * SECOND;
  const HOUR = 60 * MINUTE;
  const DAY = 24 * HOUR;

  it("reads naturally in the past", () => {
    expect(ago(5 * SECOND)).toBe("5 seconds ago");
    expect(ago(3 * MINUTE)).toBe("3 minutes ago");
    expect(ago(5 * HOUR)).toBe("5 hours ago");
    expect(ago(DAY)).toBe("yesterday");
    expect(ago(10 * DAY)).toBe("10 days ago");
    expect(ago(60 * DAY)).toBe("2 months ago");
    expect(ago(800 * DAY)).toBe("2 years ago");
  });

  it("and in the future", () => {
    expect(formatRelative(new Date(now.getTime() + 3 * DAY), now, "en-US")).toBe("in 3 days");
    expect(formatRelative(new Date(now.getTime() + 2 * HOUR), now, "en-US")).toBe("in 2 hours");
  });
});

describe("formatExact", () => {
  const moment = new Date("2026-12-24T03:32:14Z");

  it("names the second and the zone, in the zone it is asked for", () => {
    expect(formatExact(moment, { locale: "en-US", timeZone: "Africa/Nairobi" })).toBe("Dec 24, 2026, 6:32:14 AM GMT+3");
    expect(formatExact(moment, { locale: "en-US", timeZone: "UTC" })).toBe("Dec 24, 2026, 3:32:14 AM UTC");
    expect(formatExact(moment, { locale: "en-US", timeZone: "America/Los_Angeles" })).toBe("Dec 23, 2026, 7:32:14 PM PST");
  });

  it("is the same moment as the list's, only more exact", () => {
    // The list keeps minutes and no zone (`formatDate`): the two agree on the day and the minute.
    expect(formatDate(moment, "datetime", { locale: "en-US", timeZone: "Africa/Nairobi" })).toBe("Dec 24, 2026, 6:32 AM");
  });
});
