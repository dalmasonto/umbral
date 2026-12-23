import { useMemo, useState } from "react";
import { toast } from "sonner";
import { Icon } from "@/components/icon";
import { Button } from "@/components/ui/button";
import { summarize } from "@/features/records/fields/json-tools";
import { cn } from "@/lib/utils";

/** Children drawn per container before "Show more", so opening a 10,000-item array cannot freeze the page. */
const PAGE = 100;

const isContainer = (value: unknown): value is Record<string, unknown> | unknown[] => typeof value === "object" && value !== null;
const entriesOf = (value: Record<string, unknown> | unknown[]): Array<[string, unknown]> =>
  Array.isArray(value) ? value.map((item, index) => [String(index), item]) : Object.entries(value);

/** Every container's path, so "Expand all" can open them. */
function containerPaths(value: unknown, path = "", out: string[] = []): string[] {
  if (!isContainer(value)) return out;
  out.push(path);
  for (const [key, child] of entriesOf(value)) containerPaths(child, `${path}/${key}`, out);
  return out;
}

function Scalar({ value }: { value: unknown }) {
  if (value === null) return <span className="font-sans text-muted-foreground">null</span>;
  if (typeof value === "string") return <span className="break-all text-syntax-string">{JSON.stringify(value)}</span>;
  return <span>{String(value)}</span>;
}

interface NodeProps {
  name: string | null;
  value: unknown;
  path: string;
  depth: number;
  open: Set<string>;
  toggle: (path: string) => void;
}

function Node({ name, value, path, depth, open, toggle }: NodeProps) {
  const [shown, setShown] = useState(PAGE);
  const indent = { paddingLeft: `${depth * 1.25}rem` };
  if (!isContainer(value)) {
    return (
      <li role="treeitem" aria-selected={false} className="flex gap-2 pl-5" data-depth={depth} style={indent}>
        {name !== null && <span className="text-muted-foreground">{name}</span>}
        <Scalar value={value} />
      </li>
    );
  }
  const expanded = open.has(path);
  const children = entriesOf(value);
  return (
    <li role="treeitem" aria-selected={false} aria-expanded={expanded} data-depth={depth} style={indent}>
      <button type="button" onClick={() => toggle(path)} className="flex items-center gap-1 rounded hover:bg-accent">
        <Icon name={expanded ? "chevron-down" : "chevron-right"} className="size-3.5 text-muted-foreground" />
        <span className="text-muted-foreground">{name ?? (Array.isArray(value) ? "array" : "object")}</span>
        <span className="font-sans text-muted-foreground">{summarize(value)}</span>
      </button>
      {expanded && (
        <ul role="group">
          {children.slice(0, shown).map(([key, child]) => (
            <Node key={key} name={key} value={child} path={`${path}/${key}`} depth={depth + 1} open={open} toggle={toggle} />
          ))}
          {children.length > shown && (
            <li className="pl-5">
              <button type="button" className="text-xs text-muted-foreground underline-offset-4 hover:underline" onClick={() => setShown(shown + PAGE)}>
                Show {Math.min(PAGE, children.length - shown)} more of {children.length - shown} left
              </button>
            </li>
          )}
        </ul>
      )}
    </li>
  );
}

async function copy(text: string) {
  try {
    await navigator.clipboard.writeText(text);
    toast.success("Copied to the clipboard.");
  } catch (error) {
    console.warn("umbral admin: could not copy to the clipboard", error);
    toast.error("Could not copy. Select the text and copy it yourself.");
  }
}

/**
 * JSON as a collapsible tree: the whole value, not a truncated preview. The root's children are open and nested
 * levels closed, with Expand all / Collapse all and Copy (the pretty-printed JSON).
 */
export function JsonTree({ value, label, className }: { value: unknown; label: string; className?: string }) {
  const all = useMemo(() => containerPaths(value), [value]);
  const [open, setOpen] = useState<Set<string>>(() => new Set([""]));
  const toggle = (path: string) =>
    setOpen((current) => {
      const next = new Set(current);
      if (!next.delete(path)) next.add(path);
      return next;
    });
  const everythingOpen = all.length > 0 && all.every((path) => open.has(path));

  if (!isContainer(value)) {
    return (
      <div className={cn("rounded-md border border-border bg-muted/30 p-2 font-mono text-xs leading-6", className)}>
        <Scalar value={value} />
      </div>
    );
  }
  return (
    <div className={className}>
      <div className="mb-1 flex items-center justify-end gap-1">
        <Button type="button" variant="ghost" size="sm" className="h-7 px-2 text-xs text-muted-foreground" onClick={() => setOpen(everythingOpen ? new Set([""]) : new Set(all))}>
          {everythingOpen ? "Collapse all" : "Expand all"}
        </Button>
        <Button type="button" variant="ghost" size="sm" className="h-7 gap-1.5 px-2 text-xs text-muted-foreground" onClick={() => void copy(JSON.stringify(value, null, 2))}>
          <Icon name="copy" className="size-3" />
          Copy
        </Button>
      </div>
      <ul role="tree" aria-label={label} className="rounded-md border border-border bg-muted/30 p-2 font-mono text-xs leading-6 text-foreground">
        {entriesOf(value).length === 0 ? (
          <li role="treeitem" aria-selected={false} className="pl-5 font-sans text-muted-foreground">
            {Array.isArray(value) ? "Empty list" : "Empty object"}
          </li>
        ) : (
          entriesOf(value)
            .slice(0, PAGE)
            .map(([key, child]) => <Node key={key} name={key} value={child} path={`/${key}`} depth={0} open={open} toggle={toggle} />)
        )}
      </ul>
    </div>
  );
}
