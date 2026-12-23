import type { ReactNode } from "react";
import { Icon } from "@/components/icon";
import { Button } from "@/components/ui/button";
import { DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuSeparator, DropdownMenuTrigger } from "@/components/ui/dropdown-menu";
import type { ModelAction } from "@/lib/api-types";
import { BUILTIN_ICONS } from "@/features/models/actions";

/**
 * The size of a button in the row's pinned actions column (the pencil, the "⋯"): 28px. The column is sized from it, twice, plus
 * the cell's own padding (`ACTIONS_WIDTH` in `data-table.tsx`; `row-actions.test.tsx` fails if the two stop agreeing).
 */
export const ROW_ACTION_BUTTON = "size-7";

/** The "⋯" menu at the end of a row: what this viewer may do to this row, destructive actions last and set apart. */
export function RowActions({
  label,
  actions,
  onRun,
  trigger,
  side,
}: {
  label: string;
  actions: ModelAction[];
  onRun: (action: ModelAction) => void;
  /** The button that opens the menu, when it is not the row's "⋯" (the record Sheet's "Actions" button). */
  trigger?: ReactNode;
  side?: "top" | "bottom";
}) {
  if (actions.length === 0) return null;
  const safe = actions.filter((action) => action.variant !== "danger");
  const destructive = actions.filter((action) => action.variant === "danger");

  const item = (action: ModelAction) => (
    <DropdownMenuItem key={action.key} variant={action.variant === "danger" ? "destructive" : "default"} onSelect={() => onRun(action)}>
      <Icon name={action.icon ?? BUILTIN_ICONS[action.key]} fallback="zap" className="size-4" />
      {action.label}
    </DropdownMenuItem>
  );

  return (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        {trigger ?? (
          <Button variant="ghost" size="icon" aria-label={`Actions for ${label}`} className={ROW_ACTION_BUTTON}>
            <Icon name="ellipsis" className="size-4" />
          </Button>
        )}
      </DropdownMenuTrigger>
      <DropdownMenuContent align="end" side={side ?? "bottom"} className="w-52">
        {safe.map(item)}
        {safe.length > 0 && destructive.length > 0 && <DropdownMenuSeparator />}
        {destructive.map(item)}
      </DropdownMenuContent>
    </DropdownMenu>
  );
}
