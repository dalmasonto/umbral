import type { ApexOptions } from "apexcharts";
import { mixHex } from "@/lib/color";
import type { BarPayload, DonutPayload, HeatmapPayload, LinePayload, RadialPayload } from "@/lib/api-types";
import { alignSeries, compact, foldSeries, foldSlices, MAX_CHART_SERIES } from "@/features/widgets/chart-data";
import { timeAxis } from "@/features/widgets/chart-time";

/** The colours a chart needs, already resolved to hex (ApexCharts shades colours itself and cannot read oklch). */
export interface ChartTheme {
  /** chart-1..chart-5, in the order series take them. */
  series: string[];
  ink: string;
  grid: string;
  surface: string;
  foreground: string;
  dark: boolean;
  fontFamily: string;
}

export interface ChartConfig {
  type: "line" | "bar" | "donut" | "radialBar" | "heatmap" | "area";
  series: ApexOptions["series"];
  options: ApexOptions;
}

const colorAt = (theme: ChartTheme, index: number) => theme.series[index % MAX_CHART_SERIES] ?? "#888888";

/** A series (or slice) that names its own colour keeps it, when it is a plain hex; otherwise the palette in order. */
const pick = (theme: ChartTheme, explicit: Array<string | null | undefined>) =>
  explicit.map((own, i) => (own && /^#[0-9a-f]{3,8}$/i.test(own) ? own : colorAt(theme, i)));

function base(theme: ChartTheme, height: number): NonNullable<ApexOptions["chart"]> {
  return {
    height,
    fontFamily: theme.fontFamily,
    background: "transparent",
    foreColor: theme.ink,
    toolbar: { show: false },
    zoom: { enabled: false },
    animations: { enabled: false },
    parentHeightOffset: 0,
    // ApexCharts appends inline <style> elements (its base stylesheet, and legend styles for every chart) unless told not to, and the
    // production policy blocks those. Its stylesheet ships with the app instead (`apexcharts/dist/apexcharts.css` in apex-chart.tsx),
    // and the built-in legend is off (the tile draws its own), so nothing is lost.
    injectStyleSheet: false,
  };
}

const label = (theme: ChartTheme) => ({ style: { fontSize: "11px", colors: theme.ink } });
const tooltip = (theme: ChartTheme): ApexOptions["tooltip"] => ({ theme: theme.dark ? "dark" : "light" });

/**
 * Line and bar (vertical) charts: series on a shared axis, five colours at most, grid and ink from the theme. A date
 * axis is a real time axis, so ApexCharts thins the labels itself and they never touch; a category axis is labelled
 * as it comes.
 */
export function cartesian(kind: "line" | "bar", payload: LinePayload | BarPayload, theme: ChartTheme, height = 220): ChartConfig {
  // A line may ask to be drawn as an area (the line with its fill); a bar may ask to run sideways, one bar per category, which suits
  // names too long for a column's foot. A sideways bar has categories, never a time axis.
  const area = kind === "line" && "area" in payload && payload.area === true;
  const horizontal = kind === "bar" && "horizontal" in payload && payload.horizontal === true;
  const type = area ? "area" : kind;
  const { categories, series } = foldSeries(alignSeries(payload.series));
  const colors = series.map((_, i) => colorAt(theme, i));
  const axisLabel = label(theme);
  // A date axis when every x is a real date and the payload says so (`date` / `datetime`): a real time axis, so ApexCharts thins
  // the labels itself and they never touch. Its labels follow the series' own grain (see chart-time.ts).
  const time = horizontal ? null : timeAxis(categories, payload.x_type);
  const stamps = time?.stamps ?? [];
  return {
    type,
    series: series.map((s) => ({ name: s.name, data: time ? s.data.map((y, i) => ({ x: stamps[i] ?? 0, y })) : s.data })),
    options: {
      chart: { ...base(theme, height), type },
      colors,
      dataLabels: { enabled: false },
      legend: { show: false },
      stroke: kind === "line" ? { curve: "straight", width: 2 } : { show: true, width: 2, colors: [theme.surface] },
      ...(area ? { fill: { type: "solid", opacity: 0.14 } } : {}),
      markers: { size: 0, strokeColors: theme.surface, strokeWidth: 2, hover: { size: 4 } },
      plotOptions: { bar: { borderRadius: 4, borderRadiusApplication: "end", columnWidth: "58%", ...(horizontal ? { horizontal: true, barHeight: "58%" } : {}) } },
      grid: { borderColor: theme.grid, strokeDashArray: 3, padding: { left: 4, right: 8, top: 0, bottom: 0 } },
      xaxis: {
        ...(time
          ? { type: "datetime" as const, labels: { ...axisLabel, datetimeUTC: time.utc, formatter: (_value: string, stamp?: number) => (stamp === undefined ? _value : time.label(stamp)) } }
          : // On a sideways bar the categories are on the vertical axis and the figures run along the horizontal one, so the figures' formatter lives here.
            { categories, labels: horizontal ? { ...axisLabel, formatter: (value: string) => compact(Number(value)) } : axisLabel }),
        axisBorder: { color: theme.grid },
        axisTicks: { show: false },
        tooltip: { enabled: false },
      },
      // Not on a sideways bar: its vertical axis holds the category names, and a number formatter turns every one of them into "NaN".
      yaxis: horizontal ? { labels: axisLabel } : { tickAmount: 4, labels: { ...axisLabel, formatter: (value: number) => compact(value) } },
      tooltip: { ...tooltip(theme), ...(time ? { x: { formatter: (stamp: number) => time.tooltip(stamp) } } : {}), ...(kind === "line" ? { shared: true, intersect: false } : {}), y: { formatter: (value: number | null) => (value == null ? "" : value.toLocaleString()) } },
    },
  };
}

/** The series names and the colour each is drawn in, for the legend above a chart (shown from two series up). */
export function legendFor(payload: LinePayload | BarPayload, theme: ChartTheme): Array<{ name: string; color: string }> {
  return foldSeries(alignSeries(payload.series)).series.map((s, i) => ({ name: s.name, color: colorAt(theme, i) }));
}

export function donut(payload: DonutPayload, theme: ChartTheme, height = 220): ChartConfig & { legend: Array<{ name: string; color: string }> } {
  const slices = foldSlices(payload.slices.map((s) => ({ label: s.label, value: s.value, color: s.color })));
  const colors = pick(theme, slices.map((s) => s.color));
  return {
    type: "donut",
    series: slices.map((s) => s.value),
    legend: slices.map((s, i) => ({ name: s.label, color: colors[i] ?? colorAt(theme, i) })),
    options: {
      chart: { ...base(theme, height), type: "donut" },
      labels: slices.map((s) => s.label),
      colors,
      dataLabels: { enabled: false },
      legend: { show: false },
      stroke: { width: 2, colors: [theme.surface] },
      tooltip: tooltip(theme),
      plotOptions: {
        pie: {
          donut: {
            size: "68%",
            labels: {
              show: true,
              name: { fontSize: "12px", color: theme.ink },
              value: { fontSize: "20px", fontWeight: 600, color: theme.foreground, formatter: (v: string) => Number(v).toLocaleString() },
              total: { show: true, label: "Total", color: theme.ink, formatter: (w: { globals: { seriesTotals: number[] } }) => w.globals.seriesTotals.reduce((a, b) => a + b, 0).toLocaleString() },
            },
          },
        },
      },
    },
  };
}

export function radial(payload: RadialPayload, theme: ChartTheme, height = 220): ChartConfig & { legend: Array<{ name: string; color: string }> } {
  const tracks = payload.tracks.slice(0, MAX_CHART_SERIES);
  const colors = pick(theme, tracks.map((t) => t.color));
  return {
    type: "radialBar",
    series: tracks.map((t) => Math.min(100, Math.max(0, t.value))),
    legend: tracks.map((t, i) => ({ name: t.label, color: colors[i] ?? colorAt(theme, i) })),
    options: {
      chart: { ...base(theme, height), type: "radialBar" },
      labels: tracks.map((t) => t.label),
      colors,
      legend: { show: false },
      stroke: { lineCap: "round" },
      plotOptions: {
        radialBar: {
          hollow: { size: "38%" },
          track: { background: theme.grid, margin: 6 },
          dataLabels: { name: { fontSize: "12px", color: theme.ink }, value: { fontSize: "18px", fontWeight: 600, color: theme.foreground, formatter: (v: number) => `${v}%` } },
        },
      },
    },
  };
}

/** Heatmap is magnitude, so it is ONE hue in five steps from the surface to chart-1, never a rainbow. */
export function heatmap(payload: HeatmapPayload, theme: ChartTheme, height = 220): ChartConfig & { ramp: string[] } {
  const all = payload.rows.flatMap((row) => row.cells.map((cell) => cell.y));
  const low = all.length ? Math.min(...all) : 0;
  const high = all.length ? Math.max(...all) : 0;
  const step = (high - low) / 5 || 1;
  const ramp = [0.12, 0.32, 0.54, 0.77, 1].map((t) => mixHex(theme.surface, colorAt(theme, 0), t));
  const ranges = ramp.map((color, i) => ({ from: low + step * i, to: i === 4 ? high : low + step * (i + 1) - 0.0001, color }));
  const categories = payload.rows[0]?.cells.map((cell) => cell.x) ?? [];
  const axisLabel = label(theme);
  return {
    type: "heatmap",
    ramp,
    series: payload.rows.map((row) => ({ name: row.name, data: row.cells.map((cell) => ({ x: cell.x, y: cell.y })) })),
    options: {
      chart: { ...base(theme, height), type: "heatmap" },
      dataLabels: { enabled: false },
      legend: { show: false },
      plotOptions: { heatmap: { radius: 2, enableShades: false, colorScale: { ranges } } },
      stroke: { width: 2, colors: [theme.surface] },
      xaxis: { categories, labels: axisLabel, axisBorder: { show: false }, axisTicks: { show: false }, tooltip: { enabled: false } },
      yaxis: { labels: axisLabel },
      tooltip: tooltip(theme),
    },
  };
}

/** The tiny trend line under a card's value: no axes, no tooltip, one muted-ink hue. */
export function sparkline(points: number[], theme: ChartTheme): ChartConfig {
  return {
    type: "area",
    series: [{ data: points }],
    options: {
      chart: { type: "area", height: 32, width: 96, sparkline: { enabled: true }, animations: { enabled: false }, injectStyleSheet: false },
      colors: [theme.ink],
      stroke: { curve: "straight", width: 1.5 },
      fill: { type: "solid", opacity: 0.12 },
      tooltip: { enabled: false },
    },
  };
}
