import { describe, expect, it } from "vitest";
import { passwordNotice } from "@/features/records/password-notice";

describe("what to say after a password was written", () => {
  it("counts what ended, in plural and singular", () => {
    expect(passwordNotice({ changed: true, sessions_revoked: 3, tokens_revoked: 1 })).toEqual({ tone: "success", message: "Password changed. 3 sessions and 1 API token ended." });
    expect(passwordNotice({ changed: true, sessions_revoked: 1, tokens_revoked: 2 }).message).toBe("Password changed. 1 session and 2 API tokens ended.");
  });

  it("leaves out a part that is zero when the other is not", () => {
    expect(passwordNotice({ changed: true, sessions_revoked: 3, tokens_revoked: 0 }).message).toBe("Password changed. 3 sessions ended.");
    expect(passwordNotice({ changed: true, sessions_revoked: 0, tokens_revoked: 2 }).message).toBe("Password changed. 2 API tokens ended.");
    expect(passwordNotice({ changed: true, sessions_revoked: 4 }).message).toBe("Password changed. 4 sessions ended.");
  });

  it("says there was nothing to end when both are zero, which is still a success", () => {
    expect(passwordNotice({ changed: true, sessions_revoked: 0, tokens_revoked: 0 })).toEqual({ tone: "success", message: "Password changed. There were no sessions to end." });
  });

  it("warns, and promises nothing, when the store cannot end sessions", () => {
    expect(passwordNotice({ changed: true, sessions_revoked: null, tokens_revoked: 0 })).toEqual({ tone: "warning", message: "Password changed. Existing sessions were not ended." });
    // Tokens that were revoked do not turn the sessions that were not into a success.
    expect(passwordNotice({ changed: true, sessions_revoked: null, tokens_revoked: 5 }).tone).toBe("warning");
  });

  it("claims no counts for a model that has none", () => {
    expect(passwordNotice({ changed: true })).toEqual({ tone: "success", message: "Password changed." });
  });
});
