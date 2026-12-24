import { EntityLink, RecordLink, TextLink } from "@/components/entity-link";
import { ErrorState, LoadingState } from "@/components/states";
import { Icon } from "@/components/icon";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Sheet, SheetContent, SheetDescription, SheetTitle } from "@/components/ui/sheet";
import { useFocusReturn } from "@/components/use-focus-return";
import { useMemo } from "react";
import { ActionBadge, changeCount, ChangesTable } from "@/features/audit/audit-view";
import { auditForRecord } from "@/features/audit/audit-params";
import { useAuditEntry } from "@/features/audit/api";
import { useModelSchema } from "@/features/models/api";
import { formatExact, formatRelative, parseTemporal } from "@/lib/format";
import type { AuditEntry, AuditRow, SchemaField } from "@/lib/api-types";
import { paths } from "@/lib/links";

/** One audit entry in full: what happened, who did it and when, what it went through, and every field that changed. */
/**
 * Who made the change. An entry with no actor (a background task, a command) says "No user", muted, with no avatar and
 * no link: not a dash, which would read as missing data, and not "System", which the UI cannot know. Where the change
 * came from, when the entry says, follows as a small chip.
 */
export function ActorName({ row }: { row: AuditRow }) {
  if (row.actor) return <RecordLink record={row.actor} />;
  return (
    <span className="inline-flex items-center gap-2 text-muted-foreground">
      No user
      {/* Who and how are two facts: the source is its own chip, never joined to the name with a dot. */}
      {row.source_label && (
        <Badge variant="outline" className="font-normal text-muted-foreground">
          {row.source_label}
        </Badge>
      )}
    </span>
  );
}

/**
 * An audit entry in the same wide right sheet the records open in (the human's ask, room 194 #17839): the list keeps its full width
 * behind it, `?entry=<id>` is the address, and Esc, Close or a click outside close it and put focus back on the row that was opened.
 */
export function AuditSheet({ id, onClose }: { id: string; onClose: () => void }) {
  const focusReturn = useFocusReturn();
  return (
    <Sheet open onOpenChange={(open) => !open && onClose()}>
      <SheetContent side="right" className="scrollbar-themed w-full gap-0 overflow-y-auto p-0 sm:max-w-none md:w-[60vw] md:max-w-5xl" {...focusReturn}>
        <SheetDescription className="sr-only">What changed in this entry, and who changed it.</SheetDescription>
        <AuditDetail id={id} onClose={onClose} />
      </SheetContent>
    </Sheet>
  );
}

function AuditDetail({ id, onClose }: { id: string; onClose: () => void }) {
  const entry = useAuditEntry(id);
  // The sheet needs a title to have a name while the entry is still on its way or has failed; once it is here the record's own heading is the title.
  if (entry.isPending)
    return (
      <div className="p-5">
        <SheetTitle className="sr-only">Audit entry</SheetTitle>
        <LoadingState label="Loading the entry" rows={4} />
      </div>
    );
  if (entry.isError)
    return (
      <div className="p-5">
        <SheetTitle className="sr-only">Audit entry</SheetTitle>
        <ErrorState error={entry.error} onRetry={() => void entry.refetch()} />
      </div>
    );
  return <EntryDetail row={entry.data} onClose={onClose} />;
}

function EntryDetail({ row, onClose }: { row: AuditEntry; onClose: () => void }) {
  // The model's schema says what each changed field is, so a date reads as a date, a choice as its label and a linked record as a link. A viewer who cannot read the schema, or
  // before it arrives, sees the values as stored: the entry itself never waits for it.
  const schema = useModelSchema(row.model.table);
  const fields = useMemo<ReadonlyMap<string, SchemaField>>(() => new Map((schema.data?.fields ?? []).map((field) => [field.name, field])), [schema.data]);
  const when = parseTemporal(row.at, "datetime");
  const count = changeCount(row.action, row.changes.length, row.erased);
  const recordGone = row.record.exists === false;

  return (
    <div aria-live="polite" className="flex min-h-full flex-col">
      {/* pr-14 keeps the header clear of the sheet's own close button in the corner. */}
      <div className="space-y-1.5 border-b border-border py-3 pl-5 pr-14">
        <div className="flex flex-wrap items-center gap-2">
          <ActionBadge action={row.action} />
          <span className="text-sm text-muted-foreground">{count}</span>
        </div>
        <SheetTitle asChild>
          <h2 className="flex flex-wrap items-center gap-1.5 text-lg font-semibold tracking-tight">
            <EntityLink to={{ kind: "model", table: row.model.table, target: row.model.target, note: row.model.target_note }}>{row.model.label}</EntityLink>
            <Icon name="chevron-right" className="size-4 text-muted-foreground" />
            {recordGone ? (
              <>
                <span className="text-muted-foreground line-through">{row.record.label ?? `#${String(row.record.id)}`}</span>
                <span className="text-sm font-normal text-muted-foreground">Deleted</span>
              </>
            ) : (
              <RecordLink record={row.record} />
            )}
          </h2>
        </SheetTitle>
        <dl className="flex flex-wrap gap-x-5 gap-y-1 text-sm">
          <div className="flex gap-1.5">
            <dt className="text-muted-foreground">By</dt>
            <dd>
              <ActorName row={row} />
            </dd>
          </div>
          <div className="flex gap-1.5">
            <dt className="text-muted-foreground">When</dt>
            <dd className="tabular-nums">
              {when ? (
                <time dateTime={when.toISOString()} title={formatRelative(when, new Date())}>
                  {formatExact(when)}
                </time>
              ) : (
                row.at
              )}
            </dd>
          </div>
          <div className="flex gap-1.5">
            <dt className="text-muted-foreground">Through</dt>
            <dd>{row.source_label ?? <span className="text-muted-foreground">Not recorded</span>}</dd>
          </div>
        </dl>
      </div>
      <div className="flex-1 px-5 py-5">
        <ChangesTable action={row.action} changes={row.changes} erased={row.erased} afterUnavailable={row.after_unavailable} fields={fields} table={row.model.table} />
      </div>
      <div className="flex flex-wrap items-center justify-between gap-3 border-t border-border px-5 py-3">
        <Button asChild variant="ghost" className="text-muted-foreground">
          <TextLink to={auditForRecord(row.record.table, row.record.id)} className="no-underline">
            <Icon name="history" className="size-3.5" />
            All changes to this record
          </TextLink>
        </Button>
        <div className="flex items-center gap-2">
          <Button variant="outline" onClick={onClose}>
            Close
          </Button>
          {!recordGone && (
            <Button asChild>
              <TextLink to={paths.record(row.record.table, row.record.id)} className="no-underline">
                <Icon name="eye" className="size-3.5" />
                Open record
              </TextLink>
            </Button>
          )}
        </div>
      </div>
    </div>
  );
}
