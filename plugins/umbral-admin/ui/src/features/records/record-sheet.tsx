import { useMemo, type ReactNode } from "react";
import { useSearchParams } from "react-router";
import { useFocusReturn } from "@/components/use-focus-return";
import { keepsEscape } from "@/components/keeps-escape";
import { Sheet, SheetContent, SheetDescription, SheetTitle } from "@/components/ui/sheet";
import type { RecordNav } from "@/features/records/record-nav";
import { RecordSurface } from "@/features/records/record-surface";
import type { ModelSchema } from "@/lib/api-types";
import { withSheet, type SheetState } from "@/lib/links";

// Module-level so React keeps one element across renders instead of remounting the header each time.
const Heading = ({ children }: { children: ReactNode }) => <SheetTitle className="truncate text-lg">{children}</SheetTitle>;
const Description = ({ children }: { children: ReactNode }) => <SheetDescription className="truncate text-sm">{children}</SheetDescription>;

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

  const focusReturn = useFocusReturn();

  return (
    <Sheet open onOpenChange={(open) => !open && nav.close()}>
      <SheetContent side="right" showCloseButton={false} className="w-full gap-0 p-0 sm:max-w-none md:w-[60vw] md:max-w-5xl" onEscapeKeyDown={(event) => keepsEscape(event) && event.preventDefault()} {...focusReturn}>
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
