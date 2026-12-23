import { Icon } from "@/components/icon";
import { DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuLabel, DropdownMenuTrigger } from "@/components/ui/dropdown-menu";
import { cn } from "@/lib/utils";

/** What a tile needs to be arranged: where it stands, how to move it, and what just happened to it. */
export interface Arrange {
  /** 1-based place among every tile on the dashboard. */
  position: number;
  total: number;
  onMove: (delta: -1 | 1) => void;
  /** The tile was just moved: it wears a ring for a moment. */
  ring: boolean;
  /** Why the last move of this tile was refused (the server's reason), or `undefined`. */
  refusal?: string | undefined;
  onDismissRefusal: () => void;
  /** Lets the page put keyboard focus back on this tile's options button after a move. */
  buttonRef: (element: HTMLButtonElement | null) => void;
}

/**
 * The tile's options button and its menu: "Position 2 of 10", Move earlier, Move later. There are no arrows, because
 * "earlier" is left on a wide screen and up on a phone. The button takes the height of the tile's filters when it has
 * any (32px), sits on the title line when it has none (28px), and is 36px on a phone.
 */
export function TileOptions({ title, arrange, withFilters }: { title: string; arrange: Arrange; withFilters: boolean }) {
  const { position, total, onMove, ring, buttonRef } = arrange;
  return (
    <div className={cn("relative shrink-0", withFilters ? "-mt-0.5 -mr-2.5 sm:mt-0 sm:-mr-2" : "-my-2 -mr-2.5 sm:-my-1 sm:-mr-1.5")}>
      <DropdownMenu>
        <DropdownMenuTrigger asChild>
          <button
            ref={buttonRef}
            type="button"
            aria-label={`Options for ${title}`}
            title="Options"
            className={cn(
              "inline-flex size-9 items-center justify-center rounded-md text-muted-foreground hover:bg-accent hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring focus-visible:outline-none data-[state=open]:bg-accent data-[state=open]:text-foreground",
              withFilters ? "sm:size-8" : "sm:size-7",
              ring && "ring-2 ring-ring",
            )}
          >
            <Icon name="ellipsis" className="size-4" />
          </button>
        </DropdownMenuTrigger>
        <DropdownMenuContent align="end" className="w-44">
          <DropdownMenuLabel className="px-2 py-1.5 text-xs font-normal tabular-nums text-muted-foreground">
            Position {position} of {total}
          </DropdownMenuLabel>
          <DropdownMenuItem className="h-10 sm:h-8" disabled={position <= 1} onSelect={() => onMove(-1)}>
            Move earlier
          </DropdownMenuItem>
          <DropdownMenuItem className="h-10 sm:h-8" disabled={position >= total} onSelect={() => onMove(1)}>
            Move later
          </DropdownMenuItem>
        </DropdownMenuContent>
      </DropdownMenu>
    </div>
  );
}

/** "Not moved." and the server's reason, under the title of the tile that was moved. It can be dismissed. */
export function MoveRefusal({ reason, onDismiss }: { reason: string; onDismiss: () => void }) {
  return (
    <div role="alert" className="flex items-start gap-1.5 px-4 pt-2 text-xs text-foreground">
      <Icon name="circle-alert" className="mt-px size-3.5 shrink-0 text-destructive" />
      <p className="min-w-0 flex-1">
        <span className="font-medium">Not moved.</span> {reason}
      </p>
      <button
        type="button"
        aria-label="Dismiss"
        onClick={onDismiss}
        className="-my-1 -mr-1.5 inline-flex size-6 shrink-0 items-center justify-center rounded text-muted-foreground hover:bg-accent hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring focus-visible:outline-none"
      >
        <Icon name="x" className="size-3" />
      </button>
    </div>
  );
}
