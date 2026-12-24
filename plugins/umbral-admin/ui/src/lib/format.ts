/**
 * Display formatting for the data tables. Everything is pure and takes an explicit locale, time zone and "now",
 * so the output is testable and does not depend on where the tests run.
 */
export interface FormatOptions {
  /** A BCP 47 tag; the browser's own when omitted. */
  locale?: string;
  /** An IANA zone for datetimes; the viewer's own when omitted. */
  timeZone?: string;
}

function decimalSeparator(locale: string | undefined): string {
  return new Intl.NumberFormat(locale).formatToParts(1.1).find((part) => part.type === "decimal")?.value ?? ".";
}

/**
 * Numbers are grouped by locale. `bigint` and decimal columns reach the browser as strings so no digit is lost;
 * they are formatted from the digits themselves, never through a float.
 */
export function formatNumber(value: number | string, { locale }: FormatOptions = {}): string {
  if (typeof value === "number") return new Intl.NumberFormat(locale).format(value);
  const decimal = /^(-?\d+)\.(\d+)$/.exec(value);
  if (decimal) {
    const [, whole, fraction] = decimal;
    return `${new Intl.NumberFormat(locale).format(BigInt(whole!))}${decimalSeparator(locale)}${fraction}`;
  }
  if (/^-?\d+$/.test(value)) return new Intl.NumberFormat(locale).format(BigInt(value));
  return value;
}

export function formatBytes(bytes: number): string {
  const units = ["B", "KB", "MB", "GB", "TB"];
  let size = bytes;
  let unit = 0;
  while (size >= 1024 && unit < units.length - 1) {
    size /= 1024;
    unit += 1;
  }
  // One decimal at most, and none when it would be ".0".
  return `${Number.isInteger(size) ? size : Math.round(size * 10) / 10} ${units[unit]}`;
}

/**
 * A server date or datetime as a `Date`, or `null` when it is not one. A date is that calendar day (midnight
 * UTC, displayed in UTC, so it never slides to the neighbouring day in the viewer's zone). A datetime with no
 * zone is read as UTC, because that is how the server stores it, not as the viewer's local time.
 */
export function parseTemporal(raw: unknown, kind: "date" | "datetime"): Date | null {
  if (typeof raw !== "string") return null;
  if (kind === "date") {
    const match = /^(\d{4})-(\d{2})-(\d{2})$/.exec(raw);
    if (!match) return null;
    const [year, month, day] = [Number(match[1]), Number(match[2]), Number(match[3])];
    const date = new Date(Date.UTC(year, month - 1, day));
    // Reject 2026-13-45 and 2026-02-30, which `Date.UTC` would quietly roll over.
    return date.getUTCMonth() === month - 1 && date.getUTCDate() === day ? date : null;
  }
  const hasZone = /(Z|[+-]\d{2}:?\d{2})$/i.test(raw);
  const date = new Date(hasZone ? raw : `${raw}Z`);
  return Number.isNaN(date.getTime()) ? null : date;
}

export function formatDate(date: Date, kind: "date" | "datetime", { locale, timeZone }: FormatOptions = {}): string {
  return kind === "date"
    ? new Intl.DateTimeFormat(locale, { dateStyle: "medium", timeZone: "UTC" }).format(date)
    : new Intl.DateTimeFormat(locale, { dateStyle: "medium", timeStyle: "short", timeZone }).format(date);
}

/**
 * A moment to the second, with the zone it is shown in: "Dec 24, 2026, 6:32:14 AM EAT". For where the exact time is the point (one audit
 * entry), not for a list, where minutes are enough and the zone would be repeated on every row. `dateStyle` and `timeStyle` cannot be
 * combined with a zone name, so the fields are spelled out.
 */
export function formatExact(date: Date, { locale, timeZone }: FormatOptions = {}): string {
  return new Intl.DateTimeFormat(locale, { year: "numeric", month: "short", day: "numeric", hour: "numeric", minute: "2-digit", second: "2-digit", timeZoneName: "short", timeZone }).format(date);
}

const MINUTE = 60;
const HOUR = 60 * MINUTE;
const DAY = 24 * HOUR;

/** "3 minutes ago", "in 3 days": the hover text that goes with an absolute date. */
export function formatRelative(date: Date, now: Date, locale?: string): string {
  const seconds = Math.round((date.getTime() - now.getTime()) / 1000);
  const formatter = new Intl.RelativeTimeFormat(locale, { numeric: "auto" });
  const magnitude = Math.abs(seconds);
  if (magnitude < MINUTE) return formatter.format(seconds, "second");
  if (magnitude < HOUR) return formatter.format(Math.round(seconds / MINUTE), "minute");
  if (magnitude < DAY) return formatter.format(Math.round(seconds / HOUR), "hour");
  if (magnitude < 30 * DAY) return formatter.format(Math.round(seconds / DAY), "day");
  if (magnitude < 365 * DAY) return formatter.format(Math.round(seconds / (30 * DAY)), "month");
  return formatter.format(Math.round(seconds / (365 * DAY)), "year");
}
