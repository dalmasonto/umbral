import { Icon } from "@/components/icon";
import { RecordLink } from "@/components/entity-link";
import { Button } from "@/components/ui/button";
import { Cell } from "@/features/models/cells";
import type { DisplayProps } from "@/features/records/fields/types";
import type { FileDescriptor } from "@/lib/api-types";
import { formatBytes } from "@/lib/format";
import { isRecordRef } from "@/lib/record-ref";

const column = (field: DisplayProps["field"]) => ({ kind: field.kind, type: field.type });

/** The compact cell, for the kinds whose table rendering already says everything (numbers, dates, choices, a link). */
export function CellDisplay({ field, value, badges }: DisplayProps) {
  return <Cell value={value} column={column(field)} field={field} badges={badges} />;
}

/** Booleans read as a word beside the icon in a record, where there is room for it. */
export function BoolDisplay({ value }: DisplayProps) {
  if (typeof value !== "boolean") return <Cell value={value} column={{ kind: "bool", type: "boolean" }} />;
  return (
    <span className="inline-flex items-center gap-1.5">
      <Icon name={value ? "check" : "x"} className={value ? "size-4 text-success" : "size-4 text-muted-foreground"} />
      {value ? "Yes" : "No"}
    </span>
  );
}

/** Text in full: wrapped, with its line breaks, because a record is where you read the whole thing. */
export function TextDisplay({ field, value, badges }: DisplayProps) {
  if (value === null || value === undefined) return <CellDisplay field={field} value={value} badges={badges} />;
  const text = typeof value === "string" ? value : typeof value === "object" ? JSON.stringify(value) : String(value);
  if (text === "") return <span className="italic text-muted-foreground" title="Empty text">Empty</span>;
  return <span className="whitespace-pre-wrap break-words">{text}</span>;
}

export function CodeDisplay({ field, value, badges }: DisplayProps) {
  if (value === null || value === undefined || value === "") return <TextDisplay field={field} value={value} badges={badges} />;
  return (
    <pre className="max-h-80 overflow-auto rounded-md border border-border bg-muted/30 p-3 font-mono text-xs leading-5">{String(value)}</pre>
  );
}

export function MultiSelectDisplay({ field, value }: DisplayProps) {
  if (!Array.isArray(value) || value.length === 0) return <span className="text-muted-foreground">None</span>;
  return (
    <span className="flex flex-wrap gap-1">
      {value.map((item) => (
        <span key={String(item)} className="rounded-md border border-border bg-muted px-1.5 py-0.5 text-xs">
          {field.choices.find((choice) => String(choice.value) === String(item))?.label ?? String(item)}
        </span>
      ))}
    </span>
  );
}

/** Every selected row is a link: the whole list, where the table only has room for the first two. */
export function ManyToManyDisplay({ value }: DisplayProps) {
  const items = Array.isArray(value) ? value.filter(isRecordRef) : [];
  if (items.length === 0) return <span className="text-muted-foreground">None</span>;
  return (
    <span className="flex flex-wrap gap-1">
      {items.map((item) =>
        item.label === null ? (
          <span key={String(item.id)} className="inline-flex items-center gap-1 text-xs text-muted-foreground" title="You can't view this kind of record">
            <Icon name="lock" className="size-3" />
            Restricted
          </span>
        ) : (
          <RecordLink
            key={String(item.id)}
            record={item}
            className="rounded-md border border-border px-1.5 py-0.5 text-xs text-foreground no-underline hover:bg-accent"
          />
        ),
      )}
    </span>
  );
}

function isFile(value: unknown): value is FileDescriptor {
  return typeof value === "object" && value !== null && typeof (value as FileDescriptor).filename === "string" && typeof (value as FileDescriptor).url === "string";
}

/** A stored file or image as a card: what it is, how big, and a way to open and to download it. */
export function FileDisplay({ field, value, badges }: DisplayProps) {
  if (!isFile(value)) return <CellDisplay field={field} value={value} badges={badges} />;
  const image = value.preview_kind === "image";
  return (
    <span className="flex items-center gap-3 rounded-md border border-border bg-card p-2.5">
      {image ? (
        <img src={value.thumbnail_url ?? value.url} alt="" className="size-9 shrink-0 rounded-md object-cover" />
      ) : (
        <span className="grid size-9 shrink-0 place-items-center rounded-md bg-muted text-muted-foreground">
          <Icon name="file-text" className="size-4" />
        </span>
      )}
      <span className="min-w-0 flex-1">
        <a href={value.url} target="_blank" rel="noreferrer" className="block truncate font-medium underline-offset-4 hover:underline">
          {value.filename}
        </a>
        <span className="block text-xs tabular-nums text-muted-foreground">
          {value.size === null ? value.mime : `${value.mime}, ${formatBytes(value.size)}`}
        </span>
      </span>
      <Button asChild variant="outline" size="sm">
        <a href={value.url} download={value.filename}>
          <Icon name="download" className="size-3.5" />
          Download
        </a>
      </Button>
    </span>
  );
}
