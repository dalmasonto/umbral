import type { ReactNode } from "react";
import { EmptyState, ErrorState, LoadingState } from "@/components/states";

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
  children,
}: {
  query: BoundaryQuery<T>;
  isEmpty?: (data: T) => boolean;
  empty?: ReactNode;
  loading?: ReactNode;
  children: (data: T) => ReactNode;
}) {
  if (query.isPending) return <>{loading ?? <LoadingState />}</>;
  if (query.isError) return <ErrorState error={query.error} onRetry={() => void query.refetch()} />;
  const data = query.data as T;
  if (isEmpty?.(data)) return <>{empty ?? <EmptyState title="Nothing here yet" />}</>;
  return <>{children(data)}</>;
}
