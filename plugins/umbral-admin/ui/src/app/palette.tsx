import { createContext, useContext, useEffect, useMemo, useState, type ReactNode } from "react";
import { useNavigate } from "react-router";
import { Icon } from "@/components/icon";
import { ErrorState, LoadingState } from "@/components/states";
import {
  CommandDialog,
  CommandEmpty,
  CommandGroup,
  CommandInput,
  CommandItem,
  CommandList,
} from "@/components/ui/command";
import { navTargets, useNav } from "@/app/nav";
import { paths } from "@/lib/links";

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

/** Owns the ⌘K / Ctrl+K palette: one open state, shared by the keyboard shortcut and the search buttons. */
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
      {children}
      <CommandPalette />
    </PaletteContext.Provider>
  );
}

/** Reaches every model and view the user can open. Records join it when the palette search endpoint is on the envelope. */
function CommandPalette() {
  const { open, setOpen } = usePalette();
  const nav = useNav();
  const navigate = useNavigate();

  const go = (to: string) => {
    setOpen(false);
    void navigate(to);
  };

  const groups = useMemo(() => {
    const byGroup = new Map<string, ReturnType<typeof navTargets>>();
    for (const target of nav.data ? navTargets(nav.data) : []) {
      byGroup.set(target.group, [...(byGroup.get(target.group) ?? []), target]);
    }
    return [...byGroup.entries()];
  }, [nav.data]);

  return (
    <CommandDialog open={open} onOpenChange={setOpen} title="Search" description="Jump to a model or view">
      <CommandInput placeholder="Jump to a model or view…" />
      <CommandList>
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
        {nav.data && (
          <>
            <CommandEmpty>No models or views match.</CommandEmpty>
            <CommandGroup heading="Go to">
              <CommandItem value="Overview dashboard home" onSelect={() => go(paths.home)}>
                <Icon name="layout-dashboard" className="size-4 text-muted-foreground" />
                Overview
              </CommandItem>
            </CommandGroup>
            {groups.map(([group, targets]) => (
              <CommandGroup key={group} heading={group}>
                {targets.map((target) => (
                  <CommandItem
                    key={target.key}
                    value={`${target.label} ${target.detail} ${target.group}`}
                    onSelect={() => go(target.to)}
                  >
                    <Icon name={target.icon} fallback="table-2" className="size-4 text-muted-foreground" />
                    <span className="truncate">{target.label}</span>
                    <span className="ml-auto truncate font-mono text-xs text-muted-foreground">{target.detail}</span>
                  </CommandItem>
                ))}
              </CommandGroup>
            ))}
          </>
        )}
      </CommandList>
    </CommandDialog>
  );
}
