import { lazy, Suspense, type ReactNode } from "react";
import { Icon } from "@/components/icon";
import { TEXT_LINK } from "@/components/entity-link";
import { Skeleton } from "@/components/ui/skeleton";
import { cartesian, donut, heatmap, legendFor, radial, sparkline } from "@/features/widgets/chart-options";
import { useChartTheme } from "@/features/widgets/use-chart-theme";
import type { ChartConfig } from "@/features/widgets/chart-options";
import { formatDate, formatNumber, formatRelative, parseTemporal } from "@/lib/format";
import type {
  BarPayload,
  CardPayload,
  DonutPayload,
  FeedPayload,
  HeatmapPayload,
  KpiPayload,
  LinePayload,
  ProgressPayload,
  RadialPayload,
  TablePayload,
  WidgetPayload,
} from "@/lib/api-types";
import { cn } from "@/lib/utils";

// ApexCharts and its stylesheet are only fetched when a tile actually draws a chart.
const ApexChart = lazy(() => import("@/features/widgets/apex-chart"));

function Chart({ config, height = 220, label }: { config: ChartConfig; height?: number; label: string }) {
  return (
    <div role="img" aria-label={label} className="min-w-0">
      <Suspense fallback={<Skeleton className="w-full" style={{ height }} />}>
        <ApexChart config={config} height={height} />
      </Suspense>
    </div>
  );
}

function Legend({ items }: { items: Array<{ name: string; color: string }> }) {
  if (items.length < 2) return null;
  return (
    <ul className="mb-1 flex flex-wrap gap-x-4 gap-y-1 text-xs text-muted-foreground">
      {items.map((item) => (
        <li key={item.name} className="flex items-center gap-1.5">
          <span className="size-2 rounded-sm" style={{ backgroundColor: item.color }} aria-hidden="true" />
          {item.name}
        </li>
      ))}
    </ul>
  );
}

/** A change since the period before, in neutral ink with an arrow: the payload does not say whether up is good. */
function Delta({ percent, label }: { percent: number; label?: string | null | undefined }) {
  const direction = percent > 0 ? "up" : percent < 0 ? "down" : "flat";
  const magnitude = `${formatNumber(Math.round(Math.abs(percent) * 10) / 10)}%`;
  const text = `${percent > 0 ? "+" : percent < 0 ? "-" : ""}${magnitude}`;
  const spoken = `${direction === "flat" ? "No change" : direction === "up" ? "Up" : "Down"} ${magnitude}${label ? ` ${label}` : ""}`;
  return (
    <p className="flex items-center gap-1 text-xs text-muted-foreground" aria-label={spoken}>
      <Icon name={direction === "up" ? "arrow-up-right" : direction === "down" ? "arrow-down-right" : "minus"} className="size-3.5" />
      <span className="tabular-nums text-foreground">{text}</span>
      {label && <span>{label}</span>}
    </p>
  );
}

function Spark({ points }: { points: number[] }) {
  const theme = useChartTheme();
  if (points.length < 2) return null;
  return (
    <div className="hidden h-8 w-24 shrink-0 @[20rem]:block" aria-hidden="true">
      <Suspense fallback={null}>
        <ApexChart config={sparkline(points, theme)} height={32} />
      </Suspense>
    </div>
  );
}

/** What a card says in place of its figure when the figure could not be had, in the words the admin owns (the payload only names the state). */
const CARD_STATES = {
  unreadable: { icon: "circle-alert", text: "Could not be read" },
  uncountable: { icon: null, text: "This session store cannot be counted" },
} as const;

function CardBody({ payload }: { payload: CardPayload | KpiPayload }) {
  const delta = payload.kind === "card" ? payload.delta_percent : payload.delta;
  const state = payload.kind === "card" && payload.state ? CARD_STATES[payload.state] : null;
  // The same two lines as a healthy card (figure, caption), so a card that cannot be read is exactly as tall and nothing around it moves.
  if (state)
    return (
      <div className="space-y-2">
        <div className="flex items-end justify-between gap-3">
          <span className="whitespace-nowrap text-3xl font-semibold tabular-nums tracking-tight text-muted-foreground" aria-label="No value">
            —
          </span>
        </div>
        <p className="flex items-center gap-1.5 text-xs text-muted-foreground" role={payload.kind === "card" && payload.state === "unreadable" ? "alert" : undefined}>
          {state.icon && <Icon name={state.icon} className="size-3.5 shrink-0 text-destructive" />}
          {state.text}
        </p>
      </div>
    );
  return (
    <div className="space-y-2">
      <div className="flex items-end justify-between gap-3">
        <div className="flex shrink-0 items-baseline gap-2 whitespace-nowrap">
          <span className="whitespace-nowrap text-3xl font-semibold tabular-nums tracking-tight">{payload.value}</span>
          {/* The figure first, then what it is a figure of ("811.22 USD", "3.49M KES"): the unit never leads. */}
          {payload.unit && <span className="text-sm font-medium text-muted-foreground">{payload.unit}</span>}
        </div>
        {payload.sparkline && <Spark points={payload.sparkline} />}
      </div>
      {delta != null && <Delta percent={delta} label={payload.kind === "card" ? payload.delta_label : null} />}
      {payload.kind === "card" && payload.subtitle && <p className="text-xs text-muted-foreground">{payload.subtitle}</p>}
    </div>
  );
}

function CartesianBody({ kind, payload, title }: { kind: "line" | "bar"; payload: LinePayload | BarPayload; title: string }) {
  const theme = useChartTheme();
  return (
    <div>
      <Legend items={legendFor(payload, theme)} />
      <Chart config={cartesian(kind, payload, theme)} label={`${title}: ${kind} chart`} />
    </div>
  );
}

function DonutBody({ payload, title }: { payload: DonutPayload; title: string }) {
  const theme = useChartTheme();
  const config = donut(payload, theme);
  return (
    <div>
      <Legend items={config.legend} />
      <Chart config={config} label={`${title}: donut chart`} />
    </div>
  );
}

/** What the gauge adds up to, in one line with a mark for how serious it is: a check, a warning, an alert. Never colour alone. */
const STATUS_MARKS = {
  ok: { icon: "circle-check", tone: "text-success" },
  warning: { icon: "triangle-alert", tone: "text-warning" },
  error: { icon: "circle-alert", tone: "text-destructive" },
} as const;

function RadialBody({ payload, title }: { payload: RadialPayload; title: string }) {
  const theme = useChartTheme();
  const config = radial(payload, theme);
  const status = payload.status ? STATUS_MARKS[payload.status.tone] : null;
  return (
    <div>
      <Legend items={config.legend} />
      <Chart config={config} label={`${title}: radial gauge`} />
      {payload.status && status && (
        <p className="mt-1 flex items-center justify-center gap-1.5 text-sm" role={payload.status.tone === "ok" ? undefined : "status"}>
          <Icon name={status.icon} className={cn("size-4 shrink-0", status.tone)} />
          {payload.status.text}
        </p>
      )}
    </div>
  );
}

function HeatmapBody({ payload, title }: { payload: HeatmapPayload; title: string }) {
  const theme = useChartTheme();
  const config = heatmap(payload, theme);
  return (
    <div>
      <div className="mb-1 flex items-center justify-end gap-1.5 text-xs text-muted-foreground">
        <span>Fewer</span>
        {config.ramp.map((color) => (
          <span key={color} className="h-2.5 w-4 rounded-sm" style={{ backgroundColor: color }} aria-hidden="true" />
        ))}
        <span>More</span>
      </div>
      <Chart config={config} label={`${title}: heatmap`} />
    </div>
  );
}

/** Ranked bars, each filled relative to the largest (or a target): pure HTML, no chart library. */
function ProgressBody({ payload }: { payload: ProgressPayload }) {
  return (
    <ul className="space-y-3">
      {payload.items.map((item) => {
        const percent = Math.min(100, Math.max(0, item.percent));
        const own = item.color && /^#[0-9a-f]{3,8}$/i.test(item.color) ? item.color : undefined;
        return (
          <li key={item.label} className="space-y-1">
            <div className="flex items-baseline justify-between gap-3 text-sm">
              <span className="truncate">{item.label}</span>
              <span className="shrink-0 tabular-nums text-muted-foreground">{item.display}</span>
            </div>
            <div role="progressbar" aria-label={item.label} aria-valuemin={0} aria-valuemax={100} aria-valuenow={Math.round(percent)} className="h-2 overflow-hidden rounded-full bg-muted">
              <div className={cn("h-full rounded-full", !own && "bg-primary")} style={{ width: `${percent}%`, ...(own ? { backgroundColor: own } : {}) }} />
            </div>
          </li>
        );
      })}
    </ul>
  );
}

const isNumeric = (value: unknown) => typeof value === "number";

function TableBody({ payload }: { payload: TablePayload }) {
  const right = new Set(payload.columns.filter((column) => payload.rows.length > 0 && payload.rows.every((row) => row[column.key] == null || isNumeric(row[column.key]))).map((column) => column.key));
  // The first column that is not numeric is the text column. It takes what the card leaves and is cut to it: its cell is `w-full max-w-0`
  // (a table cell ignores `overflow` until it has a width to be cut to) with `block truncate` content and the full value in `title`. Every
  // other column keeps its content's width, so a status or a number is never cut. There is no width in characters or pixels, so the table
  // is never wider than its card, at any width (D7: a 32-character cap could not shrink, and pushed the Total column out of a 304px card).
  const textColumn = payload.columns.find((column) => !right.has(column.key))?.key;
  // 16px on the table's outer edges, so the first column lines up with the tile's title, and 8px between columns: that returns 32px to a
  // three-column table, which is what "CANCEL-005" needs to fit a 304px tile (D8). A one-column table has no inner edge.
  const padding = (index: number) => (payload.columns.length === 1 ? "px-4" : index === 0 ? "pl-4 pr-2" : index === payload.columns.length - 1 ? "pl-2 pr-4" : "px-2");
  const cell = (value: unknown, flexes: boolean) => {
    if (value === null || value === undefined) return <span className="text-muted-foreground">—</span>;
    const text = typeof value === "number" ? formatNumber(value) : typeof value === "object" ? JSON.stringify(value) : String(value);
    return flexes ? (
      <span className="block truncate" title={text}>
        {text}
      </span>
    ) : (
      text
    );
  };
  return (
    <div className="overflow-x-auto">
      <table className="w-full text-left text-sm">
        <thead>
          <tr className="border-y border-border bg-muted/40 text-xs text-muted-foreground">
            {payload.columns.map((column, index) => (
              <th key={column.key} scope="col" className={cn("h-9 font-medium", padding(index), right.has(column.key) && "text-right")}>
                {column.label}
              </th>
            ))}
          </tr>
        </thead>
        <tbody>
          {payload.rows.map((row, index) => (
            <tr key={index} className="border-b border-border last:border-0">
              {payload.columns.map((column, index) => (
                <td key={column.key} className={cn("py-2", padding(index), right.has(column.key) && "text-right tabular-nums", column.key === textColumn ? "w-full max-w-0" : "whitespace-nowrap")}>
                  {cell(row[column.key], column.key === textColumn)}
                </td>
              ))}
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

const initials = (name: string) =>
  name
    .split(/\s+/)
    .filter(Boolean)
    .slice(0, 2)
    .map((part) => part.charAt(0).toUpperCase())
    .join("") || "?";

/** Only a same-origin path is linked: the server's `object_link` is data, and a `javascript:` URL is not a link. */
const isLocalPath = (url: string | null | undefined): url is string => !!url && url.startsWith("/") && !url.startsWith("//") && !url.includes("\\");

function FeedBody({ payload }: { payload: FeedPayload }) {
  const now = new Date();
  return (
    <ul className="space-y-3 text-sm">
      {payload.items.map((item, index) => {
        const when = parseTemporal(item.at, "datetime");
        return (
          <li key={index} className="flex items-start gap-3">
            <span className="grid size-7 shrink-0 place-items-center rounded-full bg-muted text-xs font-medium text-foreground" aria-hidden="true">
              {item.actor === "" ? <Icon name="user" className="size-3.5 text-muted-foreground" /> : initials(item.actor)}
            </span>
            <p className="min-w-0 flex-1">
              {/* Nobody acted (a job, the command line): said plainly, as the audit log says it, never a blank or a guessed "System". */}
              {item.actor === "" ? <span className="font-medium text-muted-foreground">No user</span> : <span className="font-medium">{item.actor}</span>} {item.verb}{" "}
              {isLocalPath(item.object_link) ? (
                <a href={item.object_link} className={cn(TEXT_LINK, "font-medium")}>
                  {item.object}
                </a>
              ) : (
                <span className="font-medium">{item.object}</span>
              )}
            </p>
            <time className="shrink-0 text-xs text-muted-foreground" dateTime={when?.toISOString()} title={when ? formatDate(when, "datetime") : undefined}>
              {when ? formatRelative(when, now) : item.at}
            </time>
          </li>
        );
      })}
    </ul>
  );
}

/**
 * The footer link a table, feed, bar or radial offers: the server's own URL (followed only when it is a local path) with the words it
 * gave it ("View all users", "Open audit log"), or "View all" when it gave none.
 */
export function footerLink(payload: WidgetPayload): { href: string; label: string } | null {
  if (payload.kind !== "table" && payload.kind !== "feed" && payload.kind !== "bar" && payload.kind !== "radial") return null;
  if (!isLocalPath(payload.view_all_url)) return null;
  return { href: payload.view_all_url, label: payload.view_all_label?.trim() || "View all" };
}

/** The tile body for a payload, by its kind. */
export function WidgetBody({ payload, title }: { payload: WidgetPayload; title: string }): ReactNode {
  switch (payload.kind) {
    case "card":
    case "kpi":
      return <CardBody payload={payload} />;
    case "line":
      return <CartesianBody kind="line" payload={payload} title={title} />;
    case "bar":
      return <CartesianBody kind="bar" payload={payload} title={title} />;
    case "donut":
      return <DonutBody payload={payload} title={title} />;
    case "radial":
      return <RadialBody payload={payload} title={title} />;
    case "heatmap":
      return <HeatmapBody payload={payload} title={title} />;
    case "progress":
      return <ProgressBody payload={payload} />;
    case "table":
      return <TableBody payload={payload} />;
    case "feed":
      return <FeedBody payload={payload} />;
  }
}
