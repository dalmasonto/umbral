import { useEffect, useRef, useState } from "react";
import { Icon } from "@/components/icon";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Checkbox } from "@/components/ui/checkbox";
import { DropdownMenu, DropdownMenuCheckboxItem, DropdownMenuContent, DropdownMenuLabel, DropdownMenuSeparator, DropdownMenuTrigger } from "@/components/ui/dropdown-menu";
import { Input } from "@/components/ui/input";
import { Popover, PopoverContent, PopoverTrigger } from "@/components/ui/popover";
import { ToggleGroup, ToggleGroupItem } from "@/components/ui/toggle-group";
import type { Facet, ListColumn } from "@/lib/api-types";
import type { ListParams } from "@/features/models/list-params";
import type { Density } from "@/features/models/table-prefs";
import { RelationFilter, RelationValue } from "@/features/models/relation-filter";
import { useDebounced } from "@/lib/use-debounced";

const SEARCH_DELAY_MS = 300;

/** Typing searches after a short pause; Enter searches now; a search changed elsewhere (back, Clear) is adopted. */
function SearchBox({ value, onSearch }: { value: string; onSearch: (value: string) => void }) {
  const [text, setText] = useState(value);
  const sent = useRef(value);
  useEffect(() => {
    if (value !== sent.current) {
      sent.current = value;
      setText(value);
    }
  }, [value]);

  const debounced = useDebounced(text, SEARCH_DELAY_MS);
  useEffect(() => {
    if (debounced !== sent.current) {
      sent.current = debounced;
      onSearch(debounced);
    }
  }, [debounced, onSearch]);

  return (
    <div className="relative w-full max-w-xs">
      <Icon name="search" className="pointer-events-none absolute left-2.5 top-1/2 size-4 -translate-y-1/2 text-muted-foreground" />
      <Input
        type="search"
        value={text}
        placeholder="Search…"
        aria-label="Search this list"
        className="pl-8"
        onChange={(event) => setText(event.target.value)}
        onKeyDown={(event) => {
          if (event.key === "Enter") {
            sent.current = text;
            onSearch(text);
          }
        }}
      />
    </div>
  );
}

/** A facet the server lists without values but with a related model: chosen by searching that model, not by ticking. */
const isRelationFacet = (facet: Facet) => facet.relation !== undefined && !(facet.values && facet.values.length > 0);

function FilterMenu({
  table,
  facets,
  filters,
  relatedOf,
  onChange,
}: {
  table: string;
  facets: Facet[];
  filters: ListParams["filters"];
  relatedOf: (field: string) => string | undefined;
  onChange: (filters: ListParams["filters"]) => void;
}) {
  // A facet with neither values to tick nor a related model to search has nothing to offer: do not draw it.
  const offered = facets.filter((facet) => isRelationFacet(facet) || (facet.values && facet.values.length > 0));
  if (offered.length === 0) return null;
  const applied = Object.values(filters).reduce((count, values) => count + values.length, 0);

  const toggle = (field: string, value: string) => {
    const current = filters[field] ?? [];
    const next = current.includes(value) ? current.filter((item) => item !== value) : [...current, value];
    const { [field]: _removed, ...rest } = filters;
    onChange(next.length > 0 ? { ...rest, [field]: next } : rest);
  };
  // A relation holds one chosen record: choosing another replaces it, clearing removes the filter.
  const choose = (field: string, value: string | null) => {
    const { [field]: _removed, ...rest } = filters;
    onChange(value === null ? rest : { ...rest, [field]: [value] });
  };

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
        {offered.map((facet) =>
          isRelationFacet(facet) ? (
            <RelationFilter
              key={facet.field}
              table={table}
              facet={facet}
              related={relatedOf(facet.field)}
              selected={filters[facet.field]?.[0]}
              onChange={(value) => choose(facet.field, value)}
            />
          ) : (
            <fieldset key={facet.field} className="space-y-2">
              <legend className="text-xs font-medium text-muted-foreground">{facet.label}</legend>
              {facet.values!.map((entry) => {
                const value = String(entry.value);
                return (
                  <label key={value} className="flex cursor-pointer items-center gap-2 text-sm">
                    <Checkbox checked={(filters[facet.field] ?? []).includes(value)} onCheckedChange={() => toggle(facet.field, value)} />
                    <span className="flex-1 truncate">{entry.label}</span>
                    {entry.count !== undefined && <span className="text-xs tabular-nums text-muted-foreground">{entry.count}</span>}
                  </label>
                );
              })}
              {facet.truncated && <p className="text-xs text-muted-foreground">More values exist than are listed here.</p>}
            </fieldset>
          ),
        )}
      </PopoverContent>
    </Popover>
  );
}

function FilterChips({
  facets,
  filters,
  relatedOf,
  onChange,
}: {
  facets: Facet[];
  filters: ListParams["filters"];
  relatedOf: (field: string) => string | undefined;
  onChange: (filters: ListParams["filters"]) => void;
}) {
  return (
    <>
      {Object.entries(filters).map(([field, values]) => {
        const facet = facets.find((candidate) => candidate.field === field);
        const label = facet?.label ?? field;
        // A filter on a related record holds only its id: say who it is, the way the record names itself.
        const related = relatedOf(field);
        const shown = values.map((value) =>
          related ? <RelationValue key={value} table={related} id={value} /> : (facet?.values?.find((entry) => String(entry.value) === value)?.label ?? value),
        );
        return (
          <span key={field} className="inline-flex items-center gap-1.5 rounded-md border border-border bg-card py-1 pl-2.5 pr-1 text-sm">
            <span className="text-muted-foreground">{label}</span>
            <span className="font-medium">
              {shown.map((item, index) => (
                <span key={index}>
                  {index > 0 && ", "}
                  {item}
                </span>
              ))}
            </span>
            <button
              type="button"
              aria-label={`Remove the ${label} filter`}
              className="grid size-5 place-items-center rounded-sm text-muted-foreground hover:bg-accent hover:text-foreground"
              onClick={() => {
                const { [field]: _removed, ...rest } = filters;
                onChange(rest);
              }}
            >
              <Icon name="x" className="size-3.5" />
            </button>
          </span>
        );
      })}
    </>
  );
}

function ColumnsMenu({ columns, hidden, onChange }: { columns: ListColumn[]; hidden: string[]; onChange: (hidden: string[]) => void }) {
  const visible = columns.filter((column) => !hidden.includes(column.key));
  return (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        <Button variant="outline" size="sm">
          <Icon name="columns-3" className="size-4" />
          Columns
        </Button>
      </DropdownMenuTrigger>
      <DropdownMenuContent align="end" className="max-h-80 w-56 overflow-y-auto">
        <DropdownMenuLabel>Show columns</DropdownMenuLabel>
        <DropdownMenuSeparator />
        {columns.map((column) => {
          const shown = !hidden.includes(column.key);
          return (
            <DropdownMenuCheckboxItem
              key={column.key}
              checked={shown}
              // The table always keeps one column, or there would be nothing to see.
              disabled={shown && visible.length === 1}
              onSelect={(event) => event.preventDefault()}
              onCheckedChange={() => onChange(shown ? [...hidden, column.key] : hidden.filter((key) => key !== column.key))}
            >
              {column.label}
            </DropdownMenuCheckboxItem>
          );
        })}
      </DropdownMenuContent>
    </DropdownMenu>
  );
}

export interface ListToolbarProps {
  /** The model being listed: a relation filter searches `/models/{table}/{field}/options`. */
  table: string;
  /** The related model of a field, so a filter on a related record can name it. */
  relatedOf: (field: string) => string | undefined;
  params: ListParams;
  facets: Facet[];
  columns: ListColumn[];
  hidden: string[];
  density: Density;
  onSearch: (search: string) => void;
  onFilters: (filters: ListParams["filters"]) => void;
  onClear: () => void;
  onHiddenChange: (hidden: string[]) => void;
  onDensityChange: (density: Density) => void;
}

export function ListToolbar(props: ListToolbarProps) {
  const { params, facets } = props;
  const active = params.search !== "" || Object.keys(params.filters).length > 0;
  return (
    <div className="flex flex-wrap items-center gap-2 p-3">
      <SearchBox value={params.search} onSearch={props.onSearch} />
      <FilterMenu table={props.table} facets={facets} filters={params.filters} relatedOf={props.relatedOf} onChange={props.onFilters} />
      <FilterChips facets={facets} filters={params.filters} relatedOf={props.relatedOf} onChange={props.onFilters} />
      {active && (
        <Button variant="ghost" size="sm" onClick={props.onClear}>
          Clear
        </Button>
      )}
      <div className="ml-auto flex items-center gap-2">
        <ColumnsMenu columns={props.columns} hidden={props.hidden} onChange={props.onHiddenChange} />
        <ToggleGroup
          type="single"
          variant="outline"
          size="sm"
          value={props.density}
          aria-label="Row density"
          // A single-select group reports "" when the active item is clicked again; density always has a value.
          onValueChange={(value) => value && props.onDensityChange(value as Density)}
        >
          <ToggleGroupItem value="compact">Compact</ToggleGroupItem>
          <ToggleGroupItem value="comfortable">Comfortable</ToggleGroupItem>
        </ToggleGroup>
      </div>
    </div>
  );
}
