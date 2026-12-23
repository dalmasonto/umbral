import { useState } from "react";
import { Icon } from "@/components/icon";
import { Button } from "@/components/ui/button";
import { ToggleGroup, ToggleGroupItem } from "@/components/ui/toggle-group";
import { Cell } from "@/features/models/cells";
import { CodeSurface } from "@/features/records/fields/code-surface";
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
          <CodeSurface
            id={id}
            value={text}
            onChange={onChange}
            label={`${field.label}, JSON`}
            rows={Math.min(MAX_ROWS, Math.max(MIN_ROWS, lines))}
            invalid={bad || invalid}
            describedBy={describedBy}
            disabled={disabled}
            gutter
            errorLine={badLine}
          />
        )}
        <p role="status" className={cn("flex items-center gap-1.5 border-t border-border px-3 py-1.5 text-xs", bad ? "text-destructive" : "text-muted-foreground")}>
          {status.valid ? (
            <>
              <Icon name="circle-check" className="size-3 text-success" />
              {status.summary === "Empty" ? "Empty" : `Valid JSON, ${status.summary}`}
              <span className="ml-auto hidden text-muted-foreground sm:inline">Tab indents · Esc then Tab leaves</span>
            </>
          ) : (
            <>
              <Icon name="circle-alert" className="size-3" />
              {status.line ? `Line ${status.line}${status.column ? `, column ${status.column}` : ""}: ` : ""}
              {status.message}
            </>
          )}
        </p>
      </div>
    </div>
  );
}
