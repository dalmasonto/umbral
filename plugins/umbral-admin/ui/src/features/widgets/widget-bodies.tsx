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
  ColumnKind,
  DonutPayload,
  FeedPayload,
  HeatmapPayload,
  KpiPayload,
  LinePayload,
  ProgressPayload,
  RadialPayload,
  TableColumn,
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

const COLUMN_KINDS: readonly string[] = ["text", "number", "status", "date", "money"];

/** A column's kind as the payload says it. One this build does not know is text, as `ColumnKind` promises: more kinds may follow. */
const declaredKind = (kind: string | undefined): ColumnKind => (kind !== undefined && COLUMN_KINDS.includes(kind) ? (kind as ColumnKind) : "text");

/**
 * What a column is laid out as: the kind it declares, except that a text column holding nothing but JSON numbers is a number column. The
 * kind adds what a string cannot say (a status, a date, an amount); it does not turn a number into text, so a widget that never sets kinds
 * still gets its numbers right-aligned, in tabular figures and never cut. It reads the value's type and does not guess its meaning.
 */
function effectiveKind(column: TableColumn, rows: Array<Record<string, unknown>>): ColumnKind {
  const declared = declaredKind(column.kind);
  if (declared !== "text") return declared;
  const values = rows.map((row) => row[column.key]).filter((value) => value !== null && value !== undefined);
  return values.length > 0 && values.every((value) => typeof value === "number") ? "number" : "text";
}

const alignsRight = (kind: ColumnKind) => kind === "number" || kind === "money";

/**
 * A table that fits its tile at any width (D7, D8). Every row is one line, and nothing is measured in script:
 * - A text column has no width of its own. The block inside its cell is one line that may break anywhere (`line-clamp-1 break-all`) and
 *   is never under 4rem (`min-w-16`), so the browser's own table layout shrinks the text columns by what each can spare: a short value
 *   (a username) stays whole and a long one (an email) gets the rest, and what does not fit ends in an ellipsis, the whole value in `title`.
 *   With one text column it takes all the width the others leave.
 * - Every other column (number, money, status, date) is as wide as its content (`w-px whitespace-nowrap`): never wrapped, never cut.
 *   Numbers and amounts are right aligned in tabular figures. A heading is never wrapped either, so no column is narrower than its heading.
 * - When the floors alone are wider than the tile, the wrapper scrolls sideways inside the tile. The tile never grows.
 * - Padding is 16px at the table's two edges and 8px between columns, which returns room to a narrow tile.
 * The rules are the design's `admin-widget` (v9) and `/admin/widgets` "Tables in a tile".
 */
/** What the server writes a moment as: RFC 3339 (`2026-12-23T13:03:27Z`). A day on its own, or any other text, is not one. */
const RFC_3339 = /^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}/;

function TableBody({ payload }: { payload: TablePayload }) {
  const kinds = payload.columns.map((column) => effectiveKind(column, payload.rows));
  const now = new Date();
  const padding = (index: number) => (payload.columns.length === 1 ? "px-4" : index === 0 ? "pl-4 pr-2" : index === payload.columns.length - 1 ? "pl-2 pr-4" : "px-2");
  const cell = (value: unknown, kind: ColumnKind) => {
    if (value === null || value === undefined) return <span className="text-muted-foreground">—</span>;
    // A number is drawn as a number whatever its column says (a number among strings in a text column included).
    if (typeof value === "number") return kind === "text" ? <span className="block whitespace-nowrap text-right tabular-nums">{formatNumber(value)}</span> : formatNumber(value);
    const text = typeof value === "object" ? JSON.stringify(value) : String(value);
    // A moment reads as every other time in the admin does (the feed above it): relative, with the full date in the viewer's zone for a title.
    // Text the server did not write as a moment (a day on its own, a ready-made string) is shown as it was sent, never guessed at.
    if (kind === "date" && RFC_3339.test(text)) {
      const when = parseTemporal(text, "datetime");
      if (when) {
        return (
          <time dateTime={when.toISOString()} title={formatDate(when, "datetime")}>
            {formatRelative(when, now)}
          </time>
        );
      }
    }
    if (kind !== "text") return text;
    return (
      <span className="line-clamp-1 min-w-16 break-all" title={text}>
        {text}
      </span>
    );
  };
  return (
    <div className="overflow-x-auto">
      <table className="w-full text-left text-sm">
        <thead>
          <tr className="border-y border-border bg-muted/40 text-xs text-muted-foreground">
            {payload.columns.map((column, index) => (
              <th
                key={column.key}
                scope="col"
                data-kind={kinds[index]}
                className={cn("h-9 whitespace-nowrap font-medium", padding(index), kinds[index] !== "text" && "w-px", alignsRight(kinds[index]!) && "text-right")}
              >
                {column.label}
              </th>
            ))}
          </tr>
        </thead>
        <tbody>
          {payload.rows.map((row, rowIndex) => (
            <tr key={rowIndex} className="border-b border-border last:border-0">
              {payload.columns.map((column, index) => (
                <td key={column.key} className={cn("py-2", padding(index), kinds[index] !== "text" && "w-px whitespace-nowrap", alignsRight(kinds[index]!) && "text-right tabular-nums")}>
                  {cell(row[column.key], kinds[index]!)}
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
