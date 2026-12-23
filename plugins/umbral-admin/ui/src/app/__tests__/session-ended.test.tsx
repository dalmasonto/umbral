import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it } from "vitest";
import { bootstrapPayload, envelope, json, modelSchema, postServer, recordDoc, renderApp, unauthenticated } from "@/__tests__/harness";

const DOC = "/staff/api/models/post/1";
const edit = ["/staff/app/models/post?record=1&mode=edit"];

/**
 * A server whose session can end: while `signedIn` is false every call answers 401, and the first save does that to
 * a person who is mid-edit. `login` decides who a successful sign-in is.
 */
function endingServer(login: (body: { username: string; password: string }) => Response) {
  const state = { signedIn: true, saves: [] as Array<Record<string, unknown>> };
  const api = postServer(undefined, modelSchema({ label_singular: "Post" }));
  const guarded = (answer: () => Response) => () => (state.signedIn ? answer() : unauthenticated());
  api.handlers["GET /staff/api/bootstrap"] = guarded(() => json(200, bootstrapPayload()));
  api.handlers["GET /staff/api/nav"] = guarded(() => json(200, { apps: [], views: [] }));
  api.handlers[`GET ${DOC}`] = guarded(() => json(200, recordDoc()));
  api.handlers[`PATCH ${DOC}`] = async (request) => {
    if (!state.signedIn) return unauthenticated();
    const body = (await request.clone().json()) as Record<string, unknown>;
    state.saves.push(body);
    return json(200, recordDoc({ record: { ...recordDoc().record, ...body } }));
  };
  api.handlers["POST /staff/api/login"] = async (request) => {
    const response = login((await request.clone().json()) as { username: string; password: string });
    if (response.ok) state.signedIn = true;
    return response;
  };
  return { api, state };
}

beforeEach(() => window.localStorage.clear());

describe("a session that ends while someone is editing", () => {
  it("keeps the form where it is, and signing back in lets the same save go through with the values intact", async () => {
    const { api, state } = endingServer((body) => (body.password === "right" ? json(200, bootstrapPayload()) : envelope(401, "invalid_credentials", "No.")));
    const { router } = renderApp({ api, entries: edit });
    const title = await screen.findByLabelText(/^Title/);
    await userEvent.type(title, " more");

    // The session ends under them, and the next save finds out.
    state.signedIn = false;
    await userEvent.click(screen.getByRole("button", { name: "Save" }));

    const ask = await screen.findByRole("alertdialog");
    expect(within(ask).getByText("Your session ended")).toBeInTheDocument();
    // Still on this page, with what they typed: not sent to a sign-in page.
    expect(router.state.location.pathname).toBe("/staff/app/models/post");
    expect(router.state.location.search).toBe("?record=1&mode=edit");
    expect(screen.getByLabelText(/^Title/, { selector: "input" })).toHaveValue("Hello world more");
    // The username is kept for them; the password is theirs to type.
    expect(within(ask).getByLabelText("Username or email")).toHaveValue("alice");

    // A wrong password says so in the dialog, and the dialog stays.
    await userEvent.type(within(ask).getByLabelText("Password"), "wrong");
    await userEvent.click(within(ask).getByRole("button", { name: "Sign in" }));
    expect(await within(ask).findByRole("alert")).toBeInTheDocument();
    expect(screen.getByRole("alertdialog")).toBeInTheDocument();

    await userEvent.type(within(ask).getByLabelText("Password"), "right");
    await userEvent.click(within(ask).getByRole("button", { name: "Sign in" }));
    await waitFor(() => expect(screen.queryByRole("alertdialog")).not.toBeInTheDocument());

    // Same screen, same typed value, and saving now works.
    expect(router.state.location.search).toBe("?record=1&mode=edit");
    expect(screen.getByLabelText(/^Title/, { selector: "input" })).toHaveValue("Hello world more");
    await userEvent.click(screen.getByRole("button", { name: "Save" }));
    await waitFor(() => expect(state.saves).toEqual([{ title: "Hello world more" }]));
  });

  it("someone else signing in does not inherit the first person's page or their unsaved edits", async () => {
    const other = bootstrapPayload({ user: { ...bootstrapPayload().user, id: 2, username: "bob", email: "bob@example.com" } });
    const { api, state } = endingServer(() => json(200, other));
    const { router } = renderApp({ api, entries: edit });
    await userEvent.type(await screen.findByLabelText(/^Title/), " more");
    state.signedIn = false;
    await userEvent.click(screen.getByRole("button", { name: "Save" }));

    const ask = await screen.findByRole("alertdialog");
    await userEvent.clear(within(ask).getByLabelText("Username or email"));
    await userEvent.type(within(ask).getByLabelText("Username or email"), "bob");
    await userEvent.type(within(ask).getByLabelText("Password"), "x");
    await userEvent.click(within(ask).getByRole("button", { name: "Sign in" }));

    // Everything the first person could see is dropped, and the other person starts from the dashboard: the first
    // person's unsaved edit is gone with their page, not left for someone else to save.
    await waitFor(() => expect(router.state.location.pathname).toBe("/staff/app"));
    expect(await screen.findByRole("heading", { name: "Dashboard" })).toBeInTheDocument();
    expect(screen.queryByLabelText(/^Title/)).not.toBeInTheDocument();
    expect(screen.queryByRole("alertdialog")).not.toBeInTheDocument();
    expect(state.saves).toEqual([]);
  });
});

describe("signing out on purpose", () => {
  it("goes to the sign-in page, never to a 'session ended' dialog", async () => {
    let signedIn = true;
    const api = postServer();
    api.handlers["GET /staff/api/bootstrap"] = () => (signedIn ? json(200, bootstrapPayload()) : unauthenticated());
    api.handlers["POST /staff/api/logout"] = () => {
      signedIn = false;
      return new Response(null, { status: 204 });
    };
    renderApp({ api, entries: ["/staff/app/"] });

    await userEvent.click(await screen.findByRole("button", { name: "Account menu for alice" }));
    await userEvent.click(await screen.findByRole("menuitem", { name: "Sign out" }));
    expect(await screen.findByRole("heading", { name: "Sign in" })).toBeInTheDocument();
    expect(screen.queryByText("Your session ended")).not.toBeInTheDocument();
  });
});
