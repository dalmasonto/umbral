import { CellDisplay } from "@/features/records/fields/displays";
import { rendererFor } from "@/features/records/fields/registry";
import type { SchemaField } from "@/lib/api-types";

/**
 * One cell of an inline row that is read, not edited. A file or image column is that field's LIST cell and nothing new (Designer #18009, Builder
 * #18010): a stored image is its 24px thumbnail, a stored file its name as a link, a link the site's name with the outside mark, a value that is neither
 * muted text, and no value a dash. A row of a table has no room for the record page's card. Every other column draws as its field's own display.
 */
export function InlineCell({ field, value }: { field: SchemaField; value: unknown }) {
  if (field.kind === "file" || field.kind === "image") return <CellDisplay field={field} value={value} badges={undefined} />;
  const { Display } = rendererFor(field);
  return <Display field={field} value={value} badges={undefined} />;
}
