import { useCallback, useMemo, useRef, useState } from "react";
import { Link, useParams, useSearchParams } from "react-router";
import { Icon } from "@/components/icon";
import { QueryBoundary } from "@/components/query-boundary";
import { NotFoundPage } from "@/features/not-found/not-found-page";
import { EmptyState } from "@/components/states";
import { Button } from "@/components/ui/button";
import { Tabs, TabsList, TabsTrigger } from "@/components/ui/tabs";
import { useNav } from "@/app/nav";
import { usePrefsUpdate } from "@/app/prefs";
import { useBootstrapData } from "@/app/session";
import { TextLink } from "@/components/entity-link";
import { auditForModel } from "@/features/audit/audit-params";
import type { ModelAction, ModelSchema } from "@/lib/api-types";
import { formatNumber } from "@/lib/format";
import { inProse } from "@/lib/text";
import { cn } from "@/lib/utils";
import { RecordSheet } from "@/features/records/record-sheet";
import { paths, parseSheetState, withSheet } from "@/lib/links";
import { useModelList, useModelSchema } from "@/features/models/api";
import { bulkActionsFor, isDelete, rowActionsFor } from "@/features/models/actions";
import { BulkBar } from "@/features/models/bulk-bar";
import { Cell } from "@/features/models/cells";
import { DataTable, type Row } from "@/features/models/data-table";
import { ListToolbar } from "@/features/models/list-toolbar";
import { ROW_ACTION_BUTTON, RowActions } from "@/features/models/row-actions";
import { useConfirmedAction } from "@/features/models/use-confirmed-action";
import { focusRowAt, rowFocusTarget, useFocusAfterRemoval } from "@/features/models/use-focus-after-removal";
import { parseListParams, refusedFilters, withListChange, type ListParams } from "@/features/models/list-params";
import { isApiError } from "@/lib/api";
import { Pager } from "@/features/models/pager";
import { EMPTY_SELECTION, bulkTarget, selectAllMatching, selectionCount, togglePage, toggleRow, type Selection } from "@/features/models/selection";
import { SelectionBanner } from "@/features/models/selection-banner";
import { columnOverride } from "@/features/models/column-overrides";

export function ModelListPage() {
  const { table = "" } = useParams();
  const schema = useModelSchema(table);
  // Keyed by table, so moving between models starts with fresh selection and column choices.
  return <QueryBoundary query={schema} notFound={<NotFoundPage />}>{(data) => <ModelList key={table} table={table} schema={data} />}</QueryBoundary>;
}

function ModelList({ table, schema }: { table: string; schema: ModelSchema }) {
  const nav = useNav();
  const { capabilities } = useBootstrapData();
  const [search, setSearch] = useSearchParams();
  const perPage = schema.list.per_page;
  const params = useMemo(() => parseListParams(search, { pageSize: perPage }), [search, perPage]);
  const list = useModelList(table, params);
  const sheet = parseSheetState(search);

  const changeList = useCallback(
    (change: Partial<ListParams>, options: { replace?: boolean } = {}) =>
      setSearch((current) => withListChange(current, change, { pageSize: perPage }), { replace: options.replace ?? false }),
    [setSearch, perPage],
  );

  // Selection belongs to one result set: a new search, filter, sort or tab starts again. Paging keeps it.
  const resultSet = JSON.stringify([params.search, params.filters, params.sort, params.order, params.trash]);
  const [selection, setSelection] = useState<Selection>(EMPTY_SELECTION);
  const [seenResultSet, setSeenResultSet] = useState(resultSet);
  if (seenResultSet !== resultSet) {
    setSeenResultSet(resultSet);
    setSelection(EMPTY_SELECTION);
  }

  // The columns hidden on this list and how tall its rows are are the account's (`prefs`), so they follow the person to every device.
  const account = useBootstrapData().prefs;
  const updatePrefs = usePrefsUpdate();
  const prefs = { hidden: account.hidden_columns[table] ?? [], density: account.density };

  const fields = useMemo(() => new Map(schema.fields.map((field) => [field.name, field])), [schema]);
  const facets = list.data?.facets ?? [];
  // A stored value reads as the model's own label for it (a choice, or a badge's label), else as it was stored.
  const valueLabel = (field: string, value: string) =>
    fields.get(field)?.choices.find((choice) => String(choice.value) === value)?.label ?? schema.badges[field]?.[value]?.label ?? value;
  const pluginLabel = nav.data?.apps.find((app) => app.plugin === schema.plugin)?.label ?? schema.plugin;
  const noun = inProse(schema.label);
  const filtering = params.search !== "" || Object.keys(params.filters).length > 0;
  // When the server refuses part of the query (a filter, the sort, the search: a 422 naming it) the screen says which
  // part, shows no rows, and offers the one action that removes it. It never shows rows that ignore what the address
  // asks for: a list that quietly dropped a filter would show every row under a chip that says otherwise, and "select
  // all that match" would then act on all of them.
  const refusal = list.isError && isApiError(list.error) && list.error.code === "validation_failed" ? list.error : null;
  const refusedByField = refusal ? refusedFilters(refusal.fields) : {};
  const refusedFilterFields = Object.keys(refusedByField).filter((field) => field in params.filters);
  const refusals: Array<{ message: string; action: string; run: () => void }> = [];
  if (refusedFilterFields.length > 0) {
    refusals.push({
      message: refusedFilterFields.map((field) => `The ${inProse(fields.get(field)?.label ?? field)} filter was refused: ${(refusedByField[field] ?? []).join(" ")}`).join(" "),
      action: "Clear filters",
      run: () => changeList({ filters: Object.fromEntries(Object.entries(params.filters).filter(([field]) => !refusedFilterFields.includes(field))) }),
    });
  }
  if (refusal && (refusal.fields["sort"]?.length ?? 0) > 0 && params.sort !== null) {
    refusals.push({ message: "This list cannot be sorted by that field.", action: "Reset sorting", run: () => changeList({ sort: null, order: "asc" }) });
  }
  if (refusal && (refusal.fields["search"]?.length ?? 0) > 0 && params.search !== "") {
    refusals.push({ message: "This list cannot be searched.", action: "Clear the search", run: () => changeList({ search: "" }) });
  }
  const total = list.data?.page.total;

  const onSort = (key: string) => {
    if (params.sort !== key) changeList({ sort: key, order: "asc" });
    else if (params.order === "asc") changeList({ sort: key, order: "desc" });
    else changeList({ sort: null, order: "asc" });
  };
  const clearSearchAndFilters = () => changeList({ search: "", filters: {} });
  // A link that opens a record keeps the list's own search, filters, sort and page: it is the current URL plus the record.
  const recordLink = (row: Row, mode: "preview" | "edit") => `?${withSheet(search, { mode, record: String(row[schema.pk]) }).toString()}`;
  const openRecord = (row: Row, mode: "preview" | "edit") =>
    setSearch((current) => withSheet(current, { mode, record: String(row[schema.pk]) }));

  // What a row is called: its first shown column's value, else its key. Used for links' names and for the confirm question.
  const rowLabelOf = (row: Row) => {
    const shown = (list.data?.columns ?? []).filter((column) => !prefs.hidden.includes(column.key));
    const first = (shown.length > 0 ? shown : (list.data?.columns ?? []))[0];
    const value = first ? row[first.key] : undefined;
    return typeof value === "string" || typeof value === "number" ? String(value) : `#${String(row[schema.pk])}`;
  };

  // A delete takes the row that held focus (its menu, or the bulk bar's button, or the record's sheet) out of the page. Focus then goes to
  // the row that took its place, else the row above it, else "New ..." (and the heading for someone who may not add): see use-focus-after-removal.ts.
  const region = useRef<HTMLDivElement>(null);
  const createButton = useRef<HTMLButtonElement>(null);
  const heading = useRef<HTMLHeadingElement>(null);
  const rowIds = useMemo(() => list.data?.rows.map((row) => String(row[schema.pk])), [list.data, schema.pk]);
  const focusAfterDelete = useFocusAfterRemoval({
    ids: rowIds,
    scope: JSON.stringify([resultSet, params.page, params.pageSize]),
    place: { row: (index) => focusRowAt(region.current, index), empty: () => (createButton.current ?? heading.current)?.focus() },
  });

  // Actions: ask first when the action says so (and always for a destructive one), then run and refresh.
  const actions = useConfirmedAction({
    table,
    noun,
    softDelete: schema.soft_delete,
    onSuccess: (action, target) => {
      setSelection(EMPTY_SELECTION);
      if (isDelete(action)) focusAfterDelete(rowIds ?? [], target);
    },
  });
  const matchQuery = { search: params.search, filters: params.filters, trash: params.trash };
  const requestAction = actions.request;
  const runRowAction = (action: ModelAction, row: Row) => {
    // View and edit are navigation: they open the Sheet. Everything else runs on the server.
    if (action.key === "view") openRecord(row, "preview");
    else if (action.key === "edit") openRecord(row, "edit");
    else requestAction(action, { ids: [String(row[schema.pk])] }, 1, rowLabelOf(row));
  };
  // One row ticked is named in the question about it, as the row's own menu does ("Delete Acme Corp?"); a row that is not on this page has no name to give.
  const tickedRowName = () => {
    if (selection.kind !== "ids" || selection.ids.size !== 1) return undefined;
    const [id] = selection.ids;
    const row = list.data?.rows.find((candidate) => String(candidate[schema.pk]) === id);
    return row ? rowLabelOf(row) : undefined;
  };
  const bulkActions = bulkActionsFor(schema.actions);
  const selectedCount = selectionCount(selection, total ?? 0);

  // Two different empties: a model with nothing in it yet (offer to create the first), and a list whose search or
  // filters match nothing (offer to clear them). The sheet that fixes this copy is the design's /admin/states.
  const singular = inProse(schema.label_singular ?? "record");
  const filtersApplied = Object.keys(params.filters).length > 0;
  const emptyBody = params.trash ? (
    <EmptyState icon="trash-2" title="Trash is empty" description="Deleted records show up here." />
  ) : filtering ? (
    <EmptyState
      icon="search"
      title={`No ${noun} match these filters`}
      description="Remove a filter or change the search to see more."
      action={
        // It names what it clears: the search, the filters, or both, so nobody wonders what is left on afterwards.
        <Button variant="outline" onClick={clearSearchAndFilters}>
          {params.search !== "" && filtersApplied ? "Clear search and filters" : params.search !== "" ? "Clear search" : "Clear filters"}
        </Button>
      }
    />
  ) : params.page > 1 && (total ?? 0) > 0 ? (
    <EmptyState
      icon="search"
      title="That page does not exist"
      action={
        <Button variant="outline" size="sm" onClick={() => changeList({ page: 1 })}>
          Back to the first page
        </Button>
      }
    />
  ) : (
    <EmptyState
      icon="inbox"
      title={`No ${noun} yet`}
      description={
        schema.perms.add
          ? `${schema.label} you create will be listed here.`
          : "They will be listed here as they are added."
      }
      action={
        schema.perms.add ? (
          <Button onClick={() => setSearch((current) => withSheet(current, { mode: "create" }))}>
            <Icon name="plus" className="size-4" />
            New {singular}
          </Button>
        ) : undefined
      }
    />
  );

  return (
    <div className="space-y-6">
      <header className="flex flex-wrap items-start justify-between gap-3">
        <div className="space-y-1">
          <h1 ref={heading} tabIndex={-1} className="flex items-baseline gap-2 text-xl font-semibold tracking-tight outline-none">
            {schema.label}
            {total !== undefined && <span className="text-sm font-normal tabular-nums text-muted-foreground">{formatNumber(total)}</span>}
          </h1>
          <p className="text-sm text-muted-foreground">
            Model <code className="font-mono">{table}</code> in the{" "}
            {/* The plugin's own page is a System screen: named as a link only for someone who may open it, never as a dead end. */}
            {capabilities.system ? (
              <TextLink to={paths.plugin(schema.plugin)} className="font-medium text-foreground">
                {pluginLabel}
              </TextLink>
            ) : (
              <span className="font-medium text-foreground">{pluginLabel}</span>
            )}{" "}
            plugin
          </p>
        </div>
        <div className="flex flex-wrap items-center gap-2">
          {/* Each of these is drawn only for a viewer who may open where it leads: a link that ends in "not allowed" is a dead end. */}
          {capabilities.system && (
            <Button asChild variant="outline">
              <Link to={paths.schemaOf(table)}>
                <Icon name="workflow" className="size-3.5" />
                Schema
              </Link>
            </Button>
          )}
          {capabilities.audit_log && (
            <Button asChild variant="outline">
              <Link to={auditForModel(table)}>
                <Icon name="history" className="size-3.5" />
                History
              </Link>
            </Button>
          )}
          {schema.perms.add && (
            <Button ref={createButton} onClick={() => setSearch((current) => withSheet(current, { mode: "create" }))}>
              <Icon name="plus" className="size-3.5" />
              New {inProse(schema.label_singular ?? "record")}
            </Button>
          )}
        </div>
      </header>

      {schema.soft_delete && (
        <Tabs value={params.trash ? "trash" : "all"} onValueChange={(value) => changeList({ trash: value === "trash" })}>
          <TabsList>
            <TabsTrigger value="all">All</TabsTrigger>
            <TabsTrigger value="trash">Trash</TabsTrigger>
          </TabsList>
        </Tabs>
      )}

      <div ref={region} className="rounded-lg border border-border bg-card">
        <ListToolbar
          table={table}
          fieldOf={(name) => fields.get(name)}
          valueLabel={valueLabel}
          params={params}
          refused={refusedByField}
          searchable={schema.searchable}
          facets={facets}
          columns={list.data?.columns ?? []}
          hidden={prefs.hidden}
          density={prefs.density}
          onSearch={(value) => changeList({ search: value }, { replace: true })}
          onFilters={(filters) => changeList({ filters })}
          // A name the list no longer has (a renamed column) is dropped from what is saved: the server refuses a column that does not exist, and the whole change with it.
          onHiddenChange={(hidden) => updatePrefs({ hidden_columns: { [table]: hidden.filter((name) => (list.data?.columns ?? []).some((column) => column.key === name)) } })}
          onDensityChange={(density) => updatePrefs({ density })}
        />

        {refusals.length > 0 ? (
          <div className="space-y-3 p-4">
            <div role="alert" className="space-y-1 text-sm text-destructive">
              {refusals.map((item) => (
                <p key={item.action}>{item.message}</p>
              ))}
            </div>
            <EmptyState
              icon="search"
              title="No results"
              description="The server could not use part of this request, so no rows are shown rather than the wrong ones."
              action={
                <div className="flex flex-wrap justify-center gap-2">
                  {refusals.map((item) => (
                    <Button key={item.action} variant="outline" onClick={item.run}>
                      {item.action}
                    </Button>
                  ))}
                </div>
              }
            />
          </div>
        ) : (
        <QueryBoundary query={list} what={schema.label} kept={filtering} isEmpty={(data) => data.rows.length === 0} empty={emptyBody}>
          {(data) => {
            const pageIds = data.rows.map((row) => String(row[schema.pk]));
            const shown = data.columns.filter((column) => !prefs.hidden.includes(column.key));
            // Stale column choices (a column that was renamed or removed) must not leave an empty table.
            const columns = shown.length > 0 ? shown : data.columns;
            return (
              <>
                <SelectionBanner
                  selection={selection}
                  pageIds={pageIds}
                  total={data.page.total}
                  noun={noun}
                  onSelectAllMatching={() => setSelection(selectAllMatching())}
                  onClear={() => setSelection(EMPTY_SELECTION)}
                />
                <DataTable
                  columns={columns}
                  rows={data.rows}
                  pk={schema.pk}
                  selection={selection}
                  selectable={bulkActions.length > 0}
                  sort={{ key: params.sort, order: params.order }}
                  onSort={onSort}
                  density={prefs.density}
                  stale={list.isPlaceholderData}
                  activeId={sheet?.record}
                  caption={schema.label}
                  renderCell={(row, column) =>
                    columnOverride(schema.table, column.key, row[column.key]) ?? <Cell value={row[column.key]} column={column} field={fields.get(column.key)} badges={schema.badges[column.key]} />
                  }
                  renderRowActions={
                    data.rows.some((row) => rowActionsFor(schema.actions, data.row_actions[String(row[schema.pk])]).length > 0)
                      ? (row) => {
                          const allowed = rowActionsFor(schema.actions, data.row_actions[String(row[schema.pk])]);
                          return (
                            <span className="inline-flex items-center">
                              {/* The pencil is the menu's Edit, one click closer: editing is what most rows are opened for. */}
                              {allowed.some((action) => action.key === "edit") && (
                                <Button asChild variant="ghost" size="icon" className={cn(ROW_ACTION_BUTTON, "text-muted-foreground")}>
                                  <Link to={recordLink(row, "edit")} aria-label={`Edit ${rowLabelOf(row)}`} title="Edit">
                                    <Icon name="pencil" className="size-4" />
                                  </Link>
                                </Button>
                              )}
                              <RowActions label={rowLabelOf(row)} actions={allowed} onRun={(action) => runRowAction(action, row)} />
                            </span>
                          );
                        }
                      : undefined
                  }
                  rowHref={(row) => recordLink(row, "preview")}
                  rowLabel={rowLabelOf}
                  onOpen={openRecord}
                  pageIds={pageIds}
                  onToggleRow={(id) => setSelection((current) => toggleRow(current, id, pageIds))}
                  onTogglePage={() => setSelection((current) => togglePage(current, pageIds))}
                />
                <Pager
                  page={data.page.page}
                  pageSize={data.page.page_size}
                  total={data.page.total}
                  totalPages={data.page.total_pages}
                  onPage={(page) => changeList({ page })}
                  onPageSize={(pageSize) => changeList({ pageSize })}
                />
              </>
            );
          }}
        </QueryBoundary>
        )}
      </div>

      {sheet && (
        <RecordSheet
          schema={schema}
          state={sheet}
          onDeleted={(id) => focusAfterDelete(rowIds ?? [], { ids: [id] })}
          // A sheet no row here opened (a link on another screen, a pasted address) closes onto the record's own row, else the heading.
          focusAfterClose={() => (sheet.record ? rowFocusTarget(region.current, sheet.record) : null) ?? heading.current}
        />
      )}

      <BulkBar
        count={selectedCount}
        actions={bulkActions}
        busy={actions.busy}
        onRun={(action) => requestAction(action, bulkTarget(selection, matchQuery), selectedCount, tickedRowName())}
        onClear={() => setSelection(EMPTY_SELECTION)}
      />
      {actions.dialog}
    </div>
  );
}
