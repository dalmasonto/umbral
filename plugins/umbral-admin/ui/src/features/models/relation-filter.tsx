import { useState } from "react";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { RadioGroup, RadioGroupItem } from "@/components/ui/radio-group";
import { useRecord, useRelationOptions } from "@/features/records/api";
import type { Facet } from "@/lib/api-types";
import { useDebounced } from "@/lib/use-debounced";

/**
 * A related record, named the way it names itself ("Ada"), for a filter that holds only its id. It reads the record
 * the way the Sheet does, so the answer is shared. A record the viewer may not read is shown as its id: the filter
 * still applies, and the label is the one thing they cannot have.
 */
export function RelationValue({ table, id }: { table: string; id: string }) {
  const record = useRecord(table, id);
  if (record.isPending) return <span className="text-muted-foreground">…</span>;
  return <>{record.data?.label ?? `#${id}`}</>;
}

/**
 * Filter a list by one related record. The choices are searched on the server (a table of a million rows is never
 * loaded into a list), one at a time: a list is "of this author", and the server's single-value filter is what a
 * reverse-relation link already uses. The chosen record stays at the top, so it is visible whatever the search says.
 */
export function RelationFilter({
  table,
  facet,
  related,
  selected,
  onChange,
}: {
  /** The model being listed: the options endpoint is `/models/{table}/{field}/options`. */
  table: string;
  facet: Facet;
  /** The related model, to name the chosen record. */
  related: string | undefined;
  selected: string | undefined;
  onChange: (value: string | null) => void;
}) {
  const [text, setText] = useState("");
  const search = useDebounced(text, 250);
  const options = useRelationOptions(table, facet.field, search, true);
  const choices = (options.data?.items ?? []).filter((item) => String(item.value) !== selected);
  const noun = facet.label.toLowerCase();

  return (
    <fieldset className="space-y-2">
      <legend className="text-xs font-medium text-muted-foreground">{facet.label}</legend>
      <Input type="search" value={text} onChange={(event) => setText(event.target.value)} placeholder={`Search ${noun}…`} aria-label={`Search ${noun}`} className="h-8" />
      <RadioGroup value={selected ?? ""} onValueChange={(value) => onChange(value)} aria-label={facet.label} className="gap-1.5">
        {selected !== undefined && (
          <label className="flex cursor-pointer items-center gap-2 text-sm">
            <RadioGroupItem value={selected} />
            <span className="flex-1 truncate">{related ? <RelationValue table={related} id={selected} /> : `#${selected}`}</span>
          </label>
        )}
        {choices.map((item) => (
          <label key={String(item.value)} className="flex cursor-pointer items-center gap-2 text-sm">
            <RadioGroupItem value={String(item.value)} />
            <span className="flex-1 truncate">{item.label}</span>
          </label>
        ))}
      </RadioGroup>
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
        <p className="text-xs text-muted-foreground">{search ? "No match." : selected === undefined ? "Nothing to choose from." : "No other choices."}</p>
      ) : options.data?.has_more ? (
        <p className="text-xs text-muted-foreground">More match: type to narrow the list.</p>
      ) : null}
      {selected !== undefined && (
        <Button type="button" variant="ghost" size="sm" className="h-7 px-2" onClick={() => onChange(null)}>
          Clear {noun}
        </Button>
      )}
    </fieldset>
  );
}
