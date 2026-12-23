/**
 * How a chart's date axis is drawn. A date axis used to take whatever zone and format the charting library defaulted
 * to, so a daily series read "17 Dec 00:00" (a time nobody asked for), and for someone west of UTC the day itself could
 * land a day early. The rule is the series' own grain: a series of days is labelled with days, in the calendar the server
 * wrote them in; only a series finer than a day shows a time, in the viewer's own zone.
 */
const DAY = 86_400_000;

export interface TimeAxis {
  /** One timestamp per category, in the order given. */
  stamps: number[];
  /** Day and month series are calendar dates: drawn in UTC so the day never moves. A series with times is drawn in the viewer's zone. */
  utc: boolean;
  /** An axis label for a timestamp. */
  label: (stamp: number) => string;
  /** The longer form the tooltip's header uses. */
  tooltip: (stamp: number) => string;
}

/** The calendar day an ISO timestamp is written with, as UTC midnight: "2026-12-17T00:00:00+03:00" is the 17th, in any zone. */
const dayOf = (x: string): number => {
  const written = /^(\d{4})-(\d{2})-(\d{2})/.exec(x);
  return written ? Date.UTC(Number(written[1]), Number(written[2]) - 1, Number(written[3])) : Date.parse(x);
};

const format = (options: Intl.DateTimeFormatOptions) => {
  const formatter = new Intl.DateTimeFormat(undefined, options);
  return (stamp: number) => formatter.format(stamp);
};

/** The smallest gap between two distinct points, or null for fewer than two. */
function smallestGap(instants: number[]): number | null {
  const sorted = [...new Set(instants)].sort((a, b) => a - b);
  let gap: number | null = null;
  for (let i = 1; i < sorted.length; i += 1) {
    const step = (sorted[i] as number) - (sorted[i - 1] as number);
    gap = gap === null ? step : Math.min(gap, step);
  }
  return gap;
}

/** Whether a timestamp string carries a time of day that is not midnight: a lone point cannot say its grain by its gaps. */
const hasTimeOfDay = (x: string): boolean => {
  const time = /T(\d{2}):(\d{2}):?(\d{2})?/.exec(x);
  return time !== null && (time[1] !== "00" || time[2] !== "00" || (time[3] ?? "00") !== "00");
};

/** The axis for these x values, or null when they are not all dates (the chart is then a category axis). */
export function timeAxis(categories: string[], xType: string): TimeAxis | null {
  if ((xType !== "date" && xType !== "datetime") || categories.length === 0) return null;
  const instants = categories.map((x) => Date.parse(x));
  if (instants.some(Number.isNaN)) return null;

  const gap = smallestGap(instants);
  const fine = xType === "datetime" && (gap === null ? categories.some(hasTimeOfDay) : gap < DAY);
  if (fine) {
    const span = Math.max(...instants) - Math.min(...instants);
    const clock = format({ hour: "2-digit", minute: "2-digit" });
    const dated = format({ month: "short", day: "numeric", hour: "2-digit", minute: "2-digit" });
    return {
      stamps: instants,
      utc: false,
      // Within a day or so the date is the same on every label and says nothing: only the time.
      label: span < 2 * DAY ? clock : dated,
      tooltip: format({ year: "numeric", month: "short", day: "numeric", hour: "2-digit", minute: "2-digit" }),
    };
  }

  const stamps = categories.map(dayOf);
  const monthly = gap !== null && gap >= 27 * DAY;
  const years = new Set(stamps.map((stamp) => new Date(stamp).getUTCFullYear()));
  const day = format({ month: "short", day: "numeric", ...(years.size > 1 ? { year: "numeric" as const } : {}), timeZone: "UTC" });
  const month = format({ month: "short", year: "numeric", timeZone: "UTC" });
  return {
    stamps,
    utc: true,
    label: monthly ? month : day,
    tooltip: monthly ? month : format({ year: "numeric", month: "short", day: "numeric", timeZone: "UTC" }),
  };
}
