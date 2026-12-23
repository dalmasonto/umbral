import { Link } from "react-router";
import { EntityLink, TEXT_LINK } from "@/components/entity-link";
import { rendererFor } from "@/features/records/fields/registry";
import { inlineColumns } from "@/features/records/inlines/inline-state";
import type { InlineSpec } from "@/lib/api-types";
import { paths } from "@/lib/links";
import { cn } from "@/lib/utils";

/** A record's child rows, read-only: the first column names the row and links to it, and "Open as a list" shows them all. */
export function InlinePreview({ spec, parentId }: { spec: InlineSpec; parentId: string }) {
  const columns = inlineColumns(spec);
  const rows = spec.rows ?? [];
  const [first, ...rest] = columns;
  return (
    <div className="overflow-hidden rounded-md border border-border">
      <div className="flex items-center justify-between gap-2 bg-muted/40 px-3 py-2 text-sm">
        <span className="font-medium">
          {spec.label} <span className="font-normal tabular-nums text-muted-foreground">{rows.length}</span>
        </span>
        <Link to={paths.related(spec.model, spec.fk_field, parentId)} className={cn(TEXT_LINK, "text-muted-foreground")}>
          Open as a list
        </Link>
      </div>
      {rows.length === 0 ? (
        <p className="border-t border-border px-3 py-2 text-sm text-muted-foreground">None yet.</p>
      ) : (
        <table className="w-full text-left text-sm">
          <caption className="sr-only">{spec.label}</caption>
          <tbody>
            {rows.map((row) => (
              <tr key={String(row["id"])} className="border-t border-border">
                {first && (
                  <td className="px-3 py-2 font-medium">
                    <EntityLink to={{ kind: "record", table: spec.model, id: String(row["id"]) }}>
                      {row[first.name] === null || row[first.name] === undefined || row[first.name] === "" ? `#${String(row["id"])}` : String(row[first.name])}
                    </EntityLink>
                  </td>
                )}
                {rest.map((field) => {
                  const { Display } = rendererFor(field);
                  return (
                    <td key={field.name} className="px-3 py-2">
                      <Display field={field} value={row[field.name]} badges={undefined} />
                    </td>
                  );
                })}
              </tr>
            ))}
          </tbody>
        </table>
      )}
      {spec.truncated && <p className="border-t border-border px-3 py-2 text-xs text-muted-foreground">Only some of the rows are shown. Open the list for all of them.</p>}
    </div>
  );
}
