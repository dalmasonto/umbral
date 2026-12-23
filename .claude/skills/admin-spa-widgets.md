---
name: admin-spa-widgets
description: Use when changing how the admin SPA draws a dashboard tile (a widget kind, a chart's colours or axis, a widget filter such as the date+time range) or when a chart looks wrong under a theme or a strict CSP.
---

# The admin SPA's widget renderer

## Context

A dashboard tile is a `WidgetSpec` (title, kind, span, filters) plus a `WidgetPayload` typed by its kind (`plugins/umbral-admin/src/widgets.rs`; the TS mirror is in `ui/src/lib/api-types.ts`). `WidgetTile` (`ui/src/features/widgets/widget-tile.tsx`) renders every kind and its four states (loading, nothing for this range, failed + retry, data); `WidgetGrid` is the 12-column grid. The endpoints that serve tiles were not pinned when this was written, so the renderer takes a spec and a payload and guesses no URL: wire a `useWidgetData(key, params)` hook once `dashboard/widgets/{key}/data` is.

## Approach

1. **Charts are data first.** `chart-options.ts` is pure: `cartesian`, `donut`, `radial`, `heatmap`, `sparkline` return `{type, series, options}` for ApexCharts from a payload and a `ChartTheme`. Test options there, not through a DOM. Only `apex-chart.tsx` imports `react-apexcharts` and `apexcharts.css`, so the library is one lazy chunk (`widget-bodies.tsx` `lazy()`s it).
2. **Colours.** Series take `--chart-1..5` in order and never cycle: `foldSlices` / `foldSeries` (`chart-data.ts`) fold the extras into "Other". Heatmap is one hue in five steps from the card surface to chart-1. Text never wears a series colour. Tokens are `oklch(...)`, which ApexCharts cannot read, so `lib/color.ts` converts them to hex in pure code (no canvas). `useChartTheme` re-reads them when `<html>` changes class/`data-theme` through a `MutationObserver`; reading on the theme provider's state change would read the OLD theme, because the provider writes the attribute in an effect that runs after the chart's own.
3. **A date axis is a time axis.** When `x_type` is `date`/`datetime` and every x parses, the axis is ApexCharts' `datetime` type so it thins labels itself; labels must never touch.
4. **Card tiles.** Value and unit are one `whitespace-nowrap` line. The sparkline is the part that yields: the tile is a Tailwind `@container` and the sparkline shows from `@[15rem]`. A change is neutral ink with an arrow (the payload does not say whether up is good).
5. **Filters.** `widget-filters.ts` is the pure side (initial state, the query parameters, ISO-with-offset, presets, `rangeIsValid`); `widget-filter.tsx` the controls. Period → `period=30d`; choice → `<key>=<value>`; date range → `start=YYYY-MM-DD&end=...`; **date+time range** → `start`/`end` as ISO-8601 with the viewer's UTC offset, the zone stated in the popover, time inputs at least `w-32`, Apply off until the end is after the start, future days disabled.
6. **Links in a payload are data.** A table's or feed's `view_all_url` / `object_link` is followed only when it is a local path (`/…`, not `//`, no backslash).

## Pitfalls

- jsdom cannot lay out SVG: tests replace `react-apexcharts` with a stand-in that exposes the type, series and options it was handed (see `widgets/__tests__/widgets.test.tsx`).
- ApexCharts v8's own legend injects a `<style>` (with a `chart.nonce` hook); the tiles draw their own HTML legend and set `legend.show: false`, so none is injected. Whether ApexCharts is otherwise clean under `default-src 'self'` is for the CSP browser check (`/app/csp-probe` lists violations live).
- `--primary` is never a text colour (`design-rules.test.ts` enforces it): use `text-syntax-string` for JSON strings, ink for icons, `TextLink` for links.

## See also

- `.claude/skills/admin-spa-records.md`, `.claude/skills/admin-spa-embed.md`
- `plugins/umbral-admin/src/widgets.rs`; the design surface pages `/admin/widgets`, `/admin/`
