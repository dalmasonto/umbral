import { useId, type ReactNode } from "react";
import { Icon } from "@/components/icon";
import { describedByFor, FieldShell } from "@/features/records/fields/field-shell";
import { ATTENTION_SUMMARY } from "@/features/records/focus-attention";
import { rendererFor } from "@/features/records/fields/registry";
import type { FormValue } from "@/features/records/field-codecs";
import { readOnlyFields, type FormValues, type ServerErrors } from "@/features/records/form-state";
import type { ModelSchema, RecordDoc, SchemaField } from "@/lib/api-types";
import { cn } from "@/lib/utils";

const ZONE = Intl.DateTimeFormat().resolvedOptions().timeZone;
/** A `noedit` column on the create form says it can be given a value now and never again: the server's own sentence, shortened to a hint. */
const hintFor = (field: SchemaField, creating: boolean) =>
  field.kind === "datetime-local" ? `Your time zone: ${ZONE}.` : creating && field.readonly && !field.readonly_on_create ? "Cannot be changed after it is created." : undefined;

interface Props {
  formId: string;
  schema: ModelSchema;
  doc: RecordDoc | null;
  fields: SchemaField[];
  values: FormValues;
  onChange: (name: string, value: FormValue) => void;
  errors: ServerErrors;
  disabled: boolean;
  onSubmit: () => void;
  /** Rendered after the fields and before the read-only details: the inline tables. */
  children?: ReactNode;
}

/**
 * The record's form, generated from the schema: one control per field in declared order, chosen by the field's
 * kind (or its named widget). Errors from the server sit under the control they belong to; what does not belong
 * to a visible control is listed at the top, so nothing the server said is dropped.
 */
export function RecordForm({ formId, schema, doc, fields, values, onChange, errors, disabled, onSubmit, children }: Props) {
  const uid = useId();
  const readOnly = doc ? readOnlyFields(schema, doc) : [];
  const creating = doc === null;
  // How many fields the server refused: the summary counts them, and each one's message sits under its own control.
  const failing = Object.values(errors.byField).filter((messages) => messages.length > 0).length;
  return (
    <form
      id={formId}
      noValidate
      onSubmit={(event) => {
        event.preventDefault();
        onSubmit();
      }}
      className="space-y-6"
    >
      {(failing > 0 || errors.general.length > 0) && (
        <div role="alert" tabIndex={-1} {...{ [ATTENTION_SUMMARY]: "" }} className="flex gap-2 rounded-md border border-destructive/30 bg-destructive/10 p-3 text-sm outline-none">
          <Icon name="circle-alert" className="mt-0.5 size-4 shrink-0 text-destructive" />
          <div className="space-y-0.5">
            {failing > 0 && <p className="font-medium text-foreground">{failing === 1 ? "1 field needs attention" : `${failing} fields need attention`}</p>}
            {errors.general.length > 0 && (
              <ul className={failing > 0 ? "space-y-0.5 text-muted-foreground" : "space-y-0.5 text-destructive"}>
                {errors.general.map((message) => (
                  <li key={message}>{message}</li>
                ))}
              </ul>
            )}
          </div>
        </div>
      )}

      <div className="grid grid-cols-1 gap-x-5 gap-y-5 sm:grid-cols-2">
        {fields.map((field) => {
          const { Edit, wide } = rendererFor(field);
          const id = `${uid}-${field.name}`;
          const fieldErrors = errors.byField[field.name] ?? [];
          const hint = hintFor(field, creating);
          // A write-only field is required on create only: saving an existing record without it keeps what is stored.
          const shown = field.write_only && !creating && field.required ? { ...field, required: false } : field;
          return (
            <div key={field.name} className={cn(wide && "sm:col-span-2")}>
              <FieldShell field={shown} id={id} errors={fieldErrors} hint={hint}>
                <Edit
                  field={field}
                  value={values[field.name] ?? null}
                  onChange={(value) => onChange(field.name, value)}
                  id={id}
                  invalid={fieldErrors.length > 0}
                  describedBy={describedByFor(id, field, hint, fieldErrors)}
                  disabled={disabled}
                  table={schema.table}
                  creating={creating}
                />
              </FieldShell>
            </div>
          );
        })}
      </div>

      {children}

      {doc && readOnly.length > 0 && (
        <dl className="grid grid-cols-1 gap-x-5 gap-y-3 border-t border-border pt-4 text-sm sm:grid-cols-2">
          {readOnly.map((field) => {
            const { Display, wide } = rendererFor(field);
            return (
              <div key={field.name} className={cn(wide && "sm:col-span-2")}>
                <dt className="flex items-center gap-1.5 text-muted-foreground">
                  {field.label}
                  <Icon name="lock" className="size-3" aria-label="Read-only" role="img" />
                </dt>
                <dd className="mt-0.5">
                  <Display field={field} value={field.kind === "m2m" ? doc.m2m[field.name] : doc.record[field.name]} badges={schema.badges[field.name]} locked />
                </dd>
              </div>
            );
          })}
        </dl>
      )}
    </form>
  );
}
