import { createContext, useContext, useRef, type ReactNode } from "react";
import { Navigate, useLocation } from "react-router";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { ErrorState, LoadingState } from "@/components/states";
import { SessionEndedDialog } from "@/app/session-ended-dialog";
import { SESSION_KEY, SIGNED_OUT_KEY, fetchSession, type Session } from "@/app/session-store";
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

/**
 * Signing in. `resumeAs` is for signing back in after the session ended under someone who was working: if the same
 * person signs back in, nothing they were looking at is forgotten (what failed with a 401 is read again, and a form
 * being edited keeps its values); if someone else does, everything the first person could see is dropped (and the
 * gate sends them to the dashboard), so one person's unsaved edits are never saved by another.
 */
export function useLogin(options: { resumeAs?: SessionUser["id"] } = {}) {
  const api = useApi();
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (credentials: { username: string; password: string }) => api.post<BootstrapPayload>("/login", credentials),
    onSuccess: (data) => {
      api.setCsrf(data.csrf);
      const sameUser = options.resumeAs !== undefined && data.user.id === options.resumeAs;
      if (sameUser) void queryClient.invalidateQueries({ predicate: (query) => query.queryKey[0] !== SESSION_KEY[0] });
      else forgetEverythingButSession(queryClient);
      queryClient.removeQueries({ queryKey: SIGNED_OUT_KEY });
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
      queryClient.setQueryData(SIGNED_OUT_KEY, true);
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
  const queryClient = useQueryClient();
  // Who was signed in last, so a session that ends under them can be told apart from a visit that never had one.
  const lastSignedIn = useRef<BootstrapPayload | null>(null);
  // Signing back in after the session ended under that person: the same person resumes, someone else starts over.
  const resumeLogin = useLogin({ resumeAs: lastSignedIn.current?.user.id });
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
  if (session.data.status === "authenticated") {
    const previous = lastSignedIn.current;
    lastSignedIn.current = session.data.data;
    // A different person signed in where someone else was working: nothing of that page (an unsaved form included)
    // carries over. Rendering only the redirect unmounts it all, including its leave guards, before the navigation.
    if (previous && previous.user.id !== session.data.data.user.id) return <Navigate to={paths.home} replace />;
  }
  if (session.data.status === "anonymous") {
    if (queryClient.getQueryData(SIGNED_OUT_KEY) === true) lastSignedIn.current = null;
    // The session ended while someone was working (not a fresh visit, not their own sign-out): do not send them away
    // from the page and lose what they were doing. Keep it on screen, as the last approved user saw it, behind a
    // dialog that signs them back in.
    if (lastSignedIn.current) {
      return (
        <BootstrapContext.Provider value={lastSignedIn.current}>
          {children}
          <SessionEndedDialog user={lastSignedIn.current.user} login={resumeLogin} />
        </BootstrapContext.Provider>
      );
    }
    const here = location.pathname + location.search;
    const to = here === paths.home ? paths.login : `${paths.login}?next=${encodeURIComponent(here)}`;
    return <Navigate to={to} replace />;
  }
  return <BootstrapContext.Provider value={session.data.data}>{children}</BootstrapContext.Provider>;
}
