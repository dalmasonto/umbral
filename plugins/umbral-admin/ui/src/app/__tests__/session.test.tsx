import { screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it } from "vitest";
import { bootstrapPayload, envelope, json, mockApi, renderApp, unauthenticated } from "@/__tests__/harness";

describe("the session gate", () => {
  it("sends a signed-out visitor to the login screen and remembers where they were going", async () => {
    const api = mockApi({ "GET /staff/api/bootstrap": unauthenticated });
    const { router } = renderApp({ api, entries: ["/staff/app/models/post?record=7"] });

    expect(await screen.findByRole("heading", { name: "Sign in" })).toBeInTheDocument();
    expect(router.state.location.pathname).toBe("/staff/app/login"); // the data router keeps the basename
    expect(router.state.location.search).toBe("?next=%2Fmodels%2Fpost%3Frecord%3D7");
  });

  it("goes straight to the login screen, with no ?next, when the visitor asked for the home page", async () => {
    const api = mockApi({ "GET /staff/api/bootstrap": unauthenticated });
    const { router } = renderApp({ api });
    await screen.findByRole("heading", { name: "Sign in" });
    expect(router.state.location.search).toBe("");
  });

  it("lets a signed-in user through to the app", async () => {
    const api = mockApi({ "GET /staff/api/bootstrap": () => json(200, bootstrapPayload()), "GET /staff/api/dashboard/catalog": () => json(200, []) });
    renderApp({ api });
    expect(await screen.findByRole("heading", { name: "Dashboard" })).toBeInTheDocument();
    // The home screen is the dashboard, and it asked the server for this person's widgets.
    expect(await screen.findByText("No widgets to show")).toBeInTheDocument();
  });

  it("a server failure is an error state with a retry, never mistaken for being signed out", async () => {
    let calls = 0;
    const api = mockApi({
      "GET /staff/api/bootstrap": () =>
        ++calls === 1 ? envelope(500, "internal", "Something broke on our side.") : json(200, bootstrapPayload()),
    });
    renderApp({ api });

    // The server's own words can carry detail nobody should see: a server error says so in the product's own.
    const alert = await screen.findByRole("alert");
    expect(alert).toHaveTextContent("The server returned an error.");
    expect(alert).not.toHaveTextContent("Something broke on our side.");
    expect(screen.queryByRole("heading", { name: "Sign in" })).not.toBeInTheDocument();

    await userEvent.click(screen.getByRole("button", { name: /try again/i }));
    expect(await screen.findByRole("heading", { name: "Dashboard" })).toBeInTheDocument();
  });

  it("an unreachable server says so", async () => {
    const api = mockApi({
      "GET /staff/api/bootstrap": () => {
        throw new TypeError("Failed to fetch");
      },
    });
    renderApp({ api });
    expect(await screen.findByRole("alert")).toHaveTextContent("Can't reach the server");
  });

  it("a signed-in user who opens /login is sent on to where they were going", async () => {
    const api = mockApi({ "GET /staff/api/bootstrap": () => json(200, bootstrapPayload()) });
    const { router } = renderApp({ api, entries: ["/staff/app/login"] });
    expect(await screen.findByRole("heading", { name: "Dashboard" })).toBeInTheDocument();
    expect(router.state.location.pathname).toBe("/staff/app");
  });

  it("an address with no screen is a not-found state with a way home", async () => {
    const api = mockApi({ "GET /staff/api/bootstrap": () => json(200, bootstrapPayload()) });
    renderApp({ api, entries: ["/staff/app/nothing/here"] });
    expect(await screen.findByRole("alert")).toHaveTextContent("Not found");
    expect(screen.getByRole("link", { name: /back to the dashboard/i })).toHaveAttribute("href", "/staff/app");
  });
});
