/**
 * Response shapes of the admin JSON API, as pinned by the backend (Codex, #1692; room message 16265).
 * Field names are the server's own snake_case: these types describe the wire, so a rename on either side
 * is a compile error here rather than a silent `undefined` in a screen.
 */
import type { Csrf } from "@/lib/api";

export interface Avatar {
  /** Null unless `AdminBranding::user_avatar_field` is set; fall back to `monogram`. */
  url: string | null;
  monogram: string;
}

export interface SessionUser {
  /** Numeric or string/uuid: the primary key type of the user model. */
  id: number | string;
  username: string;
  email: string;
  is_staff: boolean;
  is_superuser: boolean;
  avatar: Avatar;
}

export interface Perms {
  /** False when no PermissionsPlugin is installed (staff-only gating). */
  enforced: boolean;
  /** True for a superuser, or when permissions are not enforced. */
  all: boolean;
  /** Sorted codenames the user holds when `all` is false, e.g. `blog.view_post`. */
  codenames: string[];
}

export interface Prefs {
  theme: "light" | "dark" | "system";
  density: "comfortable" | "compact";
  sidebar_collapsed: boolean;
  /** Columns this person hid in each list, by table. */
  hidden_columns: Record<string, string[]>;
}

/** How tall a list's rows are. One choice for the person, not one per list. */
export type Density = Prefs["density"];

/**
 * What `PATCH /prefs` takes: any subset of the preferences. A table named in `hidden_columns` has its list REPLACED (`[]` shows every
 * column again); tables not named are left alone.
 */
export type PrefsChange = Partial<Omit<Prefs, "hidden_columns">> & { hidden_columns?: Record<string, string[]> };

export interface Branding {
  site_title: string;
  site_description: string;
  brand_color: string;
  version_label: string | null;
}

/** `GET /bootstrap`, and the body of a successful `POST /login`. */
/**
 * What the viewer may open, as the server decides it (gaps8 #68/#79; one definition on the server so the sidebar and
 * the API cannot disagree). A control for something the viewer cannot open is not drawn, never drawn disabled.
 */
export interface Capabilities {
  /** May read the audit log: holds `view` on the audit trail (a superuser holds everything). */
  audit_log: boolean;
  /** May open the other System screens (Plugins, Databases, Schema, Database views): a superuser. */
  system: boolean;
}

export interface BootstrapPayload {
  admin_base: string;
  api_base: string;
  user: SessionUser;
  perms: Perms;
  capabilities: Capabilities;
  csrf: Csrf;
  prefs: Prefs;
  branding: Branding;
}

export interface ModelPerms {
  view: boolean;
  add: boolean;
  change: boolean;
  delete: boolean;
}

export interface NavModel {
  table: string;
  label: string;
  /** A Lucide icon name, if the model declared one. */
  icon: string | null;
  perms: ModelPerms;
  /** Present only with `?counts=1`; null when that table's COUNT failed server-side. */
  count?: number | null;
}

export interface NavApp {
  plugin: string;
  label: string;
  models: NavModel[];
}

export interface NavView {
  /** The view's identity: no slashes at the ends, e.g. `reports/sales`. */
  path: string;
  label: string;
  icon: string | null;
}

export interface NavViewGroup {
  label: string;
  views: NavView[];
}

/** `GET /nav`. Entries the user cannot see are absent, never disabled. */
export interface NavPayload {
  apps: NavApp[];
  views: NavViewGroup[];
}

// ---------------------------------------------------------------------------------------------------------
// Models: schema and list. Pinned by the backend (room message 16295); final once Alpha observes its green run.
// ---------------------------------------------------------------------------------------------------------

export type RecordId = string | number;

/** A record the server names, so the UI can link it. `label` is null when the viewer may not view that model. */
export interface RecordRef {
  id: RecordId;
  table: string;
  label: string | null;
  /** Which screen a link to this record's table opens. Only the audit endpoints say; absent means `model`. */
  target?: ModelTarget;
}

/** The editor a field renders with. A value outside this list is rendered as plain text and reported. */
export type FieldKind =
  | "text"
  | "textarea"
  | "number"
  | "bool"
  | "date"
  | "time"
  | "datetime-local"
  | "select"
  | "multiselect"
  | "fk"
  | "m2m"
  | "json"
  | "markdown"
  | "rte"
  | "code"
  | "file"
  | "image"
  /** A write-only secret: never in a record document, only ever sent (gaps8 #78). */
  | "password";

export interface FieldChoice {
  value: string | number | boolean;
  label: string;
}

export interface FieldRelation {
  kind: "fk" | "m2m" | "o2o";
  table: string;
}

export interface SchemaField {
  name: string;
  label: string;
  /** The storage type: text | integer | bigint | boolean | datetime | fk | json | ... */
  type: string;
  kind: FieldKind;
  /** A named custom editor (`#[umbral(widget = "...")]`), or null. */
  widget: string | null;
  nullable: boolean;
  /** Read-only on a record that exists. A `noedit` column is: it is given a value once, when the record is made. */
  readonly: boolean;
  /**
   * Read-only on the form that creates a record (the key, a column the server fills in). A `noedit` column is NOT: it is an ordinary
   * input on the create form, which is the only time it can be given a value. Absent from an older server: same as `readonly`.
   */
  readonly_on_create?: boolean;
  in_form: boolean;
  required: boolean;
  max_length: number | null;
  help: string | null;
  default: unknown;
  choices: FieldChoice[];
  /** The field holds several of its choices at once (a multi-choice column; a many-to-many field is always `true`). */
  multi: boolean;
  relation: FieldRelation | null;
  sortable: boolean;
  searchable: boolean;
  filterable: boolean;
  primary_key: boolean;
  unique: boolean;
  /**
   * The field can be written but never read: no value comes back in any record, so a form shows a closed
   * "Change password" control instead of one filled with the current value. Absent on every other field.
   */
  write_only?: boolean;
  /**
   * For a `file` or `image` field: the most bytes a file may have, and the MIME types it may be (empty: any type). The form checks a
   * file against both as soon as it is chosen; the server checks again. Absent on every other field.
   */
  max_size?: number | null;
  accept?: string[] | null;
  /** Whether a file or image field also takes a link (`#[umbral(nolink)]` turns it off). False for every other kind. */
  takes_link: boolean;
}

/** How an action is drawn, as the server names it: `danger` is one that destroys or cannot be undone. */
export type ActionVariant = "default" | "danger";

export interface ModelAction {
  key: string;
  label: string;
  /** A Lucide icon name. */
  icon: string | null;
  variant: ActionVariant;
  scope: "row" | "bulk" | "both";
  /** The developer's own wording for the question, when there is one. It changes the words, never whether to ask. */
  confirm: string | null;
  /**
   * Whether to ask before running, decided by the server: true for a `danger` action and for any with a `confirm`
   * text. The UI also asks on either of those itself, so a missing or wrong flag can only ever add a question.
   */
  requires_confirm: boolean;
  permission: string | null;
  /** Framework-provided (view, edit, delete), as opposed to the app's own. */
  builtin: boolean;
}

export interface ModelSchema {
  table: string;
  plugin: string;
  label: string;
  icon: string | null;
  /** The model's name in the singular ("Membership"), when it has one; best effort, so fall back to the plural. */
  label_singular?: string;
  pk: string;
  soft_delete: boolean;
  /** Whether a search can find anything: a model with nothing searchable refuses a `search`, so the box is left out. */
  searchable: boolean;
  perms: ModelPerms;
  password_field: string | null;
  /** Whether the model writes to the audit log (`#[umbral(audited)]`): "Open in audit log" is offered only when it does, since the page reads that store alone. */
  audited: boolean;
  fields: SchemaField[];
  list: {
    display: string[];
    filters: string[];
    search_fields: string[];
    ordering: string[];
    per_page: number;
    /** Columns the model declared editable in place in the list (`inline_edit_fields`). The SPA has no in-list editing yet (gaps8 #59). */
    inline_edit: string[];
    /** Configured width per column key (a CSS length). The list's own `columns[].width` carries the same, per column. */
    column_widths: Record<string, string>;
  };
  actions: ModelAction[];
  /** The inline children, without rows: what the create form offers. */
  inlines?: InlineSpec[];
  /** Choice and boolean badge styling per field: how a value should be drawn. */
  badges: Record<string, Record<string, BadgeSpec>>;
}

export interface ListColumn {
  key: string;
  label: string;
  type: string;
  kind: FieldKind;
  sortable: boolean;
  align: "left" | "right" | "center";
  width: string | number | null;
}

export interface Facet {
  field: string;
  label: string;
  type: string;
  /**
   * For a plain column: the distinct values present, as the stored text (a choice's label is the schema's, not
   * here). `null` means the server could not read them: unknown, not "none". Absent for a relation.
   */
  values?: string[] | null;
  /** For relations: the model to search for options. */
  relation?: { kind?: "fk" | "m2m"; table: string };
  /** More values exist than are listed here. */
  truncated?: boolean;
}

export interface ListResponse {
  columns: ListColumn[];
  /** Typed JSON, one object per row, always including the primary key. */
  rows: Array<Record<string, unknown>>;
  facets: Facet[];
  page: { page: number; page_size: number; total: number; total_pages: number };
  /** The action keys each row offers this viewer, by primary key. Bulk-only actions are not listed. */
  row_actions: Record<string, string[]>;
  /** Whether a search can find anything in this model (the schema says the same; the list repeats it). */
  searchable: boolean;
  trash: boolean;
  soft_delete: boolean;
}

/**
 * A stored file or image, as the server describes it when a record is read. `size` is null for a file with no `media_file` row
 * (stored before the storage plugin was installed); `width` and `height` are null on every read (the server does not keep them): a
 * freshly chosen image gets them from the browser instead.
 */
export interface FileDescriptor {
  /** The storage key the file is kept under. */
  key: string;
  filename: string;
  /** Null for a file with no `media_file` row (stored before the storage plugin was installed): the server does not know its size. */
  size: number | null;
  mime: string;
  preview_kind: "image" | "pdf" | "video" | "audio" | "code" | "text" | "download";
  url: string;
  thumbnail_url: string | null;
  language: string | null;
  /** An image's pixel size: null in a record read, present in the answer to an upload (`uploaded`, and the editor's upload endpoint). */
  width: number | null;
  height: number | null;
}

/**
 * A link in a file or image column (`#1719`): the record holds the link itself, as typed, and the server never fetches it, so there is no
 * size, type, thumbnail or key. `host` arrives lower-cased and in its ASCII form (a look-alike domain shows as what it is); `url` is for an
 * `href` and is NEVER a picture's `src`, in any state.
 */
export interface FileLink {
  kind: "link";
  url: string;
  host: string;
}

/**
 * What a file or image column holds that is neither a file key nor an https link: a value written while the column was plain text
 * ("/static/old.png", "http://…"). Reading it never fails. It is text and only text: never an anchor, never a `src`, whatever it looks like.
 */
export interface FileInvalid {
  kind: "invalid";
  value: string;
}

/** What a file or image column reads as, besides `null`: a stored file, a link, or a value that is neither. */
export type FileValue = FileDescriptor | FileLink | FileInvalid;

/** How a choice or boolean value is drawn (`gaps8 #27`: declarative semantic colour and icon). */
export interface BadgeSpec {
  label?: string;
  /** success | warning | destructive | info; anything else draws neutral. */
  tone?: string;
  /** A Lucide icon name. */
  icon?: string;
  /** Tailwind classes written for the template admin. The SPA never applies them: it draws `tone` and `icon` itself. */
  classes?: string;
}

/**
 * What running an action tells the UI to do next. A download is not here: an action that downloads answers
 * with the file itself, not with JSON (see `ApiClient.postForResult`).
 */
export type ActionResult =
  | { kind: "toast"; level: "success" | "info" | "warning" | "error"; message: string }
  | { kind: "refresh" }
  /** `id` is a string whatever the primary key type, so String and UUID keys work. */
  | { kind: "open_record"; table: string; id: string }
  /** A same-origin relative path (`/...`); anything else is refused by the SPA. */
  | { kind: "redirect"; url: string };

export interface RunActionResponse {
  result: ActionResult;
  /** How many rows the action ran against (after `all_matching` is resolved). A handler returns no count of its own. */
  matched: number;
}

// ---------------------------------------------------------------------------------------------------------
// Records: one row, with what the viewer may do to it. Pinned by the backend's record tests (room message
// 16350): `GET/PATCH /models/{table}/{id}`, `POST /models/{table}`; DELETE answers 204.
// ---------------------------------------------------------------------------------------------------------

/** A reverse relation: other rows that point at this one. `table` + `field` is the list to open, filtered to it. */
export interface ReverseRelation {
  table: string;
  /** The foreign key on `table` that points back at this record. */
  field: string;
  label: string;
  /** How many rows point here; null when the server did not count them (the link is still there). */
  count: number | null;
}

/**
 * Child rows edited inside their parent's record (`InlineModel`): the same field descriptors as the schema, the
 * rows themselves (absent in the schema's copy, which is for the create form), and what the viewer may do to them.
 */
export interface InlineSpec {
  /** The child's table. */
  model: string;
  /** The child's foreign key to the parent: set by the server, never edited here. */
  fk_field: string;
  label: string;
  label_singular: string;
  kind: "tabular" | "stacked" | string;
  /** How many blank rows the form offers. */
  extra: number;
  can_delete: boolean;
  readonly_fields: string[];
  perms: { add: boolean; change: boolean; delete: boolean };
  fields: SchemaField[];
  rows?: Array<Record<string, unknown>>;
  /** More rows exist than were sent. */
  truncated?: boolean;
}

export interface RecordDoc {
  table: string;
  pk: string;
  soft_delete: boolean;
  /**
   * Typed JSON, one entry per readable column. A foreign key is a `RecordRef`, a file or image a
   * `FileDescriptor`; a secret column is not here at all. Many-to-many selections are in `m2m`, not here.
   */
  record: Record<string, unknown>;
  /** How the record names itself. */
  label: string;
  link: RecordRef;
  m2m: Record<string, RecordRef[]>;
  reverse: ReverseRelation[];
  perms: ModelPerms;
  /** The action keys this viewer may run on this record (`view`, `edit`, `delete`, and the app's own). */
  row_actions: string[];
  /** Child rows to edit with this record; a child the viewer may not view is not listed. */
  inlines?: InlineSpec[];
  /** Present on the answer to a write whose body set a password: what that did. Never on a read. */
  password?: PasswordOutcome;
  /** What this write stored, by field: the files that arrived with it, described with their width and height (a read does not have them). */
  uploaded?: Record<string, FileDescriptor>;
}

/**
 * What writing a password did. On the user model the counts say how many sign-ins ended: `sessions_revoked` is
 * `null` when the session store cannot end sessions (or the app opted out), so nothing may be promised then. Any
 * other model with a password column answers `{ changed: true }` and no counts, as there are no sessions to end.
 */
export interface PasswordOutcome {
  changed: boolean;
  sessions_revoked?: number | null;
  tokens_revoked?: number | null;
}

/**
 * What a write answers for a viewer who may add or change a record but not view it: no record to show. Only a
 * full `RecordDoc` has `record`; everything else a screen needs after a save (the new id) is here.
 */
export interface RecordWriteBare {
  table: string;
  pk: string;
  id: RecordId;
  perms: ModelPerms;
  password?: PasswordOutcome;
}

export type RecordWriteAnswer = RecordDoc | RecordWriteBare;

export const isFullRecord = (answer: RecordWriteAnswer): answer is RecordDoc => "record" in answer;

/** One change to a record, as its History endpoint names it. `actor` is null for a change nobody was signed in for. */
export interface HistoryEntry {
  id: number | string;
  /** create | update | delete | action:<key> */
  action: string;
  /** The admin's own sentence: "updated Post #3 (via api)". */
  summary: string;
  /** An instant with an offset. */
  at: string;
  /** A record link; its `label` is null unless the viewer may view users. */
  actor: RecordRef | null;
}

/** `GET /models/{table}/{id}/history`: a record's trail, newest first. It needs `view` on the model and nothing more. */
export interface HistoryPage {
  table: string;
  id: string;
  entries: HistoryEntry[];
  page: { page: number; page_size: number; total: number; total_pages: number };
}

/** A page of a relation field's choices, searched on the server (`GET .../{field}/options`). */
export interface RelationOptions {
  /** `value` is typed like the related model's key (a number for an integer key, else a string): send it back as is. */
  items: Array<{ value: RecordId; label: string }>;
  page: number;
  page_size: number;
  has_more: boolean;
}

/** `GET .../{field}/options/resolve?ids[]=`: the labels of ids already chosen. An id that names no row is left out. */
export interface RelationResolved {
  items: Array<{ value: RecordId; label: string }>;
}

/** One record the search found. `id` is always a string (also for an integer key); `model_label` is the sidebar's name for its model. */
export interface SearchHit {
  table: string;
  id: string;
  label: string;
  model_label: string;
}

/**
 * `GET /search?q=`: records matching a typed query, across the models the viewer may view (at most 8, one model cannot use
 * them all up). A query under 2 characters answers `{ results: [], truncated: false }`, never an error. `truncated` says there
 * were more; the palette's "Search in" rows are how a person narrows to one model, so it draws nothing for it.
 */
export interface SearchResponse {
  results: SearchHit[];
  truncated: boolean;
}

// ---------------------------------------------------------------------------------------------------------
// Widgets: a tile is a spec plus a payload typed by its kind. Mirrors `plugins/umbral-admin/src/widgets.rs`
// (`WidgetPayload` is tagged by `kind`). `GET /dashboard/catalog` and `GET /dashboard/widgets/{key}/data` serve them.
// ---------------------------------------------------------------------------------------------------------

export interface ChartPoint {
  x: string;
  y: number;
}
export interface Series {
  name: string;
  points: ChartPoint[];
}
export interface CardPayload {
  kind: "card";
  value: string;
  unit?: string | null;
  icon?: string | null;
  subtitle?: string | null;
  delta_percent?: number | null;
  delta_label?: string | null;
  sparkline?: number[] | null;
  /** Where the card's title leads (a local path). Absent for a viewer who cannot open the target, and then the title is plain text. */
  href?: string | null;
  /**
   * The figure could not be had: `unreadable` (its source failed) or `uncountable` (the source cannot count, such as a cookie session store).
   * `value` is then a placeholder and is not shown; the card says why in its own words.
   */
  state?: "unreadable" | "uncountable" | null;
}
export interface KpiPayload {
  kind: "kpi";
  value: string;
  unit?: string | null;
  delta?: number | null;
  sparkline?: number[] | null;
}
export interface LinePayload {
  kind: "line";
  series: Series[];
  x_type: string;
  /** Draw it as an area: the line with its fill. */
  area?: boolean;
}
export interface BarPayload {
  kind: "bar";
  series: Series[];
  x_type: string;
  /** Bars run left to right, one per category, instead of up from the axis. */
  horizontal?: boolean;
  view_all_url?: string | null;
  view_all_label?: string | null;
}
export interface DonutPayload {
  kind: "donut";
  slices: Array<{ label: string; value: number; color?: string | null }>;
}
export interface RadialPayload {
  kind: "radial";
  tracks: Array<{ label: string; value: number; color?: string | null }>;
  /** One line under the gauge saying what it adds up to, with a mark for how serious it is (a check, a warning, an alert). */
  status?: { tone: "ok" | "warning" | "error"; text: string } | null;
  view_all_url?: string | null;
  view_all_label?: string | null;
}
export interface HeatmapPayload {
  kind: "heatmap";
  rows: Array<{ name: string; cells: Array<{ x: string; y: number }> }>;
}
export interface ProgressPayload {
  kind: "progress";
  items: Array<{ label: string; display: string; percent: number; color?: string | null }>;
}
/**
 * What a table widget's column holds (`ColumnKind` in `widgets.rs`), so a cell is laid out without guessing from its values: a status
 * or a date keeps its whole width, a number or an amount is aligned right, text takes what is left and is cut. Always sent; "text" when
 * the widget says nothing. More kinds may follow, so a reader draws one it does not know as text.
 */
export type ColumnKind = "text" | "number" | "status" | "date" | "money";
export interface TableColumn {
  key: string;
  label: string;
  kind: ColumnKind;
}
export interface TablePayload {
  kind: "table";
  columns: TableColumn[];
  rows: Array<Record<string, unknown>>;
  view_all_url?: string | null;
  /** The link's words ("View all users"); "View all" when absent. */
  view_all_label?: string | null;
}
export interface FeedPayload {
  kind: "feed";
  /** `actor` is an empty string when nobody acted (a job, the command line): drawn as "No user". */
  items: Array<{ actor: string; verb: string; object: string; object_link?: string | null; at: string }>;
  view_all_url?: string | null;
  view_all_label?: string | null;
}
export type WidgetPayload =
  | CardPayload
  | KpiPayload
  | LinePayload
  | BarPayload
  | DonutPayload
  | RadialPayload
  | HeatmapPayload
  | ProgressPayload
  | TablePayload
  | FeedPayload;

export interface FilterOption {
  value: string;
  label: string;
}

/** One control per filter kind. `datetime_range` is new in 0.0.14 (start/end as ISO-8601 with an offset). */
export type WidgetFilterSpec = {
  key: string;
  label: string;
  default?: string | null;
  active?: string | null;
  active_start?: string | null;
  active_end?: string | null;
} & (
  | { kind: "period"; presets: FilterOption[] }
  | { kind: "choice"; options: FilterOption[] }
  | { kind: "date_range" }
  | { kind: "datetime_range" }
);

/** `GET /dashboard/catalog`: the widgets this viewer may see, with the filters each declares. */
/** The heading a dashboard tile sits under. `index` is the section's declared position (two sections may share a title). */
export interface DashboardSection {
  index: number;
  title: string;
  subtitle: string | null;
}

export interface WidgetCatalogEntry {
  key: string;
  title: string;
  kind: WidgetPayload["kind"];
  /**
   * The section this tile is in, or null for one in none (a custom view's tiles). The catalog lists tiles section by section, in the
   * order the developer declared them, then within a section in the order this person arranged them. A tile never leaves its
   * section: the server refuses a layout that moves one. A server that does not send the key at all is read as "in none": the
   * tiles are one group with no heading.
   */
  section?: DashboardSection | null;
  /** The size the widget was registered with. Never a saved one: Reset (not built yet) goes back to it. */
  default_span: { cols: number; rows: number };
  /** The size in force for this viewer: the span they saved, else `default_span`. Tiles are drawn from this one. */
  span: { cols: number; rows: number };
  filters: WidgetFilterSpec[];
}

/** A group of a custom view's tiles, under its own heading. `index` is the section's declared position: the same for every viewer, with a gap where a section is left out for this one. */
export interface ViewSection {
  index: number;
  title: string;
  subtitle: string | null;
  widgets: WidgetCatalogEntry[];
}

/**
 * `GET /views/{path}`: an app's own page made of widgets (`AdminPlugin::view`). The tiles are the dashboard's, with the same
 * data endpoint; a widget this viewer may not see is absent, and a view they may not open is a 403. A view has no saved
 * layout, so it is never rearranged.
 */
export interface CustomView {
  path: string;
  title: string;
  subtitle: string | null;
  icon: string | null;
  /** The sidebar group it is listed under. */
  group: string;
  sections: ViewSection[];
}

/**
 * `GET /dashboard/widgets/{key}/data`. `filters` is what is in force for THIS request (an `active` value, or
 * `active_start`/`active_end` for a range), so a control is drawn from the answer, never from what was asked for.
 */
export interface WidgetData {
  key: string;
  kind: WidgetPayload["kind"];
  title: string;
  payload: WidgetPayload;
  /** Whether the widget has rows to export as CSV (a KPI, a card and a feed do not). */
  exportable: boolean;
  filters: WidgetFilterSpec[];
}

export interface WidgetSpec {
  key: string;
  title: string;
  kind: WidgetPayload["kind"];
  /** Columns (1-12) and rows of the dashboard grid. */
  span: { cols: number; rows: number };
  filters: WidgetFilterSpec[];
}

// ---------------------------------------------------------------------------------------------------------
// Audit log. `GET audit` and `GET audit/{id}` (Atlas, room 194 message 16428; not yet run against a server).
// ---------------------------------------------------------------------------------------------------------

export interface AuditRow {
  id: number | string;
  /** When it happened (an instant). */
  at: string;
  /** create | update | delete | action, or whatever the app's own audit calls it. */
  action: string;
  actor: RecordRef | null;
  model: { table: string; label: string; target?: ModelTarget; target_note?: string };
  /** `exists` is false for a record that was deleted and null when the server could not tell. */
  record: { table: string; id: RecordId; label: string | null; exists: boolean | null; target?: ModelTarget };
  /** The stored tag of what the change came through ("admin", "rest", ...): what the `source` filter takes, not what a person reads. */
  source: string | null;
  /** `source` in words ("Admin", "API", a plugin's own title, "Nightly job"). Null exactly when `source` is, never an empty string. */
  source_label: string | null;
  scope: string | null;
  /** The values were erased on request (privacy): the entry is kept, its before/after are gone. */
  erased: boolean;
  /**
   * The write happened but the row could not be read back afterwards, so the NEW values were not recorded. Never absent
   * (`false` for an ordinary event); an erased event is `false`. Unknown is not empty: see `AuditChange`.
   */
  after_unavailable: boolean;
  /** The NAMES of the changed fields; the values are only in the entry. */
  fields: string[];
  /**
   * The same fields in the same order, each as the model's own label ("ID", "Compare at price"): what to show a person, with the column
   * name in a title. A column the model no longer has keeps its column name. On every event, in the list and in the entry.
   */
  field_labels: string[];
}

export interface AuditList {
  /** False in an app that audits nothing: an empty page and a hint, not an error. */
  enabled: boolean;
  rows: AuditRow[];
  page: { page: number; page_size: number; total: number; total_pages: number };
}

/**
 * One changed field: its values, or just the fact that it changed when the column is secret. When the new value was not
 * recorded (`after_unavailable`) the change has a `before` and NO `after` key at all: a real `after: null` is a field that
 * was emptied, which is a different fact, so never test `after === null` to mean "not recorded".
 */
export type AuditChange =
  | { field: string; label: string; before: unknown; after: unknown }
  | { field: string; label: string; before: unknown }
  | { field: string; label: string; redacted: true };

export interface AuditEntry extends AuditRow {
  changes: AuditChange[];
}

// ---------------------------------------------------------------------------------------------------------
// System screens (superuser only). `GET system/plugins` (Atlas, room 194 message 16428; not yet run).
// ---------------------------------------------------------------------------------------------------------

export type MigrationStatus = "applied" | "pending" | "out_of_order" | "applied_but_missing";

export interface MigrationCounts {
  applied: number;
  pending: number;
  out_of_order: number;
  applied_but_missing: number;
}

/**
 * Where a reference to a model leads, as the server decides it (never a comparison of table names here):
 * - `model`: its list.
 * - `audit`: the core audit trail, which is not a generic model (no list, schema or record page), so it leads to the audit log.
 * - `none`: another trail table, listed because it exists but with no screen to open; drawn as plain text, never a dead link.
 * Absent means `model`: the field is additive, and an answer without it is not read as one of the others.
 */
export type ModelTarget = "model" | "audit" | "none";

/**
 * Beside every `target` that names a MODEL link (a plugin's models, a graph node or edge end, a view, an audit entry's model), the server sends
 * `target_note` exactly when the target is `"none"`: the sentence saying where that table's content lives, since a table with no screen cannot be
 * clicked into ("Read through each record's History."). Absent for `"model"` and `"audit"`. The SPA draws it as given and never writes one itself.
 */

export interface PluginInfo {
  name: string;
  /** What the plugin is called on screen: its own spelling ("REST", "OAuth", "Row-level security"), else the key in title case. Sent for every plugin, models or none. */
  title: string;
  /** 1-based position in load (migration) order: dependencies first, the app last. */
  order: number;
  depends_on: string[];
  /** The models this plugin owns, labelled as the sidebar shows them. */
  models: Array<{ table: string; label: string; target?: ModelTarget; target_note?: string }>;
  commands: Array<{ name: string; about: string }>;
  /** Null when the migration report could not be built (the cause is in the server log). */
  migrations: { counts: MigrationCounts; entries: Array<{ name: string; status: MigrationStatus }> } | null;
}

export interface PluginsPayload {
  plugins: PluginInfo[];
  /** One list for the whole app: no plugin owns a view in the registry (gaps8 #67). */
  views: Array<{ path: string; label: string; group: string }>;
  migrations_available: boolean;
}

/** `GET system/databases` (Atlas, room 194 messages 16428/16459; not yet run): one entry per configured database alias. */
export interface DatabaseInfo {
  alias: string;
  default: boolean;
  backend: string;
  /** False when the database did not answer: then `version`, `pool` figures and `extensions` are unknown, not zero. */
  reachable: boolean;
  version: string | null;
  pool: { size: number; idle: number; max: number } | null;
  /** Null when unknown; an empty list is an answer (SQLite has no catalogue). */
  extensions: Array<{ name: string; version: string }> | null;
  /** How many registered models are declared on this alias. */
  models: number;
}
export interface DatabasesPayload {
  databases: DatabaseInfo[];
}

/** `GET system/migrations`: the drift report, one database (gaps8 #69). Entries are keyed by `plugin`, not `name`. */
export interface MigrationsPayload {
  pending: number;
  has_critical_drift: boolean;
  plugins: Array<{ plugin: string; counts: MigrationCounts; entries: Array<{ name: string; status: MigrationStatus }> }>;
  orphaned: Array<{ plugin: string; name: string; status: MigrationStatus }>;
}

/** `GET schema/graph` (Atlas, room 194 message 16459; not yet run): only models the viewer may view, edges to others dropped. */
export interface SchemaGraph {
  nodes: Array<{ table: string; label: string; plugin: string; database: string; view: boolean; primary_key: string; target?: ModelTarget; target_note?: string }>;
  edges: Array<{
    from: string;
    /** Which screen a link to each end opens; absent means `model`. */
    from_target?: ModelTarget;
    from_target_note?: string;
    field: string;
    to: string;
    to_target?: ModelTarget;
    to_target_note?: string;
    kind: "fk" | "o2o" | "m2m";
    /** Null for many-to-many, which has neither. */
    nullable: boolean | null;
    on_delete: "no_action" | "cascade" | "restrict" | "set_null" | null;
  }>;
}

/** `GET schema/views`: models backed by a SQL view. Read-only; refreshing a materialized view is deferred. */
export interface SchemaViews {
  views: Array<{
    table: string;
    target?: ModelTarget;
    target_note?: string;
    label: string;
    plugin: string;
    database: string;
    materialized: boolean;
    definition: string;
    fields: Array<{ name: string; type: string; nullable: boolean }>;
  }>;
}

/** The two SQL dialects umbral renders. */
export type SqlBackend = "postgres" | "sqlite";
/** One text per database; null where that database has none (SQLite cannot store a decimal; a view has no CREATE TABLE). */
type PerBackend = Record<SqlBackend, string | null>;
/** A model a schema text names, which opens that model on the Schema screen. */
export interface SchemaTarget {
  table: string;
  label: string;
}

/**
 * `GET /schema/models/{table}`: one model as the Rust struct umbral sees, the CREATE TABLE the migration engine runs on
 * each database, and the TypeScript type typegen writes, one row per field. Built from the model registry and the
 * engine, never read from the database.
 */
export interface SchemaModel {
  model: {
    name: string;
    label: string;
    table: string;
    plugin: string;
    database: string;
    audited: boolean;
    soft_delete: boolean;
    view: boolean;
    /** Secret or private columns left out of every text here, so a copied statement is not the whole table. */
    hidden_columns: number;
  };
  backends: SqlBackend[];
  /** The database this app runs on: its SQL is shown first and marked "Used by this app". */
  active_backend: SqlBackend;
  /** `open.sql` is `CREATE TABLE "t" (`, preceded by any statement the table needs first (`CREATE EXTENSION ...;`). */
  open: { rust: string[]; sql: PerBackend | null; ts: string };
  /** `close.sql` is `);`, then the statements that follow the table (indexes, comments), one per line. Drawn verbatim. */
  close: { rust: string; sql: PerBackend | null; ts: string };
  fields: Array<{
    name: string;
    rust: { attrs: string[]; type: string; target: SchemaTarget | null };
    /** The whole column definition, quoted name included, no trailing comma. Null: no column (many to many, a view). */
    sql: PerBackend | null;
    /** Why a database has no column for it: the join table, a type that database cannot store, a view. */
    sql_note: string | null;
    /** The TypeScript type alone, without the name. */
    ts: string;
    sql_type: PerBackend | null;
    nullable: boolean;
    key: "primary" | "unique" | "foreign" | null;
    default: string | null;
    notes: string[];
  }>;
  constraints: Array<{ column: string; kind: "primary" | "unique" | "foreign" | "check"; target: SchemaTarget | null; detail: string }>;
}
