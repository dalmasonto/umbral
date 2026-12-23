import { useState } from "react";
import { Icon } from "@/components/icon";
import { Button } from "@/components/ui/button";
import { Checkbox } from "@/components/ui/checkbox";
import { Input } from "@/components/ui/input";
import { useRelationOptions, useResolvedOptions } from "@/features/records/api";
import { isApiError } from "@/lib/api";
import type { Facet } from "@/lib/api-types";
import { useDebounced } from "@/lib/use-debounced";
import { inProse } from "@/lib/text";

/** How a related record can be named: by its own label, or by why it cannot be. */
interface Named {
  id: string;
  state: "loading" | "ok" | "restricted" | "missing" | "unknown";
  label?: string;
}

const RESTRICTED = "You do not have permission to view this record.";

/**
 * The records a filter holds, named the way each names itself ("Ada"), resolved in one request through the field's
 * `options/resolve`. A viewer who may not view the related model is refused (a 403) and every record reads
 * "Restricted" with a lock, the same word the table uses; the filter still applies, and the ids are in the address
 * anyway. An id with no row is "Not found".
 */
export function useRelationNames(table: string, field: string, ids: string[]): Named[] {
  const resolved = useResolvedOptions(table, field, ids);
  return ids.map((id): Named => {
    if (resolved.isPending) return { id, state: "loading" };
    if (resolved.isError) return { id, state: isApiError(resolved.error) && resolved.error.status === 403 ? "restricted" : "unknown" };
    const found = resolved.data.items.find((item) => String(item.value) === id);
    return found ? { id, state: "ok", label: found.label } : { id, state: "missing" };
  });
}

const plain = (named: Named) =>
  named.state === "ok" ? (named.label ?? "") : named.state === "restricted" ? "Restricted" : named.state === "missing" ? "Not found" : named.state === "loading" ? "…" : `#${named.id}`;

function NamedRecord({ named }: { named: Named }) {
  switch (named.state) {
    case "ok":
      return <>{named.label}</>;
    case "restricted":
      return (
        <span className="inline-flex items-center gap-1 text-muted-foreground" title={RESTRICTED}>
          <Icon name="lock" className="size-3" />
          Restricted
        </span>
      );
    case "missing":
      return <span className="text-muted-foreground">Not found</span>;
    case "loading":
      return <span className="text-muted-foreground">…</span>;
    default:
      return <>{`#${named.id}`}</>;
  }
}

/** Up to two names, then "+N" with the rest on hover: the rule a many-to-many cell follows too. */
export function RelationNames({ table, field, ids }: { table: string; field: string; ids: string[] }) {
  const names = useRelationNames(table, field, ids);
  const shown = names.slice(0, 2);
  const rest = names.slice(2);
  return (
    <>
      {shown.map((named, index) => (
        <span key={named.id}>
          {index > 0 && ", "}
          <NamedRecord named={named} />
        </span>
      ))}
      {rest.length > 0 && (
        <span className="ml-1 text-xs text-muted-foreground" title={rest.map(plain).join(", ")}>
          +{rest.length}
        </span>
      )}
    </>
  );
}

/**
 * Filter a list by related records. The choices are searched on the server (a table of a million rows is never
 * loaded into a list); several can be ticked, and the server keeps rows that point at any of them. What is chosen
 * stays at the top, so it is visible whatever the search says.
 */
export function RelationFilter({
  table,
  facet,
  selected,
  onToggle,
  onClear,
}: {
  /** The model being listed: the options endpoint is `/models/{table}/{field}/options`. */
  table: string;
  facet: Facet;
  selected: string[];
  onToggle: (value: string) => void;
  onClear: () => void;
}) {
  const [text, setText] = useState("");
  const search = useDebounced(text, 250);
  const options = useRelationOptions(table, facet.field, search, true);
  const chosen = useRelationNames(table, facet.field, selected);
  const choices = (options.data?.items ?? []).filter((item) => !selected.includes(String(item.value)));
  const noun = inProse(facet.label);

  return (
    <fieldset className="space-y-2">
      <legend className="text-xs font-medium text-muted-foreground">{facet.label}</legend>
      <Input type="search" value={text} onChange={(event) => setText(event.target.value)} placeholder={`Search ${noun}…`} aria-label={`Search ${noun}`} className="h-8" />
      <div className="space-y-1.5">
        {chosen.map((named) => (
          <label key={named.id} className="flex cursor-pointer items-center gap-2 text-sm">
            <Checkbox checked onCheckedChange={() => onToggle(named.id)} />
            <span className="flex-1 truncate">
              <NamedRecord named={named} />
            </span>
          </label>
        ))}
        {choices.map((item) => (
          <label key={String(item.value)} className="flex cursor-pointer items-center gap-2 text-sm">
            <Checkbox checked={false} onCheckedChange={() => onToggle(String(item.value))} />
            <span className="flex-1 truncate">{item.label}</span>
          </label>
        ))}
      </div>
      {options.isPending ? (
        <p className="text-xs text-muted-foreground">Loading…</p>
      ) : options.isError ? (
        <p className="flex items-center justify-between gap-2 text-xs text-destructive" role="alert">
          Could not load the choices.
          <Button type="button" variant="ghost" size="sm" className="h-6 px-2" onClick={() => void options.refetch()}>
            Retry
          </Button>
        </p>
      ) : choices.length === 0 ? (
        <p className="text-xs text-muted-foreground">{search ? "No match." : selected.length === 0 ? "Nothing to choose from." : "No other choices."}</p>
      ) : options.data?.has_more ? (
        <p className="text-xs text-muted-foreground">More match: type to narrow the list.</p>
      ) : null}
      {selected.length > 0 && (
        <Button type="button" variant="ghost" size="sm" className="h-7 px-2" onClick={onClear}>
          Clear {noun}
        </Button>
      )}
    </fieldset>
  );
}
