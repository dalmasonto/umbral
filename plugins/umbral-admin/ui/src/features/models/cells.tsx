/**
 * One cell of the data table, drawn by the column's kind. The rules are the human's "data displayed well" list:
 * numbers right-aligned and grouped, dates localized with the relative time on hover, booleans as icons, choices
 * as labelled badges, JSON and long text as compact previews with the full value on hover, files as chips or
 * thumbnails, relations as links, and `null` shown differently from an empty value.
 */
import type { ReactNode } from "react";
import { Icon } from "@/components/icon";
import { RecordLink } from "@/components/entity-link";
import { StoredPicture } from "@/components/stored-picture";
import { Truncated } from "@/components/truncated";
import { Badge } from "@/components/ui/badge";
import type { BadgeSpec, FileDescriptor, ListColumn, SchemaField } from "@/lib/api-types";
import { isFileLink, isInvalidFile } from "@/lib/file-value";
import { isRecordRef } from "@/lib/record-ref";
import { formatBytes, formatDate, formatNumber, formatRelative, parseTemporal, type FormatOptions } from "@/lib/format";
import { cn } from "@/lib/utils";

export interface CellProps {
  value: unknown;
  column: Pick<ListColumn, "kind" | "type">;
  field?: Pick<SchemaField, "choices"> | undefined;
  badges?: Record<string, BadgeSpec> | undefined;
  format?: FormatOptions & { now?: Date };
}

const TONES: Record<string, string> = {
  success: "border-success/30 bg-success/10 text-success",
  warning: "border-warning/35 bg-warning/10 text-warning",
  destructive: "border-destructive/30 bg-destructive/10 text-destructive",
  info: "border-info/30 bg-info/10 text-info",
};
const NEUTRAL = "border-border bg-muted text-muted-foreground";

/** Shown at most this many chips before "+N". */
const CHIPS_SHOWN = 2;

function isFileDescriptor(value: unknown): value is FileDescriptor {
  return typeof value === "object" && value !== null && typeof (value as FileDescriptor).filename === "string" && typeof (value as FileDescriptor).url === "string";
}

function Toned({ spec, fallback }: { spec: BadgeSpec | undefined; fallback: string }) {
  return (
    <Badge variant="outline" className={cn("gap-1 font-normal", TONES[spec?.tone ?? ""] ?? NEUTRAL)}>
      {spec?.icon && <Icon name={spec.icon} className="size-3" />}
      {spec?.label ?? fallback}
    </Badge>
  );
}

/** `null` is "no value", which is not the same as an empty string or an empty list. */
function Nothing() {
  return (
    <span className="text-muted-foreground" aria-label="No value" title="No value">
      —
    </span>
  );
}

function Restricted() {
  return (
    <span className="inline-flex items-center gap-1 text-muted-foreground" title="You can't view this kind of record">
      <Icon name="lock" className="size-3" />
      Restricted
    </span>
  );
}

function Relation({ value }: { value: unknown }) {
  if (!isRecordRef(value)) return <Truncated text={String(value)} />;
  // `label: null` means the viewer may not view that model: never fall back to showing a bare id.
  if (value.label === null) return <Restricted />;
  return <RecordLink record={value} className="block max-w-[28ch] truncate" />;
}

function Chips({ items, render }: { items: unknown[]; render: (item: unknown) => ReactNode }) {
  if (items.length === 0) return <span className="text-muted-foreground">None</span>;
  const shown = items.slice(0, CHIPS_SHOWN);
  return (
    <span className="inline-flex items-center gap-1">
      {shown.map((item, index) => (
        <span key={index} className="max-w-[16ch] truncate rounded-md border border-border bg-muted px-1.5 py-0.5 text-xs">
          {render(item)}
        </span>
      ))}
      {items.length > CHIPS_SHOWN && <span className="text-xs text-muted-foreground">+{items.length - CHIPS_SHOWN}</span>}
    </span>
  );
}

function File({ value }: { value: unknown }) {
  // A link is the site's name (`host`, as the server read it) with the outside mark, with the whole link in its title: no room in a cell for the rest,
  // and in an image column too, because the admin loads nothing from other sites, so a link is never a thumbnail. It opens in a new tab and the other
  // site is not told which page the click came from.
  if (isFileLink(value)) {
    return (
      <a href={value.url} target="_blank" rel="noopener noreferrer" title={value.url} className="inline-flex items-center gap-1 text-foreground underline-offset-4 hover:underline">
        {value.host}
        <Icon name="external-link" className="size-3 shrink-0 text-muted-foreground" />
      </a>
    );
  }
  // Neither a file nor a link (a value written while the column was plain text): its own text, muted and cut, never a link, whatever it looks like.
  if (isInvalidFile(value)) {
    return (
      <span className="block max-w-[28ch] truncate text-muted-foreground" title={`${value.value}. Not a valid file or link.`}>
        {value.value}
      </span>
    );
  }
  if (!isFileDescriptor(value)) return <Truncated text={String(value)} />;
  const title = value.size === null ? value.filename : `${value.filename} (${formatBytes(value.size)})`;
  // An image is its thumbnail, 24px; any other file is its name as a link. Both open the file in a new tab.
  if (value.preview_kind === "image") {
    return (
      <a href={value.url} target="_blank" rel="noreferrer" title={title} className="inline-grid size-6 place-items-center overflow-hidden rounded border border-border bg-muted align-middle">
        <StoredPicture
          src={value.thumbnail_url ?? value.url}
          alt={value.filename}
          className="size-full object-cover"
          fallback={
            <>
              <Icon name="image" className="size-3.5 text-muted-foreground" />
              <span className="sr-only">{value.filename}</span>
            </>
          }
        />
      </a>
    );
  }
  return (
    <a href={value.url} target="_blank" rel="noreferrer" title={title} className="inline-block max-w-[28ch] truncate align-middle text-foreground underline-offset-4 hover:underline">
      {value.filename}
    </a>
  );
}

function Temporal({ value, kind, format }: { value: unknown; kind: "date" | "datetime"; format: CellProps["format"] }) {
  const date = parseTemporal(value, kind);
  if (!date) return <Truncated text={String(value)} />;
  const now = format?.now ?? new Date();
  return (
    <time dateTime={date.toISOString()} className="whitespace-nowrap tabular-nums" title={`${formatRelative(date, now, format?.locale)} · ${String(value)}`}>
      {formatDate(date, kind, format)}
    </time>
  );
}

function Json({ value }: { value: unknown }) {
  const compact = JSON.stringify(value);
  const empty = compact === "{}" || compact === "[]";
  return (
    <code
      className={cn("block max-w-[32ch] truncate font-mono text-xs", empty ? "text-muted-foreground/70" : "text-muted-foreground")}
      title={JSON.stringify(value, null, 2).slice(0, 4000)}
    >
      {compact}
    </code>
  );
}

export function Cell({ value, column, field, badges, format }: CellProps): ReactNode {
  if (value === null || value === undefined) return <Nothing />;

  switch (column.kind) {
    case "bool": {
      if (typeof value !== "boolean") break;
      const spec = badges?.[String(value)];
      if (spec) return <Toned spec={spec} fallback={value ? "Yes" : "No"} />;
      // A check in the text colour, and a muted dash for false: only the "yes" gets the eye, and a column of booleans reads
      // as a column of checks. The colour is not the signal (a check is the same check in any theme).
      return value ? (
        <Icon name="check" className="size-4 text-foreground" aria-label="Yes" role="img" />
      ) : (
        <Icon name="minus" className="size-4 text-muted-foreground" aria-label="No" role="img" />
      );
    }
    case "number": {
      if (typeof value !== "number" && typeof value !== "string") break;
      return <span className="tabular-nums">{formatNumber(value, format)}</span>;
    }
    case "date":
      return <Temporal value={value} kind="date" format={format} />;
    case "datetime-local":
      return <Temporal value={value} kind="datetime" format={format} />;
    case "time":
      return <span className="tabular-nums">{String(value).slice(0, 8)}</span>;
    case "select": {
      const key = String(value);
      const label = field?.choices.find((choice) => String(choice.value) === key)?.label;
      return <Toned spec={badges?.[key]} fallback={label ?? key} />;
    }
    case "multiselect":
      if (!Array.isArray(value)) break;
      return (
        <Chips
          items={value}
          render={(item) => field?.choices.find((c) => String(c.value) === String(item))?.label ?? String(item)}
        />
      );
    case "fk":
      return <Relation value={value} />;
    case "m2m":
      if (!Array.isArray(value)) break;
      return <Chips items={value} render={(item) => (isRecordRef(item) ? (item.label === null ? <Restricted /> : <RecordLink record={item} />) : String(item))} />;
    case "json":
      return <Json value={value} />;
    case "file":
    case "image":
      return <File value={value} />;
    case "markdown":
    case "textarea":
    case "rte":
    case "code": {
      const text = String(value).replace(/\s+/g, " ").trim();
      return text === "" ? <span className="italic text-muted-foreground">empty</span> : <Truncated text={text} title={String(value).slice(0, 2000)} />;
    }
    default:
      break;
  }

  if (Array.isArray(value) && value.length === 0) return <span className="text-muted-foreground">None</span>;
  if (value === "") return <span className="italic text-muted-foreground">empty</span>;
  return <Truncated text={typeof value === "object" ? JSON.stringify(value) : String(value)} />;
}
