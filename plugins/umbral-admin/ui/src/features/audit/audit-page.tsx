import { useMemo } from "react";
import { useSearchParams } from "react-router";
import { isApiError } from "@/lib/api";
import { EntityLink, RecordLink } from "@/components/entity-link";
import { Icon } from "@/components/icon";
import { QueryBoundary } from "@/components/query-boundary";
import { EmptyState } from "@/components/states";
import { Button } from "@/components/ui/button";
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from "@/components/ui/table";
import { ActorName, AuditSheet } from "@/features/audit/audit-detail";
import { parseAuditParams, withAuditChange, AUDIT_FILTERS, type AuditFilterKey } from "@/features/audit/audit-params";
import { ActionBadge, changeSummary } from "@/features/audit/audit-view";
import { useAuditList } from "@/features/audit/api";
import { AuditToolbar, useModelLabels } from "@/features/audit/audit-toolbar";
import { Pager } from "@/features/models/pager";
import { WidgetFilter } from "@/features/widgets/widget-filter";
import { describeRange } from "@/features/widgets/widget-filters";
import type { AuditRow } from "@/lib/api-types";
import { formatDate, formatNumber, formatRelative, parseTemporal } from "@/lib/format";
import { cn } from "@/lib/utils";

const FILTER_LABELS: Record<AuditFilterKey, string> = { model: "Model", row: "Record", actor: "Actor", action: "Action", source: "Through" };

function When({ at }: { at: string }) {
  const when = parseTemporal(at, "datetime");
  if (!when) return <span>{at}</span>;
  return (
    <time dateTime={when.toISOString()} title={`${formatDate(when, "datetime")} · ${formatRelative(when, new Date())}`} className="whitespace-nowrap tabular-nums text-muted-foreground">
      {formatDate(when, "datetime")}
    </time>
  );
}

function RecordCell({ row }: { row: AuditRow }) {
  const label = row.record.label ?? `#${String(row.record.id)}`;
  // A deleted record has nowhere to go: struck through, and it says why.
  if (row.record.exists === false) {
    return (
      <span className="block max-w-40 truncate text-muted-foreground line-through" title="This record was deleted">
        {label}
      </span>
    );
  }
  return <RecordLink record={row.record} className="block max-w-40 truncate font-medium" />;
}

/**
 * Who changed what, and when, across every audited model. Newest first. An entry opens in the wide right sheet the records use,
 * with its field-level before and after, and the list keeps its full width behind it; the open entry, the filters and the page are
 * all in the URL. A model's or record's own history opens it already filtered. There is no date filter because the API has none yet.
 */
export function AuditPage() {
  const [search, setSearch] = useSearchParams();
  const params = useMemo(() => parseAuditParams(search), [search]);
  const list = useAuditList(params);
  const models = useModelLabels();
  const modelLabel = (table: string) => models.find((model) => model.table === table)?.label;
  const change = (next: Parameters<typeof withAuditChange>[1], replace = false) => setSearch((current) => withAuditChange(current, next), { replace });
  const active = AUDIT_FILTERS.filter((key) => params.filters[key]);
  const ranged = !!params.range.start && !!params.range.end;
  const filtering = active.length > 0 || ranged;
  // A search that finds nothing is "No results", not "no history yet".
  const narrowed = filtering || params.search !== "";
  // A range the server refuses (a hand-edited or stale URL) is shown as refused, with its reason. It is never dropped
  // silently and the list never falls back to the unfiltered rows while the URL still claims a filter.
  const refusal = list.isError && isApiError(list.error) && list.error.code === "validation_failed" ? list.error : null;
  const rangeRefusal = refusal ? [...(refusal.fields["start"] ?? []), ...(refusal.fields["end"] ?? [])] : [];
  const rangeRefused = ranged && rangeRefusal.length > 0;
  // Any other parameter the server refused (a hand-edited actor, a flag this screen has no control for) is said the same way:
  // by name, with the server's reason, and the list stays empty rather than showing rows that ignore it.
  const otherRefusals = refusal ? Object.entries(refusal.fields).filter(([name]) => name !== "start" && name !== "end") : [];
  const refused = rangeRefused || otherRefusals.length > 0;
  const open = (id: string | number) => change({ entry: String(id) });

  return (
    <div className="space-y-6">
      <header className="space-y-1">
        <h1 className="text-xl font-semibold tracking-tight">Audit log</h1>
        <p className="max-w-2xl text-sm text-muted-foreground">Who changed what, and when. Before and after values are kept for models marked as audited.</p>
      </header>

      <AuditToolbar params={params} onSearch={(search) => change({ search })} onFilters={(filters) => change({ filters })}>
        {/* The same date-and-time range control the widgets use: end after start, the viewer's zone stated. */}
        <WidgetFilter spec={{ key: "when", label: "When", kind: "datetime_range" }} state={params.range} onChange={(range) => change({ range })} />
      </AuditToolbar>

      {filtering && (
        <div className="flex flex-wrap items-center gap-2" role="group" aria-label="Active filters">
          {ranged && (
            <span
              className={cn(
                "inline-flex h-8 items-center gap-1 whitespace-nowrap rounded-md border pl-2.5 pr-1 text-sm",
                rangeRefused ? "border-destructive/30 bg-destructive/10 text-destructive" : "border-border bg-muted",
              )}
            >
              {rangeRefused && <Icon name="circle-alert" className="size-3.5" />}
              <span className={rangeRefused ? undefined : "text-muted-foreground"}>When</span>
              <span className="font-medium tabular-nums">{describeRange("datetime_range", params.range)}</span>
              <button
                type="button"
                aria-label="Remove the When filter"
                onClick={() => change({ range: {} })}
                className="inline-flex size-6 items-center justify-center rounded text-muted-foreground hover:bg-accent hover:text-foreground"
              >
                <Icon name="x" className="size-3" />
              </button>
            </span>
          )}
          {active.map((key) => (
            <span key={key} className="inline-flex h-8 items-center gap-1 whitespace-nowrap rounded-md border border-border bg-muted pl-2.5 pr-1 text-sm">
              <span className="text-muted-foreground">{FILTER_LABELS[key]}</span>
              <span className="font-medium">{key === "model" ? (modelLabel(params.filters[key]!) ?? params.filters[key]) : params.filters[key]}</span>
              <button
                type="button"
                aria-label={`Remove the ${FILTER_LABELS[key]} filter`}
                onClick={() => change({ filters: { ...params.filters, [key]: undefined } })}
                className="inline-flex size-6 items-center justify-center rounded text-muted-foreground hover:bg-accent hover:text-foreground"
              >
                <Icon name="x" className="size-3" />
              </button>
            </span>
          ))}
          <Button type="button" variant="ghost" size="sm" className="text-muted-foreground" onClick={() => change({ filters: {}, range: {}, search: "" })}>
            Clear
          </Button>
        </div>
      )}

      {rangeRefused && (
        <p role="alert" className="text-sm text-destructive">
          The date range was refused: {rangeRefusal.join(" ")}
        </p>
      )}
      {otherRefusals.map(([name, reasons]) => (
        <p key={name} role="alert" className="text-sm text-destructive">
          The {FILTER_LABELS[name as AuditFilterKey]?.toLowerCase() ?? name} filter was refused: {reasons.join(" ")}
        </p>
      ))}

      <div className="min-w-0">
        {refused ? (
          <EmptyState
            icon="search"
            title="No results"
            description={`The server could not use ${otherRefusals.length > 0 ? "this request" : "this date range"}, so no entries are shown rather than the wrong ones.`}
            action={
              otherRefusals.length > 0 ? (
                <Button variant="outline" size="sm" onClick={() => change({ filters: {}, range: {} })}>
                  Clear filters
                </Button>
              ) : (
                <Button variant="outline" size="sm" onClick={() => change({ range: {} })}>
                  Clear the date filter
                </Button>
              )
            }
          />
        ) : (
        <QueryBoundary
          query={list}
          isEmpty={(data) => !data.enabled || data.rows.length === 0}
          empty={
            list.data && !list.data.enabled ? (
              <EmptyState icon="history" title="Nothing is being audited" description="Mark a model #[umbral(audited)] to record who changed what, with before and after values." />
            ) : narrowed ? (
              <EmptyState
                icon="search"
                title="No entries match"
                description={params.search ? "Try another search, or remove a filter." : "Remove a filter to see more."}
                action={
                  <Button variant="outline" size="sm" onClick={() => change({ filters: {}, range: {}, search: "" })}>
                    Clear filters
                  </Button>
                }
              />
            ) : (
              <EmptyState icon="history" title="No changes recorded yet" />
            )
          }
        >
          {(data) => (
            <div className="rounded-lg border border-border bg-card">
              <div className={cn("overflow-x-auto transition-opacity", list.isPlaceholderData && "opacity-60")} aria-busy={list.isPlaceholderData || undefined}>
                <Table>
                  <caption className="sr-only">Audit log</caption>
                  <TableHeader>
                    <TableRow className="hover:bg-transparent">
                      {/* Newest first: said in the header, so nobody has to guess how the pages run. */}
                      <TableHead aria-sort="descending">
                        <span className="inline-flex items-center gap-1">
                          When
                          <Icon name="arrow-down" className="size-3" aria-label="newest first" role="img" />
                        </span>
                      </TableHead>
                      <TableHead>Actor</TableHead>
                      <TableHead>Action</TableHead>
                      <TableHead>Model</TableHead>
                      <TableHead>Record</TableHead>
                      <TableHead>Changes</TableHead>
                    </TableRow>
                  </TableHeader>
                  <TableBody>
                    {data.rows.map((row) => {
                      const selected = params.entry === String(row.id);
                      return (
                        <TableRow
                          key={String(row.id)}
                          tabIndex={0}
                          aria-current={selected ? "true" : undefined}
                          aria-label={`${row.action} ${row.model.label} ${row.record.label ?? String(row.record.id)}`}
                          className={cn("cursor-pointer focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-ring", selected && "bg-accent/60")}
                          onClick={(event) => {
                            if ((event.target as HTMLElement).closest("a, button")) return;
                            open(row.id);
                          }}
                          onKeyDown={(event) => {
                            if (event.target === event.currentTarget && event.key === "Enter") {
                              event.preventDefault();
                              open(row.id);
                            }
                          }}
                        >
                          <TableCell>
                            <When at={row.at} />
                          </TableCell>
                          <TableCell>
                            <ActorName row={row} />
                          </TableCell>
                          <TableCell>
                            <ActionBadge action={row.action} />
                          </TableCell>
                          <TableCell>
                            <EntityLink to={{ kind: "model", table: row.model.table, target: row.model.target, note: row.model.target_note }}>{row.model.label}</EntityLink>
                          </TableCell>
                          <TableCell>
                            <RecordCell row={row} />
                          </TableCell>
                          <TableCell className="max-w-56 truncate text-muted-foreground" title={row.field_labels.join(", ")}>
                            {changeSummary(row)}
                          </TableCell>
                        </TableRow>
                      );
                    })}
                  </TableBody>
                </Table>
              </div>
              <Pager
                page={data.page.page}
                pageSize={data.page.page_size}
                total={data.page.total}
                totalPages={data.page.total_pages}
                onPage={(page) => change({ page })}
                onPageSize={(pageSize) => change({ pageSize })}
              />
              <p className="sr-only">{formatNumber(data.page.total)} entries</p>
            </div>
          )}
        </QueryBoundary>
        )}
      </div>

      {params.entry && <AuditSheet id={params.entry} onClose={() => change({ entry: null })} />}
    </div>
  );
}
