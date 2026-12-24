import type { ReactNode } from "react";
import { Icon } from "@/components/icon";
import { Label } from "@/components/ui/label";
import { NEEDS_ATTENTION } from "@/features/records/focus-attention";
import type { SchemaField } from "@/lib/api-types";
import { cn } from "@/lib/utils";

export const helpId = (id: string) => `${id}-help`;
export const errorId = (id: string) => `${id}-error`;

interface Props {
  field: SchemaField;
  id: string;
  errors: string[];
  /** Extra guidance the control itself knows (the viewer's time zone), shown with the schema's own help. */
  hint?: string | undefined;
  readOnly?: boolean;
  children: ReactNode;
}

/** A field's label, required marker, control, help and per-field errors; the one place those are laid out. */
export function FieldShell({ field, id, errors, hint, readOnly = false, children }: Props) {
  const help = [field.help, hint].filter(Boolean).join(" ");
  return (
    <div className="space-y-1.5" {...(errors.length > 0 && { [NEEDS_ATTENTION]: "" })}>
      <Label htmlFor={id} className="flex items-center gap-1.5">
        {field.label}
        {field.required && !readOnly && (
          <span className="text-destructive" aria-hidden="true">
            *
          </span>
        )}
        {readOnly && (
          <span className="inline-flex items-center gap-1 rounded-md border border-border px-1.5 py-0.5 text-xs font-normal text-muted-foreground">
            <Icon name="lock" className="size-3" />
            Read-only
          </span>
        )}
      </Label>
      {children}
      {help && (
        <p id={helpId(id)} className="text-xs text-muted-foreground">
          {help}
        </p>
      )}
      {errors.length > 0 && (
        <p id={errorId(id)} role="alert" className={cn("text-xs font-medium text-destructive")}>
          {errors.join(" ")}
        </p>
      )}
    </div>
  );
}

/** The `aria-describedby` for a control: its help and its errors, whichever exist. */
export function describedByFor(id: string, field: SchemaField, hint: string | undefined, errors: string[]): string | undefined {
  const ids = [(field.help || hint) && helpId(id), errors.length > 0 && errorId(id)].filter(Boolean);
  return ids.length > 0 ? ids.join(" ") : undefined;
}
