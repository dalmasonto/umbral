import { useRef } from "react";

/** What had focus when a sheet or dialog took it, and the address it pointed at if it was a link. */
type Opener = { element: HTMLElement; href: string | null };

/**
 * What a dialog or sheet gives the focus back to: the control that had it. A menu item is not that control (the menu is closing as the dialog it
 * opened takes the focus, and the item goes with it), so it stands for the button that opened the menu: Radix labels a menu with its trigger.
 * Nothing is returned for the page itself, which is where focus is when nothing had it.
 */
function openerOf(active: Element | null): Opener | null {
  const menu = active?.closest<HTMLElement>("[role=menu]");
  const trigger = menu ? document.getElementById(menu.getAttribute("aria-labelledby") ?? "") : null;
  const element = trigger ?? (active instanceof HTMLElement && active !== document.body ? active : null);
  return element ? { element, href: element.getAttribute("href") } : null;
}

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
 * Puts focus back on the control that opened a sheet or a dialog when it closes. A sheet that the URL opens, and a dialog opened from state
 * (a confirmation, the search, the "discard your changes?" question), have no trigger, and a modal Dialog returns focus to its trigger only,
 * so left alone it drops focus on the page and a keyboard user starts again from the top. Spread the result onto `SheetContent` or
 * `DialogContent` (`AlertDialogContent`): the first runs before focus moves in, so the active element is still the control that was activated.
 *
 * Focus is given back only while it is free (`focusIsFree`): if something already placed it (a delete moved it to the row that took its place),
 * that stands, and a control that is gone (its row was deleted) gives nothing back.
 *
 * A sheet nothing on this page opened (a link on another screen, a pasted address, a refresh) has no opener to go back to. `fallback` says
 * where focus goes then: somewhere on the page the sheet was over, so a keyboard user is not dropped at the top of the document. It is
 * used only while focus is free (`focusIsFree`): if something already placed focus (a delete moved it to the row that took its place), that stands.
 */
export function useFocusReturn(fallback?: () => HTMLElement | null) {
  const opener = useRef<Opener | null>(null);
  return {
    onOpenAutoFocus: () => {
      opener.current = openerOf(document.activeElement);
    },
    onCloseAutoFocus: (event: Event) => {
      const back = focusIsFree(document.activeElement) ? (focusTarget(opener.current) ?? fallback?.() ?? null) : null;
      opener.current = null;
      if (back) {
        event.preventDefault();
        back.focus();
      }
    },
  };
}
