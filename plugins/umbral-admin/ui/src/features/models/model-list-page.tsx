import { useCallback, useMemo, useState } from "react";
import { useParams, useSearchParams } from "react-router";
import { QueryBoundary } from "@/components/query-boundary";
import { EmptyState } from "@/components/states";
import { Button } from "@/components/ui/button";
import { Tabs, TabsList, TabsTrigger } from "@/components/ui/tabs";
import { useNav } from "@/app/nav";
import type { ModelSchema } from "@/lib/api-types";
import { formatNumber } from "@/lib/format";
import { paths, parseSheetState, withSheet } from "@/lib/links";
import { useModelList, useModelSchema } from "@/features/models/api";
import { Cell } from "@/features/models/cells";
import { DataTable, type Row } from "@/features/models/data-table";
import { ListToolbar } from "@/features/models/list-toolbar";
import { parseListParams, withListChange, type ListParams } from "@/features/models/list-params";
import { Pager } from "@/features/models/pager";
import { EMPTY_SELECTION, selectAllMatching, togglePage, toggleRow, type Selection } from "@/features/models/selection";
import { SelectionBanner } from "@/features/models/selection-banner";
import { readTablePrefs, writeTablePrefs, type TablePrefs } from "@/features/models/table-prefs";

export function ModelListPage() {
  const { table = "" } = useParams();
  const schema = useModelSchema(table);
  // Keyed by table, so moving between models starts with fresh selection and column choices.
  return <QueryBoundary query={schema}>{(data) => <ModelList key={table} table={table} schema={data} />}</QueryBoundary>;
}

function ModelList({ table, schema }: { table: string; schema: ModelSchema }) {
  const nav = useNav();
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

  const [prefs, setPrefs] = useState<TablePrefs>(() => readTablePrefs(window.localStorage, table));
  const updatePrefs = (next: TablePrefs) => {
    setPrefs(next);
    writeTablePrefs(window.localStorage, table, next);
  };

  const fields = useMemo(() => new Map(schema.fields.map((field) => [field.name, field])), [schema]);
  const pluginLabel = nav.data?.apps.find((app) => app.plugin === schema.plugin)?.label ?? schema.plugin;
  const noun = schema.label.toLowerCase();
  const filtering = params.search !== "" || Object.keys(params.filters).length > 0;
  const total = list.data?.page.total;

  const onSort = (key: string) => {
    if (params.sort !== key) changeList({ sort: key, order: "asc" });
    else if (params.order === "asc") changeList({ sort: key, order: "desc" });
    else changeList({ sort: null, order: "asc" });
  };
  const clearSearchAndFilters = () => changeList({ search: "", filters: {} });
  const openRecord = (row: Row, mode: "preview" | "edit") =>
    setSearch((current) => withSheet(current, { mode, record: String(row[schema.pk]) }));

  const emptyBody = params.trash ? (
    <EmptyState icon="trash-2" title="Trash is empty" description="Deleted records show up here." />
  ) : filtering ? (
    <EmptyState
      icon="search"
      title={`No ${noun} match`}
      description="Try a different search, or clear the filters."
      action={
        <Button variant="outline" size="sm" onClick={clearSearchAndFilters}>
          Clear search and filters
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
    <EmptyState icon="inbox" title={`No ${noun} yet`} />
  );

  return (
    <div className="space-y-6">
      <header className="space-y-1">
        <h1 className="flex items-baseline gap-2 text-2xl font-semibold tracking-tight">
          {schema.label}
          {total !== undefined && <span className="text-base font-normal tabular-nums text-muted-foreground">{formatNumber(total)}</span>}
        </h1>
        <p className="text-sm text-muted-foreground">
          Model <code className="font-mono">{table}</code> in the <span className="font-medium text-foreground">{pluginLabel}</span> plugin
        </p>
      </header>

      {schema.soft_delete && (
        <Tabs value={params.trash ? "trash" : "all"} onValueChange={(value) => changeList({ trash: value === "trash" })}>
          <TabsList>
            <TabsTrigger value="all">All</TabsTrigger>
            <TabsTrigger value="trash">Trash</TabsTrigger>
          </TabsList>
        </Tabs>
      )}

      <div className="rounded-lg border border-border bg-card">
        <ListToolbar
          params={params}
          facets={list.data?.facets ?? []}
          columns={list.data?.columns ?? []}
          hidden={prefs.hidden}
          density={prefs.density}
          onSearch={(value) => changeList({ search: value }, { replace: true })}
          onFilters={(filters) => changeList({ filters })}
          onClear={clearSearchAndFilters}
          onHiddenChange={(hidden) => updatePrefs({ ...prefs, hidden })}
          onDensityChange={(density) => updatePrefs({ ...prefs, density })}
        />

        <QueryBoundary query={list} isEmpty={(data) => data.rows.length === 0} empty={emptyBody}>
          {(data) => {
            const pageIds = data.rows.map((row) => String(row[schema.pk]));
            const shown = data.columns.filter((column) => !prefs.hidden.includes(column.key));
            // Stale column choices (a column that was renamed or removed) must not leave an empty table.
            const columns = shown.length > 0 ? shown : data.columns;
            const first = columns[0];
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
                  sort={{ key: params.sort, order: params.order }}
                  onSort={onSort}
                  density={prefs.density}
                  stale={list.isPlaceholderData}
                  activeId={sheet?.record}
                  caption={schema.label}
                  renderCell={(row, column) => (
                    <Cell value={row[column.key]} column={column} field={fields.get(column.key)} badges={schema.badges[column.key]} />
                  )}
                  rowHref={(row) => paths.record(table, String(row[schema.pk]))}
                  rowLabel={(row) => {
                    const value = first ? row[first.key] : undefined;
                    return typeof value === "string" || typeof value === "number" ? String(value) : `#${String(row[schema.pk])}`;
                  }}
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
      </div>
    </div>
  );
}
