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
 * Whether nobody has put focus somewhere on purpose. Focus is free when it is on the page itself (the control that held it was removed)
 * or still inside a dialog or sheet that is leaving (its exit animation has not finished, so its button is on the page a moment longer).
 * Chrome drops focus to the page the moment a focused button is disabled (the confirm button is, while its request runs), so there the
 * first case is the one that happens; a browser that keeps focus on a disabled button needs the second. Anywhere else a person, or code
 * that knew better, chose it, and it is not taken from them.
 */
export function focusIsFree(active: Element | null): boolean {
  return active === null || active === document.body || active.closest('[role="dialog"][data-state="closed"], [role="alertdialog"][data-state="closed"]') !== null;
}

/**
 * Puts focus back on the row that opened a sheet when the sheet closes. A sheet that the URL opens has no trigger, and a modal Dialog
 * returns focus to its trigger only, so left alone it drops focus on the page. Spread the result onto `SheetContent`: the first runs
 * before focus moves into the sheet, so the active element is still the row that was activated.
 *
 * A sheet nothing on this page opened (a link on another screen, a pasted address, a refresh) has no opener to go back to. `fallback` says
 * where focus goes then: somewhere on the page the sheet was over, so a keyboard user is not dropped at the top of the document. It is
 * used only while focus is free (`focusIsFree`): if something already placed focus (a delete moved it to the row that took its place), that stands.
 */
export function useFocusReturn(fallback?: () => HTMLElement | null) {
  const opener = useRef<Opener | null>(null);
  return {
    onOpenAutoFocus: () => {
      const active = document.activeElement;
      opener.current = active instanceof HTMLElement && active !== document.body ? { element: active, href: active.getAttribute("href") } : null;
    },
    onCloseAutoFocus: (event: Event) => {
      const back = focusTarget(opener.current) ?? (focusIsFree(document.activeElement) ? (fallback?.() ?? null) : null);
      opener.current = null;
      if (back) {
        event.preventDefault();
        back.focus();
      }
    },
  };
}
