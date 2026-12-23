import { QueryBoundary } from "@/components/query-boundary";
import { EmptyState, LoadingState } from "@/components/states";
import { useDashboardCatalog } from "@/features/dashboard/api";
import { useArrangement } from "@/features/dashboard/arrange";
import { WidgetCard } from "@/features/dashboard/widget-card";
import { WidgetGrid } from "@/features/widgets/widget-tile";
import type { WidgetCatalogEntry } from "@/lib/api-types";

/** The tiles, in the order this person arranged them. Its own component so the arranging state mounts only once there are tiles. */
function Overview({ entries }: { entries: WidgetCatalogEntry[] }) {
  const { forTile, announcement } = useArrangement(entries);
  return (
    <>
      {/* Each move is announced politely; a refusal is an alert on the tile itself. */}
      <p role="status" aria-live="polite" className="sr-only">
        {announcement}
      </p>
      <WidgetGrid>
        {entries.map((entry, index) => (
          <WidgetCard key={entry.key} entry={entry} arrange={forTile(entry, index)} />
        ))}
      </WidgetGrid>
    </>
  );
}

/**
 * The Overview screen: the widgets this person may see, each loading, failing and filtering on its own, so one slow or
 * broken widget never holds up the rest of the page. Every tile can be moved earlier or later from its options menu.
 */
export function DashboardPage() {
  const catalog = useDashboardCatalog();
  return (
    <div className="space-y-6">
      <h1 className="text-2xl font-semibold tracking-tight">Overview</h1>
      <QueryBoundary
        // A catalog read that fails while tiles are on screen (a refused move being put back with the server away) must not
        // replace them with an error: the error state is for having nothing to show.
        query={{ ...catalog, isError: catalog.isError && catalog.data === undefined }}
        what="The overview"
        loading={<LoadingState label="Loading the overview" rows={3} />}
        isEmpty={(entries) => entries.length === 0}
        empty={<EmptyState icon="layout-dashboard" title="No widgets to show" description="Nothing has been set up for the overview, or none of it is open to your account." />}
      >
        {(entries) => <Overview entries={entries} />}
      </QueryBoundary>
    </div>
  );
}
