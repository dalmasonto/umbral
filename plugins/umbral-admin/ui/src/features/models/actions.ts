/**
 * The rules for model actions, kept apart from the components so they can be tested directly: which actions a
 * row or a selection offers, when to ask first, and what to do with what an action answers.
 */
import type { DownloadedFile, JsonOrFile } from "@/lib/api";
import type { ModelAction, RunActionResponse } from "@/lib/api-types";
import { formatNumber } from "@/lib/format";

/** The built-in Delete: the one action that takes its rows out of the list, and so the one whose success moves focus (`use-focus-after-removal.ts`). */
export const isDelete = (action: ModelAction): boolean => action.key === "delete";

/** `view` and `edit` open the Sheet; they are in the catalog so they can be permission-gated, not run on the server. */
export const SHEET_ACTIONS = new Set(["view", "edit"]);

/** The actions one row offers: row-scoped, and in the list the server sent for exactly this row. */
export function rowActionsFor(catalog: ModelAction[], allowedForRow: string[] | undefined): ModelAction[] {
  if (!allowedForRow) return [];
  return catalog.filter((action) => action.scope !== "bulk" && allowedForRow.includes(action.key));
}

/** The actions a selection offers: bulk-scoped, minus the ones that only mean something for a single record. */
export function bulkActionsFor(catalog: ModelAction[]): ModelAction[] {
  return catalog.filter((action) => action.scope !== "row" && !SHEET_ACTIONS.has(action.key));
}

/**
 * Ask before running when the server says so, when the action brought its own question, and ALWAYS before a `danger`
 * one, whatever the other two say: a destructive action must never run unasked because a string was forgotten or a
 * flag was lost.
 */
export function needsConfirm(action: ModelAction): boolean {
  return action.requires_confirm === true || action.confirm !== null || action.variant === "danger";
}

/** "8 posts", or "1 record": the model's plural is only used for more than one, and English is never singularized. */
export function countOf(count: number, noun: string): string {
  return count === 1 ? "1 record" : `${formatNumber(count)} ${noun}`;
}

/** What an action will touch, in words: "MBR-01042" for one record, "8 memberships", or "all 2,814 memberships that match". */
export function scopeOf(count: number, noun: string, subject: string | undefined, everything: boolean): string {
  if (everything) return `all ${formatNumber(count)} ${noun} that match`;
  return count === 1 ? (subject ?? "this record") : countOf(count, noun);
}

/**
 * What the confirm dialog says when the action brought no wording of its own. Two cases:
 * - the built-in Delete, the one action the UI knows about: it says what Delete does to THIS model, which depends on
 *   whether deleted records go to the Trash;
 * - any other `danger` action: the action alone as the question ("Suspend?") and the scope in the body, which reads
 *   right for any label. It never claims the action cannot be undone: `danger` is a tone, and "Suspend" may be
 *   perfectly reversible. An irreversible action says so in its own `confirm` text.
 */
export function defaultWording(
  action: ModelAction,
  scope: { count: number; noun: string; subject: string | undefined; everything: boolean; softDelete: boolean },
): { title: string; body: string } {
  const what = scopeOf(scope.count, scope.noun, scope.subject, scope.everything);
  if (action.builtin && action.key === "delete") {
    const one = scope.count === 1 && !scope.everything;
    return {
      title: scope.count === 1 && !scope.everything && !scope.subject ? "Delete?" : `Delete ${what}?`,
      body: scope.softDelete ? (one ? "It moves to Trash and can be restored." : "They move to Trash and can be restored.") : "This can't be undone.",
    };
  }
  return { title: `${action.label}?`, body: `This applies to ${what}.` };
}

/**
 * A redirect an action asks for, if it is safe to follow: a path on this site (`/...`). A scheme, a host, a
 * protocol-relative `//host`, a backslash or a control character all make it something else, and an action must
 * not be able to send a signed-in staff member to another site. The server refuses these too; this is the
 * second check, because the server's can only run after the action has.
 */
export function safeRedirect(url: string): string | null {
  if (!url.startsWith("/") || url.startsWith("//") || url.includes("\\")) return null;
  if (/[\u0000-\u001f\u007f]/.test(url)) return null;
  return url;
}

export interface ResultEffects {
  toast: (level: "success" | "info" | "warning" | "error", message: string) => void;
  openRecord: (table: string, id: string) => void;
  /** Leaves the single-page app: a full navigation to a path on this site. */
  redirect: (path: string) => void;
  saveFile: (file: DownloadedFile) => void;
}

export interface RunContext {
  action: ModelAction;
  /** Plural, lower-case: "posts". */
  noun: string;
}

/** Carry out what an action answered: a file to save, or a result to act on. */
export function applyActionOutcome(outcome: JsonOrFile<RunActionResponse>, ctx: RunContext, fx: ResultEffects): void {
  if (outcome.kind === "file") {
    fx.saveFile(outcome.file);
    fx.toast("success", `${ctx.action.label}: downloaded ${outcome.file.filename}.`);
    return;
  }
  const { result, matched } = outcome.data;
  switch (result.kind) {
    case "toast":
      fx.toast(result.level, result.message);
      return;
    case "refresh":
      // The list is refreshed after every action; this only has to say that it ran.
      fx.toast("success", `${ctx.action.label} ran on ${countOf(matched, ctx.noun)}.`);
      return;
    case "open_record":
      fx.openRecord(result.table, result.id);
      return;
    case "redirect": {
      const path = safeRedirect(result.url);
      if (path) fx.redirect(path);
      else fx.toast("error", `${ctx.action.label} asked to send you somewhere that is not on this site, so it was not followed.`);
      return;
    }
    default: {
      // A result kind this UI does not know (a newer server): say the action ran, and what was not understood.
      const kind = (result as { kind?: unknown }).kind;
      console.warn(`umbral admin: ignoring an action result of unknown kind ${JSON.stringify(kind)}`);
      fx.toast("success", `${ctx.action.label} ran.`);
    }
  }
}

/** What an action's failure says: the server's own explanation, which for a validation failure is in `non_field`. */
export function describeActionError(error: unknown): string {
  if (error instanceof Error && "nonField" in error && Array.isArray(error.nonField) && error.nonField.length > 0) {
    return error.nonField.join(" ");
  }
  return error instanceof Error ? error.message : String(error);
}

/** The icon a built-in action shows when the server named none. */
export const BUILTIN_ICONS: Record<string, string> = { view: "eye", edit: "pencil", delete: "trash-2" };
