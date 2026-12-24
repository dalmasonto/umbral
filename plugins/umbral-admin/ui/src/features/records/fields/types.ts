import type { ComponentType } from "react";
import type { BadgeSpec, SchemaField } from "@/lib/api-types";
import type { FormValue } from "@/features/records/field-codecs";

export interface EditProps {
  field: SchemaField;
  value: FormValue;
  onChange: (value: FormValue) => void;
  /** The DOM id the field's label points at. */
  id: string;
  invalid: boolean;
  /** The id of the element holding this field's help and error text, so a screen reader reads it with the control. */
  describedBy: string | undefined;
  disabled: boolean;
  /** The model being edited: relation pickers ask `/models/{table}/{field}/options`. */
  table: string;
  /** The record is being created. A write-only field has nothing stored to keep then, so it is simply open. */
  creating: boolean;
}

export interface DisplayProps {
  field: SchemaField;
  /** The API's value for the field (for a many-to-many field, the record's list of links). */
  value: unknown;
  badges: Record<string, BadgeSpec> | undefined;
  /** The viewer may not change this value: a display with an action (a file's Download) leaves the action out. */
  locked?: boolean;
}

/** How a field is shown read-only (`Display`) and edited (`Edit`). Registered by `kind`, or by a schema `widget` name. */
export interface FieldRenderer {
  Edit: ComponentType<EditProps>;
  Display: ComponentType<DisplayProps>;
  /** Takes the whole row of the form grid instead of half of it. */
  wide?: boolean;
}
