import { Icon } from "@/components/icon";
import { Button } from "@/components/ui/button";
import type { ModelAction } from "@/lib/api-types";
import { formatNumber } from "@/lib/format";
import { BUILTIN_ICONS } from "@/features/models/actions";

/** Floats at the bottom of the content pane while rows are selected: how many, a way to clear, and what can be done. */
export function BulkBar({
  count,
  actions,
  busy,
  onRun,
  onClear,
}: {
  count: number;
  actions: ModelAction[];
  busy: boolean;
  onRun: (action: ModelAction) => void;
  onClear: () => void;
}) {
  if (count === 0) return null;
  return (
    <div
      role="toolbar"
      aria-label="Actions for the selected rows"
      className="sticky bottom-4 z-20 mx-auto mt-6 flex w-fit max-w-full flex-wrap items-center gap-2 rounded-lg border border-border bg-popover px-4 py-2 text-sm text-popover-foreground shadow-lg"
    >
      <span className="font-medium tabular-nums">{formatNumber(count)} selected</span>
      <Button variant="ghost" size="sm" onClick={onClear}>
        Clear
      </Button>
      {actions.length > 0 && <span className="mx-1 h-5 w-px bg-border" aria-hidden="true" />}
      {/* A danger action sits last, apart from the rest, in the destructive tone (as Delete is in the row menu). */}
      {[...actions.filter((action) => action.variant !== "danger"), ...actions.filter((action) => action.variant === "danger")].map((action) => (
        <Button
          key={action.key}
          variant={action.variant === "danger" ? "destructive" : "outline"}
          size="sm"
          disabled={busy}
          onClick={() => onRun(action)}
        >
          <Icon name={action.icon ?? BUILTIN_ICONS[action.key]} fallback="zap" className="size-4" />
          {action.label}
        </Button>
      ))}
    </div>
  );
}
