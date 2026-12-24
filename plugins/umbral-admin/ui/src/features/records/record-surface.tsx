import { useEffect, type ComponentType, type ReactNode } from "react";
import { Link } from "react-router";
import { Icon } from "@/components/icon";
import { EmptyState, ErrorState, ForbiddenState, LoadingState } from "@/components/states";
import { EntityLink } from "@/components/entity-link";
import { Button } from "@/components/ui/button";
import { ToggleGroup, ToggleGroupItem } from "@/components/ui/toggle-group";
import { rowActionsFor } from "@/features/models/actions";
import { RowActions } from "@/features/models/row-actions";
import { remember } from "@/app/palette-store";
import { useBootstrapData } from "@/app/session";
import { auditForRecord } from "@/features/audit/audit-params";
import { useRecord } from "@/features/records/api";
import { isApiError } from "@/lib/api";
import { useCreatePrefill } from "@/features/records/create-prefill";
import { RecordEditor } from "@/features/records/record-editor";
import type { RecordNav } from "@/features/records/record-nav";
import { HistoryPane } from "@/features/records/history";
import { RecordPreview } from "@/features/records/record-preview";
import { useRecordActions } from "@/features/records/use-record-actions";
import type { ModelSchema, RecordDoc } from "@/lib/api-types";
import { paths, type SheetMode } from "@/lib/links";
import { inProse } from "@/lib/text";

export interface SurfaceProps {
  schema: ModelSchema;
  mode: SheetMode;
  /** The record's primary key as a string; absent when creating. */
  id?: string | undefined;
  nav: RecordNav;
  /** In the Sheet there is a link to the same record as a full page; on the page itself there is not. */
  fullPageLink: boolean;
  /** The element that names the surface: a Sheet's title or a page's heading, so each gets its own semantics. */
  Heading: ComponentType<{ children: ReactNode }>;
  Description: ComponentType<{ children: ReactNode }>;
}

const isTyping = (target: EventTarget | null) =>
  target instanceof HTMLElement && (target.isContentEditable || ["INPUT", "TEXTAREA", "SELECT"].includes(target.tagName));

/**
 * One record: preview, edit or create. The Sheet and the full-page route both render this; they differ only in the
 * `nav` they pass and the elements that name them. It owns loading the record and the states around it (loading,
 * not found, forbidden), and puts the header, the scrolling body and the sticky footer in a column.
 */
export function RecordSurface({ schema, mode, id, nav, fullPageLink, Heading, Description }: SurfaceProps) {
  const creating = mode === "create";
  const { capabilities } = useBootstrapData();
  const query = useRecord(schema.table, creating ? undefined : id);
  const singular = schema.label_singular ?? "record";
  const doc = query.data;

  // What was opened last is what the search dialog offers first, so a record that loaded is remembered by this browser.
  const opened = doc && "record" in doc ? { label: doc.label, id: String(doc.record[doc.pk]) } : null;
  useEffect(() => {
    if (!opened || creating) return;
    remember({
      key: `record:${schema.table}:${opened.id}`,
      kind: "record",
      title: opened.label,
      detail: schema.label_singular ?? schema.label,
      to: paths.record(schema.table, opened.id),
      icon: schema.icon,
    });
  }, [creating, opened?.id, opened?.label, schema.table, schema.label, schema.label_singular, schema.icon]);

  const title = creating ? `New ${inProse(singular)}` : (doc?.label ?? (query.isError ? "Record" : "Loading…"));
  const canChange = doc?.perms.change ?? false;

  return (
    <div
      className="@container flex min-h-0 flex-1 flex-col"
      onKeyDown={(event) => {
        // `e` edits the record being previewed, as long as nothing is being typed into.
        if (mode === "preview" && id && canChange && event.key === "e" && !event.metaKey && !event.ctrlKey && !event.altKey && !isTyping(event.target)) {
          event.preventDefault();
          nav.toEdit(id);
        }
      }}
    >
      {/* The name has the whole row and the controls take a second one until the surface itself is wide enough for both (36rem). The rule follows the sheet's own
          width, not the window's: a 768px window gives the sheet 461px, where the name was cut to 150 of the 227px it needs beside the controls. */}
      <header className="flex flex-col gap-2 border-b border-border px-6 py-4 @xl:flex-row @xl:items-start @xl:justify-between @xl:gap-3">
        <div className="min-w-0 space-y-0.5">
          <Heading>{title}</Heading>
          <Description>
            <EntityLink to={{ kind: "model", table: schema.table }} className="font-medium text-foreground">
              {schema.label}
            </EntityLink>
            {id && <span className="tabular-nums"> · #{id}</span>}
          </Description>
        </div>
        <div className="flex shrink-0 items-center gap-1">
          {!creating && id && canChange && (
            <ToggleGroup
              type="single"
              variant="outline"
              size="sm"
              value={mode}
              aria-label="Record mode"
              onValueChange={(next) => {
                if (next === "preview") nav.toPreview(id);
                else if (next === "edit") nav.toEdit(id);
              }}
            >
              <ToggleGroupItem value="preview">Preview</ToggleGroupItem>
              <ToggleGroupItem value="edit">Edit</ToggleGroupItem>
            </ToggleGroup>
          )}
          {!creating && id && mode !== "history" && doc?.perms.view && (
            <Button type="button" variant="ghost" size="icon" title="History" aria-label="History" onClick={() => nav.toHistory(id)}>
              <Icon name="history" className="size-4" />
            </Button>
          )}
          {fullPageLink && id && (
            <Button asChild variant="ghost" size="icon" title="Open full page" aria-label="Open full page">
              <Link to={paths.recordPage(schema.table, id)}>
                <Icon name="maximize-2" className="size-4" />
              </Link>
            </Button>
          )}
          <Button type="button" variant="ghost" size="icon" title="Close" aria-label="Close" onClick={nav.close}>
            <Icon name="x" className="size-4" />
          </Button>
        </div>
      </header>

      {creating ? (
        schema.perms.add ? (
          <NewRecord schema={schema} nav={nav} />
        ) : (
          <Body>
            <ForbiddenState message={`You may not add ${inProse(schema.label)}.`} />
          </Body>
        )
      ) : query.isPending ? (
        <Body>
          <LoadingState label="Loading the record" />
        </Body>
      ) : query.isError ? (
        <Body>
          {isApiError(query.error) && query.error.code === "not_found" ? (
            // A record that is gone (deleted, or the link is wrong): say which record, and offer the two places to go.
            <EmptyState
              icon="circle-help"
              title={`This ${inProse(singular)} doesn't exist`}
              description="It may have been deleted, or the link is wrong."
              action={
                <div className="flex flex-wrap justify-center gap-2">
                  <Button asChild variant="outline">
                    <Link to={paths.model(schema.table)}>Back to {inProse(schema.label)}</Link>
                  </Button>
                  {/* A deleted record's history is the usual next question; only offered to someone who may read the log. */}
                  {capabilities.audit_log && schema.audited && id && (
                    <Button asChild variant="ghost" className="text-muted-foreground">
                      <Link to={auditForRecord(schema.table, id)}>Search the audit log</Link>
                    </Button>
                  )}
                </div>
              }
            />
          ) : (
            <ErrorState error={query.error} onRetry={() => void query.refetch()} what={`This ${singular.toLowerCase()}`} />
          )}
        </Body>
      ) : !doc || !("record" in doc) ? (
        <Body>
          <EmptyState icon="lock" title="You can't view this record" description="Your role may add or change it, but not read it." />
        </Body>
      ) : mode === "history" ? (
        <HistoryView schema={schema} doc={doc} nav={nav} />
      ) : mode === "edit" ? (
        canChange ? (
          // Keyed by the record alone: the form rebases itself on its own saves, and a refetch (the window regaining
          // focus) must not restart it and lose what is being typed.
          <RecordEditor key={String(doc.record[doc.pk])} schema={schema} doc={doc} nav={nav} />
        ) : (
          <Body>
            <ForbiddenState message={`You can view this ${inProse(singular)} but not change it.`} />
          </Body>
        )
      ) : (
        <PreviewPane schema={schema} doc={doc} nav={nav} />
      )}
    </div>
  );
}

/**
 * The form for a new record. A list filtered by exactly one value of a link column opens it with that value chosen (the child rows of one record are
 * added to that record), so the form waits for the name of what is chosen, which the list's own filter chip has already asked for.
 */
function NewRecord({ schema, nav }: { schema: ModelSchema; nav: RecordNav }) {
  const prefill = useCreatePrefill(schema, true);
  if (!prefill.ready) {
    return (
      <Body>
        <LoadingState label="Opening the form" />
      </Body>
    );
  }
  return <RecordEditor schema={schema} doc={null} nav={nav} prefill={prefill.values} />;
}

function Body({ children }: { children: ReactNode }) {
  return <div className="scrollbar-themed min-h-0 flex-1 overflow-y-auto px-6 py-5">{children}</div>;
}

/** Every change to the record, paged, inside the same sheet: the way back is the record. */
function HistoryView({ schema, doc, nav }: { schema: ModelSchema; doc: RecordDoc; nav: RecordNav }) {
  const id = String(doc.record[doc.pk]);
  return (
    <>
      <Body>
        <HistoryPane table={schema.table} id={id} audited={schema.audited} />
      </Body>
      <footer className="flex items-center justify-between gap-3 border-t border-border bg-background px-6 py-3">
        <Button type="button" variant="outline" onClick={() => nav.toPreview(id)}>
          Back to record
        </Button>
        <Button type="button" variant="outline" onClick={nav.close}>
          Close
        </Button>
      </footer>
    </>
  );
}

function PreviewPane({ schema, doc, nav }: { schema: ModelSchema; doc: RecordDoc; nav: RecordNav }) {
  const id = String(doc.record[doc.pk]);
  const actions = useRecordActions({ schema, id, subject: doc.label, onDeleted: () => nav.deleted(id) });
  const custom = rowActionsFor(schema.actions, doc.row_actions).filter((action) => action.key !== "view" && action.key !== "edit");
  return (
    <>
      <Body>
        <RecordPreview schema={schema} doc={doc} onViewHistory={() => nav.toHistory(id)} />
      </Body>
      <footer className="flex items-center justify-between gap-3 border-t border-border bg-background px-6 py-3">
        <div>
          {custom.length > 0 && (
            <RowActions
              label={doc.label}
              actions={custom}
              onRun={actions.request}
              side="top"
              trigger={
                <Button type="button" variant="outline" disabled={actions.busy}>
                  Actions
                  <Icon name="chevron-up" className="size-3.5 text-muted-foreground" />
                </Button>
              }
            />
          )}
        </div>
        <div className="flex items-center gap-2">
          <Button type="button" variant="outline" onClick={nav.close}>
            Close
          </Button>
          {doc.perms.change && (
            <Button type="button" onClick={() => nav.toEdit(id)}>
              <Icon name="pencil" className="size-3.5" />
              Edit
            </Button>
          )}
        </div>
      </footer>
      {actions.confirmDialog}
    </>
  );
}
