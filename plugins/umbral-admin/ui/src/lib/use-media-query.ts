import { useSyncExternalStore } from "react";

/** Whether a CSS media query matches right now, and stays current as the window is resized or rotated. */
export function useMediaQuery(query: string): boolean {
  return useSyncExternalStore(
    (notify) => {
      const list = window.matchMedia(query);
      list.addEventListener("change", notify);
      return () => list.removeEventListener("change", notify);
    },
    () => window.matchMedia(query).matches,
    () => false,
  );
}

/** The design's `sm` breakpoint: at and above it the pager shows page numbers, below it only "Page 1 of 8" between Previous and Next. */
export const SM_UP = "(min-width: 640px)";

/** The design's `md` breakpoint: at and above it a list is a table, below it each row is a card. */
export const MD_UP = "(min-width: 768px)";
