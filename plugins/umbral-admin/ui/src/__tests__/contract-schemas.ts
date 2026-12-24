/**
 * What the SPA expects of each Data API response, written as checkers over the SPA's OWN types (`lib/api-types.ts`).
 * `obj<T>` must name every key of `T`, so a field added to a type without a line here is a compile error, and a fixture
 * the server generated with a field the type does not name is a test failure: both directions are pinned.
 * (Under `__tests__`, so it is not an input to the embedded-dist staleness hash.)
 */
import type { Csrf } from "@/lib/api";
import type {
  ActionVariant,
  AuditChange,
  AuditEntry,
  AuditList,
  AuditRow,
  Avatar,
  BadgeSpec,
  BootstrapPayload,
  Branding,
  Capabilities,
  BarPayload,
  CardPayload,
  FeedPayload,
  FileDescriptor,
  FileInvalid,
  FileLink,
  LinePayload,
  RadialPayload,
  TableColumn,
  TablePayload,
  DatabaseInfo,
  DatabasesPayload,
  ChartPoint,
  Facet,
  FieldChoice,
  FieldKind,
  FieldRelation,
  HistoryEntry,
  HistoryPage,
  InlineSpec,
  KpiPayload,
  ListColumn,
  ListResponse,
  MigrationCounts,
  MigrationStatus,
  MigrationsPayload,
  ModelAction,
  ModelPerms,
  ModelSchema,
  ModelTarget,
  NavApp,
  NavModel,
  NavPayload,
  NavView,
  NavViewGroup,
  PasswordOutcome,
  Perms,
  PluginInfo,
  PluginsPayload,
  Prefs,
  RecordDoc,
  RecordRef,
  RecordWriteBare,
  RelationOptions,
  RelationResolved,
  SearchHit,
  SearchResponse,
  ViewSection,
  CustomView,
  DashboardSection,
  ReverseRelation,
  RunActionResponse,
  SchemaField,
  SchemaGraph,
  SchemaModel, SchemaViews,
  Series,
  SessionUser,
  WidgetCatalogEntry,
  WidgetData,
  WidgetFilterSpec,
  WidgetPayload,
  ColumnKind,
} from "@/lib/api-types";
import { any, arr, bool, dict, either, lit, members, nul, nullable, num, obj, str, tagged, type Check } from "@/__tests__/contract";

const recordId = either(str, num);
const page = obj<{ page: number; page_size: number; total: number; total_pages: number }>({ page: num, page_size: num, total: num, total_pages: num });
const target = members<ModelTarget>({ model: true, audit: true, none: true });

/**
 * `note` is present exactly when `tag` is `"none"`, and then it is a sentence: a table with no screen says where its content lives, and no other
 * table carries a note (a server that forgets one, or sends one beside "model", is a problem).
 */
const notedWhenNone =
  (tag: string, note: string): Check =>
  (value, path, out) => {
    const record = value as Record<string, unknown>;
    if (typeof record !== "object" || record === null) return;
    const none = record[tag] === "none";
    if (none && !(note in record)) out.push(`${path}.${note}: missing (${tag} is "none", so the SPA has nothing to say about where its content lives)`);
    if (!none && note in record) out.push(`${path}.${note}: present beside ${tag} ${JSON.stringify(record[tag] ?? null)}: only a "none" table has one`);
    if (note in record && !(typeof record[note] === "string" && /\S.*\.$/.test(record[note] as string))) out.push(`${path}.${note}: expected a sentence ending in a full stop, got ${JSON.stringify(record[note])}`);
  };
/** Both checks, in order. */
const allOf =
  (...checks: Check[]): Check =>
  (value, path, out) => {
    for (const check of checks) check(value, path, out);
  };

// ---- the error envelope (every non-2xx answer) ---------------------------------------------------------------

/** `{ error: { code, message, fields?, non_field?, login_url?, csrf? } }`. */
export const errorEnvelope: Check = obj<{ error: unknown }>({
  error: obj<{ code: string; message: string; fields?: Record<string, string[]>; non_field?: string[]; login_url?: string; csrf?: Csrf }>(
    { code: str, message: str, fields: dict(arr(str)), non_field: arr(str), login_url: str, csrf: obj<Csrf>({ token: str, header: str }) },
    ["fields", "non_field", "login_url", "csrf"],
  ),
});

// ---- session, nav --------------------------------------------------------------------------------------------

export const bootstrap: Check = obj<BootstrapPayload>({
  admin_base: str,
  api_base: str,
  user: obj<SessionUser>({
    id: recordId,
    username: str,
    email: str,
    is_staff: bool,
    is_superuser: bool,
    avatar: obj<Avatar>({ url: nullable(str), monogram: str }),
  }),
  perms: obj<Perms>({ enforced: bool, all: bool, codenames: arr(str) }),
  capabilities: obj<Capabilities>({ audit_log: bool, system: bool }),
  csrf: obj<Csrf>({ token: str, header: str }),
  prefs: obj<Prefs>({ theme: lit("light", "dark", "system"), density: lit("comfortable", "compact"), sidebar_collapsed: bool, hidden_columns: dict(arr(str)) }),
  branding: obj<Branding>({ site_title: str, site_description: str, brand_color: str, version_label: nullable(str) }),
});

const modelPerms = obj<ModelPerms>({ view: bool, add: bool, change: bool, delete: bool });

export const nav: Check = obj<NavPayload>({
  apps: arr(
    obj<NavApp>({
      plugin: str,
      label: str,
      models: arr(obj<NavModel>({ table: str, label: str, icon: nullable(str), perms: modelPerms, count: nullable(num) }, ["count"])),
    }),
  ),
  views: arr(obj<NavViewGroup>({ label: str, views: arr(obj<NavView>({ path: str, label: str, icon: nullable(str) })) })),
});

// ---- schema, list, record ------------------------------------------------------------------------------------

const FIELD_KINDS: Record<FieldKind, true> = {
  text: true,
  textarea: true,
  number: true,
  bool: true,
  date: true,
  time: true,
  "datetime-local": true,
  select: true,
  multiselect: true,
  fk: true,
  m2m: true,
  json: true,
  markdown: true,
  rte: true,
  code: true,
  file: true,
  image: true,
  password: true,
};
const fieldKind = members<FieldKind>(FIELD_KINDS);
const ACTION_VARIANTS: Record<ActionVariant, true> = { default: true, danger: true };

const schemaField = obj<SchemaField>(
  {
    name: str,
    label: str,
    type: str,
    kind: fieldKind,
    widget: nullable(str),
    nullable: bool,
    readonly: bool,
    readonly_on_create: bool,
    in_form: bool,
    required: bool,
    max_length: nullable(num),
    help: nullable(str),
    default: any,
    choices: arr(obj<FieldChoice>({ value: either(str, num, bool), label: str })),
    multi: bool,
    relation: nullable(obj<FieldRelation>({ kind: lit("fk", "m2m", "o2o"), table: str })),
    sortable: bool,
    searchable: bool,
    filterable: bool,
    primary_key: bool,
    unique: bool,
    write_only: bool,
    max_size: nullable(num),
    accept: nullable(arr(str)),
    takes_link: bool,
  },
  ["write_only", "max_size", "accept"],
);

const inline = obj<InlineSpec>(
  {
    model: str,
    fk_field: str,
    label: str,
    label_singular: str,
    kind: str,
    extra: num,
    can_delete: bool,
    readonly_fields: arr(str),
    perms: obj<{ add: boolean; change: boolean; delete: boolean }>({ add: bool, change: bool, delete: bool }),
    fields: arr(schemaField),
    rows: arr(dict(any)),
    truncated: bool,
  },
  ["rows", "truncated"],
);

export const modelSchema: Check = obj<ModelSchema>(
  {
    table: str,
    plugin: str,
    label: str,
    icon: nullable(str),
    label_singular: str,
    pk: str,
    soft_delete: bool,
    searchable: bool,
    perms: modelPerms,
    password_field: nullable(str),
    audited: bool,
    fields: arr(schemaField),
    list: obj<ModelSchema["list"]>({ display: arr(str), filters: arr(str), search_fields: arr(str), ordering: arr(str), per_page: num, inline_edit: arr(str), column_widths: dict(str) }),
    actions: arr(
      obj<ModelAction>({
        key: str,
        label: str,
        icon: nullable(str),
        variant: members<ActionVariant>(ACTION_VARIANTS),
        scope: lit("row", "bulk", "both"),
        confirm: nullable(str),
        requires_confirm: bool,
        permission: nullable(str),
        builtin: bool,
      }),
    ),
    inlines: arr(inline),
    badges: dict(dict(obj<BadgeSpec>({ label: str, tone: str, icon: str, classes: str }, ["label", "tone", "icon", "classes"]))),
  },
  ["label_singular", "inlines"],
);

export const listResponse: Check = obj<ListResponse>({
  columns: arr(
    obj<ListColumn>({ key: str, label: str, type: str, kind: fieldKind, sortable: bool, align: lit("left", "right", "center"), width: nullable(either(str, num)) }),
  ),
  rows: arr(dict(any)),
  facets: arr(
    obj<Facet>(
      {
        field: str,
        label: str,
        type: str,
        values: nullable(arr(str)),
        relation: obj<{ kind?: "fk" | "m2m"; table: string }>({ kind: lit("fk", "m2m"), table: str }, ["kind"]),
        truncated: bool,
      },
      ["values", "relation", "truncated"],
    ),
  ),
  page,
  row_actions: dict(arr(str)),
  searchable: bool,
  trash: bool,
  soft_delete: bool,
});

const recordRef: Check = obj<RecordRef>({ id: recordId, table: str, label: nullable(str), target }, ["target"]);

const descriptorShape = { key: str, filename: str, size: nullable(num), mime: str, preview_kind: str, url: str, thumbnail_url: nullable(str), language: nullable(str), width: nullable(num), height: nullable(num) };

/**
 * A file or image as a READ sends it, in a record's values: the size is null for a file with no `media_file` row (stored before the storage
 * plugin was installed), and a read does not carry the pixel size.
 */
export const fileDescriptor: Check = obj<FileDescriptor>(descriptorShape);

/** A file or image as an UPLOAD answers it (`uploaded`, the editor's upload endpoint): it was just stored, so its size is always known. */
export const uploadedFile: Check = obj<FileDescriptor>({ ...descriptorShape, size: num });

const passwordOutcome = obj<PasswordOutcome>({ changed: bool, sessions_revoked: nullable(num), tokens_revoked: nullable(num) }, ["sessions_revoked", "tokens_revoked"]);

export const recordDoc: Check = obj<RecordDoc>(
  {
    table: str,
    pk: str,
    soft_delete: bool,
    record: dict(any),
    label: str,
    link: recordRef,
    m2m: dict(arr(recordRef)),
    reverse: arr(obj<ReverseRelation>({ table: str, field: str, label: str, count: nullable(num) })),
    perms: modelPerms,
    row_actions: arr(str),
    inlines: arr(inline),
    password: passwordOutcome,
    uploaded: dict(uploadedFile),
  },
  ["inlines", "password", "uploaded"],
);

/**
 * A record document whose named columns are files or images: `record` is `dict(any)` (its columns are the model's own), so the
 * descriptors a read sends are held to `fileDescriptor` here, by name, or a wrong shape in them would pass unseen.
 */
export const recordDocWithFiles =
  (...columns: string[]): Check =>
  (value, path, out) => {
    recordDoc(value, path, out);
    const record = (value as { record?: Record<string, unknown> } | null)?.record;
    for (const column of columns) fileDescriptor(record?.[column], `${path}.record.${column}`, out);
  };

export const fileLink: Check = obj<FileLink>({ kind: lit("link"), url: str, host: str });
export const fileInvalid: Check = obj<FileInvalid>({ kind: lit("invalid"), value: str });

/**
 * What a file or image column reads as (`#1719`): null, a stored file (no `kind`, it has a `key`), a link (`kind: "link"`), or a value that is
 * neither (`kind: "invalid"`). A `kind` nobody listed is a problem, as is a descriptor carrying one.
 */
export const fileValue: Check = (value, path, out) => {
  if (value === null) return;
  const kind = typeof value === "object" && !Array.isArray(value) ? (value as { kind?: unknown }).kind : undefined;
  if (kind === "link") return fileLink(value, path, out);
  if (kind === "invalid") return fileInvalid(value, path, out);
  if (kind === undefined && typeof value === "object" && !Array.isArray(value)) return fileDescriptor(value, path, out);
  out.push(`${path}: expected null, a stored file, a link or an invalid value, got ${JSON.stringify(value)?.slice(0, 80)}`);
};

/** `recordDocWithFiles`, for columns that may also hold a link or a value that is neither (`fileValue`). */
export const recordDocWithFileValues =
  (...columns: string[]): Check =>
  (value, path, out) => {
    recordDoc(value, path, out);
    const record = (value as { record?: Record<string, unknown> } | null)?.record;
    for (const column of columns) fileValue(record?.[column], `${path}.record.${column}`, out);
  };

/** A record whose inline rows carry a file column: every row's value is held to `fileValue`, by the child's table and the column's name. */
export const recordDocWithInlineFiles =
  (model: string, column: string): Check =>
  (value, path, out) => {
    recordDoc(value, path, out);
    const spec = (value as { inlines?: Array<{ model?: string; rows?: Array<Record<string, unknown>> }> } | null)?.inlines?.find((inline) => inline.model === model);
    if (!spec) return void out.push(`${path}: no inline for ${model}`);
    (spec.rows ?? []).forEach((row, index) => fileValue(row[column], `${path}.inlines.${model}.rows[${index}].${column}`, out));
  };

export const prefs: Check = obj<Prefs>({ theme: lit("light", "dark", "system"), density: lit("comfortable", "compact"), sidebar_collapsed: bool, hidden_columns: dict(arr(str)) });

export const recordWriteBare: Check = obj<RecordWriteBare>({ table: str, pk: str, id: recordId, perms: modelPerms, password: passwordOutcome }, ["password"]);

export const history: Check = obj<HistoryPage>({
  table: str,
  id: str,
  entries: arr(obj<HistoryEntry>({ id: recordId, action: str, summary: str, at: str, actor: nullable(recordRef) })),
  page,
});

export const relationOptions: Check = obj<RelationOptions>({
  items: arr(obj<{ value: string | number; label: string }>({ value: recordId, label: str })),
  page: num,
  page_size: num,
  has_more: bool,
});

export const relationResolved: Check = obj<RelationResolved>({ items: arr(obj<{ value: string | number; label: string }>({ value: recordId, label: str })) });

export const searchResponse: Check = obj<SearchResponse>({
  results: arr(obj<SearchHit>({ table: str, id: str, label: str, model_label: str })),
  truncated: bool,
});

export const runActionResponse: Check = obj<RunActionResponse>({
  matched: num,
  result: tagged("kind", {
    toast: obj<{ kind: "toast"; level: "success" | "info" | "warning" | "error"; message: string }>({ kind: lit("toast"), level: lit("success", "info", "warning", "error"), message: str }),
    refresh: obj<{ kind: "refresh" }>({ kind: lit("refresh") }),
    open_record: obj<{ kind: "open_record"; table: string; id: string }>({ kind: lit("open_record"), table: str, id: str }),
    redirect: obj<{ kind: "redirect"; url: string }>({ kind: lit("redirect"), url: str }),
  }),
});

// ---- the dashboard -------------------------------------------------------------------------------------------

const span = obj<{ cols: number; rows: number }>({ cols: num, rows: num });
const option = obj<{ value: string; label: string }>({ value: str, label: str });

/** The keys every filter has; `active*` are in force only on a data answer. */
const filterBase = { key: str, label: str, default: nullable(str), active: nullable(str), active_start: nullable(str), active_end: nullable(str) };
const filterSpec: Check = tagged("kind", {
  period: obj<Extract<WidgetFilterSpec, { kind: "period" }>>({ ...filterBase, kind: lit("period"), presets: arr(option) }, ["active", "active_start", "active_end"]),
  choice: obj<Extract<WidgetFilterSpec, { kind: "choice" }>>({ ...filterBase, kind: lit("choice"), options: arr(option) }, ["active", "active_start", "active_end"]),
  date_range: obj<Extract<WidgetFilterSpec, { kind: "date_range" }>>({ ...filterBase, kind: lit("date_range") }, ["active", "active_start", "active_end"]),
  datetime_range: obj<Extract<WidgetFilterSpec, { kind: "datetime_range" }>>({ ...filterBase, kind: lit("datetime_range") }, ["active", "active_start", "active_end"]),
});

const point = obj<ChartPoint>({ x: str, y: num });
const series = obj<Series>({ name: str, points: arr(point) });
const slice = obj<{ label: string; value: number; color?: string | null }>({ label: str, value: num, color: nullable(str) }, ["color"]);

const WIDGET_KINDS: Record<WidgetPayload["kind"], true> = {
  card: true,
  kpi: true,
  line: true,
  bar: true,
  donut: true,
  radial: true,
  heatmap: true,
  progress: true,
  table: true,
  feed: true,
};
const widgetKind = members<WidgetPayload["kind"]>(WIDGET_KINDS);
const columnKind = members<ColumnKind>({ text: true, number: true, status: true, date: true, money: true });

export const widgetPayload: Check = tagged("kind", {
  card: obj<CardPayload>(
    {
      kind: lit("card"),
      value: str,
      unit: nullable(str),
      icon: nullable(str),
      subtitle: nullable(str),
      delta_percent: nullable(num),
      delta_label: nullable(str),
      sparkline: nullable(arr(num)),
      href: nullable(str),
      state: nullable(lit("unreadable", "uncountable")),
    },
    ["unit", "icon", "subtitle", "delta_percent", "delta_label", "sparkline", "href", "state"],
  ),
  kpi: obj<KpiPayload>({ kind: lit("kpi"), value: str, unit: nullable(str), delta: nullable(num), sparkline: nullable(arr(num)) }, ["unit", "delta", "sparkline"]),
  line: obj<LinePayload>({ kind: lit("line"), series: arr(series), x_type: str, area: bool }, ["area"]),
  bar: obj<BarPayload>({ kind: lit("bar"), series: arr(series), x_type: str, horizontal: bool, view_all_url: nullable(str), view_all_label: nullable(str) }, ["horizontal", "view_all_url", "view_all_label"]),
  donut: obj<{ kind: "donut"; slices: Array<{ label: string; value: number; color?: string | null }> }>({ kind: lit("donut"), slices: arr(slice) }),
  radial: obj<RadialPayload>(
    {
      kind: lit("radial"),
      tracks: arr(slice),
      status: nullable(obj<{ tone: "ok" | "warning" | "error"; text: string }>({ tone: lit("ok", "warning", "error"), text: str })),
      view_all_url: nullable(str),
      view_all_label: nullable(str),
    },
    ["status", "view_all_url", "view_all_label"],
  ),
  heatmap: obj<{ kind: "heatmap"; rows: Array<{ name: string; cells: Array<{ x: string; y: number }> }> }>({
    kind: lit("heatmap"),
    rows: arr(obj<{ name: string; cells: Array<{ x: string; y: number }> }>({ name: str, cells: arr(obj<{ x: string; y: number }>({ x: str, y: num })) })),
  }),
  progress: obj<{ kind: "progress"; items: Array<{ label: string; display: string; percent: number; color?: string | null }> }>({
    kind: lit("progress"),
    items: arr(obj<{ label: string; display: string; percent: number; color?: string | null }>({ label: str, display: str, percent: num, color: nullable(str) }, ["color"])),
  }),
  table: obj<TablePayload>(
    { kind: lit("table"), columns: arr(obj<TableColumn>({ key: str, label: str, kind: columnKind })), rows: arr(dict(any)), view_all_url: nullable(str), view_all_label: nullable(str) },
    ["view_all_url", "view_all_label"],
  ),
  feed: obj<FeedPayload>(
    {
      kind: lit("feed"),
      items: arr(obj<{ actor: string; verb: string; object: string; object_link?: string | null; at: string }>({ actor: str, verb: str, object: str, object_link: nullable(str), at: str }, ["object_link"])),
      view_all_url: nullable(str),
      view_all_label: nullable(str),
    },
    ["view_all_url", "view_all_label"],
  ),
});

const dashboardSection = obj<DashboardSection>({ index: num, title: str, subtitle: nullable(str) });
const catalogEntryShape = { key: str, title: str, kind: widgetKind, default_span: span, span, filters: arr(filterSpec), section: nullable(dashboardSection) };
const catalogEntry = obj<WidgetCatalogEntry>(catalogEntryShape);
export const dashboardCatalog: Check = arr(catalogEntry);
// TODO(gaps8 #97): a view's tiles still come without the `section` key in the committed views fixtures (the server's `for_widget`
// puts `section: null` there once Atlas regenerates them on top of Codex's batch). Make it required again then: delete the `["section"]`.
const viewEntry = obj<WidgetCatalogEntry>(catalogEntryShape, ["section"]);
/** A custom view: its tiles are catalog entries, in sections. */
export const customView: Check = obj<CustomView>({
  path: str,
  title: str,
  subtitle: nullable(str),
  icon: nullable(str),
  group: str,
  sections: arr(obj<ViewSection>({ index: num, title: str, subtitle: nullable(str), widgets: arr(viewEntry) })),
});
export const widgetData: Check = obj<WidgetData>({ key: str, kind: widgetKind, title: str, payload: widgetPayload, exportable: bool, filters: arr(filterSpec) });
export const layoutSaved: Check = obj<{ ok: boolean }>({ ok: bool });

export { nul };

// ---- the audit log -------------------------------------------------------------------------------------------

const modelRefOf = allOf(
  obj<{ table: string; label: string; target?: ModelTarget; target_note?: string }>({ table: str, label: str, target, target_note: str }, ["target", "target_note"]),
  notedWhenNone("target", "target_note"),
);
const auditRecord = obj<AuditRow["record"]>({ table: str, id: recordId, label: nullable(str), exists: nullable(bool), target }, ["target"]);

const auditRowShape = {
  id: recordId,
  at: str,
  action: str,
  actor: nullable(recordRef),
  model: modelRefOf,
  record: auditRecord,
  source: nullable(str),
  source_label: nullable(str),
  scope: nullable(str),
  erased: bool,
  after_unavailable: bool,
  fields: arr(str),
  field_labels: arr(str),
};

/** A change is `{field, label, before, after}`, `{field, label, before}` (the new value was not recorded) or `{field, label, redacted: true}`. */
const auditChange: Check = either(
  obj<Extract<AuditChange, { after: unknown }>>({ field: str, label: str, before: any, after: any }),
  obj<{ field: string; label: string; before: unknown }>({ field: str, label: str, before: any }),
  obj<{ field: string; label: string; redacted: true }>({ field: str, label: str, redacted: lit(true) }),
);

export const auditList: Check = obj<AuditList>({ enabled: bool, rows: arr(obj<AuditRow>(auditRowShape)), page });
export const auditEntry: Check = obj<AuditEntry>({ ...auditRowShape, changes: arr(auditChange) });

// ---- System screens (superuser) ------------------------------------------------------------------------------

const MIGRATION_STATUS: Record<MigrationStatus, true> = { applied: true, pending: true, out_of_order: true, applied_but_missing: true };
const migrationStatus = members<MigrationStatus>(MIGRATION_STATUS);
const migrationCounts = obj<MigrationCounts>({ applied: num, pending: num, out_of_order: num, applied_but_missing: num });
const migrationEntries = arr(obj<{ name: string; status: MigrationStatus }>({ name: str, status: migrationStatus }));

export const systemPlugins: Check = obj<PluginsPayload>({
  plugins: arr(
    obj<PluginInfo>({
      name: str,
      title: str,
      order: num,
      depends_on: arr(str),
      models: arr(
        allOf(
          obj<{ table: string; label: string; target?: ModelTarget; target_note?: string }>({ table: str, label: str, target, target_note: str }, ["target", "target_note"]),
          notedWhenNone("target", "target_note"),
        ),
      ),
      commands: arr(obj<{ name: string; about: string }>({ name: str, about: str })),
      migrations: nullable(obj<{ counts: MigrationCounts; entries: Array<{ name: string; status: MigrationStatus }> }>({ counts: migrationCounts, entries: migrationEntries })),
    }),
  ),
  views: arr(obj<{ path: string; label: string; group: string }>({ path: str, label: str, group: str })),
  migrations_available: bool,
});

export const systemMigrations: Check = obj<MigrationsPayload>({
  pending: num,
  has_critical_drift: bool,
  plugins: arr(obj<{ plugin: string; counts: MigrationCounts; entries: Array<{ name: string; status: MigrationStatus }> }>({ plugin: str, counts: migrationCounts, entries: migrationEntries })),
  orphaned: arr(obj<{ plugin: string; name: string; status: MigrationStatus }>({ plugin: str, name: str, status: migrationStatus })),
});

export const systemDatabases: Check = obj<DatabasesPayload>({
  databases: arr(
    obj<DatabaseInfo>({
      alias: str,
      default: bool,
      backend: str,
      reachable: bool,
      version: nullable(str),
      pool: nullable(obj<{ size: number; idle: number; max: number }>({ size: num, idle: num, max: num })),
      extensions: nullable(arr(obj<{ name: string; version: string }>({ name: str, version: str }))),
      models: num,
    }),
  ),
});

export const schemaGraph: Check = obj<SchemaGraph>({
  nodes: arr(
    allOf(
      obj<SchemaGraph["nodes"][number]>({ table: str, label: str, plugin: str, database: str, view: bool, primary_key: str, target, target_note: str }, ["target", "target_note"]),
      notedWhenNone("target", "target_note"),
    ),
  ),
  edges: arr(
    allOf(
      obj<SchemaGraph["edges"][number]>(
        {
          from: str,
          from_target: target,
          from_target_note: str,
          field: str,
          to: str,
          to_target: target,
          to_target_note: str,
          kind: lit("fk", "o2o", "m2m"),
          nullable: nullable(bool),
          on_delete: nullable(lit("no_action", "cascade", "restrict", "set_null")),
        },
        ["from_target", "from_target_note", "to_target", "to_target_note"],
      ),
      notedWhenNone("from_target", "from_target_note"),
      notedWhenNone("to_target", "to_target_note"),
    ),
  ),
});

const perBackend = obj<Record<"postgres" | "sqlite", string | null>>({ postgres: nullable(str), sqlite: nullable(str) });
const schemaTarget = nullable(obj<{ table: string; label: string }>({ table: str, label: str }));

export const schemaModel: Check = obj<SchemaModel>({
  model: obj<SchemaModel["model"]>({ name: str, label: str, table: str, plugin: str, database: str, audited: bool, soft_delete: bool, view: bool, hidden_columns: num }),
  backends: arr(lit("postgres", "sqlite")),
  active_backend: lit("postgres", "sqlite"),
  open: obj<SchemaModel["open"]>({ rust: arr(str), sql: nullable(perBackend), ts: str }),
  close: obj<SchemaModel["close"]>({ rust: str, sql: nullable(perBackend), ts: str }),
  fields: arr(
    obj<SchemaModel["fields"][number]>({
      name: str,
      rust: obj<SchemaModel["fields"][number]["rust"]>({ attrs: arr(str), type: str, target: schemaTarget }),
      sql: nullable(perBackend),
      sql_note: nullable(str),
      ts: str,
      sql_type: nullable(perBackend),
      nullable: bool,
      key: nullable(lit("primary", "unique", "foreign")),
      default: nullable(str),
      notes: arr(str),
    }),
  ),
  constraints: arr(
    obj<SchemaModel["constraints"][number]>({ column: str, kind: lit("primary", "unique", "foreign", "check"), target: schemaTarget, detail: str }),
  ),
});

export const schemaViews: Check = obj<SchemaViews>({
  views: arr(
    allOf(
    obj<SchemaViews["views"][number]>({
      table: str,
      target,
      target_note: str,
      label: str,
      plugin: str,
      database: str,
      materialized: bool,
      definition: str,
      fields: arr(obj<{ name: string; type: string; nullable: boolean }>({ name: str, type: str, nullable: bool })),
    }, ["target", "target_note"]),
    notedWhenNone("target", "target_note"),
    ),
  ),
});

/** `GET /models/{table}/typescript`: the model as a TypeScript type, for a developer. No screen reads it yet; this pins the shape for when one does. */
export const modelTypescript: Check = obj<{ name: string; table: string; typescript: string }>({ name: str, table: str, typescript: str });
