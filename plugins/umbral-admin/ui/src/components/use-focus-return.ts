import { useRef } from "react";

/** What had focus when a sheet took it, and the address it pointed at if it was a link. */
type Opener = { element: HTMLElement; href: string | null };

/**
 * Where focus goes when a sheet closes: the element that opened it, or, if a redraw of the list replaced that element while the
 * sheet was open, the link that now points at the same address (the row for the same record). Null when nothing opened it (a pasted
 * link, a refresh): then the page's own choice stands.
 */
function focusTarget(opener: Opener | null): HTMLElement | null {
  if (!opener) return null;
  if (opener.element.isConnected) return opener.element;
  if (opener.href === null) return null;
  return [...document.querySelectorAll<HTMLAnchorElement>("a[href]")].find((link) => link.getAttribute("href") === opener.href) ?? null;
}

/**
 * Puts focus back on the row that opened a sheet when the sheet closes. A sheet that the URL opens has no trigger, and a modal Dialog
 * returns focus to its trigger only, so left alone it drops focus on the page. Spread the result onto `SheetContent`: the first runs
 * before focus moves into the sheet, so the active element is still the row that was activated.
 */
export function useFocusReturn() {
  const opener = useRef<Opener | null>(null);
  return {
    onOpenAutoFocus: () => {
      const active = document.activeElement;
      opener.current = active instanceof HTMLElement && active !== document.body ? { element: active, href: active.getAttribute("href") } : null;
    },
    onCloseAutoFocus: (event: Event) => {
      const back = focusTarget(opener.current);
      opener.current = null;
      if (back) {
        event.preventDefault();
        back.focus();
      }
    },
  };
}
