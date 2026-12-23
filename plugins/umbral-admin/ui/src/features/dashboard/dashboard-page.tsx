import { QueryBoundary } from "@/components/query-boundary";
import { EmptyState, LoadingState } from "@/components/states";
import { useDashboardCatalog } from "@/features/dashboard/api";
import { WidgetCard } from "@/features/dashboard/widget-card";
import { WidgetGrid } from "@/features/widgets/widget-tile";

/**
 * The Overview screen: the widgets this person may see, each loading, failing and filtering on its own, so one slow or
 * broken widget never holds up the rest of the page.
 */
export function DashboardPage() {
  const catalog = useDashboardCatalog();
  return (
    <div className="space-y-6">
      <h1 className="text-2xl font-semibold tracking-tight">Overview</h1>
      <QueryBoundary
        query={catalog}
        what="The overview"
        loading={<LoadingState label="Loading the overview" rows={3} />}
        isEmpty={(entries) => entries.length === 0}
        empty={<EmptyState icon="layout-dashboard" title="No widgets to show" description="Nothing has been set up for the overview, or none of it is open to your account." />}
      >
        {(entries) => (
          <WidgetGrid>
            {entries.map((entry) => (
              <WidgetCard key={entry.key} entry={entry} />
            ))}
          </WidgetGrid>
        )}
      </QueryBoundary>
    </div>
  );
}
