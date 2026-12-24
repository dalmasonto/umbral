/**
 * The viewer's preferences (theme, row density, whether the sidebar is collapsed, the columns hidden on each list) belong to the account, not
 * the browser: they are in the bootstrap (`prefs`) and change through `PATCH /prefs`. The session query holds the one copy, so everything that
 * reads them (the shell, a list, the theme) sees a change at once, and a failed save puts back exactly what it changed.
 */
import { useCallback } from "react";
import { useMutation, useQueryClient, type QueryClient } from "@tanstack/react-query";
import { toast } from "sonner";
import { SESSION_KEY, type Session } from "@/app/session-store";
import { useApi } from "@/app/services";
import { isApiError } from "@/lib/api";
import type { Prefs, PrefsChange } from "@/lib/api-types";
import type { ThemeChoice } from "@/lib/theme";
import { useTheme } from "@/lib/theme-provider";

/** `prefs` with `change` applied, the way the server applies it: a named table's hidden columns are replaced, everything else is left alone. */
export function applyPrefsChange(prefs: Prefs, change: PrefsChange): Prefs {
  const { hidden_columns, ...rest } = change;
  return {
    ...prefs,
    ...rest,
    hidden_columns: hidden_columns ? { ...prefs.hidden_columns, ...hidden_columns } : prefs.hidden_columns,
  };
}

/** What `now` should be so that `change` is undone: each key it touched goes back to what `before` held (a table with nothing hidden before has no entry). */
export function undoPrefsChange(now: Prefs, before: Prefs, change: PrefsChange): Prefs {
  const undone: Prefs = { ...now };
  if (change.theme !== undefined) undone.theme = before.theme;
  if (change.density !== undefined) undone.density = before.density;
  if (change.sidebar_collapsed !== undefined) undone.sidebar_collapsed = before.sidebar_collapsed;
  if (change.hidden_columns) {
    const hidden = { ...now.hidden_columns };
    for (const table of Object.keys(change.hidden_columns)) {
      const was = before.hidden_columns[table];
      if (was === undefined) delete hidden[table];
      else hidden[table] = was;
    }
    undone.hidden_columns = hidden;
  }
  return undone;
}

/** The sentence a refused or failed save is told in: the server's own words for each refused part, else the error's message. */
function describeFailure(error: unknown): string {
  if (isApiError(error)) {
    const sentences = Object.values(error.fields).flat();
    if (sentences.length > 0) return sentences.join(" ");
  }
  return error instanceof Error ? error.message : String(error);
}

function writePrefs(queryClient: QueryClient, change: (prefs: Prefs) => Prefs) {
  queryClient.setQueryData<Session>(SESSION_KEY, (session) => (session?.status === "authenticated" ? { status: "authenticated", data: { ...session.data, prefs: change(session.data.prefs) } } : session));
}

/**
 * Change a preference. The change shows at once (the session's copy is updated before the request goes), the server's answer replaces it, and a
 * save that fails puts back what it changed and says why. Signed out, there is nothing to save to and nothing happens. Never reads the preferences
 * itself: a caller reads them where it already reads the bootstrap. Answers whether a save was started (false when signed out).
 */
export function usePrefsUpdate() {
  const api = useApi();
  const queryClient = useQueryClient();
  const mutation = useMutation({
    mutationFn: (change: PrefsChange) => api.patch<Prefs>("/prefs", change),
    onMutate: (change) => {
      const before = queryClient.getQueryData<Session>(SESSION_KEY);
      writePrefs(queryClient, (prefs) => applyPrefsChange(prefs, change));
      return { before: before?.status === "authenticated" ? before.data.prefs : null };
    },
    onSuccess: (answer) => writePrefs(queryClient, () => answer),
    onError: (error, change, context) => {
      const before = context?.before;
      if (before) writePrefs(queryClient, (prefs) => undoPrefsChange(prefs, before, change));
      toast.error(`Could not save that setting: ${describeFailure(error)}`);
    },
  });
  const { mutate } = mutation;
  return useCallback(
    (change: PrefsChange): boolean => {
      const session = queryClient.getQueryData<Session>(SESSION_KEY);
      if (session?.status !== "authenticated") return false;
      mutate(change);
      return true;
    },
    [queryClient, mutate],
  );
}

/**
 * Choose a theme. Signed in, the account is the only thing that changes: the session's copy is updated at once (so it shows at once), `ThemeSync`
 * applies whatever the account says, and a save that fails puts the old value back. The browser's own copy is never set separately, so it
 * cannot disagree with the account when a change and its undoing arrive in the same moment. On the login screen there is no account and the choice
 * stays in this browser. Every place that offers a theme goes through this, so none of them can forget the account.
 */
export function useChooseTheme() {
  const { setTheme } = useTheme();
  const update = usePrefsUpdate();
  return useCallback(
    (choice: ThemeChoice) => {
      if (!update({ theme: choice })) setTheme(choice);
    },
    [setTheme, update],
  );
}
