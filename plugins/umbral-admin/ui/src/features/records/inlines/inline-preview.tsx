import { EntityLink, TextLink } from "@/components/entity-link";
import { InlineCell } from "@/features/records/inlines/inline-cell";
import { inlineColumns } from "@/features/records/inlines/inline-state";
import type { InlineSpec } from "@/lib/api-types";
import { paths } from "@/lib/links";
import { cn } from "@/lib/utils";

/** What names a row in the table: the text of its cell, or its own `#id` when there is none (a value that is not text has no text to name it by). */
const nameOf = (value: unknown, id: unknown): string => (typeof value === "string" || typeof value === "number" ? String(value) : "") || `#${String(id)}`;

/**
 * A record's child rows, read-only: one cell per column, each drawn as its field's own list cell (a stored picture is its thumbnail, a link the site's
 * name), and "Open as a list" shows them all. The row's link is the first column that is not a file or an image (a picture is not a name, and drawn as
 * text it read "[object Object]"); a table with nothing but files starts with a cell holding the record's own `#id` as the link.
 */
export function InlinePreview({ spec, parentId }: { spec: InlineSpec; parentId: string }) {
  const columns = inlineColumns(spec);
  const rows = spec.rows ?? [];
  const linkColumn = columns.find((field) => field.kind !== "file" && field.kind !== "image");
  return (
    <div className="overflow-hidden rounded-md border border-border">
      <div className="flex items-center justify-between gap-2 bg-muted/40 px-3 py-2 text-sm">
        <span className="font-medium">
          {spec.label} <span className="font-normal tabular-nums text-muted-foreground">{rows.length}</span>
        </span>
        <TextLink to={paths.related(spec.model, spec.fk_field, parentId)} className="text-muted-foreground">
          Open as a list
        </TextLink>
      </div>
      {rows.length === 0 ? (
        <p className="border-t border-border px-3 py-2 text-sm text-muted-foreground">None yet.</p>
      ) : (
        <table className="w-full text-left text-sm">
          <caption className="sr-only">{spec.label}</caption>
          <tbody>
            {rows.map((row) => (
              <tr key={String(row["id"])} className="border-t border-border">
                {linkColumn === undefined && (
                  <td className="px-3 py-2 font-medium">
                    <EntityLink to={{ kind: "record", table: spec.model, id: String(row["id"]) }}>{`#${String(row["id"])}`}</EntityLink>
                  </td>
                )}
                {columns.map((field) => (
                  <td key={field.name} className={cn("px-3 py-2", field === linkColumn && "font-medium", field.kind === "number" && "text-right tabular-nums")}>
                    {field === linkColumn ? (
                      <EntityLink to={{ kind: "record", table: spec.model, id: String(row["id"]) }}>{nameOf(row[field.name], row["id"])}</EntityLink>
                    ) : (
                      <InlineCell field={field} value={row[field.name]} />
                    )}
                  </td>
                ))}
              </tr>
            ))}
          </tbody>
        </table>
      )}
      {spec.truncated && <p className="border-t border-border px-3 py-2 text-xs text-muted-foreground">Only some of the rows are shown. Open the list for all of them.</p>}
    </div>
  );
}
