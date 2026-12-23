import { Icon } from "@/components/icon";
import type { AuditChange, AuditRow, FieldKind } from "@/lib/api-types";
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
 * A stored before/after value: nothing is a dash, a boolean or number its own text, structure a compact line. When the model's
 * schema says the field is a date or a date and time, it is shown the way the list shows one ("Dec 23, 2026, 4:03 PM") with the
 * stored text on hover; any other kind stays as stored. Long unbroken text (a timestamp, a UUID) wraps anywhere rather than
 * pushing the table wider than its panel.
 */
export function AuditValue({ value, kind }: { value: unknown; kind?: FieldKind | undefined }) {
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
  return <span className="[overflow-wrap:anywhere]">{String(value)}</span>;
}

const plural = (count: number, word: string) => `${count} ${word}${count === 1 ? "" : "s"}`;
const SHOWN_FIELDS = 3;

/**
 * What an entry touched, for the list's Changes column: a create sets every field, so it says how many ("19 fields set"); any
 * other entry names the first three fields and counts the rest ("name, email, plan +16"), so the line says what changed without
 * opening the row. An entry with no field names is a dash, an erased one says so.
 */
export function changeSummary(row: Pick<AuditRow, "action" | "fields" | "erased">): string {
  if (row.erased) return "Values erased";
  if (row.fields.length === 0) return "—";
  if (row.action === "create") return `${plural(row.fields.length, "field")} set`;
  const rest = row.fields.length - SHOWN_FIELDS;
  return rest > 0 ? `${row.fields.slice(0, SHOWN_FIELDS).join(", ")} +${rest}` : row.fields.join(", ");
}

/** The detail panel's count, in the same words: a create "sets" fields, anything else "changes" them. */
export function changeCount(action: string, count: number, erased: boolean): string {
  if (erased) return "Values erased";
  if (count === 0) return "No field changes";
  return `${plural(count, "field")} ${action === "create" ? "set" : "changed"}`;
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

/**
 * The field / before / after table of one entry. A secret column was recorded as changed with no values (`redacted`):
 * its row is the field name and ONE muted cell across Before and After, never a dash in each (which would read as
 * "was empty, is empty"). An erased entry (a privacy erasure) keeps no values at all and says so. When the new values
 * were not recorded (`afterUnavailable`) a note says so once and each change shows its Before as usual with "Not
 * recorded" in place of the After, never a dash, "null" or "empty": the value is unknown, not empty. A change with no
 * `after` key is that, whatever the flag says, and a real `after: null` still shows as the emptied field it is.
 */
export function ChangesTable({ changes, erased, afterUnavailable = false, kinds }: { changes: AuditChange[]; erased: boolean; afterUnavailable?: boolean; kinds?: ReadonlyMap<string, FieldKind> }) {
  if (erased) return <p className="text-sm text-muted-foreground">Values erased.</p>;
  if (changes.length === 0) return afterUnavailable ? <AfterUnavailableNote /> : <p className="text-sm text-muted-foreground">This entry has no field-level changes.</p>;
  return (
    <div className="space-y-3">
      {afterUnavailable && <AfterUnavailableNote />}
      {/* Fixed layout: the columns are shares of the panel, not of their contents, so a long value wraps in its cell instead of widening the table past the panel (and the page past the window). */}
      <table className="w-full table-fixed text-left">
        <thead className="text-xs font-medium text-muted-foreground">
          <tr>
            <th scope="col" className="w-2/5 pb-2 pr-3 font-medium">
              Field
            </th>
            <th scope="col" className="pb-2 pr-3 font-medium">
              Before
            </th>
            <th scope="col" className="pb-2 font-medium">
              After
            </th>
          </tr>
        </thead>
        <tbody>
          {changes.map((change) => (
            <tr key={change.field} className="border-t border-border align-top">
              <td className="py-2 pr-3 font-mono text-xs text-muted-foreground [overflow-wrap:anywhere]">{change.field}</td>
              {"redacted" in change ? (
                <td colSpan={2} className="py-2 text-sm text-muted-foreground">
                  <span className="inline-flex items-center gap-1.5">
                    <Icon name="lock" className="size-3.5" />
                    Changed. Value not recorded.
                  </span>
                </td>
              ) : (
                <>
                  <td className="py-2 pr-3 text-sm">
                    <AuditValue value={change.before} kind={kinds?.get(change.field)} />
                  </td>
                  <td className="py-2 text-sm font-medium">
                    {"after" in change ? <AuditValue value={change.after} kind={kinds?.get(change.field)} /> : <span className="font-normal text-muted-foreground">Not recorded</span>}
                  </td>
                </>
              )}
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}
