import { EntityLink, RecordLink, TextLink } from "@/components/entity-link";
import { ErrorState, LoadingState } from "@/components/states";
import { Icon } from "@/components/icon";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { useMemo } from "react";
import { ActionBadge, changeCount, ChangesTable } from "@/features/audit/audit-view";
import { auditForRecord } from "@/features/audit/audit-params";
import { useAuditEntry } from "@/features/audit/api";
import { useModelSchema } from "@/features/models/api";
import { formatDate, formatRelative, parseTemporal } from "@/lib/format";
import type { AuditEntry, AuditRow, FieldKind } from "@/lib/api-types";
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
      {row.source && (
        <Badge variant="outline" className="font-normal text-muted-foreground">
          {row.source}
        </Badge>
      )}
    </span>
  );
}

export function AuditDetail({ id }: { id: string }) {
  const entry = useAuditEntry(id);
  if (entry.isPending) return <div className="p-4"><LoadingState label="Loading the entry" rows={4} /></div>;
  if (entry.isError) return <div className="p-4"><ErrorState error={entry.error} onRetry={() => void entry.refetch()} /></div>;
  return <EntryDetail row={entry.data} />;
}

function EntryDetail({ row }: { row: AuditEntry }) {
  // The model's schema says what kind each changed field is, so a date reads as a date. A viewer who cannot read the schema, or
  // before it arrives, sees the values as stored: the entry itself never waits for it.
  const schema = useModelSchema(row.model.table);
  const kinds = useMemo<ReadonlyMap<string, FieldKind>>(() => new Map((schema.data?.fields ?? []).map((field) => [field.name, field.kind])), [schema.data]);
  const when = parseTemporal(row.at, "datetime");
  const count = changeCount(row.action, row.changes.length, row.erased);
  const recordGone = row.record.exists === false;

  return (
    <div aria-live="polite">
      <div className="space-y-3 border-b border-border p-4">
        <div className="flex flex-wrap items-center gap-2">
          <ActionBadge action={row.action} />
          <span className="text-sm text-muted-foreground">{count}</span>
        </div>
        <div className="flex flex-wrap items-center gap-1.5 text-base font-semibold">
          <EntityLink to={{ kind: "model", table: row.model.table, target: row.model.target }}>{row.model.label}</EntityLink>
          <Icon name="chevron-right" className="size-3.5 text-muted-foreground" />
          {recordGone ? (
            <span className="text-muted-foreground line-through" title="This record was deleted">
              {row.record.label ?? `#${String(row.record.id)}`}
            </span>
          ) : (
            <RecordLink record={row.record} />
          )}
        </div>
        <dl className="grid grid-cols-3 gap-x-3 gap-y-1 text-sm">
          <dt className="text-muted-foreground">By</dt>
          <dd className="col-span-2"><ActorName row={row} /></dd>
          <dt className="text-muted-foreground">When</dt>
          <dd className="col-span-2 tabular-nums">
            {when ? (
              <time dateTime={when.toISOString()} title={formatRelative(when, new Date())}>
                {formatDate(when, "datetime")}
              </time>
            ) : (
              row.at
            )}
          </dd>
          <dt className="text-muted-foreground">Through</dt>
          <dd className="col-span-2">{row.source ?? <span className="text-muted-foreground">Not recorded</span>}</dd>
        </dl>
      </div>
      <div className="p-4">
        <ChangesTable changes={row.changes} erased={row.erased} afterUnavailable={row.after_unavailable} kinds={kinds} />
      </div>
      <div className="flex flex-wrap gap-2 border-t border-border p-4">
        {!recordGone && (
          <Button asChild variant="outline">
            <TextLink to={paths.record(row.record.table, row.record.id)} className="no-underline">
              <Icon name="eye" className="size-3.5" />
              Open record
            </TextLink>
          </Button>
        )}
        <Button asChild variant="ghost" className="text-muted-foreground">
          <TextLink to={auditForRecord(row.record.table, row.record.id)} className="no-underline">
            <Icon name="history" className="size-3.5" />
            All changes to this record
          </TextLink>
        </Button>
      </div>
    </div>
  );
}
