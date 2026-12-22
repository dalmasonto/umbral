import type { Bootstrap } from "@/lib/bootstrap";

/** Placeholder shell: proves the embed path end to end. Replaced by the real app shell. */
export function App({ bootstrap }: { bootstrap: Bootstrap }) {
  return (
    <main className="mx-auto flex min-h-svh max-w-xl flex-col justify-center gap-4 p-8">
      <h1 className="text-2xl font-semibold tracking-tight">umbral admin</h1>
      <p className="text-muted-foreground text-sm">
        The new admin is being built here. The classic admin is still served at{" "}
        <code className="font-mono">{bootstrap.adminBase}/</code>.
      </p>
      <dl className="grid grid-cols-[max-content_1fr] gap-x-4 gap-y-1 font-mono text-xs">
        <dt className="text-muted-foreground">adminBase</dt>
        <dd data-testid="admin-base">{bootstrap.adminBase}</dd>
        <dt className="text-muted-foreground">appBase</dt>
        <dd data-testid="app-base">{bootstrap.appBase}</dd>
        <dt className="text-muted-foreground">apiBase</dt>
        <dd data-testid="api-base">{bootstrap.apiBase}</dd>
      </dl>
    </main>
  );
}
