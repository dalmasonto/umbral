import type { FileDescriptor, FileValue, RecordRef, SchemaField } from "@/lib/api-types";
import { parseTemporal } from "@/lib/format";
import { isFileLink, isInvalidFile } from "@/lib/file-value";
import { isRecordRef } from "@/lib/record-ref";

/**
 * Between what the API sends and what a form control holds. The form keeps text in text (a number being typed is
 * "1." for a moment, not 1), keeps relations as the links the server named (so a chosen row keeps its label), and
 * keeps a datetime as the local wall-clock string `<input type="datetime-local">` speaks. Each direction is a pure
 * function, so the whole save path is testable without rendering anything.
 */

/**
 * A file chosen in the form and not sent yet (it goes with the record, on Save). `replaces` is what the field held
 * before it was chosen (a stored file, a link, or a value that was neither), so "Remove" on the chosen file puts that
 * back. `problem` is why it cannot be saved, worked out when it was chosen (too large, the wrong type), or null.
 */
export interface PickedFile {
  picked: File;
  replaces: FileValue | null;
  problem: string | null;
}

/** A stored file, a link or a value that is neither, which the person removed. It stays on the record until Save; Undo puts `removed` back. */
export interface RemovedFile {
  removed: FileValue;
}

/**
 * A link given in the form and not saved yet (it goes with the record, on Save, like a chosen file). `link` is the text exactly as typed: the
 * record keeps it as it is. `replaces` is what the field held before, so removing the given link puts that back.
 */
export interface GivenLink {
  link: string;
  replaces: FileValue | null;
}

/** A field's value as the form holds it. */
export type FormValue = string | boolean | null | RecordRef | RecordRef[] | Array<string | number | boolean> | FileValue | PickedFile | RemovedFile | GivenLink;

export const isPickedFile = (value: unknown): value is PickedFile =>
  typeof value === "object" && value !== null && (value as PickedFile).picked instanceof File;

export const isRemovedFile = (value: unknown): value is RemovedFile =>
  typeof value === "object" && value !== null && !isPickedFile(value) && typeof (value as RemovedFile).removed === "object" && (value as RemovedFile).removed !== null;

export const isGivenLink = (value: unknown): value is GivenLink =>
  typeof value === "object" && value !== null && !isPickedFile(value) && typeof (value as GivenLink).link === "string";

/** A stored file, as the server describes it. */
export const isStoredFile = (value: unknown): value is FileDescriptor =>
  typeof value === "object" && value !== null && typeof (value as FileDescriptor).key === "string" && typeof (value as FileDescriptor).filename === "string" && typeof (value as FileDescriptor).url === "string";

export { isFileLink, isInvalidFile };

/** What identifies a value a file column held, so "the same one" does not depend on the object it arrived in. */
const fileIdentity = (value: FileValue): string => (isFileLink(value) ? `link:${value.url}` : isInvalidFile(value) ? `invalid:${value.value}` : `file:${(value as FileDescriptor).key}`);

/**
 * `value: undefined` means "leave this field out of the request" (an empty field the server should default).
 * `file` is a file to send as its own part of the request instead of a value in the JSON body.
 */
export type Converted = { ok: true; value: unknown; file?: File } | { ok: false; message: string };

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
      // A stored file, a link, or a value that is neither: each is what the server sent, kept as it came.
      return api !== null && typeof api === "object" ? (api as FileValue) : null;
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
      // A chosen file travels as its own part of the request; a removed one is `null` in the body, which the server
      // reads as "clear it". A stored file that was not touched is left out, so it is never rewritten.
      // A link given is the plain string in the body, in place of a file part; the record keeps it as typed. Anything else untouched (a stored
      // file, a link, a value that is neither) is left out, so it is never rewritten: saving without touching the field leaves the value alone.
      if (isPickedFile(form)) return { ok: true, value: undefined, file: form.picked };
      if (isGivenLink(form)) return { ok: true, value: form.link };
      if (isRemovedFile(form)) return { ok: true, value: null };
      return { ok: true, value: undefined };
    case "password":
      // An empty password is never sent, on create or on edit: the server refuses "" (422) and an absent key leaves
      // the stored password alone, which is what an untouched or cancelled field means.
      return { ok: true, value: form === "" || form === null || form === undefined ? undefined : form };
    default:
      return { ok: true, value: form === "" || form === null || form === undefined ? (field.nullable ? null : "") : form };
  }
}

/** Whether two form values are the same thing to the user: relations by identity and files by key, not by object reference. */
export function sameFormValue(a: FormValue | undefined, b: FormValue | undefined): boolean {
  if (a === b) return true;
  if (isPickedFile(a) || isPickedFile(b)) return isPickedFile(a) && isPickedFile(b) && a.picked === b.picked;
  if (isGivenLink(a) || isGivenLink(b)) return isGivenLink(a) && isGivenLink(b) && a.link === b.link;
  if (isRemovedFile(a) || isRemovedFile(b)) return isRemovedFile(a) && isRemovedFile(b) && fileIdentity(a.removed) === fileIdentity(b.removed);
  if (isStoredFile(a) && isStoredFile(b)) return a.key === b.key;
  if (isFileLink(a) && isFileLink(b)) return a.url === b.url;
  if (isInvalidFile(a) && isInvalidFile(b)) return a.value === b.value;
  if (Array.isArray(a) && Array.isArray(b)) {
    return a.length === b.length && a.every((item, i) => sameFormValue(item as FormValue, b[i] as FormValue));
  }
  if (isRecordRef(a) && isRecordRef(b)) return String(a.id) === String(b.id) && a.table === b.table;
  return false;
}
