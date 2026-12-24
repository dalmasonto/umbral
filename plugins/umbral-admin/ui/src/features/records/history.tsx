import { useState } from "react";
import { RecordLink, TEXT_LINK, TextLink } from "@/components/entity-link";
import { Icon } from "@/components/icon";
import { ErrorState, LoadingState } from "@/components/states";
import { useBootstrapData } from "@/app/session";
import { auditForRecord } from "@/features/audit/audit-params";
import { Pager } from "@/features/models/pager";
import { useRecordHistory } from "@/features/records/api";
import type { HistoryEntry } from "@/lib/api-types";
import { formatDate, formatNumber, formatRelative, parseTemporal } from "@/lib/format";
import { cn } from "@/lib/utils";

const RESTRICTED = "You do not have permission to view this record.";
/** The History endpoint takes 1 to 100 a page. */
const HISTORY_PAGE_SIZES = [10, 25, 50, 100];

/** The time of an entry: one column (10.5rem, wide enough for "Dec 24, 2026, 12:09 PM") that never breaks over two lines, so every name after it starts at the same place. */
function When({ at }: { at: string }) {
  const when = parseTemporal(at, "datetime");
  if (!when) return <span className="min-w-42 shrink-0 whitespace-nowrap text-muted-foreground">{at}</span>;
  return (
    <time dateTime={when.toISOString()} title={`${formatDate(when, "datetime")} · ${formatRelative(when, new Date())}`} className="min-w-42 shrink-0 whitespace-nowrap tabular-nums text-muted-foreground">
      {formatDate(when, "datetime")}
    </time>
  );
}

/** Who did it: a link to them, "Restricted" when the viewer may not see users, "No user" when there was nobody. */
function Actor({ actor }: { actor: HistoryEntry["actor"] }) {
  if (!actor) return <span className="text-muted-foreground">No user</span>;
  if (actor.label === null) {
    return (
      <span className="inline-flex items-center gap-1.5 text-muted-foreground" title={RESTRICTED}>
        <Icon name="lock" className="size-3.5" />
        Restricted
      </span>
    );
  }
  return <RecordLink record={actor} className="font-medium" />;
}

function Entries({ entries }: { entries: HistoryEntry[] }) {
  return (
    <ul className="divide-y divide-border rounded-md border border-border text-sm">
      {entries.map((entry) => (
        <li key={entry.id} className="flex flex-wrap items-baseline gap-x-3 gap-y-1 px-3 py-2">
          <When at={entry.at} />
          <Actor actor={entry.actor} />
          {/* In a narrow sheet the sentence goes under the time and the name instead of squeezing them. */}
          <span className="min-w-0 flex-1 basis-40 text-muted-foreground">{entry.summary}</span>
        </li>
      ))}
    </ul>
  );
}

/**
 * The link to this record's changes in the audit log: only for someone who may read it, and only for a model that is audited (`schema.audited`). The
 * record's History above it is the admin's own write log, which every model has; the Audit log page reads the audit store, which holds audited models
 * alone, so for any other model the link would open "No entries match": a link to nowhere.
 */
function OpenInAuditLog({ table, id, audited }: { table: string; id: string; audited: boolean }) {
  const { capabilities } = useBootstrapData();
  if (!capabilities.audit_log || !audited) return null;
  return (
    <TextLink to={auditForRecord(table, id)} className="text-muted-foreground no-underline hover:underline">
      Open in audit log
    </TextLink>
  );
}

/**
 * The newest changes to a record, in its preview. Read from the record's own History endpoint, which needs only
 * `view` on the model, so anyone who can read the record can read this. It fails on its own: a history that could not
 * be loaded says so and offers a retry, and the rest of the record is still there.
 */
export function HistoryBlock({ table, id, audited, onViewAll }: { table: string; id: string; audited: boolean; onViewAll: () => void }) {
  const history = useRecordHistory(table, id, 1, 5);
  const total = history.data?.page.total ?? 0;
  return (
    <section aria-labelledby="record-history" className="space-y-3">
      <div className="flex flex-wrap items-center justify-between gap-x-4 gap-y-1">
        <h3 id="record-history" className="text-sm font-medium text-foreground">
          History
        </h3>
        <span className="flex items-center gap-4 text-sm">
          {total > 0 && (
            <button type="button" className={cn(TEXT_LINK, "font-medium")} onClick={onViewAll}>
              View all {formatNumber(total)} {total === 1 ? "change" : "changes"}
            </button>
          )}
          <OpenInAuditLog table={table} id={id} audited={audited} />
        </span>
      </div>
      {history.isPending ? (
        <LoadingState label="Loading the history" rows={2} />
      ) : history.isError ? (
        <ErrorState error={history.error} onRetry={() => void history.refetch()} what="The history" />
      ) : history.data.entries.length === 0 ? (
        <p className="rounded-md border border-border px-3 py-2 text-sm text-muted-foreground">No changes recorded for this record.</p>
      ) : (
        <Entries entries={history.data.entries} />
      )}
    </section>
  );
}

/** Every change to a record, newest first and paged: where "View all changes" and the sheet's History button lead. */
export function HistoryPane({ table, id, audited }: { table: string; id: string; audited: boolean }) {
  const [page, setPage] = useState(1);
  const [pageSize, setPageSize] = useState(25);
  const history = useRecordHistory(table, id, page, pageSize);
  return (
    <section aria-labelledby="record-history-all" className="space-y-3">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <h2 id="record-history-all" className="text-sm font-medium text-foreground">
          All changes
          {history.data && <span className="ml-1.5 font-normal tabular-nums text-muted-foreground">{formatNumber(history.data.page.total)}</span>}
        </h2>
        <OpenInAuditLog table={table} id={id} audited={audited} />
      </div>
      {history.isPending ? (
        <LoadingState label="Loading the history" />
      ) : history.isError ? (
        <ErrorState error={history.error} onRetry={() => void history.refetch()} what="The history" />
      ) : history.data.entries.length === 0 ? (
        <p className="rounded-md border border-border px-3 py-2 text-sm text-muted-foreground">No changes recorded for this record.</p>
      ) : (
        <div className="overflow-hidden rounded-md border border-border">
          <Entries entries={history.data.entries} />
          <Pager
            page={history.data.page.page}
            pageSize={history.data.page.page_size}
            total={history.data.page.total}
            totalPages={history.data.page.total_pages}
            onPage={setPage}
            onPageSize={(size) => {
              setPageSize(size);
              setPage(1);
            }}
            sizes={HISTORY_PAGE_SIZES}
          />
        </div>
      )}
    </section>
  );
}
