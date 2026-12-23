import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it } from "vitest";
import {
  bootstrapPayload,
  envelope,
  json,
  mockApi,
  navPayload,
  renderApp,
  signedInServer,
  unauthenticated,
} from "@/__tests__/harness";
import type { NavPayload } from "@/lib/api-types";

afterEach(() => {
  window.localStorage.clear();
  document.documentElement.removeAttribute("data-theme");
  document.documentElement.classList.remove("dark");
});

/** The sidebar, once the shell has rendered (it only does after the session resolves). */
async function findSidebar(): Promise<HTMLElement> {
  return waitFor(() => {
    const element = document.querySelector<HTMLElement>('[data-slot="sidebar"]');
    expect(element).not.toBeNull();
    return element!;
  });
}

describe("the sidebar", () => {
  it("shows the branding and who is signed in", async () => {
    renderApp({ api: signedInServer() });
    expect(await screen.findByText("umbral v0.0.14")).toBeInTheDocument();
    expect(within(await findSidebar()).getByText("umbral admin")).toBeInTheDocument();
    expect(within(await findSidebar()).getByText("alice")).toBeInTheDocument();
    expect(within(await findSidebar()).getByText("Staff")).toBeInTheDocument();
    expect(within(await findSidebar()).getByText("AL")).toBeInTheDocument(); // monogram: no avatar picture configured
  });

  it("links every model and view under the configured admin base, and marks the current page", async () => {
    renderApp({ api: signedInServer() });
    const posts = await within(await findSidebar()).findByRole("link", { name: "Posts" });
    expect(posts).toHaveAttribute("href", "/staff/app/models/post");
    expect(within(await findSidebar()).getByRole("link", { name: "Comments" })).toHaveAttribute("href", "/staff/app/models/comment");
    expect(within(await findSidebar()).getByRole("link", { name: "Sales report" })).toHaveAttribute(
      "href",
      "/staff/app/views/reports/sales",
    );
    expect(within(await findSidebar()).getByRole("link", { name: "Overview" })).toHaveAttribute("aria-current", "page");
    expect(posts).not.toHaveAttribute("aria-current");
  });

  it("folds models beyond the first eight behind an expander that says how many", async () => {
    const models = Array.from({ length: 10 }, (_, i) => ({
      table: `t${i + 1}`,
      label: `Model ${i + 1}`,
      icon: null,
      perms: { view: true, add: true, change: true, delete: true },
    }));
    const nav: NavPayload = { apps: [{ plugin: "big", label: "Big", models }], views: [] };
    renderApp({ api: signedInServer({}, nav) });

    expect(await within(await findSidebar()).findByRole("link", { name: "Model 8" })).toBeInTheDocument();
    expect(within(await findSidebar()).queryByRole("link", { name: "Model 9" })).not.toBeInTheDocument();

    await userEvent.click(within(await findSidebar()).getByRole("button", { name: "2 more models…" }));
    expect(within(await findSidebar()).getByRole("link", { name: "Model 10" })).toBeInTheDocument();
    await userEvent.click(within(await findSidebar()).getByRole("button", { name: "Show fewer models" }));
    expect(within(await findSidebar()).queryByRole("link", { name: "Model 9" })).not.toBeInTheDocument();
  });

  it("says so, instead of showing an empty menu, when the user can open nothing", async () => {
    renderApp({ api: signedInServer({}, { apps: [], views: [] }) });
    expect(await within(await findSidebar()).findByText(/nothing is registered for you/i)).toBeInTheDocument();
  });

  it("a nav failure is an error state with a retry, and the rest of the app still works", async () => {
    let calls = 0;
    const api = signedInServer({
      "GET /staff/api/nav": () => (++calls === 1 ? envelope(500, "internal", "Nav is down.") : json(200, navPayload())),
    });
    renderApp({ api });

    expect(await within(await findSidebar()).findByText("Nav is down.")).toBeInTheDocument();
    expect(screen.getByRole("heading", { name: "Overview" })).toBeInTheDocument();

    await userEvent.click(within(await findSidebar()).getByRole("button", { name: /try again/i }));
    expect(await within(await findSidebar()).findByRole("link", { name: "Posts" })).toBeInTheDocument();
  });
});

describe("the ⌘K palette", () => {
  const openPalette = async () => {
    await userEvent.keyboard("{Control>}k{/Control}");
    return screen.findByRole("dialog");
  };

  it("opens on Ctrl/⌘+K, finds a view by name, and goes there", async () => {
    const { router } = renderApp({ api: signedInServer() });
    await within(await findSidebar()).findByRole("link", { name: "Posts" });

    const dialog = await openPalette();
    await userEvent.type(within(dialog).getByPlaceholderText(/jump to a model or view/i), "sales");
    await userEvent.click(await within(dialog).findByRole("option", { name: /sales report/i }));

    await waitFor(() => expect(router.state.location.pathname).toBe("/staff/app/views/reports/sales"));
    await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());
  });

  it("reaches models the sidebar folds away", async () => {
    const models = Array.from({ length: 10 }, (_, i) => ({
      table: `t${i + 1}`,
      label: `Model ${i + 1}`,
      icon: null,
      perms: { view: true, add: true, change: true, delete: true },
    }));
    const nav: NavPayload = { apps: [{ plugin: "big", label: "Big", models }], views: [] };
    const { router } = renderApp({ api: signedInServer({}, nav) });
    await within(await findSidebar()).findByRole("link", { name: "Model 1" });

    const dialog = await openPalette();
    await userEvent.type(within(dialog).getByPlaceholderText(/jump to/i), "Model 10");
    await userEvent.click(await within(dialog).findByRole("option", { name: /model 10/i }));
    await waitFor(() => expect(router.state.location.pathname).toBe("/staff/app/models/t10"));
  });

  it("says when nothing matches", async () => {
    renderApp({ api: signedInServer() });
    await within(await findSidebar()).findByRole("link", { name: "Posts" });
    const dialog = await openPalette();
    await userEvent.type(within(dialog).getByPlaceholderText(/jump to/i), "zzzz");
    expect(await within(dialog).findByText("No models or views match.")).toBeInTheDocument();
  });

  it("the sidebar's search button opens it too", async () => {
    renderApp({ api: signedInServer() });
    await userEvent.click(await screen.findByRole("button", { name: /search…/i }));
    expect(await screen.findByRole("dialog")).toBeInTheDocument();
  });
});

describe("the top bar", () => {
  it("breadcrumbs are links at every level but the current page", async () => {
    renderApp({ api: signedInServer(), entries: ["/staff/app/nothing/here"] });
    const current = await screen.findByText("Not found", { selector: '[aria-current="page"]' });
    expect(current).toBeInTheDocument();
    const nav = screen.getByRole("navigation", { name: "breadcrumb" });
    expect(within(nav).getByRole("link", { name: "Overview" })).toHaveAttribute("href", "/staff/app");
  });

  it("switches theme and remembers it", async () => {
    renderApp({ api: signedInServer() });
    await screen.findByRole("heading", { name: "Overview" });

    await userEvent.click(screen.getByRole("button", { name: "Change theme" }));
    await userEvent.click(await screen.findByRole("menuitemradio", { name: "Dark" }));

    expect(document.documentElement).toHaveClass("dark");
    expect(document.documentElement).toHaveAttribute("data-theme", "dark");
    expect(JSON.parse(window.localStorage.getItem("umbral-admin-theme")!)).toEqual({ theme: "dark" });
  });
});

describe("leaving", () => {
  it("signing out posts to /logout with the session's CSRF token and returns to the sign-in screen", async () => {
    let signedIn = true;
    const api = mockApi({
      "GET /staff/api/bootstrap": () => (signedIn ? json(200, bootstrapPayload()) : unauthenticated()),
      "GET /staff/api/nav": () => json(200, navPayload()),
      "POST /staff/api/logout": () => {
        signedIn = false;
        return new Response(null, { status: 204 });
      },
    });
    renderApp({ api });

    await userEvent.click(await screen.findByRole("button", { name: "Sign out" }));

    expect(await screen.findByRole("heading", { name: "Sign in" })).toBeInTheDocument();
    const post = api.requests.find((r) => r.method === "POST")!;
    expect(post.headers.get("X-CSRF-Token")).toBe("session-token");
  });

  it("a session that ends while the app is open sends the user to sign in", async () => {
    let signedIn = true;
    const api = mockApi({
      "GET /staff/api/bootstrap": () => (signedIn ? json(200, bootstrapPayload()) : unauthenticated()),
      "GET /staff/api/nav": () => {
        signedIn = false; // the session expires between the bootstrap and the first nav call
        return unauthenticated();
      },
    });
    renderApp({ api });
    expect(await screen.findByRole("heading", { name: "Sign in" })).toBeInTheDocument();
  });
});
