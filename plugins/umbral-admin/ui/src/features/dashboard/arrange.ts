import { useCallback, useEffect, useRef, useState } from "react";
import { useQueryClient } from "@tanstack/react-query";
import { useApi } from "@/app/services";
import { isApiError } from "@/lib/api";
import type { Arrange } from "@/features/widgets/tile-options";
import { catalogKey } from "@/features/dashboard/api";
import type { WidgetCatalogEntry } from "@/lib/api-types";
import { hasHeadings, sectionRuns } from "@/features/dashboard/sections";

/** How long a tile that was just moved wears its ring. */
export const RING_MS = 1500;

/** Said when the server could not be reached, or failed: the move is put back and nothing else is known. */
export const NO_ANSWER = "The server did not answer.";

/** The whole order, each tile with the size in force: what `PUT /dashboard/layout` takes. Anything left out would drop to the end. */
export function layoutBody(entries: WidgetCatalogEntry[]) {
  return entries.map((entry) => ({ key: entry.key, span: { cols: entry.span.cols, rows: entry.span.rows } }));
}

/**
 * The server's reason a move was refused, written for the tile that was moved: a problem with that tile's own entry
 * reads as it is, and a problem with another tile starts with that tile's title ("Requests by status: Unknown
 * widget."). `sent` is the order that was refused, because `layout[3]` means the fourth tile of THAT order.
 */
export function refusalReason(error: unknown, sent: WidgetCatalogEntry[], movedKey: string): string {
  // Nothing came back (status 0), or the server failed: all that is known is that the move did not happen.
  if (!isApiError(error) || error.status === 0 || error.status >= 500) return NO_ANSWER;
  if (error.code !== "validation_failed") return error.message;

  const problems: Array<{ entry: WidgetCatalogEntry | undefined; reason: string }> = [];
  for (const [field, messages] of Object.entries(error.fields)) {
    const at = /^layout\[(\d+)\]$/.exec(field);
    problems.push({ entry: at ? sent[Number(at[1])] : undefined, reason: messages.join(" ") });
  }
  // The moved tile's own problem first: it is the one the person is looking at.
  const own = problems.find((problem) => problem.entry?.key === movedKey);
  const first = own ?? problems[0];
  if (first) return first.entry && first.entry.key !== movedKey ? `${first.entry.title}: ${first.reason}` : first.reason;
  return error.nonField[0] ?? error.message;
}

interface Job {
  entries: WidgetCatalogEntry[];
  movedKey: string;
}

/**
 * Arranging the dashboard: each tile's options menu moves it one place earlier or later. A move shows at once (the
 * catalog the tiles are drawn from is rewritten in place) and is saved at once, the whole order each time. There is no
 * edit mode and no Save.
 *
 * - Saves go one at a time, and while one is in flight only the LATEST order waits behind it, so the order that ends
 *   up saved is the last one the person made, whatever the network does.
 * - A refusal puts the tiles back to the last order the server accepted and says why on the tile that was moved. A 4xx
 *   means the catalog on screen is stale (a widget was removed, access was lost), so it is read again; without that
 *   every later move would be refused the same way. A failure with no answer puts the tiles back and reads nothing.
 * - Keyboard focus returns to the moved tile's options button, so the same move can be repeated.
 */
export function useArrangement(entries: WidgetCatalogEntry[]) {
  const api = useApi();
  const queryClient = useQueryClient();

  /** The order the server last vouched for: what a refused move goes back to. */
  const confirmed = useRef(entries);
  const inFlight = useRef(false);
  const queued = useRef<Job | null>(null);
  const buttons = useRef(new Map<string, HTMLButtonElement>());

  const [moved, setMoved] = useState<{ key: string; at: number } | null>(null);
  const [refusal, setRefusal] = useState<{ key: string; reason: string } | null>(null);
  const [announcement, setAnnouncement] = useState("");

  // Whatever the server says while nothing of ours is waiting on it becomes the order to go back to.
  useEffect(() => {
    if (!inFlight.current && queued.current === null) confirmed.current = entries;
  }, [entries]);

  // The ring lasts a moment. Focus goes back to the button that made the move: the menu returns it to its trigger when it
  // closes, and this makes it certain once the tile has changed place (a node that is moved in the page can lose focus).
  useEffect(() => {
    if (moved === null) return;
    buttons.current.get(moved.key)?.focus();
    const timer = setTimeout(() => setMoved((current) => (current?.at === moved.at ? null : current)), RING_MS);
    return () => clearTimeout(timer);
  }, [moved]);

  const flush: () => Promise<void> = useCallback(async () => {
    if (inFlight.current) return;
    const job = queued.current;
    if (job === null) return;
    queued.current = null;
    inFlight.current = true;
    try {
      await api.put("/dashboard/layout", layoutBody(job.entries));
      confirmed.current = job.entries;
      setRefusal(null);
    } catch (error) {
      // Anything newer was built on the order that was just refused.
      queued.current = null;
      queryClient.setQueryData(catalogKey, confirmed.current);
      setRefusal({ key: job.movedKey, reason: refusalReason(error, job.entries, job.movedKey) });
      if (isApiError(error) && error.status >= 400 && error.status < 500) void queryClient.invalidateQueries({ queryKey: catalogKey });
    } finally {
      inFlight.current = false;
    }
    if (queued.current !== null) await flush();
  }, [api, queryClient]);

  const move = useCallback(
    (key: string, delta: -1 | 1) => {
      const current = queryClient.getQueryData<WidgetCatalogEntry[]>(catalogKey) ?? entries;
      const from = current.findIndex((entry) => entry.key === key);
      const to = from + delta;
      if (from < 0 || to < 0 || to >= current.length) return;
      // A tile moves within its own section: the menu never offers a move across (the first and last of a section disable theirs),
      // and if that ever broke the server would refuse it and the tile would say so, which is better than this quietly not moving.
      const run = sectionRuns(current).find((candidate) => from >= candidate.start && from < candidate.start + candidate.entries.length);
      if (!run) return;
      const next = [...current];
      [next[from], next[to]] = [next[to]!, next[from]!];

      // A read already on its way would bring back the order from before this move.
      void queryClient.cancelQueries({ queryKey: catalogKey });
      queryClient.setQueryData(catalogKey, next);
      setMoved({ key, at: Date.now() });
      // Position and count are the section's; the section is named when the page names its sections at all.
      const named = hasHeadings(sectionRuns(next)) && run.title !== null ? ` in ${run.title}` : "";
      setAnnouncement(`${current[from]!.title} moved ${delta < 0 ? "earlier" : "later"}. Position ${to - run.start + 1} of ${run.entries.length}${named}.`);
      queued.current = { entries: next, movedKey: key };
      void flush();
    },
    [entries, flush, queryClient],
  );

  /** What a tile is given to be arranged: its place among the tiles of ITS section, so the first and last of each disable a move out. */
  const forTile = (entry: WidgetCatalogEntry, index: number): Arrange => {
    const run = sectionRuns(entries).find((candidate) => index >= candidate.start && index < candidate.start + candidate.entries.length);
    return {
      position: index - (run?.start ?? 0) + 1,
      total: run?.entries.length ?? entries.length,
      onMove: (delta) => move(entry.key, delta),
      ring: moved?.key === entry.key,
      refusal: refusal?.key === entry.key ? refusal.reason : undefined,
      onDismissRefusal: () => setRefusal(null),
      buttonRef: (element) => {
        if (element) buttons.current.set(entry.key, element);
        else buttons.current.delete(entry.key);
      },
    };
  };

  return { forTile, announcement };
}
