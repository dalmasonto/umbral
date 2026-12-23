import type { WidgetFilterSpec } from "@/lib/api-types";

/**
 * What a person has chosen for one filter. A period or a choice is one `value`; a date range is `start` and `end`
 * (`YYYY-MM-DD`); a date-and-time range is `start` and `end` as ISO-8601 with the viewer's UTC offset.
 */
export interface FilterState {
  value?: string;
  start?: string;
  end?: string;
  /** A range that was asked to be cleared: sent as the empty pair (`start=&end=`), which the server defines as no window. */
  cleared?: true;
}
export type FilterStates = Record<string, FilterState>;

export function initialFilterStates(specs: WidgetFilterSpec[]): FilterStates {
  const out: FilterStates = {};
  for (const spec of specs) {
    if (spec.kind === "date_range" || spec.kind === "datetime_range") {
      const state: FilterState = {};
      if (spec.active_start) state.start = spec.active_start;
      if (spec.active_end) state.end = spec.active_end;
      out[spec.key] = state;
    } else {
      const value = spec.active ?? spec.default;
      out[spec.key] = value ? { value } : {};
    }
  }
  return out;
}

/** The query parameters the data endpoint reads: `period=30d`, `<choice key>=<value>`, `start=...&end=...`. */
export function filterParams(specs: WidgetFilterSpec[], states: FilterStates): Record<string, string> {
  const out: Record<string, string> = {};
  for (const spec of specs) {
    const state = states[spec.key] ?? {};
    if (spec.kind === "period") {
      if (state.value) out["period"] = state.value;
    } else if (spec.kind === "choice") {
      if (state.value) out[spec.key] = state.value;
    } else if (state.cleared) {
      out["start"] = "";
      out["end"] = "";
    } else if (state.start && state.end) {
      out["start"] = state.start;
      out["end"] = state.end;
    }
  }
  return out;
}

/**
 * What the controls show once the server has answered: the filters it reports in force, nothing else. A control never
 * shows the window that was asked for if the server did not apply it, and one with nothing in force shows its label.
 */
export function statesFromAnswer(answered: WidgetFilterSpec[]): FilterStates {
  const out: FilterStates = {};
  for (const spec of answered) {
    if (spec.kind === "date_range" || spec.kind === "datetime_range") {
      out[spec.key] = spec.active_start && spec.active_end ? { start: spec.active_start, end: spec.active_end } : {};
    } else {
      out[spec.key] = spec.active ? { value: spec.active } : {};
    }
  }
  return out;
}

const pad = (n: number, width = 2) => String(n).padStart(width, "0");

/** `2026-12-19T09:12:00+03:00`: a moment with the viewer's own UTC offset, which is what a range filter sends. */
export function toOffsetIso(date: Date): string {
  const offset = -date.getTimezoneOffset();
  const sign = offset >= 0 ? "+" : "-";
  const abs = Math.abs(offset);
  return (
    `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())}T` +
    `${pad(date.getHours())}:${pad(date.getMinutes())}:${pad(date.getSeconds())}${sign}${pad(Math.floor(abs / 60))}:${pad(abs % 60)}`
  );
}

/** `YYYY-MM-DD` of a local day. */
export const toDay = (date: Date) => `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())}`;

/** A `YYYY-MM-DD` as a local-midnight date; `undefined` when it is not one. */
export function fromDay(value: string | undefined): Date | undefined {
  const match = value ? /^(\d{4})-(\d{2})-(\d{2})/.exec(value) : null;
  return match ? new Date(Number(match[1]), Number(match[2]) - 1, Number(match[3])) : undefined;
}

/** The viewer's zone, stated next to a time range so nobody has to guess what "08:00" means: "Africa/Nairobi (UTC+3)". */
export function zoneLabel(now = new Date()): string {
  const name = Intl.DateTimeFormat().resolvedOptions().timeZone;
  const offset = -now.getTimezoneOffset();
  const sign = offset >= 0 ? "+" : "-";
  const hours = Math.floor(Math.abs(offset) / 60);
  const minutes = Math.abs(offset) % 60;
  return `${name} (UTC${sign}${hours}${minutes ? `:${pad(minutes)}` : ""})`;
}

export interface RangePreset {
  label: string;
  range: (now: Date) => { start: Date; end: Date };
}

const HOUR = 3_600_000;
export const DATETIME_PRESETS: RangePreset[] = [
  { label: "Last hour", range: (now) => ({ start: new Date(now.getTime() - HOUR), end: now }) },
  { label: "Last 24 hours", range: (now) => ({ start: new Date(now.getTime() - 24 * HOUR), end: now }) },
  { label: "Today", range: (now) => ({ start: new Date(now.getFullYear(), now.getMonth(), now.getDate()), end: now }) },
  { label: "Last 7 days", range: (now) => ({ start: new Date(now.getTime() - 7 * 24 * HOUR), end: now }) },
];
export const DATE_PRESETS: RangePreset[] = [
  { label: "Last 7 days", range: (now) => ({ start: new Date(now.getFullYear(), now.getMonth(), now.getDate() - 6), end: now }) },
  { label: "Last 30 days", range: (now) => ({ start: new Date(now.getFullYear(), now.getMonth(), now.getDate() - 29), end: now }) },
  { label: "This month", range: (now) => ({ start: new Date(now.getFullYear(), now.getMonth(), 1), end: now }) },
];

/** A range is applicable when both ends exist and the end is after the start (the Apply button stays off until then). */
export function rangeIsValid(start: Date | undefined, end: Date | undefined): boolean {
  return !!start && !!end && end.getTime() > start.getTime();
}

/** What the trigger button says about the current choice: "Dec 18, 08:00 – Dec 19, 20:00", or the prompt. */
export function describeRange(kind: "date_range" | "datetime_range", state: FilterState, emptyLabel?: string): string {
  const start = kind === "date_range" ? fromDay(state.start) : state.start ? new Date(state.start) : undefined;
  const end = kind === "date_range" ? fromDay(state.end) : state.end ? new Date(state.end) : undefined;
  if (!start || !end || Number.isNaN(start.getTime()) || Number.isNaN(end.getTime())) return emptyLabel ?? (kind === "date_range" ? "Choose dates" : "Choose a date and time range");
  const options: Intl.DateTimeFormatOptions = kind === "date_range" ? { dateStyle: "medium" } : { month: "short", day: "numeric", hour: "2-digit", minute: "2-digit" };
  const format = new Intl.DateTimeFormat(undefined, options);
  return `${format.format(start)} – ${format.format(end)}`;
}
