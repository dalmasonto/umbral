import { Link } from "react-router";
import { Icon } from "@/components/icon";
import { rendererFor } from "@/features/records/fields/registry";
import { HistoryBlock } from "@/features/records/history";
import { InlinePreview } from "@/features/records/inlines/inline-preview";
import type { ModelSchema, RecordDoc, SchemaField } from "@/lib/api-types";
import { paths } from "@/lib/links";
import { cn } from "@/lib/utils";
import { inProse } from "@/lib/text";
import { columnOverride } from "@/features/models/column-overrides";

/** Everything on a record the viewer can see, in declared order: the key is the record's name, not a field. */
export function previewFields(schema: ModelSchema, doc: RecordDoc): SchemaField[] {
  return schema.fields.filter(
    (field) => !field.primary_key && field.name !== schema.password_field && (field.name in doc.record || field.name in doc.m2m),
  );
}

/**
 * A record read-only. Every value is drawn by its field's Display renderer (the same registry as the edit form), and
 * every relation on screen is a link: related records open in their own Sheet, and reverse relations open that
 * model's list filtered to this record.
 */
export function RecordPreview({ schema, doc, onViewHistory }: { schema: ModelSchema; doc: RecordDoc; onViewHistory: () => void }) {
  const fields = previewFields(schema, doc);
  const inlines = doc.inlines ?? [];
  // A reverse relation that is also an inline is already shown as its table: do not list it twice.
  const otherRelations = doc.reverse.filter((relation) => !inlines.some((spec) => spec.model === relation.table && spec.fk_field === relation.field));
  return (
    <div className="space-y-8">
      <dl className="grid grid-cols-1 gap-x-8 gap-y-4 text-sm sm:grid-cols-2">
        {fields.map((field) => {
          const { Display, wide } = rendererFor(field);
          return (
            <div key={field.name} className={cn("min-w-0", wide && "sm:col-span-2")}>
              <dt className="text-muted-foreground">{field.label}</dt>
              <dd className="mt-0.5 min-w-0 text-foreground">
                {columnOverride(schema.table, field.name, doc.record[field.name]) ?? (
                  <Display field={field} value={field.kind === "m2m" ? doc.m2m[field.name] : doc.record[field.name]} badges={schema.badges[field.name]} />
                )}
              </dd>
            </div>
          );
        })}
      </dl>

      {(inlines.length > 0 || otherRelations.length > 0) && (
        <section aria-labelledby="record-related" className="space-y-3">
          <h3 id="record-related" className="text-sm font-medium">
            Related
          </h3>
          {inlines.map((spec) => (
            <InlinePreview key={spec.model} spec={spec} parentId={String(doc.record[doc.pk])} />
          ))}
          <ul className="space-y-2">
            {otherRelations.map((relation) => (
              <li key={`${relation.table}.${relation.field}`}>
                <Link
                  to={paths.related(relation.table, relation.field, String(doc.record[doc.pk]))}
                  className="flex items-center justify-between gap-2 rounded-md border border-border px-3 py-2 text-sm hover:bg-accent"
                >
                  <span className="font-medium">
                    {relation.label}
                    {relation.count !== null && <span className="ml-1.5 font-normal tabular-nums text-muted-foreground">{relation.count}</span>}
                  </span>
                  <span className="flex items-center gap-1 text-muted-foreground">
                    View {inProse(relation.label)} for this {inProse(schema.label_singular ?? "record")}
                    <Icon name="chevron-right" className="size-3.5" />
                  </span>
                </Link>
              </li>
            ))}
          </ul>
        </section>
      )}

      {/* What was done to this record, newest first: read through the record's own History, which needs only `view`. */}
      {doc.perms.view && <HistoryBlock table={schema.table} id={String(doc.record[doc.pk])} audited={schema.audited} onViewAll={onViewHistory} />}
    </div>
  );
}
