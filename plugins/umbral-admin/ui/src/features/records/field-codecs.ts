import type { FileDescriptor, RecordRef, SchemaField } from "@/lib/api-types";
import { parseTemporal } from "@/lib/format";
import { isRecordRef } from "@/lib/record-ref";

/**
 * Between what the API sends and what a form control holds. The form keeps text in text (a number being typed is
 * "1." for a moment, not 1), keeps relations as the links the server named (so a chosen row keeps its label), and
 * keeps a datetime as the local wall-clock string `<input type="datetime-local">` speaks. Each direction is a pure
 * function, so the whole save path is testable without rendering anything.
 */

/** A field's value as the form holds it. */
export type FormValue = string | boolean | null | RecordRef | RecordRef[] | Array<string | number | boolean> | FileDescriptor;

/** `value: undefined` means "leave this field out of the request" (an empty field the server should default). */
export type Converted = { ok: true; value: unknown } | { ok: false; message: string };

const pad = (n: number) => String(n).padStart(2, "0");

/** `2026-12-19T06:12:04Z` → `2026-12-19T09:12` in the viewer's zone, which is the zone the list shows it in. */
function toLocalInput(raw: unknown): string {
  const date = parseTemporal(raw, "datetime");
  if (!date) return "";
  return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())}T${pad(date.getHours())}:${pad(date.getMinutes())}`;
}

export function toFormValue(field: SchemaField, api: unknown, m2m?: RecordRef[]): FormValue {
  switch (field.kind) {
    case "bool":
      return typeof api === "boolean" ? api : null;
    case "number":
      return api === null || api === undefined ? "" : String(api);
    case "date":
      return typeof api === "string" ? api.slice(0, 10) : "";
    case "time":
      return typeof api === "string" ? api : "";
    case "datetime-local":
      return toLocalInput(api);
    case "select":
      return api === null || api === undefined ? "" : String(api);
    case "multiselect":
      return Array.isArray(api) ? (api as Array<string | number | boolean>) : [];
    case "fk":
      if (isRecordRef(api)) return api;
      return api === null || api === undefined || !field.relation
        ? null
        : { id: api as string | number, table: field.relation.table, label: null };
    case "m2m":
      return m2m ?? [];
    case "json":
      return api === null || api === undefined ? "" : JSON.stringify(api, null, 2);
    case "file":
    case "image":
      return api !== null && typeof api === "object" ? (api as FileDescriptor) : null;
    case "password":
      // Write-only: there is never a value to load, whatever the record happens to hold under the name.
      return "";
    default:
      if (api === null || api === undefined) return "";
      return typeof api === "string" ? api : typeof api === "object" ? JSON.stringify(api) : String(api);
  }
}

/** The empty value of a field: what a blank form starts from when the schema has no default for it. */
export function emptyFormValue(field: SchemaField): FormValue {
  return toFormValue(field, field.default ?? null, []);
}

export function toApiValue(field: SchemaField, form: FormValue | undefined): Converted {
  const empty = field.nullable ? null : undefined;
  switch (field.kind) {
    case "bool":
      return { ok: true, value: typeof form === "boolean" ? form : empty };
    case "number": {
      if (form === "" || form === null || form === undefined) return { ok: true, value: empty };
      const parsed = Number(String(form));
      return Number.isNaN(parsed) ? { ok: false, message: "Enter a number." } : { ok: true, value: parsed };
    }
    case "date":
    case "time":
      return { ok: true, value: form === "" || form === null || form === undefined ? empty : form };
    case "datetime-local": {
      if (form === "" || form === null || form === undefined) return { ok: true, value: empty };
      const date = new Date(String(form));
      return Number.isNaN(date.getTime()) ? { ok: false, message: "Enter a valid date and time." } : { ok: true, value: date.toISOString() };
    }
    case "select": {
      if (form === "" || form === null || form === undefined) return { ok: true, value: empty };
      // Choices can be numbers or booleans; the control holds their text, so give back the typed original.
      const choice = field.choices.find((c) => String(c.value) === form);
      return { ok: true, value: choice ? choice.value : form };
    }
    case "multiselect":
      return { ok: true, value: Array.isArray(form) ? form : [] };
    case "fk":
      return { ok: true, value: isRecordRef(form) ? form.id : empty };
    case "m2m":
      return { ok: true, value: Array.isArray(form) ? form.filter(isRecordRef).map((ref) => ref.id) : [] };
    case "json": {
      if (typeof form !== "string" || form.trim() === "") return { ok: true, value: empty };
      try {
        return { ok: true, value: JSON.parse(form) as unknown };
      } catch (error) {
        return { ok: false, message: `Not valid JSON: ${error instanceof Error ? error.message : "could not parse"}.` };
      }
    }
    case "file":
    case "image":
      // Uploads are not part of the JSON record contract yet (gaps8): a stored file is shown, never rewritten.
      return { ok: true, value: undefined };
    case "password":
      // An empty password is never sent, on create or on edit: the server refuses "" (422) and an absent key leaves
      // the stored password alone, which is what an untouched or cancelled field means.
      return { ok: true, value: form === "" || form === null || form === undefined ? undefined : form };
    default:
      return { ok: true, value: form === "" || form === null || form === undefined ? (field.nullable ? null : "") : form };
  }
}

/** Whether two form values are the same thing to the user: relations by identity, not by object reference. */
export function sameFormValue(a: FormValue | undefined, b: FormValue | undefined): boolean {
  if (a === b) return true;
  if (Array.isArray(a) && Array.isArray(b)) {
    return a.length === b.length && a.every((item, i) => sameFormValue(item as FormValue, b[i] as FormValue));
  }
  if (isRecordRef(a) && isRecordRef(b)) return String(a.id) === String(b.id) && a.table === b.table;
  return false;
}
