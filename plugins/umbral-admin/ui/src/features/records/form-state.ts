import { ApiError } from "@/lib/api";
import type { ModelSchema, RecordDoc, SchemaField } from "@/lib/api-types";
import { emptyFormValue, isPickedFile, sameFormValue, toApiValue, toFormValue, type FormValue } from "@/features/records/field-codecs";

export type FormValues = Record<string, FormValue>;

/**
 * The stored password hash, which is never edited as a plain field. The write-only "password" entry that stands for
 * it in the schema is a different thing: it is how the hash gets set, so it is not this column even if it shares
 * the name.
 */
const isHashColumn = (schema: ModelSchema, field: SchemaField) => field.name === schema.password_field && !field.write_only;

/** Whether the form is making a record or changing one that exists: a `noedit` column is an input in the first and read-only in the second. */
export type FormMode = "create" | "edit";

/** Whether a field is read-only in this mode. A server that does not say (`readonly_on_create` absent) means the same as `readonly`. */
export const isReadonlyIn = (field: SchemaField, mode: FormMode): boolean => (mode === "create" ? (field.readonly_on_create ?? field.readonly) : field.readonly);

/** The fields a person fills in: in the form, not read-only in this mode, not the primary key, and not the stored password hash. */
export function editableFields(schema: ModelSchema, mode: FormMode = "edit"): SchemaField[] {
  return schema.fields.filter((field) => field.in_form && !isReadonlyIn(field, mode) && !field.primary_key && !isHashColumn(schema, field));
}

/**
 * Everything on the record the form does not edit but the viewer should still see: read-only and non-form columns
 * (created/updated stamps), minus the key, minus anything the server withheld (a secret column is not in the record).
 */
export function readOnlyFields(schema: ModelSchema, doc: RecordDoc): SchemaField[] {
  const editable = new Set(editableFields(schema).map((field) => field.name));
  return schema.fields.filter(
    (field) =>
      !editable.has(field.name) &&
      !field.primary_key &&
      !isHashColumn(schema, field) &&
      (field.name in doc.record || field.name in doc.m2m),
  );
}

/**
 * What each editable field holds when the form opens: the saved record's values, or the schema's defaults for a new one, with the columns a list
 * filtered by one value started filled in (`prefill`, for a new record only).
 */
export function initialValues(schema: ModelSchema, doc: RecordDoc | null, prefill: FormValues = {}): FormValues {
  const values: FormValues = {};
  for (const field of editableFields(schema, doc ? "edit" : "create")) {
    values[field.name] = doc ? toFormValue(field, doc.record[field.name], doc.m2m[field.name]) : (prefill[field.name] ?? emptyFormValue(field));
  }
  return values;
}

export function changedFields(fields: SchemaField[], initial: FormValues, values: FormValues): SchemaField[] {
  return fields.filter((field) => !sameFormValue(initial[field.name], values[field.name]));
}

export interface Payload {
  body: Record<string, unknown>;
  /** Files chosen in the form, by the field they belong to. They are sent as parts of the request, not in `body`. */
  files: Record<string, File>;
  /** Fields whose text could not be turned into a value (invalid JSON, a date that is not one): nothing is sent. */
  errors: Record<string, string[]>;
}

/**
 * The request body. An existing record sends only what changed (so an untouched field, including one this form can
 * not edit faithfully, is never rewritten); a new one sends every field that has a value. A field the server should
 * default (empty, required, no value to send) is left out rather than sent as a made-up empty.
 */
export function buildPayload(schema: ModelSchema, initial: FormValues, values: FormValues, creating: boolean): Payload {
  const fields = creating ? editableFields(schema, "create") : changedFields(editableFields(schema, "edit"), initial, values);
  const body: Record<string, unknown> = {};
  const files: Record<string, File> = {};
  const errors: Record<string, string[]> = {};
  for (const field of fields) {
    const converted = toApiValue(field, values[field.name]);
    if (!converted.ok) errors[field.name] = [converted.message];
    else if (converted.file) files[field.name] = converted.file;
    else if (converted.value !== undefined) body[field.name] = converted.value;
  }
  return { body, files, errors };
}

/** Whether a chosen file was refused the moment it was chosen (too large, the wrong type): Save waits until it is replaced or removed. */
export function hasRefusedFile(fields: SchemaField[], values: FormValues): boolean {
  return fields.some((field) => {
    const value = values[field.name];
    return (field.kind === "file" || field.kind === "image") && isPickedFile(value) && value.problem !== null;
  });
}

export interface ServerErrors {
  byField: Record<string, string[]>;
  /** Messages about the record as a whole, plus any about a field this form does not show, each naming the field. */
  general: string[];
}

/** A 422 split into what belongs under a control and what belongs at the top of the form. Nothing is dropped. */
export function sortServerErrors(error: ApiError, shown: SchemaField[]): ServerErrors {
  const names = new Set(shown.map((field) => field.name));
  const byField: Record<string, string[]> = {};
  const general = [...error.nonField];
  for (const [name, messages] of Object.entries(error.fields)) {
    // Messages about inline rows are placed on their rows by `sortInlineErrors`, not listed again here.
    if (name.startsWith("inlines.")) continue;
    if (names.has(name)) byField[name] = messages;
    else general.push(...messages.map((message) => `${name}: ${message}`));
  }
  const hasInlineErrors = Object.keys(error.fields).some((name) => name.startsWith("inlines."));
  if (general.length === 0 && Object.keys(byField).length === 0 && !hasInlineErrors) general.push(error.message);
  return { byField, general };
}
