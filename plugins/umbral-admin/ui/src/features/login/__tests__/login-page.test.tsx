import { act, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it, vi } from "vitest";
import { bootstrapPayload, envelope, json, mockApi, renderApp, unauthenticated } from "@/__tests__/harness";

afterEach(() => vi.useRealTimers());

/** A server where nobody is signed in until `POST /login` succeeds. */
function signedOutServer(login: (request: Request) => Response | Promise<Response>) {
  let signedIn = false;
  return mockApi({
    "GET /staff/api/bootstrap": () => (signedIn ? json(200, bootstrapPayload()) : unauthenticated()),
    "POST /staff/api/login": async (request) => {
      const response = await login(request);
      if (response.ok) signedIn = true;
      return response;
    },
  });
}

async function signIn(username: string, password: string) {
  await userEvent.type(await screen.findByLabelText("Username or email"), username);
  await userEvent.type(screen.getByLabelText("Password"), password);
  await userEvent.click(screen.getByRole("button", { name: /sign in/i }));
}

describe("signing in", () => {
  it("posts the credentials with the CSRF token the signed-out 401 handed out, then lands in the app", async () => {
    const api = signedOutServer(() => json(200, bootstrapPayload()));
    renderApp({ api, entries: ["/staff/app/login"] });

    await signIn("  alice  ", "s3cret");

    expect(await screen.findByRole("heading", { name: "Dashboard" })).toBeInTheDocument();
    const post = api.requests.find((r) => r.method === "POST")!;
    expect(new URL(post.url).pathname).toBe("/staff/api/login");
    expect(post.headers.get("X-CSRF-Token")).toBe("anon-token");
    expect(await post.json()).toEqual({ username: "alice", password: "s3cret" }); // username trimmed
  });

  it("returns to where the visitor was going", async () => {
    const api = signedOutServer(() => json(200, bootstrapPayload()));
    const { router } = renderApp({ api, entries: ["/staff/app/login?next=%2Fviews%2Freports%2Fsales"] });
    await signIn("alice", "s3cret");
    await waitFor(() => expect(router.state.location.pathname).toBe("/staff/app/views/reports/sales"));
  });

  it("will not be redirected off the site by a crafted ?next", async () => {
    const api = signedOutServer(() => json(200, bootstrapPayload()));
    const { router } = renderApp({ api, entries: ["/staff/app/login?next=%2F%2Fevil.example%2Fphish"] });
    await signIn("alice", "s3cret");
    expect(await screen.findByRole("heading", { name: "Dashboard" })).toBeInTheDocument();
    expect(router.state.location.pathname).toBe("/staff/app");
  });

  it("wrong credentials: one generic message, the password is cleared and focused, the username stays", async () => {
    const api = signedOutServer(() => envelope(401, "invalid_credentials", "Invalid username or password."));
    renderApp({ api, entries: ["/staff/app/login"] });

    await signIn("alice", "wrong");

    expect(await screen.findByRole("alert")).toHaveTextContent("Invalid username or password.");
    expect(screen.getByLabelText("Username or email")).toHaveValue("alice");
    const password = screen.getByLabelText("Password");
    expect(password).toHaveValue("");
    expect(password).toHaveFocus();
  });

  it("a blank field shows the server's message under that field", async () => {
    const api = signedOutServer(() =>
      envelope(422, "validation_failed", "Please fix the errors below.", {
        fields: { username: ["This field is required."], password: ["This field is required."] },
      }),
    );
    renderApp({ api, entries: ["/staff/app/login"] });

    await userEvent.click(await screen.findByRole("button", { name: /sign in/i }));

    const username = await screen.findByLabelText("Username or email");
    await waitFor(() => expect(username).toHaveAttribute("aria-invalid", "true"));
    expect(screen.getAllByText("This field is required.")).toHaveLength(2);
    expect(screen.queryByRole("alert")).not.toBeInTheDocument(); // no generic banner for a field error
  });

  it("a server error shows its message above the form and keeps what was typed", async () => {
    const api = signedOutServer(() => envelope(500, "internal", "Something broke on our side."));
    renderApp({ api, entries: ["/staff/app/login"] });

    await signIn("alice", "s3cret");

    expect(await screen.findByRole("alert")).toHaveTextContent("Something broke on our side.");
    expect(screen.getByLabelText("Username or email")).toHaveValue("alice");
    expect(screen.getByLabelText("Password")).toHaveValue("s3cret");
  });

  it("refuses to post, with no network call, when no CSRF token is known", async () => {
    const api = mockApi({
      // A 401 with no csrf in it: the server did not hand one out.
      "GET /staff/api/bootstrap": () => envelope(401, "unauthenticated", "Sign in.", { login_url: "/staff/login" }),
    });
    renderApp({ api, entries: ["/staff/app/login"] });

    await signIn("alice", "s3cret");

    expect(await screen.findByRole("alert")).toHaveTextContent(/csrf/i);
    expect(api.requests.some((r) => r.method === "POST")).toBe(false);
  });

  it("shows and hides the password on request", async () => {
    const api = signedOutServer(() => json(200, bootstrapPayload()));
    renderApp({ api, entries: ["/staff/app/login"] });
    const password = await screen.findByLabelText("Password");
    expect(password).toHaveAttribute("type", "password");

    await userEvent.click(screen.getByRole("button", { name: "Show password" }));
    expect(password).toHaveAttribute("type", "text");
    await userEvent.click(screen.getByRole("button", { name: "Hide password" }));
    expect(password).toHaveAttribute("type", "password");
  });
});

describe("too many attempts", () => {
  it("counts down the server's Retry-After and keeps Sign in disabled until it reaches zero", async () => {
    // Fake only the interval, so Testing Library's own timers and the promises keep running.
    vi.useFakeTimers({ toFake: ["setInterval", "clearInterval"] });
    const api = signedOutServer(() =>
      envelope(429, "rate_limited", "Too many login attempts.", {}, { "Retry-After": "3" }),
    );
    renderApp({ api, entries: ["/staff/app/login"] });

    await signIn("alice", "s3cret");

    expect(await screen.findByRole("alert")).toHaveTextContent("Too many sign-in attempts. Try again in 3 s.");
    const button = screen.getByRole("button", { name: /try again in 3 s/i });
    expect(button).toBeDisabled();

    await act(async () => void vi.advanceTimersByTime(1000));
    expect(screen.getByRole("alert")).toHaveTextContent("Try again in 2 s.");

    await act(async () => void vi.advanceTimersByTime(2000));
    expect(screen.getByRole("alert")).toHaveTextContent("You can try signing in again now.");
    expect(screen.getByRole("button", { name: /sign in/i })).toBeEnabled();
  });
});
