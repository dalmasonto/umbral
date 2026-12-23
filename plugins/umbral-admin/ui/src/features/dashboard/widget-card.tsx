import { useRef, useState } from "react";
import { isApiError } from "@/lib/api";
import type { WidgetCatalogEntry, WidgetData, WidgetSpec } from "@/lib/api-types";
import { useExportHref, useWidgetData } from "@/features/dashboard/api";
import { filterParams, statesFromAnswer, type FilterState, type FilterStates } from "@/features/widgets/widget-filters";
import type { Arrange } from "@/features/widgets/tile-options";
import { WidgetTile } from "@/features/widgets/widget-tile";

/** The server's reason it refused this tile's window: a 422 naming `start` or `end`. Anything else is an ordinary failure. */
function rangeRefusal(error: unknown): string | null {
  if (!isApiError(error) || error.code !== "validation_failed") return null;
  // The real server words both ends the same way ("Use an ISO-8601 date and time with an offset..."), so say each reason once.
  const reasons = [...new Set([...(error.fields["start"] ?? []), ...(error.fields["end"] ?? [])])];
  return reasons.length > 0 ? reasons.join(" ") : null;
}

const isRange = (kind: string) => kind === "date_range" || kind === "datetime_range";

/** Before the server has confirmed anything, a range shows its label (never a window nobody confirmed); the other picks stay. */
function unconfirmed(entry: WidgetCatalogEntry, picked: FilterStates): FilterStates {
  const out: FilterStates = {};
  for (const filter of entry.filters) if (!isRange(filter.kind) && picked[filter.key]) out[filter.key] = picked[filter.key]!;
  return out;
}

/**
 * One dashboard tile, fed by the widget's own data endpoint. What the controls show is what the server says is in force
 * (never what was asked for), so a window it did not apply cannot look applied. When it refuses a window (422) the tile
 * keeps its last good data, the control keeps naming the window that data belongs to, and the refusal is one line on the
 * control; with nothing earlier to show, the tile offers only "Reset the range", since "Try again" would repeat it.
 */
export function WidgetCard({ entry, arrange }: { entry: WidgetCatalogEntry; arrange?: Arrange | undefined }) {
  // Only what the person has picked: everything else is the server's to decide (their last pick, then the default).
  const [picked, setPicked] = useState<FilterStates>({});
  const params = filterParams(entry.filters, picked);
  const query = useWidgetData(entry.key, params);
  const exportHref = useExportHref(entry.key, params);

  // The last answer that succeeded, kept for as long as a later request is refused.
  const lastGood = useRef<WidgetData | null>(null);
  if (query.isSuccess && !query.isPlaceholderData) lastGood.current = query.data;

  const spec: WidgetSpec = { key: entry.key, title: entry.title, kind: entry.kind, span: entry.span, filters: entry.filters };
  const refusal = query.isError ? rangeRefusal(query.error) : null;
  const shown: WidgetData | null = query.isSuccess ? query.data : refusal !== null ? lastGood.current : null;
  // What the controls show: the answer's `active` values, filter by filter. A filter the answer does not list has nothing in
  // force, so it shows its label rather than a stale pick.
  const states: FilterStates = shown ? statesFromAnswer(entry.filters.map((filter) => shown.filters.find((answered) => answered.key === filter.key) ?? filter)) : {};

  // "Clear" on a range hands back an empty state; the server only forgets a window when it is told to (`start=&end=`).
  const onFilter = (key: string, next: FilterState) => {
    const range = entry.filters.some((filter) => filter.key === key && isRange(filter.kind));
    const empty = next.value === undefined && next.start === undefined && next.end === undefined;
    setPicked((current) => ({ ...current, [key]: range && empty ? { cleared: true } : next }));
  };
  const rangeKey = entry.filters.find((filter) => isRange(filter.kind))?.key;
  const reset = rangeKey ? () => setPicked((current) => ({ ...current, [rangeKey]: { cleared: true } })) : undefined;

  const status = shown ? "ready" : query.isError ? (refusal !== null ? "refused" : "error") : "loading";
  return (
    <WidgetTile
      spec={spec}
      status={status}
      payload={shown?.payload}
      onRetry={() => void query.refetch()}
      filterStates={shown ? states : unconfirmed(entry, picked)}
      onFilter={onFilter}
      refusal={refusal ?? undefined}
      onReset={reset}
      exportHref={shown?.exportable ? exportHref : undefined}
      stale={query.isPlaceholderData}
      arrange={arrange}
    />
  );
}

