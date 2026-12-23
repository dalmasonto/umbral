import { Icon } from "@/components/icon";
import { TEXT_LINK } from "@/components/entity-link";
import { Button } from "@/components/ui/button";
import { Skeleton } from "@/components/ui/skeleton";
import { isEmptyPayload } from "@/features/widgets/chart-data";
import { footerLink, WidgetBody } from "@/features/widgets/widget-bodies";
import { WidgetFilter } from "@/features/widgets/widget-filter";
import type { FilterState, FilterStates } from "@/features/widgets/widget-filters";
import type { WidgetPayload, WidgetSpec } from "@/lib/api-types";
import { cn } from "@/lib/utils";

/**
 * Written out in full so Tailwind can see every class: a tile takes all 12 columns on a phone, spans of 4 or less
 * pair up from `sm`, and the declared span applies from `lg`.
 */
const SPAN: Record<number, string> = {
  1: "lg:col-span-1",
  2: "lg:col-span-2",
  3: "lg:col-span-3",
  4: "lg:col-span-4",
  5: "lg:col-span-5",
  6: "lg:col-span-6",
  7: "lg:col-span-7",
  8: "lg:col-span-8",
  9: "lg:col-span-9",
  10: "lg:col-span-10",
  11: "lg:col-span-11",
  12: "lg:col-span-12",
};

export type TileStatus = "loading" | "error" | "ready";

interface Props {
  spec: WidgetSpec;
  status: TileStatus;
  payload?: WidgetPayload | undefined;
  onRetry?: (() => void) | undefined;
  filterStates?: FilterStates | undefined;
  onFilter?: ((key: string, next: FilterState) => void) | undefined;
}

/**
 * One dashboard tile: a title (and the icon a card payload names), the widget's own filters, and a body by kind.
 * It has all four states a data surface needs: loading, nothing to show for this range, failed (with a retry), and
 * the data.
 */
export function WidgetTile({ spec, status, payload, onRetry, filterStates = {}, onFilter }: Props) {
  const cols = Math.min(12, Math.max(1, Math.round(spec.span.cols)));
  const icon = payload?.kind === "card" ? payload.icon : null;
  const subtitle = payload?.kind === "card" ? null : null;
  const link = payload ? footerLink(payload) : null;
  const empty = status === "ready" && payload ? isEmptyPayload(payload as WidgetPayload & Record<string, unknown>) : false;

  return (
    <section
      aria-label={spec.title}
      className={cn(
        // `@container` lets the tile's contents (the sparkline) answer to the tile's own width, not the window's.
        "@container col-span-12 flex min-w-0 flex-col rounded-lg border border-border bg-card text-card-foreground",
        cols <= 4 && "sm:col-span-6",
        SPAN[cols],
      )}
    >
      <header className="flex flex-wrap items-start justify-between gap-x-3 gap-y-2 px-4 pt-4">
        <div className="flex min-w-0 items-start gap-2">
          {icon && <Icon name={icon} className="mt-0.5 size-4 shrink-0 text-muted-foreground" />}
          <div className="min-w-0">
            <h3 className="truncate text-sm font-medium">{spec.title}</h3>
            {subtitle && <p className="mt-0.5 truncate text-xs text-muted-foreground">{subtitle}</p>}
          </div>
        </div>
        {spec.filters.length > 0 && (
          <div className="flex flex-wrap items-center gap-2">
            {spec.filters.map((filter) => (
              <WidgetFilter key={filter.key} spec={filter} state={filterStates[filter.key] ?? {}} onChange={(next) => onFilter?.(filter.key, next)} />
            ))}
          </div>
        )}
      </header>

      <div className={cn("min-w-0 flex-1 pt-3", payload?.kind === "table" && status === "ready" && !empty ? "" : "px-4 pb-4")}>
        {status === "loading" && (
          <div aria-busy="true" role="status" className="space-y-3">
            <span className="sr-only">Loading {spec.title}…</span>
            <Skeleton className="h-7 w-28" />
            <Skeleton className="h-3 w-40" />
            <Skeleton className="h-16 w-full" />
          </div>
        )}
        {status === "error" && (
          <div role="alert" className="flex min-h-28 flex-col items-center justify-center text-center">
            <p className="flex items-center gap-1.5 text-sm font-medium">
              <Icon name="circle-alert" className="size-3.5 text-destructive" />
              This widget could not load
            </p>
            <p className="mt-1 text-sm text-muted-foreground">The server returned an error.</p>
            {onRetry && (
              <Button type="button" variant="outline" size="sm" className="mt-3" onClick={onRetry}>
                <Icon name="refresh-cw" className="size-3.5" />
                Try again
              </Button>
            )}
          </div>
        )}
        {status === "ready" && empty && (
          <div className="flex min-h-28 flex-col items-center justify-center text-center">
            <p className="text-sm font-medium">No data for this range</p>
            <p className="mt-1 text-sm text-muted-foreground">Try a longer period.</p>
          </div>
        )}
        {status === "ready" && !empty && payload && <WidgetBody payload={payload} title={spec.title} />}
      </div>

      {status === "ready" && link && (
        <div className="border-t border-border px-4 py-2.5">
          <a href={link} className={cn(TEXT_LINK, "rounded-sm text-sm font-medium focus-visible:ring-2 focus-visible:ring-ring")}>
            View all
          </a>
        </div>
      )}
    </section>
  );
}

/** The dashboard's 12-column grid. Every tile is a `WidgetTile`, whatever its kind. */
export function WidgetGrid({ children }: { children: React.ReactNode }) {
  return <div className="grid grid-cols-12 gap-4">{children}</div>;
}
