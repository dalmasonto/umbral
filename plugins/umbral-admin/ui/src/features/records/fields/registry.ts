import type { SchemaField } from "@/lib/api-types";
import { FileEdit } from "@/features/records/fields/file-edit";
import { BoolDisplay, CellDisplay, CodeDisplay, FileDisplay, ManyToManyDisplay, MultiSelectDisplay, TextDisplay } from "@/features/records/fields/displays";
import {
  BoolEdit,
  CodeEdit,
  DateEdit,
  DateTimeEdit,
  MultiSelectEdit,
  NumberEdit,
  SelectEdit,
  TextEdit,
  TextareaEdit,
  TimeEdit,
} from "@/features/records/fields/edit-controls";
import { JsonDisplay, JsonEdit } from "@/features/records/fields/json-edit";
import { MarkdownDisplay, MarkdownEdit } from "@/features/records/fields/markdown-edit";
import { PasswordDisplay, PasswordEdit } from "@/features/records/fields/password-edit";
import { FkEdit, ManyToManyEdit } from "@/features/records/fields/relation-edit";
import type { FieldRenderer } from "@/features/records/fields/types";

/**
 * How each kind of field is shown and edited. A field names its kind (`text`, `fk`, `json`...); a model can also
 * name a custom editor with `#[umbral(widget = "...")]`, which is looked up here first. Adding an editor is adding
 * an entry: nothing else in the form changes.
 */
export const FIELD_RENDERERS: Record<string, FieldRenderer> = {
  text: { Edit: TextEdit, Display: TextDisplay },
  textarea: { Edit: TextareaEdit, Display: TextDisplay, wide: true },
  number: { Edit: NumberEdit, Display: CellDisplay },
  bool: { Edit: BoolEdit, Display: BoolDisplay },
  date: { Edit: DateEdit, Display: CellDisplay },
  "datetime-local": { Edit: DateTimeEdit, Display: CellDisplay },
  time: { Edit: TimeEdit, Display: CellDisplay },
  select: { Edit: SelectEdit, Display: CellDisplay },
  multiselect: { Edit: MultiSelectEdit, Display: MultiSelectDisplay },
  fk: { Edit: FkEdit, Display: CellDisplay },
  m2m: { Edit: ManyToManyEdit, Display: ManyToManyDisplay, wide: true },
  json: { Edit: JsonEdit, Display: JsonDisplay, wide: true },
  markdown: { Edit: MarkdownEdit, Display: MarkdownDisplay, wide: true },
  code: { Edit: CodeEdit, Display: CodeDisplay, wide: true },
  // A rich-text field holds HTML. It is edited and shown as its source: rendering it would need an HTML
  // sanitizer on the page, which is its own piece of work (gaps8 #56).
  rte: { Edit: CodeEdit, Display: CodeDisplay, wide: true },
  file: { Edit: FileEdit, Display: FileDisplay, wide: true },
  image: { Edit: FileEdit, Display: FileDisplay, wide: true },
  // Write-only: edited with a closed "Change password" control, never filled in, never shown.
  password: { Edit: PasswordEdit, Display: PasswordDisplay },
};

const warned = new Set<string>();
function warnOnce(key: string, message: string) {
  if (warned.has(key)) return;
  warned.add(key);
  console.warn(`umbral admin: ${message}`);
}

/** The renderer for a field: its named widget if one is registered, else its kind, else plain text (and say so). */
export function rendererFor(field: SchemaField): FieldRenderer {
  if (field.widget) {
    const custom = FIELD_RENDERERS[field.widget];
    if (custom) return custom;
    warnOnce(`widget:${field.widget}`, `"${field.name}" asks for the widget "${field.widget}", which is not registered; using its ${field.kind} editor.`);
  }
  const byKind = FIELD_RENDERERS[field.kind];
  if (byKind) return byKind;
  warnOnce(`kind:${field.kind}`, `"${field.name}" has the field kind "${field.kind}", which has no editor; showing it as text.`);
  return FIELD_RENDERERS["text"] as FieldRenderer;
}
