import type { ReactNode } from "react";
import { WidgetGrid } from "@/features/widgets/widget-tile";

/** A run of tiles under one heading. `index` is the section's declared position, which is what tells two sections apart (two may share a title); null is a run of tiles in no section, which has no heading. */
export interface TileSection<T> {
  index: number | null;
  title: string | null;
  subtitle: string | null;
  tiles: T[];
}

/**
 * Tiles grouped under the headings the developer wrote: one `<section>` per group, each with its own 12-column grid. `headed` says
 * whether the headings are drawn at all (the caller knows: with one declared section there is nothing to tell apart), and a group
 * with no title (tiles in no section) never has one. A group with no tiles is not drawn. The heading is the title in medium
 * weight, and the subtitle follows it on the same line, wrapping under it on a phone.
 */
export function SectionGrid<T>({ sections, idPrefix, headed, render }: { sections: Array<TileSection<T>>; idPrefix: string; headed: boolean; render: (tile: T) => ReactNode }) {
  const drawn = sections.filter((section) => section.tiles.length > 0);
  return (
    <>
      {drawn.map((section, position) => {
        const id = `${idPrefix}-${section.index ?? `none-${position}`}`;
        const heading = headed && section.title !== null;
        return (
          <section key={id} aria-labelledby={heading ? id : undefined} className="space-y-3">
            {heading && (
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
