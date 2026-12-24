import type { ReactNode } from "react";
import { EmptyState, ErrorState, LoadingState } from "@/components/states";
import { isApiError } from "@/lib/api";

interface BoundaryQuery<T> {
  isPending: boolean;
  isError: boolean;
  error: unknown;
  data: T | undefined;
  refetch: () => unknown;
}

/**
 * Renders the designed state for a query: loading, error (403 / 404 / retryable), empty, or the data. A
 * screen that shows server data goes through this, so it cannot ship without one of the four states.
 */
export function QueryBoundary<T>({
  query,
  isEmpty,
  empty,
  loading,
  notFound,
  what,
  kept,
  children,
}: {
  query: BoundaryQuery<T>;
  /** What is being loaded ("Memberships"), for the failure title. */
  what?: string;
  /** The person's filters survive a retry: say so. */
  kept?: boolean;
  isEmpty?: (data: T) => boolean;
  empty?: ReactNode;
  loading?: ReactNode;
  /** A page whose address names the thing it shows (a model, a view): the screen for when the server says there is no such thing, instead of the server's sentence. */
  notFound?: ReactNode;
  children: (data: T) => ReactNode;
}) {
  if (query.isPending) return <>{loading ?? <LoadingState />}</>;
  if (query.isError && notFound !== undefined && isApiError(query.error) && query.error.code === "not_found") return <>{notFound}</>;
  if (query.isError) return <ErrorState error={query.error} onRetry={() => void query.refetch()} {...(what !== undefined ? { what } : {})} {...(kept !== undefined ? { kept } : {})} />;
  const data = query.data as T;
  if (isEmpty?.(data)) return <>{empty ?? <EmptyState title="Nothing here yet" />}</>;
  return <>{children(data)}</>;
}
