import { useRef, useState } from "react";
import { Icon } from "@/components/icon";
import { Button } from "@/components/ui/button";
import { ToggleGroup, ToggleGroupItem } from "@/components/ui/toggle-group";
import { Cell } from "@/features/models/cells";
import { JsonTree } from "@/features/records/fields/json-tree";
import { formatJson, inspectJson } from "@/features/records/fields/json-tools";
import type { DisplayProps, EditProps } from "@/features/records/fields/types";
import { cn } from "@/lib/utils";

const MIN_ROWS = 6;
const MAX_ROWS = 24;

/** A JSON field in a record: the whole value as a collapsible tree. */
export function JsonDisplay({ field, value }: DisplayProps) {
  if (value === null || value === undefined) return <Cell value={value} column={{ kind: "json", type: field.type }} />;
  return <JsonTree value={value} label={field.label} />;
}

/**
 * JSON as text, with line numbers, a live parse check and Format. The parse check is what keeps a typo from being
 * saved: the form refuses to send text that does not parse. It is a plain textarea on purpose: it needs no library
 * that injects `<style>` tags, so it works under a strict content security policy.
 */
export function JsonEdit({ field, value, onChange, id, invalid, describedBy, disabled }: EditProps) {
  const text = typeof value === "string" ? value : "";
  const status = inspectJson(text);
  const [view, setView] = useState<"code" | "tree">("code");
  const gutter = useRef<HTMLDivElement>(null);
  const lines = text.split("\n").length;
  const bad = !status.valid;
  const badLine = status.valid ? null : status.line;

  return (
    <div className="space-y-1.5">
      <div className="flex items-center justify-end gap-2">
        <Button type="button" variant="outline" size="sm" className="h-8 gap-1.5" disabled={disabled || bad || text.trim() === ""} onClick={() => onChange(formatJson(text))}>
          <Icon name="braces" className="size-3.5" />
          Format
        </Button>
        <ToggleGroup type="single" variant="outline" size="sm" value={view} aria-label={`${field.label} view`} onValueChange={(next) => next && setView(next as "code" | "tree")}>
          <ToggleGroupItem value="code">Code</ToggleGroupItem>
          <ToggleGroupItem value="tree" disabled={bad || text.trim() === ""}>
            Tree
          </ToggleGroupItem>
        </ToggleGroup>
      </div>

      <div className={cn("overflow-hidden rounded-md border bg-background", bad || invalid ? "border-destructive" : "border-input")}>
        {view === "tree" && status.valid && status.value !== undefined ? (
          <JsonTree value={status.value} label={field.label} className="p-2" />
        ) : (
          <div className="flex">
            <div ref={gutter} aria-hidden="true" className="relative w-10 shrink-0 select-none overflow-hidden border-r border-border bg-muted/40 font-mono text-xs leading-5 text-muted-foreground">
              <div className="absolute inset-x-0 top-0 px-2 py-2 text-right tabular-nums">
                {Array.from({ length: lines }, (_, index) => (
                  <div key={index} className={index + 1 === badLine ? "font-semibold text-destructive" : undefined}>
                    {index + 1}
                  </div>
                ))}
              </div>
            </div>
            <textarea
              id={id}
              value={text}
              rows={Math.min(MAX_ROWS, Math.max(MIN_ROWS, lines))}
              spellCheck={false}
              disabled={disabled}
              aria-label={`${field.label}, JSON`}
              aria-invalid={bad || invalid || undefined}
              aria-describedby={describedBy}
              onChange={(event) => onChange(event.target.value)}
              onScroll={(event) => {
                if (gutter.current) gutter.current.scrollTop = event.currentTarget.scrollTop;
              }}
              className="min-w-0 flex-1 resize-none bg-transparent px-3 py-2 font-mono text-xs leading-5 outline-none disabled:opacity-50"
            />
          </div>
        )}
        <p role="status" className={cn("flex items-center gap-1.5 border-t border-border px-3 py-1.5 text-xs", bad ? "text-destructive" : "text-muted-foreground")}>
          {status.valid ? (
            <>
              <Icon name="circle-check" className="size-3 text-success" />
              {status.summary === "Empty" ? "Empty" : `Valid JSON, ${status.summary}`}
            </>
          ) : (
            <>
              <Icon name="circle-alert" className="size-3" />
              {status.line ? `Line ${status.line}: ` : ""}
              {status.message}
            </>
          )}
        </p>
      </div>
    </div>
  );
}
