---
name: admin-spa-widgets
description: Use when changing how the admin SPA draws a dashboard tile (a widget kind, a chart's colours or axis, a widget filter such as the date+time range) or when a chart looks wrong under a theme or a strict CSP.
---

# The admin SPA's widget renderer

## Context

A dashboard tile is a `WidgetSpec` (title, kind, span, filters) plus a `WidgetPayload` typed by its kind (`plugins/umbral-admin/src/widgets.rs`; the TS mirror is in `ui/src/lib/api-types.ts`). `WidgetTile` (`ui/src/features/widgets/widget-tile.tsx`) renders every kind and its four states (loading, nothing for this range, failed + retry, data); `WidgetGrid` is the 12-column grid. The tiles are fed by `features/dashboard/`: `useDashboardCatalog()` (`GET /dashboard/catalog` → `WidgetCatalogEntry[]`), `useWidgetData(key, params)` (`GET /dashboard/widgets/{key}/data` → `WidgetData`, `keepPreviousData`) and `useExportHref(key, params)` (a plain `<a download>` to `…/export.csv` under the same params). `DashboardPage` is the Overview: `QueryBoundary` over the catalog, then a `WidgetGrid` of `WidgetCard`s. `WidgetCard` owns one tile's filter state and its refusal logic (below); a tile never knows a URL.

## Approach

1. **Charts are data first.** `chart-options.ts` is pure: `cartesian`, `donut`, `radial`, `heatmap`, `sparkline` return `{type, series, options}` for ApexCharts from a payload and a `ChartTheme`. Test options there, not through a DOM. Only `apex-chart.tsx` imports `react-apexcharts` and `apexcharts.css`, so the library is one lazy chunk (`widget-bodies.tsx` `lazy()`s it).
2. **Colours.** Series take `--chart-1..5` in order and never cycle: `foldSlices` / `foldSeries` (`chart-data.ts`) fold the extras into "Other". Heatmap is one hue in five steps from the card surface to chart-1. Text never wears a series colour. Tokens are `oklch(...)`, which ApexCharts cannot read, so `lib/color.ts` converts them to hex in pure code (no canvas). `useChartTheme` re-reads them when `<html>` changes class/`data-theme` through a `MutationObserver`; reading on the theme provider's state change would read the OLD theme, because the provider writes the attribute in an effect that runs after the chart's own.
3. **A date axis is a time axis.** When `x_type` is `date`/`datetime` and every x parses, the axis is ApexCharts' `datetime` type so it thins labels itself; labels must never touch.
4. **Card tiles.** Value and unit are one `whitespace-nowrap` line. The sparkline is the part that yields: the tile is a Tailwind `@container` and the sparkline shows from `@[15rem]`. A change is neutral ink with an arrow (the payload does not say whether up is good).
5. **Filters.** `widget-filters.ts` is the pure side (initial state, the query parameters, ISO-with-offset, presets, `rangeIsValid`); `widget-filter.tsx` the controls. Period → `period=30d`; choice → `<key>=<value>`; date range → `start=YYYY-MM-DD&end=...`; **date+time range** → `start`/`end` as ISO-8601 with the viewer's UTC offset, the zone stated in the popover, time inputs at least `w-32`, Apply off until the end is after the start, future days disabled.
6. **The controls are drawn from the ANSWER, never from the ask.** `WidgetCard` keeps only what the person explicitly picked (`picked`) and sends only that, so the server's remembered pick and its default apply to the rest. What a control shows is `statesFromAnswer(...)` over the answer's `active` / `active_start` / `active_end`; a range with nothing in force shows its label (`describeRange(kind, state, label)`), and before the first answer a range shows its label too (`unconfirmed`). A range's Clear arrives as an empty `FilterState`; `WidgetCard.onFilter` turns that into `{cleared: true}`, which `filterParams` sends as the empty pair `start=&end=` (omitting the params would leave the server on its remembered window, so Clear would do nothing).
7. **A refused range (422 with `fields.start` or `fields.end`) is not an error state.** With an earlier good answer (`lastGood`) the tile keeps that data, the control keeps the window THAT data belongs to (drawn refused: destructive tone, `circle-alert`), and one `role=alert` line under the header carries the server's reason; no Try again, no Reset. With no earlier answer the status is `refused`: no chart, the same line, one action "Reset the range" (`start=&end=`). The widget window parameters are `start`/`end` (never `from`/`to`) and the server's parser is strict. Tests: `features/dashboard/__tests__/dashboard.test.tsx` (one per case; mutate `widget-card.tsx` to prove they bite).
8. **Links in a payload are data.** A table's or feed's `view_all_url` / `object_link` is followed only when it is a local path (`/…`, not `//`, no backslash).

## Pitfalls

- jsdom cannot lay out SVG: tests replace `react-apexcharts` with a stand-in that exposes the type, series and options it was handed (see `widgets/__tests__/widgets.test.tsx`).
- ApexCharts v8's own legend injects a `<style>` (with a `chart.nonce` hook); the tiles draw their own HTML legend and set `legend.show: false`, so none is injected. Whether ApexCharts is otherwise clean under `default-src 'self'` is for the CSP browser check (`/app/csp-probe` lists violations live).
- `--primary` is never a text colour (`design-rules.test.ts` enforces it): use `text-syntax-string` for JSON strings, ink for icons, `TextLink` for links.

## See also

- `.claude/skills/admin-spa-records.md`, `.claude/skills/admin-spa-embed.md`
- `features/dashboard/widget-card.tsx`, `features/dashboard/api.ts`; `plugins/umbral-admin/src/widgets.rs`; the design surface pages `/admin/widgets`, `/admin/`
