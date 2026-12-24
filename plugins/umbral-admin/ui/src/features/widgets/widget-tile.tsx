import { Icon } from "@/components/icon";
import { TEXT_LINK } from "@/components/entity-link";
import { Button } from "@/components/ui/button";
import { Skeleton } from "@/components/ui/skeleton";
import { isEmptyPayload } from "@/features/widgets/chart-data";
import { footerLink, WidgetBody } from "@/features/widgets/widget-bodies";
import { WidgetFilter } from "@/features/widgets/widget-filter";
import { MoveRefusal, TileOptions, type Arrange } from "@/features/widgets/tile-options";
import type { FilterState, FilterStates } from "@/features/widgets/widget-filters";
import type { WidgetPayload, WidgetSpec } from "@/lib/api-types";
import { cn } from "@/lib/utils";

/**
 * Written out in full so Tailwind can see every class: a tile takes all 12 columns on a phone, spans of 4 or less
 * pair up from `sm`, and the declared span applies from `lg`.
 */
/**
 * The developer's span, from the grid's own width and not the window's (D8): a container query on the `grid` container (see
 * `WidgetGrid`), because the sidebar takes 256px of the window and a tile that is "4 of 12" of a window is far narrower than that of the
 * room the grid really has. Below 40rem every tile is a full row; from 40rem a tile of span 4 or less is half a row and a wider one is
 * still a full row; from 56rem (`@4xl`) every tile has the span its developer gave it. Literal class names, so Tailwind sees them.
 */
const SPAN: Record<number, string> = {
  1: "@4xl/grid:col-span-1",
  2: "@4xl/grid:col-span-2",
  3: "@4xl/grid:col-span-3",
  4: "@4xl/grid:col-span-4",
  5: "@4xl/grid:col-span-5",
  6: "@4xl/grid:col-span-6",
  7: "@4xl/grid:col-span-7",
  8: "@4xl/grid:col-span-8",
  9: "@4xl/grid:col-span-9",
  10: "@4xl/grid:col-span-10",
  11: "@4xl/grid:col-span-11",
  12: "@4xl/grid:col-span-12",
};

/**
 * `refused`: the server refused the range this tile asked for and there is nothing earlier to show (a hand-written
 * address), so the body offers the one way out instead of "Try again", which would repeat the refused request.
 */
export type TileStatus = "loading" | "error" | "ready" | "refused";

interface Props {
  spec: WidgetSpec;
  status: TileStatus;
  payload?: WidgetPayload | undefined;
  onRetry?: (() => void) | undefined;
  filterStates?: FilterStates | undefined;
  onFilter?: ((key: string, next: FilterState) => void) | undefined;
  /** The server's reason it refused this tile's range: the control is drawn as refused and the reason sits under it. */
  refusal?: string | undefined;
  /** Sends the empty range, which the server defines as no window, so the tile loads its default. */
  onReset?: (() => void) | undefined;
  /** Where the widget's rows download as CSV, when it has rows to export. */
  exportHref?: string | undefined;
  /** The data shown is from before the last change: a new answer is on its way. */
  stale?: boolean | undefined;
  /** A dashboard tile can be arranged: it gets an options menu with Move earlier and Move later. */
  arrange?: Arrange | undefined;
}

/**
 * One dashboard tile: a title (and the icon a card payload names), the widget's own filters, and a body by kind.
 * It has all four states a data surface needs: loading, nothing to show for this range, failed (with a retry), and
 * the data.
 */
export function WidgetTile({ spec, status, payload, onRetry, filterStates = {}, onFilter, refusal, onReset, exportHref, stale = false, arrange }: Props) {
  const cols = Math.min(12, Math.max(1, Math.round(spec.span.cols)));
  const icon = payload?.kind === "card" ? payload.icon : null;
  // A card's link is its title (a footer line would double a small card's height); every other kind keeps the footer link.
  const titleHref = payload?.kind === "card" && payload.href && payload.href.startsWith("/") && !payload.href.startsWith("//") ? payload.href : null;
  const link = payload ? footerLink(payload) : null;
  const empty = status === "ready" && payload ? isEmptyPayload(payload as WidgetPayload & Record<string, unknown>) : false;

  return (
    <section
      aria-label={spec.title}
      aria-busy={stale || undefined}
      className={cn(
        stale && "opacity-70 transition-opacity",
        arrange?.ring && "ring-2 ring-ring ring-offset-2 ring-offset-background",
        // `@container` lets the tile's contents (the sparkline) answer to the tile's own width, not the window's.
        "@container col-span-12 flex min-w-0 flex-col rounded-lg border border-border bg-card text-card-foreground",
        cols <= 4 && "@min-[40rem]/grid:col-span-6",
        SPAN[cols],
      )}
    >
      <header>
        <div className="flex items-start gap-1 px-4 pt-4">
          <div className="flex min-w-0 flex-1 flex-wrap items-start justify-between gap-x-3 gap-y-2">
            <div className="flex min-w-0 items-start gap-2">
              {icon && <Icon name={icon} className="mt-0.5 size-4 shrink-0 text-muted-foreground" />}
              <div className="min-w-0">
                <h3 className="truncate text-sm font-medium">
                  {titleHref ? (
                    <a href={titleHref} className={cn(TEXT_LINK, "rounded-sm focus-visible:ring-2 focus-visible:ring-ring")}>
                      {spec.title}
                    </a>
                  ) : (
                    spec.title
                  )}
                </h3>
              </div>
            </div>
            {(spec.filters.length > 0 || exportHref) && (
              <div className="flex flex-wrap items-center gap-2">
                {spec.filters.map((filter) => (
                  <WidgetFilter
                    key={filter.key}
                    spec={filter}
                    state={filterStates[filter.key] ?? {}}
                    onChange={(next) => onFilter?.(filter.key, next)}
                    refused={refusal !== undefined && (filter.kind === "date_range" || filter.kind === "datetime_range")}
                  />
                ))}
                {exportHref && (
                  <Button
                    asChild
                    variant="ghost"
                    size="icon"
                    // Beside filters it is their height and sits on their line; alone it sits on the title's line, like the options button.
                    className={cn("text-muted-foreground", spec.filters.length > 0 ? "size-8" : "-my-2 size-9 sm:-my-1 sm:size-7")}
                  >
                    <a href={exportHref} download aria-label={`Export ${spec.title} as CSV`} title="Export CSV">
                      <Icon name="download" className="size-4" />
                    </a>
                  </Button>
                )}
              </div>
            )}
            {refusal !== undefined && (
              <p role="alert" className="flex basis-full items-center justify-end gap-1.5 text-xs text-destructive">
                <Icon name="circle-alert" className="size-3.5 shrink-0" />
                {refusal}
              </p>
            )}
          </div>
          {arrange && <TileOptions title={spec.title} arrange={arrange} withFilters={spec.filters.length > 0} />}
        </div>
        {arrange?.refusal !== undefined && <MoveRefusal reason={arrange.refusal} onDismiss={arrange.onDismissRefusal} />}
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
        {status === "refused" && (
          <div className="flex min-h-28 flex-col items-center justify-center gap-3 text-center">
            <p className="text-sm text-muted-foreground">Nothing is shown for a range the server could not use.</p>
            {onReset && (
              <Button type="button" variant="outline" size="sm" onClick={onReset}>
                Reset the range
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
          <a href={link.href} className={cn(TEXT_LINK, "rounded-sm text-sm font-medium focus-visible:ring-2 focus-visible:ring-ring")}>
            {link.label}
          </a>
        </div>
      )}
    </section>
  );
}

/**
 * The dashboard's 12-column grid. Every tile is a `WidgetTile`, whatever its kind. It is a named container (`grid`), so the tiles' spans
 * follow the width the grid really has (see `SPAN`), which a window breakpoint cannot know: it does not see the sidebar, open or collapsed.
 */
export function WidgetGrid({ children }: { children: React.ReactNode }) {
  return <div className="@container/grid grid grid-cols-12 gap-4">{children}</div>;
}
