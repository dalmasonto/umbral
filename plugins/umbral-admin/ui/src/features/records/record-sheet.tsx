import { useEffect, useMemo, useRef, type ReactNode } from "react";
import { useSearchParams } from "react-router";
import { useFocusReturn } from "@/components/use-focus-return";
import { keepsEscape } from "@/components/keeps-escape";
import { Sheet, SheetContent, SheetDescription, SheetTitle } from "@/components/ui/sheet";
import { usePageName } from "@/app/page-name";
import { useRecord } from "@/features/records/api";
import type { RecordNav } from "@/features/records/record-nav";
import { RecordSurface } from "@/features/records/record-surface";
import type { ModelSchema } from "@/lib/api-types";
import { withSheet, type SheetState } from "@/lib/links";
import { inProse } from "@/lib/text";

// Module-level so React keeps one element across renders instead of remounting the header each time.
const Heading = ({ children }: { children: ReactNode }) => <SheetTitle className="truncate text-lg">{children}</SheetTitle>;
const Description = ({ children }: { children: ReactNode }) => <SheetDescription className="truncate text-sm">{children}</SheetDescription>;

/**
 * The record, in a wide Sheet over its model's list. The URL is the state (`?record=7&mode=edit`), so back and
 * forward, refresh and a pasted link all land on the same record in the same mode, and the list behind it keeps
 * its search, filters, sort and page. Esc, a click outside and Close all leave through the URL, where the unsaved-
 * changes guard can ask first.
 */
export function RecordSheet({
  schema,
  state,
  onDeleted,
  focusAfterClose,
}: {
  schema: ModelSchema;
  state: SheetState;
  /** The record shown was deleted here: the list behind says where focus goes. */
  onDeleted?: (id: string) => void;
  /** Where focus goes when the sheet closes and no row on this page opened it (see `useFocusReturn`). */
  focusAfterClose?: () => HTMLElement | null;
}) {
  const [, setSearch] = useSearchParams();
  // The list passes a new function on every render; `nav` is handed down the whole surface and stays one object, so it reads the latest through a ref.
  const deleted = useRef(onDeleted);
  useEffect(() => {
    deleted.current = onDeleted;
  });
  const nav = useMemo<RecordNav>(
    () => ({
      toPreview: (id) => setSearch((current) => withSheet(current, { mode: "preview", record: id })),
      toEdit: (id) => setSearch((current) => withSheet(current, { mode: "edit", record: id })),
      toHistory: (id) => setSearch((current) => withSheet(current, { mode: "history", record: id })),
      toCreate: () => setSearch((current) => withSheet(current, { mode: "create" })),
      close: () => setSearch((current) => withSheet(current, null)),
      deleted: (id) => {
        deleted.current?.(id);
        setSearch((current) => withSheet(current, null));
      },
    }),
    [setSearch],
  );

  const focusReturn = useFocusReturn(focusAfterClose);

  // Update the browser tab title via the shell's single `useTabTitle` hook (gaps8 #133).
  // While loading (or on error) `sheetTitle` is undefined so the list title stays without flashing.
  const creating = state.mode === "create";
  const recordQuery = useRecord(schema.table, creating ? undefined : state.record);
  const doc = recordQuery.data;
  const singular = schema.label_singular ?? "record";
  const sheetTitle = creating
    ? `New ${inProse(singular)} · ${schema.label}`
    : doc && "record" in doc
      ? `${doc.label} · ${schema.label}`
      : undefined;
  usePageName({ title: sheetTitle });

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
