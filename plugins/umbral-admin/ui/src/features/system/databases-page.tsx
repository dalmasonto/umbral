import { useQueryClient } from "@tanstack/react-query";
import { Icon } from "@/components/icon";
import { TextLink } from "@/components/entity-link";
import { QueryBoundary } from "@/components/query-boundary";
import { Button } from "@/components/ui/button";
import { useDatabases, useMigrations } from "@/features/system/api";
import { humanize } from "@/features/system/plugins-page";
import { useNav } from "@/app/nav";
import type { DatabaseInfo, MigrationStatus, MigrationsPayload } from "@/lib/api-types";
import { formatNumber } from "@/lib/format";
import { paths } from "@/lib/links";
import { cn } from "@/lib/utils";

const BACKENDS: Record<string, string> = { postgres: "PostgreSQL", postgresql: "PostgreSQL", sqlite: "SQLite", mysql: "MySQL" };
const backendName = (backend: string) => BACKENDS[backend.toLowerCase()] ?? humanize(backend);

/** Connections in use are the pool's size less its idle ones, out of the most it may open: nothing more is known. */
function PoolMeter({ pool }: { pool: NonNullable<DatabaseInfo["pool"]> }) {
  const inUse = Math.max(0, pool.size - pool.idle);
  const percent = pool.max > 0 ? Math.min(100, Math.round((inUse / pool.max) * 100)) : 0;
  return (
    <div className="col-span-2">
      <dt className="flex items-baseline justify-between text-muted-foreground">
        <span>Connections in use</span>
        <span className="tabular-nums text-foreground">
          {inUse} of {pool.max}
        </span>
      </dt>
      <dd className="mt-1.5">
        <div className="h-2 overflow-hidden rounded-full bg-muted" role="progressbar" aria-label="Connections in use" aria-valuemin={0} aria-valuemax={pool.max} aria-valuenow={inUse}>
          <div className="h-full rounded-full bg-primary" style={{ width: `${percent}%` }} />
        </div>
        <div className="mt-1 text-xs tabular-nums text-muted-foreground">{pool.idle} idle</div>
      </dd>
    </div>
  );
}

function DatabaseCard({ database }: { database: DatabaseInfo }) {
  return (
    <section aria-labelledby={`db-${database.alias}`} className="col-span-12 rounded-lg border border-border bg-card lg:col-span-6">
      <div className="flex flex-wrap items-center justify-between gap-2 border-b border-border px-4 py-3">
        <h2 id={`db-${database.alias}`} className="flex items-center gap-2 text-base font-semibold">
          <Icon name="database" className="size-4 text-muted-foreground" />
          <span className="font-mono text-sm">{database.alias}</span>
          {database.default && <span className="rounded-md border border-border px-1.5 py-0.5 text-xs font-normal text-muted-foreground">default</span>}
        </h2>
        <span className="text-sm text-muted-foreground">{database.reachable && database.version ? `${backendName(database.backend)} ${database.version}` : backendName(database.backend)}</span>
      </div>
      {database.reachable ? (
        <dl className="grid grid-cols-2 gap-x-6 gap-y-3 p-4 text-sm">
          {database.pool ? <PoolMeter pool={database.pool} /> : null}
          <div>
            <dt className="text-muted-foreground">Models stored here</dt>
            <dd className="mt-0.5 tabular-nums">{formatNumber(database.models)}</dd>
          </div>
        </dl>
      ) : (
        // Never a zero for what is not known: the database did not answer, so its version, pool and extensions are blank.
        <p role="alert" className="flex items-center gap-2 p-4 text-sm text-muted-foreground">
          <Icon name="circle-alert" className="size-4 text-destructive" />
          Could not reach this database.
        </p>
      )}
    </section>
  );
}

const STATUS: Record<MigrationStatus, { label: string; icon: string; tone: string }> = {
  applied: { label: "Up to date", icon: "circle-check", tone: "border-success/30 bg-success/10 text-success" },
  pending: { label: "Pending", icon: "clock", tone: "border-warning/40 bg-warning/10 text-warning" },
  out_of_order: { label: "Out of order", icon: "triangle-alert", tone: "border-warning/40 bg-warning/10 text-warning" },
  applied_but_missing: { label: "File missing", icon: "circle-alert", tone: "border-destructive/30 bg-destructive/10 text-destructive" },
};

/** The worst thing wrong with a plugin's migrations, which is the status shown for it. */
function worst(plugin: MigrationsPayload["plugins"][number]): MigrationStatus {
  if (plugin.counts.applied_but_missing > 0) return "applied_but_missing";
  if (plugin.counts.out_of_order > 0) return "out_of_order";
  if (plugin.counts.pending > 0) return "pending";
  return "applied";
}

function MigrationsSection({ labelOf, defaultAlias }: { labelOf: (name: string) => string; defaultAlias: string | null }) {
  const query = useMigrations();
  return (
    <section aria-labelledby="db-mig" className="space-y-3">
      <h2 id="db-mig" className="text-sm font-medium">
        Migrations by plugin
      </h2>
      <QueryBoundary query={query} isEmpty={(data) => data.plugins.length === 0 && data.orphaned.length === 0} empty={<p className="text-sm text-muted-foreground">No plugin has migrations.</p>}>
        {(data) => (
          <>
            {data.has_critical_drift && (
              <div role="alert" className="flex items-start gap-3 rounded-lg border border-destructive/30 bg-destructive/10 p-4 text-sm">
                <Icon name="circle-alert" className="mt-0.5 size-4 shrink-0 text-destructive" />
                <p>
                  <span className="font-medium">Migrations do not match the database.</span> A migration is recorded as applied but its file is missing, or was applied out of order. Fix this before applying anything else.
                </p>
              </div>
            )}
            {data.pending > 0 && (
              <div role="status" className="flex items-start gap-3 rounded-lg border border-warning/40 bg-warning/10 p-4 text-sm">
                <Icon name="triangle-alert" className="mt-0.5 size-4 shrink-0 text-warning" />
                <p>
                  <span className="font-medium">
                    {data.pending} migration{data.pending === 1 ? " is" : "s are"} not applied{defaultAlias ? <> on <span className="font-mono text-xs">{defaultAlias}</span></> : ""}.
                  </span>{" "}
                  <span className="text-muted-foreground">
                    Apply {data.pending === 1 ? "it" : "them"} from a terminal with <code className="rounded bg-background px-1 py-0.5 font-mono text-xs text-foreground">umbral migrate</code>.
                  </span>
                </p>
              </div>
            )}
            <div className="overflow-x-auto rounded-lg border border-border bg-card">
              <table className="w-full text-left text-sm">
                <caption className="sr-only">Migrations by plugin</caption>
                <thead className="bg-muted/40 text-xs font-medium text-muted-foreground">
                  <tr>
                    <th scope="col" className="h-9 px-3 font-medium">Plugin</th>
                    <th scope="col" className="h-9 px-3 text-right font-medium">Applied</th>
                    <th scope="col" className="h-9 px-3 text-right font-medium">Pending</th>
                    <th scope="col" className="h-9 px-3 font-medium">Not applied yet</th>
                    <th scope="col" className="h-9 px-3 font-medium">Status</th>
                  </tr>
                </thead>
                <tbody>
                  {data.plugins.map((plugin) => {
                    const status = worst(plugin);
                    const notApplied = plugin.entries.filter((entry) => entry.status !== "applied").map((entry) => entry.name);
                    return (
                      <tr key={plugin.plugin} className="border-t border-border">
                        <td className="px-3 py-2">
                          <TextLink to={`${paths.plugins}?plugin=${encodeURIComponent(plugin.plugin)}`} className="font-medium">
                            {labelOf(plugin.plugin)}
                          </TextLink>
                        </td>
                        <td className="px-3 py-2 text-right tabular-nums">{plugin.counts.applied}</td>
                        <td className={cn("px-3 py-2 text-right tabular-nums", plugin.counts.pending === 0 ? "text-muted-foreground" : "font-medium")}>{plugin.counts.pending}</td>
                        <td className="px-3 py-2 font-mono text-xs">{notApplied.length > 0 ? notApplied.join(", ") : <span className="text-muted-foreground" title="None">—</span>}</td>
                        <td className="px-3 py-2">
                          <span className={cn("inline-flex items-center gap-1 rounded-md border px-1.5 py-0.5 text-xs font-medium", STATUS[status].tone)}>
                            <Icon name={STATUS[status].icon} className="size-3" />
                            {STATUS[status].label}
                          </span>
                        </td>
                      </tr>
                    );
                  })}
                </tbody>
              </table>
            </div>
            {data.orphaned.length > 0 && (
              <div className="rounded-lg border border-border bg-card p-4 text-sm">
                <p className="font-medium">Recorded as applied, with no plugin or file to match</p>
                <ul className="mt-2 space-y-1 font-mono text-xs">
                  {data.orphaned.map((entry) => (
                    <li key={`${entry.plugin}/${entry.name}`}>
                      {entry.plugin} / {entry.name}
                    </li>
                  ))}
                </ul>
              </div>
            )}
          </>
        )}
      </QueryBoundary>
    </section>
  );
}

/**
 * The connections this app uses, whether their migrations are applied, and what is installed. Read-only: nothing here
 * changes the database (pending migrations are applied from a terminal). What the server could not learn is blank,
 * never a zero, and a database that did not answer says so instead of drawing empty figures.
 */
export function DatabasesPage() {
  const queryClient = useQueryClient();
  const databases = useDatabases();
  const nav = useNav();
  const labels = new Map((nav.data?.apps ?? []).map((app) => [app.plugin, app.label]));
  const labelOf = (name: string) => labels.get(name) ?? humanize(name);
  const asOf = databases.dataUpdatedAt ? new Intl.DateTimeFormat(undefined, { timeStyle: "medium" }).format(databases.dataUpdatedAt) : null;

  return (
    <div className="space-y-6">
      <header className="flex flex-wrap items-start justify-between gap-3">
        <div className="min-w-0 space-y-1">
          <h1 className="text-xl font-semibold tracking-tight">Databases</h1>
          <p className="max-w-2xl text-sm text-muted-foreground">Connections this app uses, whether their migrations are applied, and what is installed. Read-only.</p>
        </div>
        <div className="flex items-center gap-2">
          {asOf && <span className="text-xs tabular-nums text-muted-foreground">as of {asOf}</span>}
          <Button type="button" variant="outline" disabled={databases.isFetching} onClick={() => void queryClient.invalidateQueries({ queryKey: ["system"] })}>
            <Icon name="refresh-cw" className="size-3.5" />
            Refresh
          </Button>
        </div>
      </header>

      <QueryBoundary query={databases} isEmpty={(data) => data.databases.length === 0} empty={<p className="text-sm text-muted-foreground">No database is configured.</p>}>
        {(data) => {
          const defaultAlias = data.databases.find((database) => database.default)?.alias ?? null;
          const withExtensions = data.databases.filter((database) => database.reachable && database.backend.toLowerCase().startsWith("postgres"));
          return (
            <>
              <div className="grid grid-cols-12 gap-4">
                {data.databases.map((database) => (
                  <DatabaseCard key={database.alias} database={database} />
                ))}
              </div>
              <MigrationsSection labelOf={labelOf} defaultAlias={defaultAlias} />
              {withExtensions.map((database) => (
                <section key={database.alias} aria-labelledby={`ext-${database.alias}`} className="space-y-3">
                  <h2 id={`ext-${database.alias}`} className="text-sm font-medium">
                    PostgreSQL extensions on <span className="font-mono text-xs">{database.alias}</span>{" "}
                    {database.extensions && <span className="font-normal tabular-nums text-muted-foreground">{database.extensions.length}</span>}
                  </h2>
                  {database.extensions === null ? (
                    <p className="text-sm text-muted-foreground">The extensions could not be read.</p>
                  ) : database.extensions.length === 0 ? (
                    <p className="text-sm text-muted-foreground">No extensions are installed.</p>
                  ) : (
                    <div className="overflow-x-auto rounded-lg border border-border bg-card">
                      <table className="w-full text-left text-sm">
                        <caption className="sr-only">Extensions on {database.alias}</caption>
                        <thead className="bg-muted/40 text-xs font-medium text-muted-foreground">
                          <tr>
                            <th scope="col" className="h-9 px-3 font-medium">Extension</th>
                            <th scope="col" className="h-9 px-3 font-medium">Version</th>
                          </tr>
                        </thead>
                        <tbody>
                          {database.extensions.map((extension) => (
                            <tr key={extension.name} className="border-t border-border">
                              <td className="px-3 py-2 font-mono text-xs">{extension.name}</td>
                              <td className="px-3 py-2 tabular-nums">{extension.version}</td>
                            </tr>
                          ))}
                        </tbody>
                      </table>
                    </div>
                  )}
                </section>
              ))}
            </>
          );
        }}
      </QueryBoundary>
    </div>
  );
}
