import type { DashboardSection, WidgetCatalogEntry } from "@/lib/api-types";

/** A run of consecutive tiles that share a section (or share having none): what is drawn under one heading, and what a tile can be moved within. */
export interface SectionRun {
  /** The section's declared position, or null for the tiles that are in none. */
  index: number | null;
  title: string | null;
  subtitle: string | null;
  /** Where the run starts in the whole list. */
  start: number;
  entries: WidgetCatalogEntry[];
}

/**
 * The catalog is a flat list in display order, sections one after another. Tiles are grouped by `section.index`, never by an
 * equal title (two sections may share a name), in the order received; tiles with no section form a run with no heading, in
 * their place in the order. A tile never leaves its run.
 */
export function sectionRuns(entries: WidgetCatalogEntry[]): SectionRun[] {
  const runs: SectionRun[] = [];
  entries.forEach((entry, position) => {
    const section: DashboardSection | null = entry.section ?? null;
    const last = runs.at(-1);
    if (last && last.index === (section?.index ?? null)) {
      last.entries.push(entry);
      return;
    }
    runs.push({ index: section?.index ?? null, title: section?.title ?? null, subtitle: section?.subtitle ?? null, start: position, entries: [entry] });
  });
  return runs;
}

/** Headings are drawn only when the app declares more than one section: with one (or none) there is nothing to tell apart. */
export const hasHeadings = (runs: SectionRun[]): boolean => new Set(runs.flatMap((run) => (run.index === null ? [] : [run.index]))).size > 1;
