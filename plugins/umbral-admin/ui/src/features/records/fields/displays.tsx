import { Icon } from "@/components/icon";
import { RecordLink } from "@/components/entity-link";
import { Button } from "@/components/ui/button";
import { Cell } from "@/features/models/cells";
import type { DisplayProps } from "@/features/records/fields/types";
import { isStoredFile } from "@/features/records/field-codecs";
import { StoredPicture } from "@/components/stored-picture";
import { storedFacts } from "@/features/records/fields/file-facts";
import { cn } from "@/lib/utils";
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

/**
 * A stored file or image as the same row the edit sheet shows: a tile (an image's is 56px and opens the full picture in a
 * new tab), the name as a link, what it is and how big, and Download. A row the viewer may not change has no Download:
 * it is a record of what is stored, not an action.
 */
export function FileDisplay({ field, value, badges, locked }: DisplayProps) {
  if (!isStoredFile(value)) return <CellDisplay field={field} value={value} badges={badges} />;
  const image = field.kind === "image";
  const picture = image && value.preview_kind === "image";
  return (
    <span className={cn("flex items-center gap-3 rounded-lg border p-3", locked ? "border-border bg-muted/40" : "border-input bg-card")}>
      {picture ? (
        <a href={value.url} target="_blank" rel="noreferrer" aria-label={`Open ${value.filename}`} className="grid size-14 shrink-0 place-items-center overflow-hidden rounded-md border border-border bg-muted">
          <StoredPicture src={value.thumbnail_url ?? value.url} alt="" className="size-full object-cover" fallback={<Icon name="image" className="size-5 text-muted-foreground" />} />
        </a>
      ) : (
        <span className={cn("grid shrink-0 place-items-center rounded-md bg-muted text-muted-foreground", image ? "size-14 border border-border" : "size-10")}>
          <Icon name={image ? "image" : "file-text"} className={image ? "size-5" : "size-4"} />
        </span>
      )}
      <span className="min-w-0 flex-1">
        <a href={value.url} target="_blank" rel="noreferrer" className="block truncate text-sm font-medium underline-offset-4 hover:underline">
          {value.filename}
        </a>
        <span className="block text-xs tabular-nums text-muted-foreground">{storedFacts(value)}</span>
      </span>
      {!locked && (
        <Button asChild variant="outline" size="sm">
          <a href={value.url} download={value.filename}>
            <Icon name="download" className="size-3.5" />
            Download
          </a>
        </Button>
      )}
    </span>
  );
}
