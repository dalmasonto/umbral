import { useState } from "react";
import { Link } from "react-router";
import { Icon } from "@/components/icon";
import { Button } from "@/components/ui/button";
import { Command, CommandEmpty, CommandGroup, CommandInput, CommandItem, CommandList } from "@/components/ui/command";
import { Popover, PopoverContent, PopoverTrigger } from "@/components/ui/popover";
import { useRelationOptions } from "@/features/records/api";
import { isApiError } from "@/lib/api";
import type { EditProps } from "@/features/records/fields/types";
import type { RecordRef, SchemaField } from "@/lib/api-types";
import { paths } from "@/lib/links";
import { isRecordRef } from "@/lib/record-ref";
import { useDebounced } from "@/lib/use-debounced";
import { cn } from "@/lib/utils";
import { inProse } from "@/lib/text";

/** The label a chosen row shows: its name, or "Restricted" when the viewer may not view that model (never a bare id). */
function nameOf(ref: RecordRef) {
  return ref.label === null ? (
    <span className="inline-flex items-center gap-1 text-muted-foreground">
      <Icon name="lock" className="size-3" />
      Restricted
    </span>
  ) : (
    ref.label
  );
}

interface PickerProps {
  table: string;
  field: SchemaField;
  /** Rows already chosen, left out of the list (many-to-many) or marked (foreign key). */
  chosen: RecordRef[];
  onPick: (ref: RecordRef) => void;
  trigger: React.ReactNode;
  open: boolean;
  onOpenChange: (open: boolean) => void;
}

/**
 * The searchable list behind both relation controls. Choices are asked of the server as the person types, one page
 * at a time, so a table of a million rows is never loaded to fill a dropdown.
 */
function OptionsPopover({ table, field, chosen, onPick, trigger, open, onOpenChange }: PickerProps) {
  const [search, setSearch] = useState("");
  const query = useDebounced(search, 200);
  const options = useRelationOptions(table, field.name, query.trim(), open);
  const relationTable = field.relation?.table ?? "";
  const chosenIds = new Set(chosen.map((ref) => String(ref.id)));
  // The server refuses the options of someone who may not view the related model (403: the field is restricted), and
  // a search on a model with nothing searchable (422 on `search`).
  const refusal = options.isError && isApiError(options.error) ? options.error : null;
  const restricted = refusal?.status === 403;
  const cannotSearch = refusal?.code === "validation_failed" && (refusal.fields["search"]?.length ?? 0) > 0;

  return (
    <Popover
      open={open}
      onOpenChange={(next) => {
        if (!next) setSearch("");
        onOpenChange(next);
      }}
    >
      <PopoverTrigger asChild>{trigger}</PopoverTrigger>
      <PopoverContent className="w-(--radix-popover-trigger-width) min-w-64 p-0" align="start">
        {/* The server does the matching, so cmdk must not filter what it was given a second time. */}
        <Command shouldFilter={false}>
          <CommandInput value={search} onValueChange={setSearch} placeholder={`Search ${inProse(field.label)}…`} />
          <CommandList>
            {restricted ? (
              <p className="flex items-center justify-center gap-1.5 px-3 py-6 text-sm text-muted-foreground" title="You do not have permission to view the choices.">
                <Icon name="lock" className="size-3.5" />
                Restricted
              </p>
            ) : cannotSearch ? (
              <div className="space-y-2 px-3 py-6 text-center text-sm">
                <p role="alert" className="text-muted-foreground">
                  This list cannot be searched.
                </p>
                <Button type="button" variant="outline" size="sm" onClick={() => setSearch("")}>
                  Clear the search
                </Button>
              </div>
            ) : options.isError ? (
              <p role="alert" className="px-3 py-6 text-center text-sm text-destructive">
                Could not load the choices. Try again.
              </p>
            ) : options.isPending ? (
              <p className="px-3 py-6 text-center text-sm text-muted-foreground">Loading…</p>
            ) : (
              <>
                <CommandEmpty>No matches.</CommandEmpty>
                <CommandGroup>
                  {options.data.items.map((item) => {
                    const picked = chosenIds.has(String(item.value));
                    return (
                      <CommandItem
                        key={String(item.value)}
                        value={String(item.value)}
                        disabled={picked && field.kind === "m2m"}
                        onSelect={() => onPick({ id: item.value, table: relationTable, label: item.label })}
                      >
                        <span className="truncate">{item.label}</span>
                        {picked && <Icon name="check" className="ml-auto size-3.5 text-muted-foreground" />}
                      </CommandItem>
                    );
                  })}
                </CommandGroup>
                {options.data.has_more && (
                  <p className="border-t px-3 py-2 text-xs text-muted-foreground">More match: keep typing to narrow the list.</p>
                )}
              </>
            )}
          </CommandList>
        </Command>
      </PopoverContent>
    </Popover>
  );
}

/** A foreign key: the chosen row (a link to it), a way to clear it, and the searchable list. */
export function FkEdit({ field, value, onChange, id, invalid, describedBy, disabled, table }: EditProps) {
  const [open, setOpen] = useState(false);
  const selected = isRecordRef(value) ? value : null;

  return (
    <div
      className={cn(
        "flex h-9 items-center gap-1 rounded-md border bg-background pl-3 pr-1 text-sm shadow-xs focus-within:ring-[3px] focus-within:ring-ring/50",
        invalid ? "border-destructive" : "border-input",
        disabled && "opacity-50",
      )}
    >
      <OptionsPopover
        table={table}
        field={field}
        chosen={selected ? [selected] : []}
        open={open}
        onOpenChange={setOpen}
        onPick={(ref) => {
          onChange(ref);
          setOpen(false);
        }}
        trigger={
          <button
            id={id}
            type="button"
            role="combobox"
            aria-expanded={open}
            aria-haspopup="listbox"
            aria-invalid={invalid || undefined}
            aria-describedby={describedBy}
            disabled={disabled}
            className="min-w-0 flex-1 truncate bg-transparent text-left outline-none"
          >
            {selected ? nameOf(selected) : <span className="text-muted-foreground">Select…</span>}
          </button>
        }
      />
      {selected && selected.label !== null && (
        <Button asChild variant="ghost" size="icon" className="size-7 text-muted-foreground">
          <Link to={paths.record(selected.table, selected.id)} title={`Open this ${inProse(field.label)}`} aria-label={`Open ${field.label} ${selected.label}`}>
            <Icon name="arrow-up-right" className="size-3.5" />
          </Link>
        </Button>
      )}
      {selected && field.nullable && (
        <Button type="button" variant="ghost" size="icon" className="size-7 text-muted-foreground" disabled={disabled} aria-label={`Clear ${field.label}`} onClick={() => onChange(null)}>
          <Icon name="x" className="size-3.5" />
        </Button>
      )}
      <Icon name="chevrons-up-down" className="mr-1.5 size-3.5 shrink-0 text-muted-foreground" />
    </div>
  );
}

/** A many-to-many field: the chosen rows as removable chips, and a button that opens the searchable list. */
export function ManyToManyEdit({ field, value, onChange, id, invalid, describedBy, disabled, table }: EditProps) {
  const [open, setOpen] = useState(false);
  const chosen = Array.isArray(value) ? value.filter(isRecordRef) : [];

  return (
    <div
      className={cn(
        "flex min-h-9 flex-wrap items-center gap-1.5 rounded-md border bg-background px-2 py-1.5 text-sm shadow-xs",
        invalid ? "border-destructive" : "border-input",
        disabled && "opacity-50",
      )}
    >
      {chosen.map((ref) => (
        <span key={String(ref.id)} className="inline-flex h-6 items-center gap-1 rounded-md border border-border bg-muted pl-2 pr-0.5 text-xs">
          {nameOf(ref)}
          <button
            type="button"
            disabled={disabled}
            aria-label={`Remove ${ref.label ?? `#${ref.id}`}`}
            className="inline-flex size-5 items-center justify-center rounded text-muted-foreground hover:text-foreground"
            onClick={() => onChange(chosen.filter((other) => String(other.id) !== String(ref.id)))}
          >
            <Icon name="x" className="size-3" />
          </button>
        </span>
      ))}
      <OptionsPopover
        table={table}
        field={field}
        chosen={chosen}
        open={open}
        onOpenChange={setOpen}
        onPick={(ref) => onChange([...chosen, ref])}
        trigger={
          <button
            id={id}
            type="button"
            role="combobox"
            aria-expanded={open}
            aria-haspopup="listbox"
            aria-describedby={describedBy}
            disabled={disabled}
            className="inline-flex h-6 items-center gap-1 rounded-md px-1.5 text-xs text-muted-foreground hover:bg-accent hover:text-foreground"
          >
            <Icon name="plus" className="size-3" />
            {chosen.length === 0 ? `Add ${inProse(field.label)}` : "Add"}
          </button>
        }
      />
    </div>
  );
}
