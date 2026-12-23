/**
 * The session, as a value. Signed-out is a normal state, not an error: `GET /bootstrap` answering 401 means
 * "anonymous", and the 401 envelope hands out the CSRF token the login POST needs. Every other failure
 * (network, 5xx, a proxy) still throws, so it reaches an error state instead of being mistaken for a
 * signed-out user.
 */
import type { ApiClient } from "@/lib/api";
import { isApiError } from "@/lib/api";
import type { BootstrapPayload } from "@/lib/api-types";

export const SESSION_KEY = ["session"] as const;

export type Session = { status: "authenticated"; data: BootstrapPayload } | { status: "anonymous" };

export async function fetchSession(api: ApiClient): Promise<Session> {
  try {
    const data = await api.get<BootstrapPayload>("/bootstrap");
    api.setCsrf(data.csrf);
    return { status: "authenticated", data };
  } catch (error) {
    if (isApiError(error) && error.isUnauthenticated) {
      api.setCsrf(error.csrf ?? null);
      return { status: "anonymous" };
    }
    throw error;
  }
}
