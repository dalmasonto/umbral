import { RecordLink } from "@/components/entity-link";
import { Icon } from "@/components/icon";
import { useResolvedOptions } from "@/features/records/api";
import type { AuditChange, AuditRow, SchemaField } from "@/lib/api-types";
import { formatDate, parseTemporal } from "@/lib/format";
import { cn } from "@/lib/utils";

const TONES: Record<string, { tone: string; icon: string }> = {
  create: { tone: "border-success/30 bg-success/10 text-success", icon: "plus" },
  update: { tone: "border-info/30 bg-info/10 text-info", icon: "pencil" },
  delete: { tone: "border-destructive/30 bg-destructive/10 text-destructive", icon: "trash-2" },
  action: { tone: "border-border bg-muted text-muted-foreground", icon: "zap" },
};
const OTHER = { tone: "border-border bg-muted text-muted-foreground", icon: "circle-help" };

/** What kind of change it was: always a word and an icon, never colour alone. */
export function ActionBadge({ action }: { action: string }) {
  const style = TONES[action] ?? OTHER;
  return (
    <span className={cn("inline-flex items-center gap-1 whitespace-nowrap rounded-md border px-1.5 py-0.5 text-xs font-medium", style.tone)}>
      <Icon name={style.icon} className="size-3" />
      {action}
    </span>
  );
}

/**
 * A linked record, drawn as a link to it with its name (the stored id in the title). Until the name arrives, or for a viewer who may not
 * read the related model (the resolve is refused), the stored value stands in as text: it is the one fact that is certain.
 */
function LinkedValue({ table, field, value }: { table: string; field: SchemaField; value: string | number }) {
  const stored = String(value);
  const resolved = useResolvedOptions(table, field.name, [stored]);
  const label = resolved.data?.items.find((item) => String(item.value) === stored)?.label;
  if (!label || !field.relation) return <span title={stored} className="[overflow-wrap:anywhere]">{stored}</span>;
  return <RecordLink record={{ table: field.relation.table, id: value, label }} title={stored} />;
}

/**
 * A stored before/after value, drawn by the field's kind with the stored text on hover: a date as a date ("Dec 23, 2026, 4:03 PM"),
 * a choice as its label, a linked record as a link to it. Any other kind stays as stored. Nothing is a dash except a value that is
 * empty (a muted dash); an empty string says "empty". Long unbroken text (a timestamp, a UUID) wraps anywhere rather than pushing
 * the table wider than its sheet. `table` is the audited model, which the linked record's name is resolved through.
 */
export function AuditValue({ value, field, table }: { value: unknown; field?: SchemaField | undefined; table?: string | undefined }) {
  if (value === null || value === undefined) return <span className="text-muted-foreground">—</span>;
  if (typeof value === "object") {
    const compact = JSON.stringify(value);
    return (
      <code className="block max-w-full truncate font-mono text-xs" title={JSON.stringify(value, null, 2)}>
        {compact}
      </code>
    );
  }
  if (value === "") return <span className="italic text-muted-foreground">empty</span>;
  const kind = field?.kind;
  if ((kind === "datetime-local" || kind === "date") && typeof value === "string") {
    const temporal = kind === "date" ? "date" : "datetime";
    const date = parseTemporal(value, temporal);
    if (date)
      return (
        <time dateTime={date.toISOString()} title={value} className="tabular-nums [overflow-wrap:anywhere]">
          {formatDate(date, temporal)}
        </time>
      );
  }
  const choice = field?.choices.find((candidate) => String(candidate.value) === String(value));
  if (choice) return <span title={String(value)} className="[overflow-wrap:anywhere]">{choice.label}</span>;
  if (field && table && field.relation && (field.relation.kind === "fk" || field.relation.kind === "o2o") && (typeof value === "string" || typeof value === "number"))
    return <LinkedValue table={table} field={field} value={value} />;
  return <span className="[overflow-wrap:anywhere]">{String(value)}</span>;
}

const plural = (count: number, word: string) => `${count} ${word}${count === 1 ? "" : "s"}`;
const SHOWN_FIELDS = 3;

/**
 * What an entry touched, for the list's Changes column: a create sets every field, so it says how many ("19 fields set"); any
 * other entry names the first three fields and counts the rest ("Name, Email, Plan +16"), so the line says what changed without
 * opening the row. The names are the fields' LABELS (`field_labels`, the words the model's own screens use), never the column
 * names in `fields`. An entry with no field names is a dash, an erased one says so.
 */
export function changeSummary(row: Pick<AuditRow, "action" | "field_labels" | "erased">): string {
  if (row.erased) return "Values erased";
  if (row.field_labels.length === 0) return "—";
  if (row.action === "create") return `${plural(row.field_labels.length, "field")} set`;
  const rest = row.field_labels.length - SHOWN_FIELDS;
  return rest > 0 ? `${row.field_labels.slice(0, SHOWN_FIELDS).join(", ")} +${rest}` : row.field_labels.join(", ");
}

/**
 * The sheet's count, in the same words as the list: a create "sets" fields, a delete "removes" them, an update "changes" them. A hidden
 * field is counted (it did change). An erased entry says so where the count would be, and an entry that is not erased and still has no
 * rows says "Not recorded".
 */
export function changeCount(action: string, count: number, erased: boolean): string {
  if (erased) return "Values erased";
  if (count === 0) return "Not recorded";
  return `${plural(count, "field")} ${action === "create" ? "set" : action === "delete" ? "removed" : "changed"}`;
}

/**
 * Said once above the changes of an event whose new values were not recorded: a gap in the audit trail the reader should
 * see, but not an error they can fix, so a warning mark with the text in ink.
 */
export function AfterUnavailableNote() {
  return (
    <p className="flex items-start gap-2 text-sm text-foreground">
      <Icon name="triangle-alert" className="mt-0.5 size-4 shrink-0 text-warning" />
      The new values were not recorded for this change.
    </p>
  );
}

const HIDDEN = (
  <span className="inline-flex items-center gap-1.5">
    <Icon name="lock" className="size-3.5 shrink-0" />
    Hidden. This field&apos;s values are never recorded.
  </span>
);

const NOT_RECORDED = <span className="font-normal text-muted-foreground">Not recorded</span>;

/** The value a create or a delete shows for a field: a create's is what was set, a delete's is what the record had. Undefined when the entry did not keep it. */
function singleValue(action: string, change: Exclude<AuditChange, { redacted: true }>): { kept: boolean; value: unknown } {
  if (action === "delete") return { kept: "before" in change, value: "before" in change ? change.before : undefined };
  return { kept: "after" in change, value: "after" in change ? change.after : undefined };
}

/**
 * The table of what one entry changed. An update has Field, Before and After; a create and a delete have Field and Value, because the
 * other column would be all dashes. In a create or a delete a field with no value gets no row: the empty ones are named in one line
 * under the table (the header still counts them). A field the model keeps out of the log (`redacted`) is its name and ONE muted cell
 * across the value columns, never a dash in each, which would read "was empty, is empty". When the new values were lost
 * (`afterUnavailable`) one note says so and each After says "Not recorded", never a dash or "empty": the value is unknown. A change
 * with no `after` key is that whatever the flag says, and a real `after: null` is a field that was emptied. An erased entry (a privacy
 * erasure) keeps no values and says so in one sentence, and an entry with no rows that is not erased says what changed was not
 * recorded; neither draws an empty table.
 */
export function ChangesTable({
  action,
  changes,
  erased,
  afterUnavailable = false,
  fields,
  table,
}: {
  action: string;
  changes: AuditChange[];
  erased: boolean;
  afterUnavailable?: boolean;
  fields?: ReadonlyMap<string, SchemaField>;
  table?: string;
}) {
  if (erased) return <p className="text-sm text-foreground">The values of this entry were erased for privacy.</p>;
  if (changes.length === 0) return afterUnavailable ? <AfterUnavailableNote /> : <p className="text-sm text-muted-foreground">What changed was not recorded.</p>;

  const single = action === "create" || action === "delete";
  const empty = single ? changes.filter((change) => !("redacted" in change) && singleValue(action, change).kept && singleValue(action, change).value == null) : [];
  const shown = single ? changes.filter((change) => !empty.includes(change)) : changes;
  const named = (list: AuditChange[]) => list.map((change) => change.label).join(", ");

  // A field is named by its label; the column name stays one hover away for someone matching the log to the database.
  const field = (change: AuditChange) => (
    <th scope="row" title={change.field} className="py-2.5 pr-4 align-top font-normal text-foreground [overflow-wrap:anywhere]">
      {change.label}
    </th>
  );
  const valueCell = (value: unknown, change: AuditChange) => <AuditValue value={value} field={fields?.get(change.field)} table={table} />;

  return (
    <div className="space-y-3">
      {action === "delete" && <p className="text-sm text-muted-foreground">This record no longer exists. These are the values it had when it was deleted.</p>}
      {afterUnavailable && <AfterUnavailableNote />}
      {/* Fixed layout: the columns are shares of the sheet, not of their contents, so a long value wraps in its cell instead of widening the table past it. */}
      <table className="w-full table-fixed text-left text-sm">
        <thead className="text-xs text-muted-foreground">
          <tr className="border-b border-border">
            <th scope="col" className={cn("pb-2 pr-4 font-medium", single ? "w-1/3" : "w-1/4")}>
              Field
            </th>
            {single ? (
              <th scope="col" className="pb-2 font-medium">
                Value
              </th>
            ) : (
              <>
                <th scope="col" className="pb-2 pr-4 font-medium">
                  Before
                </th>
                <th scope="col" className="pb-2 font-medium">
                  After
                </th>
              </>
            )}
          </tr>
        </thead>
        <tbody className="divide-y divide-border">
          {shown.map((change) => (
            <tr key={change.field}>
              {field(change)}
              {"redacted" in change ? (
                <td colSpan={single ? 1 : 2} className="py-2.5 align-top text-muted-foreground">
                  {HIDDEN}
                </td>
              ) : single ? (
                <td className="py-2.5 align-top font-medium">{singleValue(action, change).kept ? valueCell(singleValue(action, change).value, change) : NOT_RECORDED}</td>
              ) : (
                <>
                  <td className="py-2.5 pr-4 align-top text-muted-foreground">{valueCell(change.before, change)}</td>
                  <td className="py-2.5 align-top font-medium">{"after" in change ? valueCell(change.after, change) : <span className="font-normal text-muted-foreground">Not recorded</span>}</td>
                </>
              )}
            </tr>
          ))}
        </tbody>
      </table>
      {empty.length > 0 && (
        <p className="border-t border-border pt-3 text-sm text-muted-foreground">
          <span className="text-foreground">{action === "delete" ? `${plural(empty.length, "field")} ${empty.length === 1 ? "was" : "were"} empty:` : `${plural(empty.length, "field")} left empty:`}</span> {named(empty)}.
        </p>
      )}
    </div>
  );
}
