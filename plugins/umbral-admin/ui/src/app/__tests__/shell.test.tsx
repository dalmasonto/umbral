import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it } from "vitest";
import {
  bootstrapPayload,
  envelope,
  json,
  mockApi,
  navPayload,
  postServer,
  renderApp,
  signedInServer,
  superuserBootstrap,
  unauthenticated,
} from "@/__tests__/harness";
import { SHELL_HEADER_HEIGHT } from "@/app/shell-metrics";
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
    expect(within(await findSidebar()).getByRole("link", { name: "Dashboard" })).toHaveAttribute("aria-current", "page");
    expect(posts).not.toHaveAttribute("aria-current");
  });

  const twoPlugins = (): NavPayload => {
    const perms = { view: true, add: true, change: true, delete: true };
    return {
      apps: [
        { plugin: "club", label: "Club", models: [{ table: "account", label: "Accounts", icon: "users", perms }, { table: "invoice", label: "Invoices", icon: "file-text", perms }] },
        { plugin: "auth", label: "Auth", models: [{ table: "user", label: "Users", icon: "user", perms }] },
        { plugin: "tasks", label: "Tasks", models: [{ table: "task", label: "Tasks", icon: "zap", perms }] },
      ],
      views: [],
    };
  };

  it("groups models by plugin: the first group is open, the others open when asked, and none is cut off", async () => {
    renderApp({ api: signedInServer({}, twoPlugins()) });
    const sidebar = await findSidebar();
    expect(await within(sidebar).findByRole("link", { name: "Accounts" })).toBeInTheDocument();
    expect(within(sidebar).queryByRole("link", { name: "Users" })).not.toBeInTheDocument();

    await userEvent.click(within(sidebar).getByRole("button", { name: /^Auth/ }));
    expect(within(sidebar).getByRole("link", { name: "Users" })).toHaveAttribute("href", "/staff/app/models/user");
    await userEvent.click(within(sidebar).getByRole("button", { name: /^Auth/ }));
    expect(within(sidebar).queryByRole("link", { name: "Users" })).not.toBeInTheDocument();
  });

  it("opens the group that holds the page you are on", async () => {
    renderApp({ api: signedInServer({}, twoPlugins()), entries: ["/staff/app/models/user"] });
    const users = await within(await findSidebar()).findByRole("link", { name: "Users" });
    expect(users).toHaveAttribute("aria-current", "page");
  });

  it("'Filter models' narrows the list across every group, opening what it finds, and says when nothing matches", async () => {
    renderApp({ api: signedInServer({}, twoPlugins()) });
    const sidebar = await findSidebar();
    await within(sidebar).findByRole("link", { name: "Accounts" });

    await userEvent.type(within(sidebar).getByRole("textbox", { name: "Filter models" }), "task");
    expect(within(sidebar).getByRole("link", { name: "Tasks" })).toBeInTheDocument();
    expect(within(sidebar).queryByRole("link", { name: "Accounts" })).not.toBeInTheDocument();
    expect(within(sidebar).queryByRole("button", { name: /^Club/ })).not.toBeInTheDocument();

    await userEvent.clear(within(sidebar).getByRole("textbox", { name: "Filter models" }));
    await userEvent.type(within(sidebar).getByRole("textbox", { name: "Filter models" }), "zzz");
    expect(within(sidebar).getByText("No model matches.")).toBeInTheDocument();
  });

  it("asks the server for the nav without counts, which cost a COUNT per model", async () => {
    const api = signedInServer({}, twoPlugins());
    renderApp({ api });
    await within(await findSidebar()).findByRole("link", { name: "Accounts" });
    const navRequests = api.requests.filter((r) => new URL(r.url).pathname === "/staff/api/nav");
    expect(navRequests.length).toBeGreaterThan(0);
    for (const request of navRequests) expect(new URL(request.url).searchParams.has("counts")).toBe(false);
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

    expect(await within(await findSidebar()).findByText("The server returned an error.")).toBeInTheDocument();
    expect(screen.getByRole("heading", { name: "Dashboard" })).toBeInTheDocument();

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
    await userEvent.type(within(dialog).getByPlaceholderText(/search records, models and pages/i), "sales");
    await userEvent.click(await within(dialog).findByRole("option", { name: /sales report/i }));

    await waitFor(() => expect(router.state.location.pathname).toBe("/staff/app/views/reports/sales"));
    await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());
  });

  it("reaches a model in a group that is collapsed", async () => {
    const perms = { view: true, add: true, change: true, delete: true };
    const nav: NavPayload = {
      apps: [
        { plugin: "club", label: "Club", models: [{ table: "account", label: "Accounts", icon: null, perms }] },
        { plugin: "auth", label: "Auth", models: [{ table: "user", label: "Users", icon: null, perms }] },
      ],
      views: [],
    };
    const { router } = renderApp({ api: signedInServer({}, nav) });
    await within(await findSidebar()).findByRole("link", { name: "Accounts" });
    expect(within(await findSidebar()).queryByRole("link", { name: "Users" })).not.toBeInTheDocument();

    const dialog = await openPalette();
    await userEvent.type(within(dialog).getByPlaceholderText(/search records/i), "Users");
    await userEvent.click(await within(dialog).findByRole("option", { name: /users/i }));
    await waitFor(() => expect(router.state.location.pathname).toBe("/staff/app/models/user"));
  });

  it("says when nothing matches", async () => {
    renderApp({ api: signedInServer() });
    await within(await findSidebar()).findByRole("link", { name: "Posts" });
    const dialog = await openPalette();
    await userEvent.type(within(dialog).getByPlaceholderText(/search records/i), "zzzz");
    const said = await within(dialog).findByText(/No model, page or record matches/);
    expect(within(said).getByText("“zzzz”")).toBeInTheDocument();
  });

  it("the top bar's Search button opens it too", async () => {
    renderApp({ api: signedInServer() });
    await userEvent.click(await screen.findByRole("button", { name: "Search" }));
    expect(await screen.findByRole("dialog")).toBeInTheDocument();
  });
});

describe("the shell's two headers", () => {
  it("the sidebar's header and the top bar are one height, from one definition, with nothing in the sidebar's adding to it", async () => {
    renderApp({ api: signedInServer(), entries: ["/staff/app/"] });
    const sidebar = await findSidebar();
    const sidebarHeader = sidebar.querySelector<HTMLElement>('[data-slot="sidebar-header"]')!;
    const topBar = screen.getByRole("banner");
    // jsdom has no layout, so this pins the definition both share (`h-14`, border included) rather than pixels; the design
    // draws them as one band. Padding on the sidebar's header would add to its height, so it carries none vertically.
    expect(sidebarHeader).toHaveClass(SHELL_HEADER_HEIGHT);
    expect(topBar).toHaveClass(SHELL_HEADER_HEIGHT);
    expect(sidebarHeader.className).not.toMatch(/(^|\s)(p|py|pt|pb)-(?!0(\s|$))\d/);
  });
});

describe("the top bar", () => {
  it("breadcrumbs are links at every level but the current page", async () => {
    renderApp({ api: signedInServer(), entries: ["/staff/app/nothing/here"] });
    const current = await screen.findByText("Not found", { selector: '[aria-current="page"]' });
    expect(current).toBeInTheDocument();
    const nav = screen.getByRole("navigation", { name: "breadcrumb" });
    expect(within(nav).getByRole("link", { name: "Dashboard" })).toHaveAttribute("href", "/staff/app");
  });

  it("on the Dashboard the trail is the word alone: no icon and separator that name the same place twice", async () => {
    renderApp({ api: signedInServer(), entries: ["/staff/app/"] });
    const current = await screen.findByText("Dashboard", { selector: '[aria-current="page"]' });
    const nav = screen.getByRole("navigation", { name: "breadcrumb" });
    // (The current page is a `role=link` span marked aria-disabled, so it is anchors and the icon that must be absent.)
    expect(nav.querySelector("a")).toBeNull();
    expect(within(nav).queryAllByRole("listitem").map((item) => item.textContent)).toEqual(["Dashboard"]);
    expect(nav.querySelector("svg")).toBeNull();
    expect(current).toBeInTheDocument();
  });

  describe("the trail on a model's screens", () => {
    const plain = () => postServer();
    const asSuperuser = () => {
      const api = postServer();
      api.handlers["GET /staff/api/bootstrap"] = () => json(200, superuserBootstrap());
      return api;
    };
    const trail = () => screen.getByRole("navigation", { name: "breadcrumb" });
    // The icon-only back button under `sm` is a list item too: it has no name.
    const names = () => within(trail()).queryAllByRole("listitem").map((item) => item.textContent ?? "").filter((text) => text !== "");

    it("starts with the plugin, not the Dashboard, and the plugin names its page for someone who may open it", async () => {
      renderApp({ api: asSuperuser(), entries: ["/staff/app/models/post"] });
      await screen.findByRole("heading", { name: /Posts/ });
      expect(names()).toEqual(["Blog", "Posts"]);
      expect(within(trail()).queryByRole("link", { name: "Dashboard" })).not.toBeInTheDocument();
      expect(within(trail()).getByRole("link", { name: "Blog" })).toHaveAttribute("href", "/staff/app/system/plugins?plugin=blog");
      expect(within(trail()).getByText("Posts")).toHaveAttribute("aria-current", "page");
    });

    it("is not a link to a page that someone without System access would be refused: it is the plugin's name, plain", async () => {
      renderApp({ api: plain(), entries: ["/staff/app/models/post"] });
      await screen.findByRole("heading", { name: /Posts/ });
      expect(names()).toEqual(["Blog", "Posts"]);
      expect(within(trail()).queryByRole("link", { name: "Blog" })).not.toBeInTheDocument();
    });

    it("carries on to the record: plugin, model (a link back to its list), then the record", async () => {
      renderApp({ api: asSuperuser(), entries: ["/staff/app/models/post/1"] });
      await screen.findByRole("heading", { level: 1 });
      expect(names()).toEqual(["Blog", "Posts", "#1"]);
      expect(within(trail()).getByRole("link", { name: "Posts" })).toHaveAttribute("href", "/staff/app/models/post");
    });

    it("names the plugin in the page's subtitle as the same link, and plain for someone who may not open it", async () => {
      const first = renderApp({ api: asSuperuser(), entries: ["/staff/app/models/post"] });
      const subtitle = await screen.findByText(/in the/, { selector: "p" });
      expect(within(subtitle).getByRole("link", { name: "Blog" })).toHaveAttribute("href", "/staff/app/system/plugins?plugin=blog");
      first.unmount();

      renderApp({ api: plain(), entries: ["/staff/app/models/post"] });
      const quiet = await screen.findByText(/in the/, { selector: "p" });
      expect(within(quiet).queryByRole("link")).not.toBeInTheDocument();
      expect(quiet).toHaveTextContent("Model post in the Blog plugin");
    });
  });

  it("switches theme and remembers it", async () => {
    renderApp({ api: signedInServer() });
    await screen.findByRole("heading", { name: "Dashboard" });

    await userEvent.click(screen.getByRole("button", { name: "Change theme" }));
    await userEvent.click(await screen.findByRole("menuitemradio", { name: "Dark" }));

    // Signed in, the account says what the theme is (the session's copy is updated at once), so it shows a tick later, and this browser's copy follows.
    await waitFor(() => expect(document.documentElement).toHaveClass("dark"));
    expect(document.documentElement).toHaveAttribute("data-theme", "dark");
    expect(JSON.parse(window.localStorage.getItem("umbral-admin-theme")!)).toEqual({ theme: "dark" });
  });
});

describe("the account menu", () => {
  it("holds the appearance choice", async () => {
    renderApp({ api: signedInServer() });
    await userEvent.click(await screen.findByRole("button", { name: "Account menu for alice" }));
    await userEvent.click(await screen.findByRole("menuitem", { name: "Appearance" }));
    await userEvent.click(await screen.findByRole("menuitemradio", { name: "Dark" }));
    await waitFor(() => expect(document.documentElement).toHaveClass("dark"));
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

    await userEvent.click(await screen.findByRole("button", { name: "Account menu for alice" }));
    expect(await screen.findByText("alice@example.com")).toBeInTheDocument();
    await userEvent.click(await screen.findByRole("menuitem", { name: "Sign out" }));

    expect(await screen.findByRole("heading", { name: "Sign in" })).toBeInTheDocument();
    const post = api.requests.find((r) => r.method === "POST")!;
    expect(post.headers.get("X-CSRF-Token")).toBe("session-token");
  });

  it("a session that ends while the app is open says so, and keeps the page behind it", async () => {
    let signedIn = true;
    const api = mockApi({
      "GET /staff/api/bootstrap": () => (signedIn ? json(200, bootstrapPayload()) : unauthenticated()),
      "GET /staff/api/nav": () => {
        signedIn = false; // the session expires between the bootstrap and the first nav call
        return unauthenticated();
      },
    });
    renderApp({ api });
    const ask = await screen.findByRole("alertdialog");
    expect(within(ask).getByText("Your session ended")).toBeInTheDocument();
    expect(within(ask).getByText(/the form you were editing keeps its values/)).toBeInTheDocument();
    // Not sent to the sign-in page: the screen is still there, behind the dialog.
    expect(screen.queryByRole("heading", { name: "Sign in" })).not.toBeInTheDocument();
    expect(screen.getByRole("heading", { name: "Dashboard", hidden: true })).toBeInTheDocument();
  });
});

describe("the page's landmarks", () => {
  it("has one main region around the page, with the top bar as the page's banner outside it", async () => {
    renderApp({ api: signedInServer() });
    await screen.findByRole("heading", { name: "Dashboard" });
    // Two nested <main>s (the sidebar's inset and the page's own) was one too many, and put the top bar inside the main.
    const mains = screen.getAllByRole("main");
    expect(mains).toHaveLength(1);
    const banner = screen.getByRole("banner");
    expect(mains[0]).not.toContainElement(banner);
    expect(within(banner).getByRole("button", { name: "Search" })).toBeInTheDocument();
    expect(within(mains[0]!).getByRole("heading", { name: "Dashboard" })).toBeInTheDocument();
  });
});
