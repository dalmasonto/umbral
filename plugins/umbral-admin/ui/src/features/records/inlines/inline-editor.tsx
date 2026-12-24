import { useId, useRef } from "react";
import { Icon } from "@/components/icon";
import { TextLink } from "@/components/entity-link";
import { Button } from "@/components/ui/button";
import { describedByFor, errorId } from "@/features/records/fields/field-shell";
import { rendererFor } from "@/features/records/fields/registry";
import { InlineCell } from "@/features/records/inlines/inline-cell";
import { NEEDS_ATTENTION } from "@/features/records/focus-attention";
import { blankRow, canAddInlineRows, editableInlineColumns, inlineColumns, requiredFileColumns, undrawnFieldErrors, type InlineErrors, type InlineRow } from "@/features/records/inlines/inline-state";
import type { FormValue } from "@/features/records/field-codecs";
import type { FieldKind, InlineSpec } from "@/lib/api-types";
import { paths } from "@/lib/links";
import { cn } from "@/lib/utils";
import { inProse } from "@/lib/text";

interface Props {
  spec: InlineSpec;
  rows: InlineRow[];
  onChange: (rows: InlineRow[]) => void;
  errors: InlineErrors["byRow"];
  disabled: boolean;
  /** The parent's id, to link "Open as a list" to the child rows of this record. Null while the parent is not saved yet. */
  parentId: string | null;
  /** The parent's own singular label in prose case ("membership"), for the sentence an unsaved parent gets. */
  parentLabel: string;
}

/**
 * The least a cell may be squeezed to: a text box keeps 144px and a number box 80px (the cell's 8px padding on both sides is the other 16), so on a phone the table scrolls inside its box rather than
 * leaving "Front view" as "Fr" (every other column kept its width and the text box took what was left, 41px).
 */
const MIN_WIDTH: Partial<Record<FieldKind, string>> = { text: "min-w-40", textarea: "min-w-40", number: "min-w-24" };

/** What a new row of this inline needs and cannot be given here: "a picture" when every such column is an image, else "a file". */
function needsLine(spec: InlineSpec): string {
  return requiredFileColumns(spec).every((field) => field.kind === "image") ? "a picture" : "a file";
}

/**
 * The child rows of a record, edited in a table inside the record's form. Each cell is the field's own editor (the
 * same registry as the parent form). Saved rows can be marked for removal (undoable until Save), new rows are added
 * with the button, and what the server says about a row or a cell is shown on that row or cell.
 */
export function InlineEditor({ spec, rows, onChange, errors, disabled, parentId, parentLabel }: Props) {
  const uid = useId();
  const box = useRef<HTMLDivElement>(null);
  const columns = inlineColumns(spec);
  // A saved row edits what an update may change; a new row is a create, where a `noedit` column is an input too.
  const editableOnSaved = new Set(editableInlineColumns(spec, "edit").map((field) => field.name));
  const editableOnNew = new Set(editableInlineColumns(spec, "create").map((field) => field.name));
  const visible = rows.filter((row) => !(row.id === null && row.deleted));
  const canRemoveSaved = spec.can_delete && spec.perms.delete;
  const setRow = (key: string, patch: Partial<InlineRow>) => onChange(rows.map((row) => (row.key === key ? { ...row, ...patch } : row)));
  /** Focus a control of a row once the row has been redrawn: a microtask runs after React has drawn it (the pressed button is gone with the row's old controls). */
  const focusLater = (attribute: string, key: string) => queueMicrotask(() => [...(box.current?.querySelectorAll<HTMLElement>(`[${attribute}]`) ?? [])].find((element) => element.getAttribute(attribute) === key)?.focus());
  const setValue = (key: string, name: string, value: FormValue) =>
    onChange(rows.map((row) => (row.key === key ? { ...row, values: { ...row.values, [name]: value } } : row)));

  return (
    <div className="space-y-1.5">
      <div className="flex items-center justify-between gap-2">
        <span className="text-sm font-medium">
          {spec.label} <span className="font-normal tabular-nums text-muted-foreground">{rows.filter((row) => row.id !== null && !row.deleted).length}</span>
        </span>
        {parentId !== null && (
          <TextLink to={paths.related(spec.model, spec.fk_field, parentId)} className="text-sm text-muted-foreground">
            Open as a list
          </TextLink>
        )}
      </div>

      {/* `relative`: the labels that only a screen reader sees are absolutely placed, and without a positioned box they sit outside this scroll box and widen the page. */}
      <div ref={box} className="relative overflow-x-auto rounded-md border border-border">
        <table className="w-full text-left text-sm">
          <caption className="sr-only">{spec.label}</caption>
          <thead className="bg-muted/40 text-xs font-medium text-muted-foreground">
            <tr>
              {columns.map((field) => (
                <th key={field.name} scope="col" className="h-9 px-3 font-medium">
                  {field.label}
                </th>
              ))}
              <th scope="col" className="h-9 w-10 px-2">
                <span className="sr-only">Remove</span>
              </th>
            </tr>
          </thead>
          <tbody>
            {visible.length === 0 && (
              <tr className="border-t border-border">
                <td colSpan={columns.length + 1} className="px-3 py-3 text-muted-foreground">
                  None yet.
                </td>
              </tr>
            )}
            {visible.map((row, index) => {
              const rowErrors = errors[row.key];
              const mayEdit = row.id === null ? spec.perms.add : spec.perms.change;
              const name = `${spec.label_singular} ${index + 1}`;
              // A cell with an input shows its own errors. What the server said about any other cell (a stored file is shown, not edited) is said on the row's own line.
              const hasInput = (field: { name: string }) => (row.id === null ? editableOnNew : editableOnSaved).has(field.name) && mayEdit;
              const rowMessages = rowErrors
                ? [...rowErrors.row, ...undrawnFieldErrors(spec, rowErrors.byField, new Set(columns.filter(hasInput).map((field) => field.name)))]
                : [];
              if (row.deleted) {
                return (
                  <tr key={row.key} className="border-t border-border bg-destructive/5">
                    <td colSpan={columns.length} className="px-3 py-2 text-muted-foreground line-through">
                      {name} will be removed when you save.
                    </td>
                    <td className="px-2 py-1.5">
                      <Button
                        type="button"
                        variant="ghost"
                        size="sm"
                        disabled={disabled}
                        data-inline-undo={row.key}
                        onClick={() => {
                          setRow(row.key, { deleted: false });
                          // Back to the row it was: the focus goes to that row's Remove, as Remove gave it to Undo.
                          focusLater("data-inline-remove", row.key);
                        }}
                      >
                        Undo
                      </Button>
                    </td>
                  </tr>
                );
              }
              return [
                <tr key={row.key} className="border-t border-border align-top">
                  {columns.map((field) => {
                    const { Edit } = rendererFor(field);
                    const id = `${uid}-${row.key}-${field.name}`;
                    const cellErrors = rowErrors?.byField[field.name] ?? [];
                    return (
                      <td key={field.name} className={cn("px-2 py-1.5", MIN_WIDTH[field.kind])} {...(hasInput(field) && cellErrors.length > 0 && { [NEEDS_ATTENTION]: "" })}>
                        {hasInput(field) ? (
                          <>
                            <label htmlFor={id} className="sr-only">
                              {field.label}, {name}
                            </label>
                            <Edit
                              field={field}
                              value={row.values[field.name] ?? null}
                              onChange={(value) => setValue(row.key, field.name, value)}
                              id={id}
                              invalid={cellErrors.length > 0}
                              describedBy={describedByFor(id, field, undefined, cellErrors)}
                              disabled={disabled}
                              table={spec.model}
                              creating={row.id === null}
                            />
                            {cellErrors.length > 0 && (
                              <p id={errorId(id)} role="alert" className="mt-1 text-xs font-medium text-destructive">
                                {cellErrors.join(" ")}
                              </p>
                            )}
                          </>
                        ) : (
                          <span className="block px-1 py-1.5">
                            <InlineCell field={field} value={row.raw[field.name]} />
                          </span>
                        )}
                      </td>
                    );
                  })}
                  <td className="px-2 py-1.5">
                    {(row.id === null || canRemoveSaved) && (
                      <Button
                        type="button"
                        variant="ghost"
                        size="icon"
                        className="size-7 text-muted-foreground hover:bg-destructive/10 hover:text-destructive"
                        disabled={disabled}
                        aria-label={`Remove ${name}`}
                        title="Remove"
                        data-inline-remove={row.key}
                        onClick={() => {
                          setRow(row.key, { deleted: true });
                          // The row turns into its "will be removed" line, and this button goes with it: Undo takes the focus.
                          focusLater("data-inline-undo", row.key);
                        }}
                      >
                        <Icon name="trash-2" className="size-3.5" />
                      </Button>
                    )}
                  </td>
                </tr>,
                rowMessages.length > 0 ? (
                  <tr key={`${row.key}:errors`} className={cn("bg-destructive/5")}>
                    <td colSpan={columns.length + 1} role="alert" tabIndex={-1} {...{ [NEEDS_ATTENTION]: "" }} className="px-3 py-1.5 text-xs font-medium text-destructive outline-none">
                      {name}: {rowMessages.join(" ")}
                    </td>
                  </tr>
                ) : null,
              ];
            })}
          </tbody>
        </table>
        {spec.perms.add && !canAddInlineRows(spec) && (
          // A new row of this inline needs a file or an image, and a child row cannot carry one here: it is added from the list, where the child has its own form.
          // Before the parent is saved there is no list to go to, so the sentence says to save first and carries no link.
          <p className="border-t border-border px-3 py-2 text-sm text-muted-foreground">
            {parentId === null ? (
              <>
                {spec.label} need {needsLine(spec)}. Save the {parentLabel} first, then add them from its list.
              </>
            ) : (
              <>
                {spec.label} need {needsLine(spec)}, so add them from{" "}
                <TextLink to={paths.related(spec.model, spec.fk_field, parentId)}>the list</TextLink>.
              </>
            )}
          </p>
        )}
        {canAddInlineRows(spec) && (
          <button
            type="button"
            disabled={disabled}
            onClick={() => onChange([...rows, blankRow(spec)])}
            className="flex h-9 w-full items-center gap-1.5 border-t border-border px-3 text-sm text-muted-foreground hover:bg-accent hover:text-foreground disabled:opacity-50"
          >
            <Icon name="plus" className="size-3.5" />
            Add {inProse(spec.label_singular)}
          </button>
        )}
      </div>
      {spec.truncated && (
        <p className="text-xs text-muted-foreground">Only some of the rows are shown here. Open the list to see all of them.</p>
      )}
    </div>
  );
}
