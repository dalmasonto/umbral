import { useEffect, useRef, useState } from "react";
import { Icon } from "@/components/icon";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Checkbox } from "@/components/ui/checkbox";
import {
  DropdownMenu,
  DropdownMenuCheckboxItem,
  DropdownMenuContent,
  DropdownMenuLabel,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { Input } from "@/components/ui/input";
import { Popover, PopoverContent, PopoverTrigger } from "@/components/ui/popover";
import type { Facet, ListColumn, SchemaField } from "@/lib/api-types";
import type { ListParams } from "@/features/models/list-params";
import type { Density } from "@/features/models/table-prefs";
import { RelationFilter, RelationNames } from "@/features/models/relation-filter";
import { useDebounced } from "@/lib/use-debounced";
import { cn } from "@/lib/utils";

const SEARCH_DELAY_MS = 300;
/** A heading inside a menu is a label for the items under it, not another item: the size and tone of a field name in the Filter popover. */
const MENU_HEADING = "text-xs font-medium text-muted-foreground";

/** Typing searches after a short pause; Enter searches now; a search changed elsewhere (back, Clear) is adopted. */
export function SearchBox({
  value,
  onSearch,
  placeholder = "Search…",
  label = "Search this list",
}: {
  value: string;
  onSearch: (value: string) => void;
  placeholder?: string;
  label?: string;
}) {
  const [text, setText] = useState(value);
  const sent = useRef(value);
  useEffect(() => {
    if (value !== sent.current) {
      sent.current = value;
      setText(value);
    }
  }, [value]);

  // The latest callback, read when the pause ends. The effect below must run when the TEXT settles, never because the
  // caller passed a new function: a page that builds `onSearch` inline gives a new one every render, and re-running then
  // sent the stale paused text and wiped out a search just submitted with Enter.
  const latest = useRef(onSearch);
  latest.current = onSearch;
  const debounced = useDebounced(text, SEARCH_DELAY_MS);
  useEffect(() => {
    if (debounced !== sent.current) {
      sent.current = debounced;
      latest.current(debounced);
    }
  }, [debounced]);

  const input = useRef<HTMLInputElement>(null);
  return (
    // The one part of the line that gives way when space is short: it grows to 320px and shrinks before anything else does.
    <div className="relative min-w-0 flex-1 sm:max-w-xs">
      <Icon name="search" className="pointer-events-none absolute left-2.5 top-1/2 size-4 -translate-y-1/2 text-muted-foreground" />
      <Input
        ref={input}
        type="search"
        value={text}
        placeholder={placeholder}
        aria-label={label}
        // The browser's own clear control would sit under ours.
        className={cn("h-8 pl-8 [&::-webkit-search-cancel-button]:hidden [&::-webkit-search-cancel-button]:appearance-none", text !== "" && "pr-9")}
        onChange={(event) => setText(event.target.value)}
        onKeyDown={(event) => {
          if (event.key === "Enter") {
            sent.current = text;
            onSearch(text);
          }
        }}
      />
      {text !== "" && (
        <button
          type="button"
          aria-label="Clear search"
          className="absolute right-1.5 top-1/2 grid size-6 -translate-y-1/2 place-items-center rounded-sm text-muted-foreground hover:bg-accent hover:text-foreground"
          onClick={() => {
            // Now, not after the pause: clearing is a decision, not typing.
            sent.current = "";
            setText("");
            onSearch("");
            input.current?.focus();
          }}
        >
          <Icon name="x" className="size-3.5" />
        </button>
      )}
    </div>
  );
}

/** A facet that carries a related model instead of values: chosen by searching that model, not by ticking. */
const isRelationFacet = (facet: Facet) => facet.relation !== undefined && facet.values === undefined;

/**
 * A facet with neither values to tick nor a related model to search has nothing to offer: it is not drawn. One whose values
 * could not be read (`null`) is drawn and says so: unknown is not the same as none.
 */
const isOffered = (facet: Facet) => isRelationFacet(facet) || facet.values === null || (facet.values !== undefined && facet.values.length > 0);

const toggleFilter = (filters: ListParams["filters"], field: string, value: string): ListParams["filters"] => {
  const current = filters[field] ?? [];
  const next = current.includes(value) ? current.filter((item) => item !== value) : [...current, value];
  const { [field]: _removed, ...rest } = filters;
  return next.length > 0 ? { ...rest, [field]: next } : rest;
};
const clearFilter = (filters: ListParams["filters"], field: string): ListParams["filters"] => {
  const { [field]: _removed, ...rest } = filters;
  return rest;
};

/** One field's choices: ticks for values, a search for a related model. The Filter menu and a chip's popover show the same thing. */
function FacetOptions({
  table,
  facet,
  filters,
  valueLabel,
  onChange,
}: {
  table: string;
  facet: Facet;
  filters: ListParams["filters"];
  /** How a stored value reads: the model's own label for a choice, else the value itself. */
  valueLabel: (field: string, value: string) => string;
  onChange: (filters: ListParams["filters"]) => void;
}) {
  if (isRelationFacet(facet)) {
    return (
      <RelationFilter
        table={table}
        facet={facet}
        selected={filters[facet.field] ?? []}
        onToggle={(value) => onChange(toggleFilter(filters, facet.field, value))}
        onClear={() => onChange(clearFilter(filters, facet.field))}
      />
    );
  }
  return (
    <fieldset className="space-y-2">
      <legend className="text-xs font-medium text-muted-foreground">{facet.label}</legend>
      {facet.values === null && <p className="text-xs text-muted-foreground">The values could not be loaded.</p>}
      {(facet.values ?? []).map((value) => (
        <label key={value} className="flex cursor-pointer items-center gap-2 text-sm">
          <Checkbox checked={(filters[facet.field] ?? []).includes(value)} onCheckedChange={() => onChange(toggleFilter(filters, facet.field, value))} />
          <span className="flex-1 truncate">{valueLabel(facet.field, value)}</span>
        </label>
      ))}
      {facet.truncated && <p className="text-xs text-muted-foreground">More values exist than are listed here.</p>}
    </fieldset>
  );
}

function FilterMenu({
  table,
  facets,
  filters,
  valueLabel,
  onChange,
}: {
  table: string;
  facets: Facet[];
  filters: ListParams["filters"];
  valueLabel: (field: string, value: string) => string;
  onChange: (filters: ListParams["filters"]) => void;
}) {
  const offered = facets.filter(isOffered);
  if (offered.length === 0) return null;
  // The badge counts the fields that are filtered, which is how many chips there are: a field with two values ticked is one filter.
  const applied = Object.keys(filters).length;

  return (
    <Popover>
      <PopoverTrigger asChild>
        <Button variant="outline" size="sm">
          <Icon name="filter" className="size-4" />
          Filter
          {applied > 0 && <Badge variant="secondary">{applied}</Badge>}
        </Button>
      </PopoverTrigger>
      <PopoverContent align="start" className="max-h-96 w-72 space-y-4 overflow-y-auto">
        {offered.map((facet) => (
          <FacetOptions key={facet.field} table={table} facet={facet} filters={filters} valueLabel={valueLabel} onChange={onChange} />
        ))}
      </PopoverContent>
    </Popover>
  );
}

function FilterChips({
  table,
  facets,
  filters,
  refused,
  relatedOf,
  fieldOf,
  valueLabel,
  onChange,
}: {
  /** The model being listed: a related record's name is resolved through `/models/{table}/{field}/options/resolve`. */
  table: string;
  valueLabel: (field: string, value: string) => string;
  facets: Facet[];
  filters: ListParams["filters"];
  /** Filters the server refused, by field: drawn as refused, never as if they had worked. */
  refused: Record<string, string[]>;
  relatedOf: (field: string) => string | undefined;
  fieldOf: (name: string) => SchemaField | undefined;
  onChange: (filters: ListParams["filters"]) => void;
}) {
  return (
    <>
      {Object.entries(filters).map(([field, values]) => {
        const facet = facets.find((candidate) => candidate.field === field);
        // A chip is drawn from the URL, so it must read well before the list answers (and when it fails): the schema's
        // own labels and choices stand in for the list's facet.
        const own = fieldOf(field);
        const label = facet?.label ?? own?.label ?? field;
        // A filter on a related record holds only ids: say who they are, the way each record names itself.
        const named = relatedOf(field) !== undefined;
        const isRefused = field in refused;
        const text = values.map((value) => valueLabel(field, value)).join(", ");
        const face = (
          <>
            {isRefused && <Icon name="circle-alert" className="size-3.5 shrink-0" />}
            <span className={cn("shrink-0", !isRefused && "text-muted-foreground")}>{label}</span>
            <span className="max-w-56 truncate font-medium">{named ? <RelationNames table={table} field={field} ids={values} /> : text}</span>
          </>
        );
        // Changing a chip where it sits needs that field's choices: until the list has answered there are none to offer, and a
        // button that does nothing is a dead end, so the name is only a button once it can open them.
        const changeable = facet !== undefined && isOffered(facet);
        const NAME = "inline-flex h-full min-w-0 items-center gap-1.5 rounded-l-md pl-2 pr-1.5";
        return (
          <span
            key={field}
            className={cn(
              "inline-flex h-8 max-w-full items-center rounded-md border text-[0.8125rem] sm:h-7",
              isRefused ? "border-destructive/30 bg-destructive/10 text-destructive" : "border-border bg-muted/60",
            )}
          >
            {changeable ? (
              <Popover>
                <PopoverTrigger asChild>
                  <button type="button" title={named ? undefined : text} className={cn(NAME, "hover:bg-accent focus-visible:ring-2 focus-visible:ring-ring focus-visible:outline-none")}>
                    {face}
                  </button>
                </PopoverTrigger>
                <PopoverContent align="start" className="max-h-96 w-72 space-y-4 overflow-y-auto">
                  <FacetOptions table={table} facet={facet} filters={filters} valueLabel={valueLabel} onChange={onChange} />
                </PopoverContent>
              </Popover>
            ) : (
              <span className={NAME} title={named ? undefined : text}>
                {face}
              </span>
            )}
            <button
              type="button"
              aria-label={`Remove the ${label} filter`}
              className="grid h-full w-8 shrink-0 place-items-center rounded-r-md text-muted-foreground hover:bg-accent hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring focus-visible:outline-none sm:w-6"
              onClick={() => onChange(clearFilter(filters, field))}
            >
              <Icon name="x" className="size-3.5" />
            </button>
          </span>
        );
      })}
    </>
  );
}

/**
 * What the list looks like, for this person: how tight the rows are, and which columns show. Density is chosen once, so it
 * has no button of its own (Filter, Columns and a two-word density switch left 17px for search in a 768px window): both live
 * in one menu, pinned right, which is its icon alone under 640px. Choosing keeps the menu open, so a few columns can be
 * ticked in one visit.
 */
function ViewMenu({
  columns,
  hidden,
  density,
  onHiddenChange,
  onDensityChange,
}: {
  columns: ListColumn[];
  hidden: string[];
  density: Density;
  onHiddenChange: (hidden: string[]) => void;
  onDensityChange: (density: Density) => void;
}) {
  const visible = columns.filter((column) => !hidden.includes(column.key));
  return (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        <Button variant="outline" size="sm" aria-label="View options" className="ml-auto shrink-0">
          <Icon name="sliders-horizontal" className="size-4" />
          <span className="hidden sm:inline">View</span>
        </Button>
      </DropdownMenuTrigger>
      <DropdownMenuContent align="end" className="w-56">
        <DropdownMenuLabel className={MENU_HEADING}>Row density</DropdownMenuLabel>
        {/* A radio group reports the chosen value; density always has one, so there is no "none" to handle. */}
        <DropdownMenuRadioGroup value={density} onValueChange={(value) => onDensityChange(value as Density)}>
          <DropdownMenuRadioItem value="compact" onSelect={(event) => event.preventDefault()}>
            Compact
          </DropdownMenuRadioItem>
          <DropdownMenuRadioItem value="comfortable" onSelect={(event) => event.preventDefault()}>
            Comfortable
          </DropdownMenuRadioItem>
        </DropdownMenuRadioGroup>
        <DropdownMenuSeparator />
        <DropdownMenuLabel className={MENU_HEADING}>Columns</DropdownMenuLabel>
        <div className="max-h-64 overflow-y-auto">
          {columns.map((column) => {
            const shown = !hidden.includes(column.key);
            return (
              <DropdownMenuCheckboxItem
                key={column.key}
                checked={shown}
                // The table always keeps one column, or there would be nothing to see.
                disabled={shown && visible.length === 1}
                onSelect={(event) => event.preventDefault()}
                onCheckedChange={() => onHiddenChange(shown ? [...hidden, column.key] : hidden.filter((key) => key !== column.key))}
              >
                {column.label}
              </DropdownMenuCheckboxItem>
            );
          })}
        </div>
      </DropdownMenuContent>
    </DropdownMenu>
  );
}

export interface ListToolbarProps {
  /** How a stored filter value reads (a choice's label, else the value): the schema's, not the list's. */
  valueLabel: (field: string, value: string) => string;
  /** The model being listed: a relation filter searches `/models/{table}/{field}/options`. */
  table: string;
  /** The model's own field by name: where a filter's label, choices and related model come from when the list has not answered. */
  fieldOf: (name: string) => SchemaField | undefined;
  params: ListParams;
  /** Filters the server refused (a 422 naming them): their chips are drawn as refused. */
  refused: Record<string, string[]>;
  /** The model has something to search; a box that could only answer "nothing" is not drawn. */
  searchable: boolean;
  facets: Facet[];
  columns: ListColumn[];
  hidden: string[];
  density: Density;
  onSearch: (search: string) => void;
  onFilters: (filters: ListParams["filters"]) => void;
  onHiddenChange: (hidden: string[]) => void;
  onDensityChange: (density: Density) => void;
}

export function ListToolbar(props: ListToolbarProps) {
  const { params, facets } = props;
  // The related model of a field, from the schema, else from the facet the list advertised for it.
  const relatedOf = (field: string) => props.fieldOf(field)?.relation?.table ?? facets.find((facet) => facet.field === field)?.relation?.table;
  const filtered = Object.keys(params.filters).length;
  // Each line has one job, so nothing can land alone under a gap: the controls never wrap, and the applied filters wrap from
  // the left on a line of their own that exists only while something is applied.
  return (
    <div>
      <div className="flex items-center gap-2 p-3">
        {props.searchable && <SearchBox value={params.search} onSearch={props.onSearch} />}
        <FilterMenu table={props.table} facets={facets} filters={params.filters} valueLabel={props.valueLabel} onChange={props.onFilters} />
        <ViewMenu columns={props.columns} hidden={props.hidden} density={props.density} onHiddenChange={props.onHiddenChange} onDensityChange={props.onDensityChange} />
      </div>
      {filtered > 0 && (
        <div className="-mt-1 flex flex-wrap items-center gap-1.5 px-3 pb-3">
          <FilterChips table={props.table} facets={facets} filters={params.filters} refused={props.refused} relatedOf={relatedOf} fieldOf={props.fieldOf} valueLabel={props.valueLabel} onChange={props.onFilters} />
          {/* From two chips: with one, its × does the same thing. It clears the filters and leaves the search to its own ×. */}
          {filtered > 1 && (
            <Button variant="ghost" size="sm" className="h-8 px-2 text-[0.8125rem] text-muted-foreground hover:bg-accent hover:text-foreground sm:h-7" onClick={() => props.onFilters({})}>
              Clear filters
            </Button>
          )}
        </div>
      )}
    </div>
  );
}
