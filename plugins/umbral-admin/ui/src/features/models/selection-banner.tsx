import { Button } from "@/components/ui/button";
import { formatNumber } from "@/lib/format";
import type { Selection } from "@/features/models/selection";

/**
 * "All 25 on this page are selected. Select all 2,814 that match": the step between ticking a page and acting
 * on every match across pages. It only appears when there is a choice to make (the page is fully ticked and more
 * rows match), or when "all matching" is already on, so it can be undone.
 */
export function SelectionBanner({
  selection,
  pageIds,
  total,
  noun,
  onSelectAllMatching,
  onClear,
}: {
  selection: Selection;
  pageIds: string[];
  total: number;
  /** Plural, lower-case: "memberships". */
  noun: string;
  onSelectAllMatching: () => void;
  onClear: () => void;
}) {
  if (selection.kind === "all-matching") {
    return (
      <Banner>
        All {formatNumber(total)} {noun} that match are selected.
        <Button variant="link" size="sm" className="h-auto p-0" onClick={onClear}>
          Clear selection
        </Button>
      </Banner>
    );
  }
  const wholePageTicked = pageIds.length > 0 && pageIds.every((id) => selection.ids.has(id));
  if (!wholePageTicked || total <= pageIds.length) return null;
  return (
    <Banner>
      All {formatNumber(pageIds.length)} {noun} on this page are selected.
      <Button variant="link" size="sm" className="h-auto p-0" onClick={onSelectAllMatching}>
        Select all {formatNumber(total)} that match
      </Button>
    </Banner>
  );
}

function Banner({ children }: { children: React.ReactNode }) {
  return (
    <div role="status" className="flex flex-wrap items-center justify-center gap-2 border-y border-border bg-muted/50 px-4 py-2 text-sm">
      {children}
    </div>
  );
}
