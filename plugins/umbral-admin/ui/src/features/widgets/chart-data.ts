import type { ChartPoint, Series } from "@/lib/api-types";

/**
 * A chart never cycles its palette: there are five colours (chart-1..5), so anything past that is folded into
 * "Other" rather than drawn in a repeated hue that reads as the same thing.
 */
export const MAX_CHART_SERIES = 5;

export interface Slice {
  label: string;
  value: number;
  color?: string | null | undefined;
}

/** The biggest slices up to the palette, the rest summed into one "Other" slice (kept last). */
export function foldSlices(slices: Slice[], max = MAX_CHART_SERIES): Slice[] {
  if (slices.length <= max) return slices;
  const ranked = [...slices].sort((a, b) => b.value - a.value);
  const head = ranked.slice(0, max - 1);
  const rest = ranked.slice(max - 1);
  return [...head, { label: "Other", value: rest.reduce((sum, slice) => sum + slice.value, 0) }];
}

/** The categories of a set of series (every series shares the first one's x order), and each series as aligned numbers. */
export function alignSeries(series: Series[]): { categories: string[]; series: Array<{ name: string; data: number[] }> } {
  const categories: string[] = [];
  for (const s of series) for (const point of s.points) if (!categories.includes(point.x)) categories.push(point.x);
  return {
    categories,
    series: series.map((s) => {
      const byX = new Map<string, number>(s.points.map((point: ChartPoint) => [point.x, point.y]));
      return { name: s.name, data: categories.map((x) => byX.get(x) ?? 0) };
    }),
  };
}

/** Fold the smallest series (by total) into one "Other" series (summed per x) when there are more than the palette holds. */
export function foldSeries(aligned: ReturnType<typeof alignSeries>, max = MAX_CHART_SERIES): ReturnType<typeof alignSeries> {
  if (aligned.series.length <= max) return aligned;
  const total = (data: number[]) => data.reduce((sum, value) => sum + value, 0);
  const ranked = [...aligned.series].sort((a, b) => total(b.data) - total(a.data));
  const head = ranked.slice(0, max - 1);
  const rest = ranked.slice(max - 1);
  const other = aligned.categories.map((_, i) => rest.reduce((sum, s) => sum + (s.data[i] ?? 0), 0));
  return { categories: aligned.categories, series: [...head, { name: "Other", data: other }] };
}

/** 1,200 → "1.2k", 3,400,000 → "3.4M": axis labels, where the full number does not fit. */
export function compact(value: number): string {
  const abs = Math.abs(value);
  const trim = (n: number) => n.toFixed(1).replace(/\.0$/, "");
  if (abs >= 1e6) return `${trim(value / 1e6)}M`;
  if (abs >= 1e3) return `${trim(value / 1e3)}k`;
  return String(Math.round(value * 10) / 10);
}

/** Whether a payload has anything to draw: a tile with nothing to show says so instead of drawing an empty chart. */
export function isEmptyPayload(payload: { kind: string } & Record<string, unknown>): boolean {
  const arrays = {
    line: "series",
    bar: "series",
    donut: "slices",
    radial: "tracks",
    heatmap: "rows",
    progress: "items",
    table: "rows",
    feed: "items",
  } as const;
  const key = arrays[payload.kind as keyof typeof arrays];
  if (!key) return false;
  const list = payload[key];
  if (!Array.isArray(list) || list.length === 0) return true;
  if (payload.kind === "line" || payload.kind === "bar") return (list as Series[]).every((s) => s.points.length === 0);
  if (payload.kind === "donut") return (list as Slice[]).every((slice) => slice.value === 0);
  return false;
}
