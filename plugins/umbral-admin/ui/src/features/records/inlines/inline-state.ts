import { ApiError } from "@/lib/api";
import type { InlineSpec, SchemaField } from "@/lib/api-types";
import { emptyFormValue, sameFormValue, toApiValue, toFormValue } from "@/features/records/field-codecs";
import { isReadonlyIn, type FormMode } from "@/features/records/form-state";
import type { FormValues } from "@/features/records/form-state";

/** One child row in the form. `id` is null until it is saved; `deleted` marks a saved row to remove on Save. */
export interface InlineRow {
  /** Stable across edits and re-orders, so React and the server's per-row errors can find the row again. */
  key: string;
  id: string | null;
  values: FormValues;
  /** What the server sent, for the columns the form shows but does not edit (and for a viewer who may not change rows). */
  raw: Record<string, unknown>;
  deleted: boolean;
}

/** Every inline's rows, by the child's table. */
export type InlineValues = Record<string, InlineRow[]>;

/** The columns shown for an inline: the child's fields, minus its key and the foreign key back to the parent. */
export function inlineColumns(spec: InlineSpec): SchemaField[] {
  return spec.fields.filter((field) => !field.primary_key && field.name !== spec.fk_field);
}

/** The columns a person can edit; the rest are shown read-only. */
export function editableInlineColumns(spec: InlineSpec, mode: FormMode = "edit"): SchemaField[] {
  // A write-only field (a password) is written through the record's own body; the inline payload has no contract for
  // one, so it is not offered here (gaps8 #57). A file is the same: the multipart write names a file part by the record's own
  // field, so a child row has no way to carry one, and its stored file is shown read-only instead (gaps8 #111).
  return inlineColumns(spec).filter(
    (field) =>
      field.in_form && !isReadonlyIn(field, mode) && !field.write_only && field.kind !== "file" && field.kind !== "image" && !spec.readonly_fields.includes(field.name),
  );
}

export const isEditableInline = (spec: InlineSpec) => spec.perms.change || spec.perms.add;

/**
 * The file or image columns a NEW row of this inline must fill in: required, and a person is meant to fill them (not a column the server fills
 * in, not one the model marks read-only). A child row cannot carry a file (gaps8 #111), so a new row of such an inline can never be valid here.
 */
export function requiredFileColumns(spec: InlineSpec): SchemaField[] {
  return inlineColumns(spec).filter(
    (field) =>
      (field.kind === "file" || field.kind === "image") && field.required && field.in_form && !isReadonlyIn(field, "create") && !spec.readonly_fields.includes(field.name),
  );
}

/** Whether the editor offers new rows: the viewer may add them, and a new row can be completed here (no required picture or file to give it). */
export const canAddInlineRows = (spec: InlineSpec) => spec.perms.add && requiredFileColumns(spec).length === 0;

function rowFrom(spec: InlineSpec, raw: Record<string, unknown>): InlineRow {
  const values: FormValues = {};
  for (const field of editableInlineColumns(spec)) values[field.name] = toFormValue(field, raw[field.name]);
  const id = raw["id"];
  return { key: `row:${String(id)}`, id: id === undefined || id === null ? null : String(id), values, raw, deleted: false };
}

let blankCounter = 0;
export function blankRow(spec: InlineSpec): InlineRow {
  const values: FormValues = {};
  // A new row is a create: a `noedit` column is an input on it.
  for (const field of editableInlineColumns(spec, "create")) values[field.name] = emptyFormValue(field);
  return { key: `new:${++blankCounter}`, id: null, values, raw: {}, deleted: false };
}

/** The rows the form opens with: what is saved, plus the blank rows the model asks to offer (when a new row can be added and completed here). */
export function initialInlines(specs: InlineSpec[]): InlineValues {
  const out: InlineValues = {};
  for (const spec of specs) {
    const saved = (spec.rows ?? []).map((raw) => rowFrom(spec, raw));
    const blanks = canAddInlineRows(spec) ? Array.from({ length: spec.extra }, () => blankRow(spec)) : [];
    out[spec.model] = [...saved, ...blanks];
  }
  return out;
}

/** A new row nobody has typed in: it is not sent, so the blank rows offered by `extra` cost nothing if left alone. */
function isUntouchedBlank(spec: InlineSpec, row: InlineRow): boolean {
  if (row.id !== null) return false;
  return editableInlineColumns(spec, "create").every((field) => sameFormValue(row.values[field.name], emptyFormValue(field)));
}

/** Whether anything about the inlines differs from what the form opened with. */
export function inlinesChanged(specs: InlineSpec[], initial: InlineValues, current: InlineValues): boolean {
  return specs.some((spec) => {
    const before = initial[spec.model] ?? [];
    const rows = current[spec.model] ?? [];
    // Removing a row that was never saved (an offered blank, or one just added) leaves nothing to save.
    if (rows.some((row) => row.deleted && row.id !== null)) return true;
    const savedBefore = before.filter((row) => row.id !== null);
    const savedNow = rows.filter((row) => row.id !== null);
    if (savedBefore.length !== savedNow.length) return true;
    if (rows.some((row) => row.id === null && !row.deleted && !isUntouchedBlank(spec, row))) return true;
    return savedNow.some((row) => {
      const original = savedBefore.find((candidate) => candidate.key === row.key);
      return !original || editableInlineColumns(spec).some((field) => !sameFormValue(original.values[field.name], row.values[field.name]));
    });
  });
}

export interface InlinePayload {
  /** `{ "<table>": [rows] }`, or empty when no inline changed. */
  body: Record<string, Array<Record<string, unknown>>>;
  /** The row key each sent entry came from, in order: the server reports errors by position in the array we sent. */
  sent: Record<string, string[]>;
  /** Errors found before sending (invalid JSON in a cell), by row key then field. */
  errors: Record<string, Record<string, string[]>>;
}

/**
 * The inline part of a save: changed saved rows (`{id, changed fields}`), removed saved rows (`{id, _delete: true}`)
 * and new rows that were filled in. Untouched rows are not sent at all.
 */
export function buildInlinePayload(specs: InlineSpec[], initial: InlineValues, current: InlineValues): InlinePayload {
  const out: InlinePayload = { body: {}, sent: {}, errors: {} };
  for (const spec of specs) {
    const columns = editableInlineColumns(spec, "edit");
    const newColumns = editableInlineColumns(spec, "create");
    const entries: Array<Record<string, unknown>> = [];
    const keys: string[] = [];
    for (const row of current[spec.model] ?? []) {
      if (row.id !== null) {
        if (row.deleted) {
          if (spec.can_delete && spec.perms.delete) {
            entries.push({ id: row.raw["id"], _delete: true });
            keys.push(row.key);
          }
          continue;
        }
        const original = (initial[spec.model] ?? []).find((candidate) => candidate.key === row.key);
        const changed = columns.filter((field) => !original || !sameFormValue(original.values[field.name], row.values[field.name]));
        if (changed.length === 0) continue;
        // The id goes back exactly as the server sent it (a number stays a number, a UUID a string).
        const entry: Record<string, unknown> = { id: row.raw["id"] };
        for (const field of changed) {
          const converted = toApiValue(field, row.values[field.name]);
          if (!converted.ok) (out.errors[row.key] ??= {})[field.name] = [converted.message];
          else if (converted.value !== undefined) entry[field.name] = converted.value;
        }
        entries.push(entry);
        keys.push(row.key);
      } else if (!row.deleted && !isUntouchedBlank(spec, row)) {
        const entry: Record<string, unknown> = {};
        for (const field of newColumns) {
          const converted = toApiValue(field, row.values[field.name]);
          if (!converted.ok) (out.errors[row.key] ??= {})[field.name] = [converted.message];
          else if (converted.value !== undefined) entry[field.name] = converted.value;
        }
        entries.push(entry);
        keys.push(row.key);
      }
    }
    if (entries.length > 0) {
      out.body[spec.model] = entries;
      out.sent[spec.model] = keys;
    }
  }
  return out;
}

export interface InlineErrors {
  /** Per row key: messages under a cell (by field) and about the row as a whole. */
  byRow: Record<string, { byField: Record<string, string[]>; row: string[] }>;
}

const INLINE_KEY = /^inlines\.([^.]+)\.(\d+)(?:\.(.+))?$/;

export function isInlineErrorKey(name: string): boolean {
  return name.startsWith("inlines.");
}

/** Sort a 422's `inlines.<table>.<i>[.<field>]` keys onto the rows they were about, using the order they were sent in. */
export function sortInlineErrors(error: ApiError, sent: InlinePayload["sent"]): { errors: InlineErrors; unplaced: string[] } {
  const errors: InlineErrors = { byRow: {} };
  const unplaced: string[] = [];
  for (const [name, messages] of Object.entries(error.fields)) {
    if (!isInlineErrorKey(name)) continue;
    const match = INLINE_KEY.exec(name);
    const rowKey = match ? sent[match[1] ?? ""]?.[Number(match[2])] : undefined;
    if (!match || rowKey === undefined) {
      unplaced.push(...messages.map((message) => `${name}: ${message}`));
      continue;
    }
    const slot = (errors.byRow[rowKey] ??= { byField: {}, row: [] });
    if (match[3]) slot.byField[match[3]] = messages;
    else slot.row.push(...messages);
  }
  return { errors, unplaced };
}

/**
 * What the server said about cells of a row that have no input on it (a stored file is shown, not edited; a column the form does not show),
 * as sentences for the row's own line: "Image: This field is required." A message must never be dropped because the cell it names cannot show
 * it. `drawn` is the names of the cells that do show their own errors.
 */
export function undrawnFieldErrors(spec: InlineSpec, byField: Record<string, string[]>, drawn: ReadonlySet<string>): string[] {
  const labels = new Map(spec.fields.map((field) => [field.name, field.label]));
  return Object.entries(byField)
    .filter(([name]) => !drawn.has(name))
    .map(([name, messages]) => `${labels.get(name) ?? name}: ${messages.join(" ")}`);
}
