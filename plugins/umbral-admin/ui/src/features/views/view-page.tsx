import { useParams } from "react-router";
import { Icon } from "@/components/icon";
import { QueryBoundary } from "@/components/query-boundary";
import { EmptyState, LoadingState } from "@/components/states";
import { WidgetCard } from "@/features/dashboard/widget-card";
import { NotFoundPage } from "@/features/not-found/not-found-page";
import { useCustomView } from "@/features/views/api";
import { SectionGrid } from "@/features/widgets/section-grid";
import type { CustomView } from "@/lib/api-types";

/**
 * An app's own page (`AdminPlugin::view`): a title and tiles in the sections the developer wrote, drawn by the same tile as
 * the Dashboard and read from the same data endpoint. There is no options menu and no moving: a view has no saved layout,
 * and a drag on one used to overwrite the dashboard's (the template admin's bug, not carried over).
 */
function ViewBody({ view }: { view: CustomView }) {
  const sections = view.sections.map((section) => ({ index: section.index, title: section.title, subtitle: section.subtitle, tiles: section.widgets }));
  return (
    <>
      <header className="space-y-1">
        <h1 className="flex items-center gap-2 text-xl font-semibold tracking-tight">
          <Icon name={view.icon} fallback="layout-dashboard" className="size-5 shrink-0 text-muted-foreground" />
          {view.title}
        </h1>
        {view.subtitle && <p className="max-w-2xl text-sm text-muted-foreground">{view.subtitle}</p>}
      </header>
      <SectionGrid sections={sections} idPrefix="view-section" headed={sections.filter((section) => section.tiles.length > 0).length > 1} render={(entry) => <WidgetCard key={entry.key} entry={entry} />} />
    </>
  );
}

export function ViewPage() {
  const path = useParams()["*"] ?? "";
  const query = useCustomView(path);
  return (
    <div className="space-y-6">
      <QueryBoundary
        query={query}
        what="This page"
        notFound={<NotFoundPage />}
        loading={<LoadingState label="Loading the page" rows={3} />}
        isEmpty={(view) => view.sections.every((section) => section.widgets.length === 0)}
        empty={<EmptyState icon="layout-dashboard" title="Nothing to show here" description="This page has no widgets, or none of them is open to your account." />}
      >
        {(view) => <ViewBody view={view} />}
      </QueryBoundary>
    </div>
  );
}
