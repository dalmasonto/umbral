import { useImperativeHandle, useRef, type Ref } from "react";
import { indentEdit } from "@/features/records/fields/code-tools";
import { cn } from "@/lib/utils";

export interface CodeSurfaceHandle {
  selection: () => { start: number; end: number };
  /** Put the caret or selection back after a controlled edit has re-rendered. */
  select: (start: number, end: number) => void;
}

interface Props {
  ref?: Ref<CodeSurfaceHandle>;
  value: string;
  onChange: (value: string) => void;
  id: string;
  /** The accessible name (the field's label): the surface is a code box, not a labelled input. */
  label: string;
  rows: number;
  invalid: boolean;
  describedBy: string | undefined;
  disabled: boolean;
  /** Line numbers beside the text (JSON). */
  gutter?: boolean;
  /** The 1-based line to mark in the gutter (where the JSON stopped parsing). */
  errorLine?: number | null;
}

/**
 * The text surface of the JSON and markdown editors, and the SEAM for swapping it: the editors above it
 * (toolbar, validation, preview) only talk to this interface (a value, an `onChange`, a selection handle), so a
 * different engine (CodeMirror) can replace this file's body without touching the forms or the field registry.
 *
 * It is a textarea. Tab indents (two spaces; Shift+Tab outdents; a selection indents every line), and Esc then
 * Tab leaves the box, so the keyboard is never trapped.
 */
export function CodeSurface({ ref, value, onChange, id, label, rows, invalid, describedBy, disabled, gutter = false, errorLine = null }: Props) {
  const area = useRef<HTMLTextAreaElement>(null);
  const gutterEl = useRef<HTMLDivElement>(null);
  const released = useRef(false);

  useImperativeHandle(ref, () => ({
    selection: () => ({ start: area.current?.selectionStart ?? 0, end: area.current?.selectionEnd ?? 0 }),
    select: (start, end) => {
      requestAnimationFrame(() => {
        area.current?.focus();
        area.current?.setSelectionRange(start, end);
      });
    },
  }));

  const lines = value.split("\n").length;

  return (
    <div className="flex">
      {gutter && (
        <div ref={gutterEl} aria-hidden="true" className="relative w-10 shrink-0 select-none overflow-hidden border-r border-border bg-muted/40 font-mono text-xs leading-5 text-muted-foreground">
          <div className="absolute inset-x-0 top-0 px-2 py-2 text-right tabular-nums">
            {Array.from({ length: lines }, (_, index) => (
              <div key={index} className={index + 1 === errorLine ? "font-semibold text-destructive" : undefined}>
                {index + 1}
              </div>
            ))}
          </div>
        </div>
      )}
      <textarea
        ref={area}
        id={id}
        value={value}
        rows={rows}
        spellCheck={false}
        disabled={disabled}
        aria-label={label}
        aria-invalid={invalid || undefined}
        aria-describedby={describedBy}
        onChange={(event) => onChange(event.target.value)}
        onScroll={(event) => {
          if (gutterEl.current) gutterEl.current.scrollTop = event.currentTarget.scrollTop;
        }}
        onBlur={() => {
          released.current = false;
        }}
        onKeyDown={(event) => {
          if (event.key === "Escape") {
            // Esc followed by Tab moves focus on, as it would from any other control.
            released.current = true;
            return;
          }
          if (event.key !== "Tab" || event.metaKey || event.ctrlKey || event.altKey) {
            released.current = false;
            return;
          }
          if (released.current) {
            released.current = false;
            return;
          }
          event.preventDefault();
          const el = event.currentTarget;
          const edit = indentEdit(el.value, el.selectionStart, el.selectionEnd, event.shiftKey);
          onChange(edit.text);
          requestAnimationFrame(() => el.setSelectionRange(edit.start, edit.end));
        }}
        className={cn("min-w-0 flex-1 resize-y bg-transparent p-3 font-mono text-xs leading-5 outline-none disabled:opacity-50", gutter && "resize-none px-3 py-2")}
      />
    </div>
  );
}
