import { useLayoutEffect, useState, type RefObject } from "react";

/** Which edges of a horizontal scroller have content beyond them: where a pinned column should draw its divider. */
export interface ScrollEdges {
  /** Scrolled away from the start: content is hidden under the columns pinned to the left. */
  start: boolean;
  /** More to the right than fits: content is hidden under the columns pinned to the right. */
  end: boolean;
}

const NONE: ScrollEdges = { start: false, end: false };

/**
 * Watches the scroller that holds `anchor` (found from the element itself, so a component that owns its own scroller
 * does not have to hand it over). A divider drawn all the time would cut through a table that fits; this draws it only
 * where something is actually tucked under a pinned column.
 */
export function useScrollEdges(anchor: RefObject<HTMLElement | null>, scrollerSelector: string): ScrollEdges {
  const [edges, setEdges] = useState<ScrollEdges>(NONE);
  useLayoutEffect(() => {
    const scroller = anchor.current?.closest<HTMLElement>(scrollerSelector);
    if (!scroller) return;
    const measure = () => {
      const start = scroller.scrollLeft > 0;
      // A pixel of slack: scrollLeft is fractional on zoomed screens, and a rounding error is not "more to the right".
      const end = scroller.scrollLeft + scroller.clientWidth < scroller.scrollWidth - 1;
      setEdges((current) => (current.start === start && current.end === end ? current : { start, end }));
    };
    measure();
    scroller.addEventListener("scroll", measure, { passive: true });
    const observer = typeof ResizeObserver === "undefined" ? null : new ResizeObserver(measure);
    observer?.observe(scroller);
    if (anchor.current) observer?.observe(anchor.current);
    return () => {
      scroller.removeEventListener("scroll", measure);
      observer?.disconnect();
    };
  }, [anchor, scrollerSelector]);
  return edges;
}
