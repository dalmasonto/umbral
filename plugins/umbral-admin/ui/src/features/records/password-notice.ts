import { formatNumber } from "@/lib/format";
import type { PasswordOutcome } from "@/lib/api-types";

export interface PasswordNotice {
  /** `warning` is for the one answer the person has to act on: sign-ins that were left alive. */
  tone: "success" | "warning";
  message: string;
}

const count = (n: number, noun: string) => `${formatNumber(n)} ${noun}${n === 1 ? "" : "s"}`;

/**
 * What to tell the person after a password was written. It reports what the server says happened, never what was
 * intended: a store that cannot end sessions answers `null`, and then the notice must not claim a sign-out.
 *
 * - counts: "Password changed. 3 sessions and 1 API token ended." A part that is zero is left out when the other is not.
 * - both zero: there was nothing to end.
 * - `null`: a warning, because an admin often resets a password on a compromised account and old sessions are still alive.
 * - no counts at all (a model that is not the user model): there are no sessions to end, so just "Password changed."
 */
export function passwordNotice(outcome: PasswordOutcome): PasswordNotice {
  const sessions = outcome.sessions_revoked;
  if (sessions === null) return { tone: "warning", message: "Password changed. Existing sessions were not ended." };
  if (typeof sessions !== "number") return { tone: "success", message: "Password changed." };

  const tokens = typeof outcome.tokens_revoked === "number" ? outcome.tokens_revoked : 0;
  const ended = [sessions > 0 && count(sessions, "session"), tokens > 0 && count(tokens, "API token")].filter(Boolean);
  if (ended.length === 0) return { tone: "success", message: "Password changed. There were no sessions to end." };
  return { tone: "success", message: `Password changed. ${ended.join(" and ")} ended.` };
}
