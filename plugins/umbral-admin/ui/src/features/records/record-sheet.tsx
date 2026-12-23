import { useMemo, useRef, type ReactNode } from "react";
import { useSearchParams } from "react-router";
import { Sheet, SheetContent, SheetDescription, SheetTitle } from "@/components/ui/sheet";
import type { RecordNav } from "@/features/records/record-nav";
import { RecordSurface } from "@/features/records/record-surface";
import type { ModelSchema } from "@/lib/api-types";
import { withSheet, type SheetState } from "@/lib/links";

// Module-level so React keeps one element across renders instead of remounting the header each time.
const Heading = ({ children }: { children: ReactNode }) => <SheetTitle className="truncate text-lg">{children}</SheetTitle>;
const Description = ({ children }: { children: ReactNode }) => <SheetDescription className="truncate text-sm">{children}</SheetDescription>;

/** What had focus when the sheet took it, and the address it pointed at if it was a link. */
type Opener = { element: HTMLElement; href: string | null };

/**
 * Where focus goes when the sheet closes: the element that opened it, or, if a redraw of the list replaced that element while the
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
 * The record, in a wide Sheet over its model's list. The URL is the state (`?record=7&mode=edit`), so back and
 * forward, refresh and a pasted link all land on the same record in the same mode, and the list behind it keeps
 * its search, filters, sort and page. Esc, a click outside and Close all leave through the URL, where the unsaved-
 * changes guard can ask first.
 */
export function RecordSheet({ schema, state }: { schema: ModelSchema; state: SheetState }) {
  const [, setSearch] = useSearchParams();
  const nav = useMemo<RecordNav>(
    () => ({
      toPreview: (id) => setSearch((current) => withSheet(current, { mode: "preview", record: id })),
      toEdit: (id) => setSearch((current) => withSheet(current, { mode: "edit", record: id })),
      toHistory: (id) => setSearch((current) => withSheet(current, { mode: "history", record: id })),
      toCreate: () => setSearch((current) => withSheet(current, { mode: "create" })),
      close: () => setSearch((current) => withSheet(current, null)),
    }),
    [setSearch],
  );

  const opener = useRef<Opener | null>(null);

  return (
    <Sheet open onOpenChange={(open) => !open && nav.close()}>
      <SheetContent
        side="right"
        showCloseButton={false}
        // The sheet is opened by the URL and has no trigger, and a modal Dialog returns focus to its trigger only, so left alone it drops
        // focus on the page. This runs before focus moves into the sheet, so the active element is still the row that was activated.
        onOpenAutoFocus={() => {
          const active = document.activeElement;
          opener.current = active instanceof HTMLElement && active !== document.body ? { element: active, href: active.getAttribute("href") } : null;
        }}
        onCloseAutoFocus={(event) => {
          const back = focusTarget(opener.current);
          opener.current = null;
          if (back) {
            event.preventDefault();
            back.focus();
          }
        }}
        className="w-full gap-0 p-0 sm:max-w-none md:w-[60vw] md:max-w-5xl"
      >
        <RecordSurface
          schema={schema}
          mode={state.mode}
          id={state.record}
          nav={nav}
          fullPageLink
          Heading={Heading}
          Description={Description}
        />
      </SheetContent>
    </Sheet>
  );
}
