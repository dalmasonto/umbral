import type { ReactNode } from "react";
import { WidgetGrid } from "@/features/widgets/widget-tile";

/** A run of tiles under one heading. `index` is the section's declared position, which is what tells two sections apart: two may share a title. */
export interface TileSection<T> {
  index: number;
  title: string;
  subtitle: string | null;
  tiles: T[];
}

/**
 * Tiles grouped under the headings the developer wrote: one `<section>` per group, each with its own 12-column grid. With
 * one group there is no heading (a page with a single section has nothing to tell apart), and a group with no tiles is not
 * drawn. The heading is the title in medium weight, and the subtitle follows it on the same line, wrapping under it on a phone.
 */
export function SectionGrid<T>({ sections, idPrefix, render }: { sections: Array<TileSection<T>>; idPrefix: string; render: (tile: T) => ReactNode }) {
  const drawn = sections.filter((section) => section.tiles.length > 0);
  const headed = drawn.length > 1;
  return (
    <>
      {drawn.map((section) => {
        const id = `${idPrefix}-${section.index}`;
        return (
          <section key={section.index} aria-labelledby={headed ? id : undefined} className="space-y-3">
            {headed && (
              <div className="flex flex-wrap items-baseline gap-x-2">
                <h2 id={id} className="text-sm font-medium text-foreground">
                  {section.title}
                </h2>
                {section.subtitle && <p className="text-sm text-muted-foreground">{section.subtitle}</p>}
              </div>
            )}
            <WidgetGrid>{section.tiles.map(render)}</WidgetGrid>
          </section>
        );
      })}
    </>
  );
}
