import { createContext, useContext, type ReactNode } from "react";
import { MutationCache, QueryCache, QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { Toaster } from "@/components/ui/sonner";
import { TooltipProvider } from "@/components/ui/tooltip";
import { SESSION_KEY, fetchSession } from "@/app/session-store";
import { createApiClient, isApiError, type ApiClient } from "@/lib/api";
import type { Bootstrap } from "@/lib/bootstrap";
import { ThemeProvider } from "@/lib/theme-provider";

export interface Services {
  /** What the page told us at load: where the admin, this app and the API are mounted. */
  page: Bootstrap;
  api: ApiClient;
  queryClient: QueryClient;
}

export interface ServiceOptions {
  /** Tests inject a scripted `fetch`. */
  fetch?: typeof fetch;
  /** Tests turn retries off. */
  retry?: boolean | ((failureCount: number, error: unknown) => boolean);
}

/**
 * Reads are retried only when asking again could help: a network failure or a 5xx. A client error (401, 403,
 * 404, 422, 429) will answer the same way, so retrying it only delays the screen that explains it.
 */
export function shouldRetry(failureCount: number, error: unknown): boolean {
  if (failureCount >= 2) return false;
  return !(isApiError(error) && error.status >= 400 && error.status < 500);
}

export function createServices(page: Bootstrap, options: ServiceOptions = {}): Services {
  // Any call that learns the session has ended re-reads it, which lands the user on the login screen.
  const onError = (error: unknown) => {
    if (isApiError(error) && error.isUnauthenticated) void queryClient.invalidateQueries({ queryKey: SESSION_KEY });
  };
  const queryClient: QueryClient = new QueryClient({
    defaultOptions: { queries: { retry: options.retry ?? shouldRetry, staleTime: 30_000 } },
    // The session query itself is exempt: it is the one that is allowed to see a 401.
    queryCache: new QueryCache({
      onError: (error, query) => {
        if (query.queryKey[0] !== SESSION_KEY[0]) onError(error);
      },
    }),
    mutationCache: new MutationCache({ onError }),
  });
  const api: ApiClient = createApiClient({
    apiBase: page.apiBase,
    fetch: options.fetch,
    // A rejected CSRF token is refreshed by re-reading the session, then the write is retried once.
    refreshCsrf: async () => {
      const session = await fetchSession(api);
      return session.status === "authenticated" ? session.data.csrf : null;
    },
  });
  return { page, api, queryClient };
}

const ServicesContext = createContext<Services | null>(null);

export function AppProviders({ services, children }: { services: Services; children: ReactNode }) {
  return (
    <ServicesContext.Provider value={services}>
      <QueryClientProvider client={services.queryClient}>
        <ThemeProvider>
          <TooltipProvider>
            {children}
            <Toaster />
          </TooltipProvider>
        </ThemeProvider>
      </QueryClientProvider>
    </ServicesContext.Provider>
  );
}

export function useServices(): Services {
  const services = useContext(ServicesContext);
  if (!services) throw new Error("useServices must be used inside <AppProviders>");
  return services;
}

export const useApi = (): ApiClient => useServices().api;
export const usePage = (): Bootstrap => useServices().page;
