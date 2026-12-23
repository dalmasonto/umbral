import { Command as CommandPrimitive } from "cmdk";
import { createContext, Fragment, useContext, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { useLocation, useNavigate } from "react-router";
import { useQueries } from "@tanstack/react-query";
import { Icon } from "@/components/icon";
import { ErrorState, LoadingState } from "@/components/states";
import { Command, CommandGroup, CommandItem, CommandList } from "@/components/ui/command";
import { Dialog, DialogContent, DialogDescription, DialogHeader, DialogTitle } from "@/components/ui/dialog";
import { useNav } from "@/app/nav";
import { findTargets, goToTargets, highlight, paletteTargets, usableRecents, type PaletteTarget } from "@/app/palette-model";
import { readMemory, remember, rememberModelOpened, type PaletteMemory } from "@/app/palette-store";
import { useRecordSearch } from "@/app/record-search";
import { useApi } from "@/app/services";
import { useBootstrapData } from "@/app/session";
import { modelKeys } from "@/features/models/api";
import type { ModelSchema } from "@/lib/api-types";
import { paths } from "@/lib/links";
import { cn } from "@/lib/utils";

interface PaletteContextValue {
  open: boolean;
  setOpen: (open: boolean) => void;
}

const PaletteContext = createContext<PaletteContextValue | null>(null);

export function usePalette(): PaletteContextValue {
  const value = useContext(PaletteContext);
  if (!value) throw new Error("usePalette must be used inside <PaletteProvider>");
  return value;
}

const NO_MEMORY: PaletteMemory = { recent: [], uses: {} };

/** Owns the ⌘K / Ctrl+K dialog: one open state, shared by the keyboard shortcut and the search buttons. */
export function PaletteProvider({ children }: { children: ReactNode }) {
  const [open, setOpen] = useState(false);

  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if ((event.metaKey || event.ctrlKey) && event.key.toLowerCase() === "k") {
        event.preventDefault();
        setOpen((current) => !current);
      }
    };
    document.addEventListener("keydown", onKeyDown);
    return () => document.removeEventListener("keydown", onKeyDown);
  }, []);

  const value = useMemo(() => ({ open, setOpen }), [open]);
  return (
    <PaletteContext.Provider value={value}>
      <RememberVisits />
      {children}
      <CommandPalette />
    </PaletteContext.Provider>
  );
}

/** Notes where the person goes, so the dialog can open on what they use: each model's list, and each page. */
function RememberVisits() {
  const nav = useNav();
  const { capabilities } = useBootstrapData();
  const { pathname } = useLocation();
  const targets = useMemo(() => (nav.data ? paletteTargets(nav.data, capabilities) : []), [nav.data, capabilities]);

  // A model's list counts once per visit: this must not depend on `targets`, which changes when the nav arrives.
  useEffect(() => {
    const model = /^\/models\/([^/]+)$/.exec(pathname)?.[1];
    if (model) rememberModelOpened(decodeURIComponent(model));
  }, [pathname]);

  // A page is remembered once the nav can say what it is called (`remember` moves an entry up, it never adds a second).
  useEffect(() => {
    if (pathname === paths.home) return;
    const page = targets.find((target) => target.kind !== "model" && target.to === pathname);
    if (page) remember({ key: page.key, kind: "page", title: page.title, detail: page.detail, to: page.to, icon: page.icon });
  }, [pathname, targets]);
  return null;
}

/** A label with the letters the query matched drawn semibold. */
function Label({ text, ranges }: { text: string; ranges: Array<[number, number]> }) {
  return (
    <span className="truncate text-foreground">
      {/* Plain text for the unmatched runs, so the spaces between words stay in the name a screen reader speaks. */}
      {highlight(text, ranges).map((part, index) => (part.matched ? <b key={index} className="font-semibold">{part.text}</b> : <Fragment key={index}>{part.text}</Fragment>))}
    </span>
  );
}

const KBD = "inline-flex h-5 min-w-5 items-center justify-center rounded border border-border bg-background px-1 font-sans text-xs text-muted-foreground";

/** One row: an icon, the name, one detail in muted text, and on the right what it is. The selected row says what Enter does. */
function Row({ value, icon, title, ranges = [], detail, kind, onSelect }: { value: string; icon: string | null; title: string; ranges?: Array<[number, number]>; detail?: string; kind: string; onSelect: () => void }) {
  return (
    <CommandItem value={value} onSelect={onSelect} className="group/row h-11 gap-2.5 rounded-md px-2 py-0 sm:h-9">
      <Icon name={icon} fallback="table" className="size-4 shrink-0 text-muted-foreground" />
      <Label text={title} ranges={ranges} />
      {detail && <span className="hidden min-w-0 truncate text-muted-foreground sm:inline">{detail}</span>}
      <span className="ml-auto shrink-0 pl-2 text-xs text-muted-foreground">{kind}</span>
      <kbd aria-hidden="true" className={cn(KBD, "hidden group-data-[selected=true]/row:inline-flex")}>
        ↵
      </kbd>
    </CommandItem>
  );
}

const GROUP = "p-0 pb-1 [&_[cmdk-group-heading]]:flex [&_[cmdk-group-heading]]:h-7 [&_[cmdk-group-heading]]:items-center [&_[cmdk-group-heading]]:px-2 [&_[cmdk-group-heading]]:py-0";

/**
 * The model on screen, then up to two more that can be searched: where a typed query can be handed on. The two more are the
 * models this person opens most (what Go to ranks), so they are places they actually work in: a model never opened is not
 * offered, because the first two in the menu's order are usually plugin internals nobody asked for. A model is searchable when
 * its schema says so (the schemas are cached, so a model already seen costs nothing).
 */
function useSearchableModels(targets: PaletteTarget[], uses: Record<string, number>, current: string | undefined, enabled: boolean): PaletteTarget[] {
  const api = useApi();
  const byTable = useMemo(() => new Map(targets.flatMap((target) => (target.table ? [[target.table, target] as const] : []))), [targets]);
  const candidates = useMemo(() => {
    const opened = targets.filter((target) => target.table !== undefined && (uses[target.table] ?? 0) > 0);
    const ranked = goToTargets(opened, uses, 6).flatMap((target) => (target.table ? [target.table] : []));
    return [...new Set([...(current && byTable.has(current) ? [current] : []), ...ranked])].slice(0, 4);
  }, [targets, uses, current, byTable]);
  const schemas = useQueries({
    queries: candidates.map((table) => ({
      queryKey: modelKeys.schema(table),
      queryFn: () => api.get<ModelSchema>(`/models/${encodeURIComponent(table)}/schema`),
      staleTime: 5 * 60_000,
      enabled,
    })),
  });
  return useMemo(() => {
    const searchable = candidates.flatMap((table, index) => (schemas[index]?.data?.searchable ? [byTable.get(table)!] : []));
    // The model on screen first, whatever its rank, then at most two others.
    const first = searchable.filter((target) => target.table === current);
    const others = searchable.filter((target) => target.table !== current);
    return [...first, ...others].slice(0, first.length > 0 ? 3 : 2);
  }, [candidates, schemas, byTable, current]);
}

/** Two rows that hold the Records group's place while the server answers, so nothing jumps when it does. */
function RecordsPlaceholder() {
  return (
    <CommandGroup heading="Records" className={GROUP} aria-busy="true">
      {[0, 1].map((n) => (
        <div key={n} aria-hidden="true" className="flex h-11 items-center gap-2.5 px-2 sm:h-9">
          <span className="size-4 shrink-0 animate-pulse rounded bg-muted" />
          <span className={cn("h-3 animate-pulse rounded bg-muted", n ? "w-40" : "w-56")} />
        </div>
      ))}
    </CommandGroup>
  );
}

/**
 * Finds a record, a model or a page. Before anything is typed it opens on what this person had open last and the places
 * they go most (never the whole model list: that is the sidebar's job); typing matches the start of a word in a label,
 * and, past two characters and a pause, asks the server for records (`GET /search`). The other groups never wait for it.
 */
function CommandPalette() {
  const { open, setOpen } = usePalette();
  const nav = useNav();
  const navigate = useNavigate();
  const { capabilities } = useBootstrapData();
  const { pathname } = useLocation();
  const [query, setQuery] = useState("");
  const typed = query.trim();
  /** What had focus when the dialog opened: a controlled dialog has no trigger for Radix to give focus back to. */
  const opener = useRef<HTMLElement | null>(null);

  const memory = useMemo(() => (open ? readMemory() : NO_MEMORY), [open]);
  const targets = useMemo(() => (nav.data ? paletteTargets(nav.data, capabilities) : []), [nav.data, capabilities]);
  const current = /^\/models\/([^/]+)/.exec(pathname)?.[1];
  const currentTable = current ? decodeURIComponent(current) : undefined;
  const searchIn = useSearchableModels(targets, memory.uses, currentTable, open && typed.length > 0);
  const records = useRecordSearch(typed, open);
  /** The row a person moved to with the arrow keys or the pointer; until then the selection follows the first row. */
  const [moved, setMoved] = useState<string | null>(null);
  /**
   * True while the event that moved the pointer or pressed an arrow key is still being handled, so the selection the list reports in
   * that same event is the person's and the list's own choosing of a row (it picks one whenever its rows change) is not taken for it.
   */
  const byPerson = useRef(false);
  const personActed = () => {
    byPerson.current = true;
    setTimeout(() => {
      byPerson.current = false;
    }, 0);
  };
  const iconOf = useMemo(() => new Map(targets.flatMap((target) => (target.table ? [[target.table, target.icon] as const] : []))), [targets]);

  const go = (to: string) => {
    setOpen(false);
    void navigate(to);
  };
  const onOpenChange = (next: boolean) => {
    setOpen(next);
    if (!next) setQuery("");
    byPerson.current = false;
    setMoved(null);
  };
  const type = (next: string) => {
    setQuery(next);
    // A new query starts again from its first row.
    byPerson.current = false;
    setMoved(null);
  };

  const recents = useMemo(() => usableRecents(memory, targets), [memory, targets]);
  const goTo = useMemo(() => goToTargets(targets, memory.uses), [targets, memory.uses]);
  const hits = useMemo(() => (typed ? findTargets(targets, typed, memory.uses) : []), [targets, typed, memory.uses]);

  const models = targets.filter((target) => target.kind === "model").length;
  const pages = targets.length - models;
  const found = records.state === "done" ? records.results : [];
  const resultCount = hits.length + found.length + searchIn.length;
  // The first row, in the order the groups are drawn: Enter opens what is at the top, and records arriving later (they come
  // from the server after a pause) go above "Search in", so the selection has to move up to them rather than stay where it was.
  const firstRow = hits[0] ? `hit ${hits[0].target.key}` : found[0] ? `record ${found[0].table} ${found[0].id}` : searchIn[0] ? `searchin ${searchIn[0].key}` : "";
  const waiting = records.state === "pending";
  // "Nothing found" is about what was searched: not said while records are still coming, and not said when they could not be
  // searched (that would claim there are none). Search in is still offered under it, because a list search can find what a name cannot.
  const nothing = typed.length > 0 && hits.length === 0 && found.length === 0 && records.state !== "pending" && records.state !== "error";
  const hint = !nav.data
    ? ""
    : typed
      ? waiting
        ? "Searching records"
        : nothing
          ? "No matches"
          : `${resultCount} result${resultCount === 1 ? "" : "s"}`
      : `${nav.data.apps.length} plugins, ${models} models, ${pages} pages`;

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogHeader className="sr-only">
        <DialogTitle>Search</DialogTitle>
        <DialogDescription>Search records, models and pages</DialogDescription>
      </DialogHeader>
      <DialogContent
        showCloseButton={false}
        // Runs before focus moves into the dialog, so the active element is still the one to go back to.
        onOpenAutoFocus={() => {
          opener.current = document.activeElement instanceof HTMLElement ? document.activeElement : null;
        }}
        onCloseAutoFocus={(event) => {
          const back = opener.current;
          opener.current = null;
          // Back to where the person was, unless it is gone (a navigation replaced the page): then Radix's own choice stands.
          if (back && back !== document.body && back.isConnected) {
            event.preventDefault();
            back.focus();
          }
        }}
        className="top-24 translate-y-0 gap-0 overflow-hidden rounded-xl p-0 shadow-2xl max-sm:top-2 max-sm:max-w-[calc(100%-1rem)] sm:max-w-xl"
      >
        <Command
          shouldFilter={false}
          loop
          className="rounded-xl"
          value={typed ? (moved ?? firstRow) : (moved ?? undefined)}
          onValueChange={(value) => {
            if (byPerson.current) setMoved(value);
          }}
          onKeyDownCapture={(event) => {
            if (event.key === "ArrowDown" || event.key === "ArrowUp") personActed();
          }}
          onPointerMoveCapture={personActed}
        >
          <div className="flex h-12 items-center gap-2.5 border-b border-border px-3.5">
            <Icon name="search" className="size-4 shrink-0 text-muted-foreground" />
            <CommandPrimitive.Input
              value={query}
              onValueChange={type}
              placeholder="Search records, models and pages"
              aria-label="Search"
              className="w-full bg-transparent text-sm text-foreground outline-hidden placeholder:text-muted-foreground"
            />
            <kbd className={KBD}>Esc</kbd>
          </div>
          <CommandList className="max-h-[26rem] p-1.5">
            {nav.isPending && (
              <div className="p-4">
                <LoadingState label="Loading" rows={3} />
              </div>
            )}
            {nav.isError && (
              <div className="p-4">
                <ErrorState error={nav.error} onRetry={() => void nav.refetch()} />
              </div>
            )}
            {nav.data && !typed && (
              <>
                {recents.length > 0 && (
                  <CommandGroup heading="Recent" className={GROUP}>
                    {recents.map((entry) => (
                      <Row key={entry.key} value={`recent ${entry.key}`} icon={entry.icon} title={entry.title} kind={entry.detail} onSelect={() => go(entry.to)} />
                    ))}
                  </CommandGroup>
                )}
                <CommandGroup heading="Go to" className={GROUP}>
                  {goTo.map((target) => (
                    <Row key={target.key} value={`goto ${target.key}`} icon={target.icon} title={target.title} kind={target.detail} onSelect={() => go(target.to)} />
                  ))}
                </CommandGroup>
              </>
            )}
            {nav.data && typed && (
              <>
                {nothing && (
                  <p role="status" className="px-2 pb-2 pt-2.5 text-sm text-muted-foreground">
                    No model, page or record matches <span className="font-medium text-foreground">“{typed}”</span>.
                  </p>
                )}
                {hits.length > 0 && (
                  <CommandGroup heading="Models and pages" className={GROUP}>
                    {hits.map(({ target, ranges }) => (
                      <Row key={target.key} value={`hit ${target.key}`} icon={target.icon} title={target.title} ranges={ranges} kind={target.detail} onSelect={() => go(target.to)} />
                    ))}
                  </CommandGroup>
                )}
                {waiting && <RecordsPlaceholder />}
                {records.state === "error" && (
                  <CommandGroup heading="Records" className={GROUP}>
                    <p role="alert" className="px-2 py-1.5 text-sm text-muted-foreground">
                      Records could not be searched.
                    </p>
                  </CommandGroup>
                )}
                {found.length > 0 && (
                  <CommandGroup heading="Records" className={GROUP}>
                    {found.map((hit) => (
                      <Row
                        key={`${hit.table}:${hit.id}`}
                        value={`record ${hit.table} ${hit.id}`}
                        icon={iconOf.get(hit.table) ?? null}
                        title={hit.label}
                        kind={hit.model_label}
                        onSelect={() => go(paths.record(hit.table, hit.id))}
                      />
                    ))}
                  </CommandGroup>
                )}
                {searchIn.length > 0 && (
                  <CommandGroup heading="Search in" className={GROUP}>
                    {searchIn.map((target) => (
                      <Row
                        key={target.key}
                        value={`searchin ${target.key}`}
                        icon="search"
                        title={`Search ${target.title} for “${typed}”`}
                        kind={target.table === currentTable ? "This model" : target.detail}
                        onSelect={() => go(`${paths.model(target.table ?? "")}?search=${encodeURIComponent(typed)}`)}
                      />
                    ))}
                  </CommandGroup>
                )}
              </>
            )}
          </CommandList>
          <div className="flex items-center justify-between gap-3 border-t border-border bg-muted/40 px-3.5 py-2 text-xs text-muted-foreground">
            {/* A phone has no arrow keys, and the hints would wrap and cut the count: it shows the count alone. */}
            <span className="hidden items-center gap-3 sm:flex">
              <span className="flex items-center gap-1 whitespace-nowrap">
                <kbd className={KBD}>↑</kbd>
                <kbd className={KBD}>↓</kbd>
                to move
              </span>
              <span className="flex items-center gap-1 whitespace-nowrap">
                <kbd className={KBD}>↵</kbd>
                to open
              </span>
            </span>
            <span role="status" className="truncate tabular-nums">
              {hint}
            </span>
          </div>
        </Command>
      </DialogContent>
    </Dialog>
  );
}
