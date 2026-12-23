import { useLayoutEffect, useSyncExternalStore } from "react";
import { useLocation } from "react-router";

/**
 * What a page knows about itself that its route cannot say. A route knows its URL and the nav, so it can name a model or
 * a screen; it cannot know that the address holds nothing (that is the server's answer) or what a record is called (that
 * is the record). The page that has learned it says so here, and the breadcrumbs and the tab title read it back.
 */
export interface PageName {
  /** This address holds nothing: its trail is just "Not found", whatever route matched it (`/models/nope` matches one). */
  notFound?: boolean | undefined;
  /** What the tab calls the page, in place of the route's own last crumb: a record's label, where the route only has "#5". */
  title?: string | undefined;
}

// One entry per address, set while the page that knows is on screen and gone when it leaves, so a name never outlives its page.
const names = new Map<string, PageName>();
const listeners = new Set<() => void>();

const subscribe = (listener: () => void) => {
  listeners.add(listener);
  return () => void listeners.delete(listener);
};
const changed = () => listeners.forEach((listener) => listener());

/** A page tells the shell what it is called. A layout effect, so the first paint of the page already carries it. */
export function usePageName({ notFound, title }: PageName) {
  const { pathname } = useLocation();
  useLayoutEffect(() => {
    names.set(pathname, { notFound, title });
    changed();
    return () => {
      names.delete(pathname);
      changed();
    };
  }, [pathname, notFound, title]);
}

/** What the page at this address said about itself, if it did. */
export function useNameOfPage(): PageName | undefined {
  const { pathname } = useLocation();
  return useSyncExternalStore(subscribe, () => names.get(pathname));
}
