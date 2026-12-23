import { useEffect, useRef } from "react";
import { useBlocker, type Blocker } from "react-router";

/**
 * Stops an unsaved form being lost. While `dirty`, any in-app navigation (closing the Sheet, opening another
 * record, a sidebar link, the back button) is held as a `blocked` blocker for the caller to ask about, and
 * closing or reloading the tab triggers the browser's own prompt. `allow()` lets the next navigation through
 * without asking, for the moment right after a successful save or delete, when the form is about to be
 * replaced anyway and its dirty flag has not caught up.
 */
export function useLeaveGuard(dirty: boolean): { blocker: Blocker; allow: () => void } {
  const allowed = useRef(false);
  const blocker = useBlocker(({ currentLocation, nextLocation }) => {
    if (allowed.current) {
      allowed.current = false;
      return false;
    }
    return dirty && currentLocation.pathname + currentLocation.search !== nextLocation.pathname + nextLocation.search;
  });

  useEffect(() => {
    if (!dirty) return;
    const warn = (event: BeforeUnloadEvent) => {
      event.preventDefault();
    };
    window.addEventListener("beforeunload", warn);
    return () => window.removeEventListener("beforeunload", warn);
  }, [dirty]);

  return {
    blocker,
    allow: () => {
      allowed.current = true;
    },
  };
}
