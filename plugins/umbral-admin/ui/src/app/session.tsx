import { createContext, useContext, type ReactNode } from "react";
import { Navigate, useLocation } from "react-router";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { ErrorState, LoadingState } from "@/components/states";
import { SESSION_KEY, fetchSession, type Session } from "@/app/session-store";
import { useApi } from "@/app/services";
import type { BootstrapPayload, SessionUser } from "@/lib/api-types";
import { paths } from "@/lib/links";

export function useSession() {
  const api = useApi();
  return useQuery({
    queryKey: SESSION_KEY,
    queryFn: () => fetchSession(api),
    // The session changes only through login and logout, which write it directly.
    staleTime: Infinity,
    gcTime: Infinity,
  });
}

/**
 * The signed-in user's bootstrap, handed down by `RequireAuth`. Screens below the gate read it from here
 * and NOT from the live session query. When the session ends, the query turns anonymous a tick before
 * React re-renders the gate, and a child that re-renders in between (the sign-out button, whose own
 * mutation just finished) would see a signed-out session it can never legitimately see. Through the
 * context, a child only ever sees what the gate last approved, and the gate unmounts it when that changes.
 */
const BootstrapContext = createContext<BootstrapPayload | null>(null);

export function useBootstrapData(): BootstrapPayload {
  const data = useContext(BootstrapContext);
  if (!data) throw new Error("useBootstrapData must be used below <RequireAuth>");
  return data;
}

export const useUser = (): SessionUser => useBootstrapData().user;

/** Drops everything the previous user could see, keeping only the session that replaces it. */
function forgetEverythingButSession(queryClient: ReturnType<typeof useQueryClient>) {
  queryClient.removeQueries({ predicate: (query) => query.queryKey[0] !== SESSION_KEY[0] });
}

export function useLogin() {
  const api = useApi();
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (credentials: { username: string; password: string }) => api.post<BootstrapPayload>("/login", credentials),
    onSuccess: (data) => {
      api.setCsrf(data.csrf);
      forgetEverythingButSession(queryClient);
      queryClient.setQueryData<Session>(SESSION_KEY, { status: "authenticated", data });
    },
  });
}

export function useLogout() {
  const api = useApi();
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: () => api.post<void>("/logout"),
    onSuccess: () => {
      forgetEverythingButSession(queryClient);
      queryClient.setQueryData<Session>(SESSION_KEY, { status: "anonymous" });
      // The next login needs a fresh CSRF token, which the signed-out bootstrap 401 hands out.
      void queryClient.invalidateQueries({ queryKey: SESSION_KEY });
    },
  });
}

function FullPage({ children }: { children: ReactNode }) {
  return <div className="mx-auto flex min-h-svh max-w-md flex-col justify-center p-6">{children}</div>;
}

/** Everything below renders only for a signed-in user; anonymous visitors go to /login and come back. */
export function RequireAuth({ children }: { children: ReactNode }) {
  const session = useSession();
  const location = useLocation();
  if (session.isPending) {
    return (
      <FullPage>
        <LoadingState label="Loading the admin" rows={3} />
      </FullPage>
    );
  }
  if (session.isError) {
    return (
      <FullPage>
        <ErrorState error={session.error} onRetry={() => void session.refetch()} />
      </FullPage>
    );
  }
  if (session.data.status === "anonymous") {
    const here = location.pathname + location.search;
    const to = here === paths.home ? paths.login : `${paths.login}?next=${encodeURIComponent(here)}`;
    return <Navigate to={to} replace />;
  }
  return <BootstrapContext.Provider value={session.data.data}>{children}</BootstrapContext.Provider>;
}
