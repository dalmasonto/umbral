import { lazy, Suspense, useRef, useState } from "react";
import { Icon } from "@/components/icon";
import { Button } from "@/components/ui/button";
import { Skeleton } from "@/components/ui/skeleton";
import { ToggleGroup, ToggleGroupItem } from "@/components/ui/toggle-group";
import { Cell } from "@/features/models/cells";
import { applyMarkdownFormat, type MarkdownFormat } from "@/features/records/fields/markdown-tools";
import type { DisplayProps, EditProps } from "@/features/records/fields/types";
import { cn } from "@/lib/utils";

// The markdown parser is large: it is downloaded only when a record has a markdown field to show.
const MarkdownPreview = lazy(() => import("@/features/records/fields/markdown-preview"));

function Preview({ source, className }: { source: string; className?: string }) {
  if (source.trim() === "") return <p className={cn("text-sm italic text-muted-foreground", className)}>Nothing to preview.</p>;
  return (
    <Suspense fallback={<Skeleton className={cn("h-16 w-full", className)} />}>
      <MarkdownPreview source={source} className={className} />
    </Suspense>
  );
}

/** Rendered markdown: what the text will look like to whoever reads it. */
export function MarkdownDisplay({ field, value }: DisplayProps) {
  if (value === null || value === undefined) return <Cell value={value} column={{ kind: "markdown", type: field.type }} />;
  const source = String(value);
  if (source === "") return <span className="italic text-muted-foreground" title="Empty text">Empty</span>;
  return (
    <div className="rounded-md border border-border bg-card p-3">
      <Preview source={source} />
    </div>
  );
}

const TOOLBAR: Array<{ format: MarkdownFormat; label: string; icon: string }> = [
  { format: "bold", label: "Bold", icon: "bold" },
  { format: "italic", label: "Italic", icon: "italic" },
  { format: "heading", label: "Heading", icon: "heading" },
  { format: "list", label: "List", icon: "list" },
  { format: "link", label: "Link", icon: "link" },
  { format: "code", label: "Code", icon: "code" },
];

type View = "write" | "split" | "preview";

/** Markdown source with a formatting toolbar and a live, sanitized preview: Write, Split or Preview. */
export function MarkdownEdit({ field, value, onChange, id, invalid, describedBy, disabled }: EditProps) {
  const text = typeof value === "string" ? value : "";
  const [view, setView] = useState<View>("split");
  const area = useRef<HTMLTextAreaElement>(null);

  const format = (kind: MarkdownFormat) => {
    const el = area.current;
    if (!el) return;
    const edit = applyMarkdownFormat(text, el.selectionStart, el.selectionEnd, kind);
    onChange(edit.text);
    // The textarea is controlled, so restore the selection once React has written the new text.
    requestAnimationFrame(() => {
      el.focus();
      el.setSelectionRange(edit.start, edit.end);
    });
  };

  return (
    <div className="space-y-1.5">
      <div className="flex justify-end">
        <ToggleGroup type="single" variant="outline" size="sm" value={view} aria-label={`${field.label} view`} onValueChange={(next) => next && setView(next as View)}>
          <ToggleGroupItem value="write">Write</ToggleGroupItem>
          <ToggleGroupItem value="split">Split</ToggleGroupItem>
          <ToggleGroupItem value="preview">Preview</ToggleGroupItem>
        </ToggleGroup>
      </div>
      <div className={cn("overflow-hidden rounded-md border bg-background", invalid ? "border-destructive" : "border-input")}>
        {view !== "preview" && (
          <div role="toolbar" aria-label="Formatting" className="flex items-center gap-0.5 border-b border-border px-1.5 py-1">
            {TOOLBAR.map((item) => (
              <Button key={item.format} type="button" variant="ghost" size="icon" className="size-7 text-muted-foreground" disabled={disabled} aria-label={item.label} title={item.label} onClick={() => format(item.format)}>
                <Icon name={item.icon} className="size-3.5" />
              </Button>
            ))}
            <span className="ml-auto pr-1.5 text-xs text-muted-foreground">Markdown</span>
          </div>
        )}
        <div className={cn("grid grid-cols-1", view === "split" && "md:grid-cols-2")}>
          {view !== "preview" && (
            <textarea
              ref={area}
              id={id}
              rows={8}
              value={text}
              spellCheck={false}
              disabled={disabled}
              aria-invalid={invalid || undefined}
              aria-describedby={describedBy}
              onChange={(event) => onChange(event.target.value)}
              className="w-full resize-y bg-transparent p-3 font-mono text-xs leading-5 outline-none disabled:opacity-50"
            />
          )}
          {view !== "write" && (
            <div aria-label="Rendered preview" className={cn("min-h-24 p-3", view === "split" && "border-t border-border md:border-l md:border-t-0")}>
              <Preview source={text} />
            </div>
          )}
        </div>
      </div>
    </div>
  );
}
