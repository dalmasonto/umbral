import { screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it } from "vitest";
import { envelope, postServer, renderApp, signedInServer } from "@/__tests__/harness";

// An address that holds nothing is ONE screen, whichever way the person got there: a path no route has, a model that does not
// exist, a view that does not exist. It says it in the admin's own words, it has a way out, and the breadcrumb does not echo
// the raw name from the URL as if it were a place.
const SENTENCE = "There is nothing at this address.";

const noModel = () => envelope(404, "not_found", "No model with table `nope`.");
const noView = () => envelope(404, "not_found", "There is no view `no/such/view`.");

const cases = [
  { what: "a path no route has", entries: ["/staff/app/nowhere/at/all"], api: () => signedInServer(), raw: "nowhere" },
  { what: "a model that does not exist", entries: ["/staff/app/models/nope"], api: () => signedInServer({ "GET /staff/api/models/nope/schema": noModel }), raw: "nope" },
  { what: "a record of a model that does not exist", entries: ["/staff/app/models/nope/7"], api: () => signedInServer({ "GET /staff/api/models/nope/schema": noModel }), raw: "nope" },
  { what: "a view that does not exist", entries: ["/staff/app/views/no/such/view"], api: () => signedInServer({ "GET /staff/api/views/no/such/view": noView }), raw: "such" },
] as const;

beforeEach(() => window.localStorage.clear());

describe.each(cases)("$what", ({ entries, api, raw }) => {
  it("is the one Not found screen: an h1, the admin's own sentence and a way back, with none of the server's words", async () => {
    renderApp({ api: api(), entries: [...entries] });

    expect(await screen.findByRole("heading", { level: 1, name: "Not found" })).toBeInTheDocument();
    expect(screen.getByText(SENTENCE)).toBeInTheDocument();
    // The server's sentences carry the name in backticks; neither they nor a backtick may reach the screen.
    expect(screen.queryByText(/No model with table|There is no view/)).not.toBeInTheDocument();
    expect(document.body.textContent).not.toContain("`");
    expect(screen.getAllByRole("heading", { level: 1 })).toHaveLength(1);
  });

  it("names itself 'Not found' in the breadcrumb, and does not show the raw name from the URL as a place", async () => {
    renderApp({ api: api(), entries: [...entries] });
    await screen.findByRole("heading", { level: 1, name: "Not found" });

    const trail = screen.getByRole("navigation", { name: "breadcrumb" });
    expect(within(trail).getByText("Not found")).toHaveAttribute("aria-current", "page");
    expect(within(trail).queryByText(new RegExp(raw))).not.toBeInTheDocument();
    expect(within(trail).queryByText(/^#7$/)).not.toBeInTheDocument();
  });

  it("goes back to the dashboard from its link", async () => {
    const { router } = renderApp({ api: api(), entries: [...entries] });
    await userEvent.click(await screen.findByRole("link", { name: "Back to the dashboard" }));
    expect(router.state.location.pathname).toBe("/staff/app");
    expect(screen.queryByRole("heading", { name: "Not found" })).not.toBeInTheDocument();
  });
});

describe("only 'no such thing' is Not found", () => {
  it("a model the viewer may not open says so, as it did, and keeps its name in the trail", async () => {
    const api = postServer();
    api.handlers["GET /staff/api/models/post/schema"] = () => envelope(403, "forbidden", "You do not have permission to view this model.");
    renderApp({ api, entries: ["/staff/app/models/post"] });

    expect(await screen.findByText("You don't have access to this")).toBeInTheDocument();
    expect(screen.queryByRole("heading", { name: "Not found" })).not.toBeInTheDocument();
    expect(within(screen.getByRole("navigation", { name: "breadcrumb" })).getByText("Posts")).toBeInTheDocument();
  });

  it("a record that does not exist in a model that does is the model's own screen, with its own way back", async () => {
    const api = postServer();
    api.handlers["GET /staff/api/models/post/99"] = () => envelope(404, "not_found", "No post with id 99.");
    renderApp({ api, entries: ["/staff/app/models/post/99"] });

    expect(await screen.findByText(/doesn't exist/)).toBeInTheDocument();
    // Not the address-level screen: the trail still says which model this was, and the way back is to that model.
    expect(screen.queryByRole("heading", { name: "Not found" })).not.toBeInTheDocument();
    expect(within(screen.getByRole("navigation", { name: "breadcrumb" })).getByText("Posts")).toBeInTheDocument();
    expect(screen.queryByText(SENTENCE)).not.toBeInTheDocument();
  });
});
