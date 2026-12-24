import type { ReactNode } from "react";
import { Button } from "@/components/ui/button";
import { Icon } from "@/components/icon";
import { Skeleton } from "@/components/ui/skeleton";
import { isApiError } from "@/lib/api";

/**
 * The four states every data surface must design: loading, empty, error and 403. Screens do not hand-roll
 * them; they render these (usually through `QueryBoundary`), so none can be forgotten.
 */
function Panel({
  icon,
  title,
  children,
  role,
  heading = false,
}: {
  icon: string;
  title: string;
  children?: ReactNode;
  role?: "alert" | "status";
  /** The panel is the whole screen, so its title is the page's `h1`; inside a screen's body it is only a line of text. */
  heading?: boolean;
}) {
  return (
    <div role={role} className="flex flex-col items-center justify-center gap-3 rounded-lg border border-dashed border-border px-6 py-14 text-center">
      <span className="grid size-10 place-items-center rounded-full bg-muted text-muted-foreground">
        <Icon name={icon} className="size-5" />
      </span>
      <div className="space-y-1">
        {heading ? <h1 className="text-sm font-medium text-foreground">{title}</h1> : <p className="text-sm font-medium text-foreground">{title}</p>}
        {children}
      </div>
    </div>
  );
}

export function LoadingState({ label = "Loading", rows = 5 }: { label?: string; rows?: number }) {
  return (
    <div role="status" aria-busy="true" className="space-y-2">
      <span className="sr-only">{label}…</span>
      {Array.from({ length: rows }, (_, i) => (
        <Skeleton key={i} className="h-9 w-full" />
      ))}
    </div>
  );
}

export function EmptyState({
  icon = "inbox",
  title,
  description,
  action,
}: {
  icon?: string;
  title: string;
  description?: string;
  action?: ReactNode;
}) {
  return (
    <Panel icon={icon} title={title}>
      {description && <p className="max-w-sm text-sm text-muted-foreground">{description}</p>}
      {action && <div className="pt-2">{action}</div>}
    </Panel>
  );
}

export function ForbiddenState({ message }: { message?: string }) {
  return (
    <Panel icon="lock" title="You don't have access to this" role="alert">
      <p className="max-w-sm text-sm text-muted-foreground">
        {message || "Ask an administrator for the permission this needs."}
      </p>
    </Panel>
  );
}

export function NotFoundState({ message, heading = false }: { message?: string; heading?: boolean }) {
  return (
    <Panel icon="circle-help" title="Not found" role="alert" heading={heading}>
      <p className="max-w-sm text-sm text-muted-foreground">
        {message || "This does not exist, or it was removed."}
      </p>
    </Panel>
  );
}

const ERROR_TITLES: Record<string, string> = {
  network_error: "Can't reach the server",
  bad_response: "Unexpected response from the server",
};

/**
 * Picks the right state for a failure: 403 and 404 are their own screens; everything else offers a retry. `what` names
 * what could not be loaded ("Memberships"), and `kept` says the person's filters survive a retry. A server error
 * (5xx) never shows the server's own message: it can carry driver detail, and the person can do nothing with it.
 */
export function ErrorState({ error, onRetry, what, kept = false }: { error: unknown; onRetry?: () => void; what?: string; kept?: boolean }) {
  if (isApiError(error)) {
    if (error.code === "forbidden") return <ForbiddenState message={error.message} />;
    if (error.code === "not_found") return <NotFoundState message={error.message} />;
  }
  const code = isApiError(error) ? error.code : "";
  const serverFault = isApiError(error) && error.status >= 500;
  const title = ERROR_TITLES[code] ?? (what ? `${what} could not be loaded` : "Something went wrong");
  const message = serverFault ? `The server returned an error.${kept ? " Your filters are kept." : ""}` : error instanceof Error ? error.message : String(error);
  return (
    <Panel icon="circle-alert" title={title} role="alert">
      <p className="max-w-md text-sm text-muted-foreground">{message}</p>
      {onRetry && (
        <div className="pt-2">
          <Button variant="outline" size="sm" onClick={onRetry}>
            <Icon name="refresh-cw" className="size-3.5" />
            Try again
          </Button>
        </div>
      )}
    </Panel>
  );
}
