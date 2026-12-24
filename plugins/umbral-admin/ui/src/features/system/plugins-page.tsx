import { useState } from "react";
import { useSearchParams } from "react-router";
import { EntityLink } from "@/components/entity-link";
import { Icon } from "@/components/icon";
import { QueryBoundary } from "@/components/query-boundary";
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from "@/components/ui/table";
import { usePlugins } from "@/features/system/api";
import type { MigrationStatus, PluginInfo } from "@/lib/api-types";
import { cn } from "@/lib/utils";

/** "tenants" → "Tenants", "umbral_logs" → "Umbral logs": a plugin has a name, not a label, in the registry. */
export function humanize(name: string): string {
  const words = name.replaceAll(/[_-]+/g, " ").trim();
  return words.charAt(0).toUpperCase() + words.slice(1);
}

const STATUS: Record<MigrationStatus, { label: string; icon: string; tone: string }> = {
  applied: { label: "Applied", icon: "check", tone: "text-muted-foreground" },
  pending: { label: "Pending", icon: "clock", tone: "rounded-md border border-warning/40 bg-warning/10 px-1.5 py-0.5 font-medium text-warning" },
  out_of_order: { label: "Out of order", icon: "triangle-alert", tone: "rounded-md border border-warning/40 bg-warning/10 px-1.5 py-0.5 font-medium text-warning" },
  applied_but_missing: { label: "Applied, file missing", icon: "circle-alert", tone: "rounded-md border border-destructive/30 bg-destructive/10 px-1.5 py-0.5 font-medium text-destructive" },
};

function StatusMark({ status }: { status: MigrationStatus }) {
  const { label, icon, tone } = STATUS[status];
  return (
    <span className={cn("inline-flex shrink-0 items-center gap-1 text-xs", tone)}>
      <Icon name={icon} className="size-3" />
      {label}
    </span>
  );
}

/** "14 applied, 2 pending" from the counts, with nothing said about a status that has none. */
function MigrationSummary({ plugin }: { plugin: PluginInfo }) {
  if (!plugin.migrations) return <span className="text-muted-foreground">Unavailable</span>;
  const { counts } = plugin.migrations;
  // A plugin with no migrations at all says nothing, as an em dash: "0 applied" reads as a problem it does not have.
  if (counts.applied + counts.pending + counts.out_of_order + counts.applied_but_missing === 0) {
    return (
      <span className="text-muted-foreground" aria-label="No migrations" title="No migrations">
        —
      </span>
    );
  }
  const unusual = (["pending", "out_of_order", "applied_but_missing"] as const).filter((status) => counts[status] > 0);
  return (
    <span className="tabular-nums">
      <span className="text-muted-foreground">{counts.applied} applied</span>
      {unusual.map((status) => (
        <span key={status} className={cn("ml-1.5 inline-flex items-center gap-1 text-xs", STATUS[status].tone)}>
          <Icon name={STATUS[status].icon} className="size-3" />
          {counts[status]} {STATUS[status].label.toLowerCase()}
        </span>
      ))}
    </span>
  );
}

function PluginDetail({ plugin, label, labelOf, onSelect }: { plugin: PluginInfo; label: string; labelOf: (name: string) => string; onSelect: (name: string) => void }) {
  const entries = plugin.migrations?.entries ?? [];
  // The newest first, three of them: the rest are the count above.
  const recent = [...entries].reverse().slice(0, 3);
  const earlier = entries.length - recent.length;
  return (
    <div className="rounded-lg border border-border bg-card" aria-live="polite">
      <div className="border-b border-border p-4">
        <h2 className="text-base font-semibold">{label}</h2>
        <p className="mt-0.5 text-sm text-muted-foreground">
          Loaded {ordinal(plugin.order)}.
          {plugin.depends_on.length > 0 && (
            <>
              {" "}
              Depends on{" "}
              {plugin.depends_on.map((name, index) => (
                <span key={name}>
                  {index > 0 && (index === plugin.depends_on.length - 1 ? " and " : ", ")}
                  <button type="button" onClick={() => onSelect(name)} className="font-medium text-foreground underline decoration-1 underline-offset-4 decoration-muted-foreground/50 hover:decoration-foreground">
                    {labelOf(name)}
                  </button>
                </span>
              ))}
              .
            </>
          )}
        </p>
      </div>

      <section aria-labelledby="plugin-models" className="border-b border-border p-4">
        <h3 id="plugin-models" className="text-sm font-medium">
          Models <span className="font-normal tabular-nums text-muted-foreground">{plugin.models.length}</span>
        </h3>
        {plugin.models.length === 0 ? (
          <p className="mt-2 text-sm text-muted-foreground">None.</p>
        ) : (
          <ul className="mt-2 divide-y divide-border rounded-md border border-border text-sm">
            {plugin.models.map((model) => (
              <li key={model.table} className="px-3 py-1.5">
                <EntityLink to={{ kind: "model", table: model.table, target: model.target, note: model.target_note }} className="font-medium">
                  {model.label}
                </EntityLink>
              </li>
            ))}
          </ul>
        )}
      </section>

      <section aria-labelledby="plugin-migrations" className="border-b border-border p-4">
        <h3 id="plugin-migrations" className="text-sm font-medium">
          Migrations <span className="font-normal tabular-nums text-muted-foreground">{entries.length}</span>
        </h3>
        {!plugin.migrations ? (
          <p className="mt-2 text-sm text-muted-foreground">The migration status could not be read.</p>
        ) : entries.length === 0 ? (
          <p className="mt-2 text-sm text-muted-foreground">This plugin has no migrations.</p>
        ) : (
          <>
            <ul className="mt-2 space-y-1.5 text-sm">
              {recent.map((entry) => (
                <li key={entry.name} className="flex items-center justify-between gap-3">
                  <span className="truncate font-mono text-xs">{entry.name}</span>
                  <StatusMark status={entry.status} />
                </li>
              ))}
            </ul>
            {earlier > 0 && <p className="mt-2 text-xs text-muted-foreground">{earlier} earlier migration{earlier === 1 ? " is" : "s are"} listed in the total above.</p>}
          </>
        )}
      </section>

      <section aria-labelledby="plugin-adds" className="p-4">
        <h3 id="plugin-adds" className="text-sm font-medium">
          Commands
        </h3>
        {plugin.commands.length === 0 ? (
          <p className="mt-2 text-sm text-muted-foreground">None.</p>
        ) : (
          <>
            <dl className="mt-2 space-y-2 text-sm">
              {plugin.commands.map((command) => (
                <div key={command.name} className="flex items-baseline justify-between gap-3">
                  <dt className="rounded-md border border-border px-1.5 py-0.5 font-mono text-xs">{command.name}</dt>
                  <dd className="text-right text-muted-foreground">{command.about}</dd>
                </div>
              ))}
            </dl>
            <p className="mt-2 text-xs text-muted-foreground">
              Commands run from a terminal with <span className="font-mono">umbral &lt;command&gt;</span>.
            </p>
          </>
        )}
      </section>
    </div>
  );
}

function ordinal(n: number): string {
  const rule = new Intl.PluralRules("en", { type: "ordinal" }).select(n);
  return `${n}${{ one: "st", two: "nd", few: "rd", other: "th", zero: "th", many: "th" }[rule]}`;
}

/**
 * Everything this app loads, in load order, and what each plugin adds: its models (each a link to its list), its
 * migrations and what is pending, and its commands. Superusers only. Which plugin owns a view or a widget is not in the
 * registry, so neither is shown here (gaps8 #67).
 */
export function PluginsPage() {
  const query = usePlugins();
  const [search, setSearch] = useSearchParams();
  const [filter, setFilter] = useState("");
  const term = filter.trim().toLowerCase();

  return (
    <div className="space-y-6">
      <header className="space-y-1">
        <h1 className="text-xl font-semibold tracking-tight">Plugins</h1>
        <p className="max-w-2xl text-sm text-muted-foreground">Everything this app loads, in load order, and what each one adds to the admin.</p>
      </header>

      <QueryBoundary query={query} isEmpty={(data) => data.plugins.length === 0} empty={<p className="text-sm text-muted-foreground">No plugins are loaded.</p>}>
        {(data) => {
          // A plugin is named by the registry's own title (`PluginInfo.title`: "REST", "OAuth", "Row-level security"), which is sent for EVERY
          // plugin: the sidebar's labels exist only for plugins that own a model, and a title derived from the key spells "Rest" and "Oauth".
          // A name the registry does not list (a dependency that was never registered) is shown as the key it was given.
          const titles = new Map(data.plugins.map((plugin) => [plugin.name, plugin.title]));
          const labelOf = (name: string) => titles.get(name) ?? name;
          const shown = data.plugins.filter((plugin) => !term || plugin.name.toLowerCase().includes(term) || labelOf(plugin.name).toLowerCase().includes(term));
          // The one the address names, else the first: the detail pane is never an empty box with an instruction in it.
          const selected = data.plugins.find((plugin) => plugin.name === search.get("plugin")) ?? data.plugins[0];
          const select = (name: string) => setSearch((current) => { const next = new URLSearchParams(current); next.set("plugin", name); return next; });
          return (
            <div className="grid grid-cols-12 items-start gap-4">
              <div className="col-span-12 overflow-x-auto rounded-lg border border-border bg-card lg:col-span-7">
                <div className="p-3">
                  <label className="flex h-8 w-full items-center gap-2 rounded-md border border-input bg-background px-2.5 focus-within:ring-2 focus-within:ring-ring sm:w-64">
                    <Icon name="search" className="size-3.5 text-muted-foreground" />
                    <input type="text" value={filter} onChange={(event) => setFilter(event.target.value)} placeholder="Filter plugins" aria-label="Filter plugins" className="w-full bg-transparent text-sm placeholder:text-muted-foreground focus:outline-none" />
                  </label>
                </div>
                <Table>
                  <caption className="sr-only">Plugins in load order</caption>
                  <TableHeader>
                    <TableRow className="hover:bg-transparent">
                      <TableHead className="w-12 text-right">Order</TableHead>
                      <TableHead>Plugin</TableHead>
                      <TableHead className="text-right">Models</TableHead>
                      <TableHead>Migrations</TableHead>
                    </TableRow>
                  </TableHeader>
                  <TableBody>
                    {shown.length === 0 && (
                      <TableRow>
                        <TableCell colSpan={4} className="py-6 text-center text-muted-foreground">
                          No plugin matches.
                        </TableCell>
                      </TableRow>
                    )}
                    {shown.map((plugin) => (
                      <TableRow
                        key={plugin.name}
                        tabIndex={0}
                        aria-current={selected?.name === plugin.name ? "true" : undefined}
                        aria-label={labelOf(plugin.name)}
                        onClick={() => select(plugin.name)}
                        onKeyDown={(event) => {
                          if (event.key === "Enter") {
                            event.preventDefault();
                            select(plugin.name);
                          }
                        }}
                        className={cn("cursor-pointer focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-ring", selected?.name === plugin.name && "bg-muted/60")}
                      >
                        <TableCell className="text-right tabular-nums text-muted-foreground">{plugin.order}</TableCell>
                        <TableCell className="font-medium">{labelOf(plugin.name)}</TableCell>
                        <TableCell className={cn("text-right tabular-nums", plugin.models.length === 0 && "text-muted-foreground")}>{plugin.models.length}</TableCell>
                        <TableCell>
                          <MigrationSummary plugin={plugin} />
                        </TableCell>
                      </TableRow>
                    ))}
                  </TableBody>
                </Table>
                {!data.migrations_available && <p className="border-t border-border px-4 py-2 text-xs text-muted-foreground">Migration status could not be read, so it is not shown.</p>}
              </div>
              <div className="col-span-12 lg:sticky lg:top-20 lg:col-span-5">
                {selected && <PluginDetail plugin={selected} label={labelOf(selected.name)} labelOf={labelOf} onSelect={select} />}
              </div>
            </div>
          );
        }}
      </QueryBoundary>
    </div>
  );
}
