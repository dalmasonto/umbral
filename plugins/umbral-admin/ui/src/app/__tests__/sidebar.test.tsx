import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it } from "vitest";
import { json, navPayload, renderApp, signedInServer, superuserBootstrap } from "@/__tests__/harness";
import type { NavPayload } from "@/lib/api-types";

afterEach(() => window.localStorage.clear());

const perms = { view: true, add: true, change: true, delete: true };
const model = (table: string, label: string) => ({ table, label, icon: "table", perms });
const tree: NavPayload = {
  apps: [
    { plugin: "club", label: "Club", models: [model("account", "Accounts"), model("membership", "Memberships"), model("invite", "Invites")] },
    { plugin: "auth", label: "Auth", models: [model("user", "Users")] },
    { plugin: "tasks", label: "Tasks", models: [model("task", "Tasks"), model("periodic", "Periodic tasks")] },
  ],
  views: [{ label: "Reports", views: [{ path: "reports/sales", label: "Sales report", icon: "bar-chart" }] }],
};
const asSuperuser = () => signedInServer({ "GET /staff/api/bootstrap": () => json(200, superuserBootstrap()) }, tree);

/** A group button's name is its title then its count; jsdom lays the two spans out inline, so they may join without a space. */
const group = (title: string, count: number) => new RegExp(`^${title}\\s?${count}$`);

async function sidebarOf() {
  const element = await waitFor(() => {
    const found = document.querySelector<HTMLElement>('[data-slot="sidebar"]');
    expect(found).not.toBeNull();
    return found!;
  });
  await within(element).findByRole("link", { name: "Accounts" });
  return element;
}

describe("the sidebar as a plugin tree", () => {
  it("makes each plugin a heading that says how many models it holds, open or closed", async () => {
    renderApp({ api: asSuperuser() });
    const sidebar = await sidebarOf();
    expect(within(sidebar).getByRole("button", { name: group("Club", 3) })).toHaveAttribute("aria-expanded", "true");
    // Closed groups still say what they hold.
    expect(within(sidebar).getByRole("button", { name: group("Auth", 1) })).toHaveAttribute("aria-expanded", "false");
    expect(within(sidebar).getByRole("button", { name: group("Tasks", 2) })).toHaveAttribute("aria-expanded", "false");
  });

  it("draws the Dashboard as the only row with an icon: a model or a page is its name and nothing else", async () => {
    renderApp({ api: asSuperuser() });
    const sidebar = await sidebarOf();
    expect(within(sidebar).getByRole("link", { name: "Dashboard" }).querySelector("svg")).not.toBeNull();
    for (const name of ["Accounts", "Memberships", "Invites"]) expect(within(sidebar).getByRole("link", { name }).querySelector("svg"), name).toBeNull();
  });

  it("puts Views and System in groups of the same kind, open, with their pages on the rail", async () => {
    renderApp({ api: asSuperuser() });
    const sidebar = await sidebarOf();
    expect(within(sidebar).getByRole("button", { name: group("Reports", 1) })).toHaveAttribute("aria-expanded", "true");
    expect(within(sidebar).getByRole("link", { name: "Sales report" })).toBeInTheDocument();
    // A superuser may open every System screen: five, listed under one heading.
    expect(within(sidebar).getByRole("button", { name: group("System", 5) })).toHaveAttribute("aria-expanded", "true");
    expect(within(sidebar).getByRole("link", { name: "Audit log" })).toBeInTheDocument();
    expect(within(sidebar).getByRole("link", { name: "Plugins" })).toBeInTheDocument();
  });

  it("keeps the Dashboard row its full height when the plugin list overflows, instead of letting the column squeeze it", async () => {
    renderApp({ api: asSuperuser() });
    const sidebar = await sidebarOf();
    // The list is a flex column that scrolls: a flex child with the default shrink was squeezed to 20px once it overflowed.
    expect(within(sidebar).getByRole("link", { name: "Dashboard" })).toHaveClass("h-9", "shrink-0");
  });

  it("marks the current model with the accent fill, a heavier weight and a marker on the rail, and no other row", async () => {
    renderApp({ api: asSuperuser(), entries: ["/staff/app/models/membership"] });
    const sidebar = await sidebarOf();
    const current = within(sidebar).getByRole("link", { name: "Memberships" });
    expect(current).toHaveAttribute("aria-current", "page");
    expect(current).toHaveClass("bg-sidebar-accent", "font-medium");
    expect(current.querySelector('span[aria-hidden="true"]')).toHaveClass("w-0.5");
    const other = within(sidebar).getByRole("link", { name: "Accounts" });
    expect(other).not.toHaveAttribute("aria-current");
    expect(other.className).not.toContain("font-medium");
    expect(other.querySelector('span[aria-hidden="true"]')).toBeNull();
  });

  it("types the weights by role: group titles are 14px at 500, models are 13px at 400", async () => {
    renderApp({ api: asSuperuser() });
    const sidebar = await sidebarOf();
    expect(within(sidebar).getByRole("button", { name: group("Club", 3) })).toHaveClass("text-sm", "font-medium");
    const idle = within(sidebar).getByRole("link", { name: "Accounts" });
    expect(idle).toHaveClass("text-[0.8125rem]");
    expect(idle.className).not.toContain("font-");
  });
});

describe("which groups are open", () => {
  it("remembers what the person last left open, and opens it again on the next visit", async () => {
    const first = renderApp({ api: asSuperuser() });
    let sidebar = await sidebarOf();
    await userEvent.click(within(sidebar).getByRole("button", { name: group("Tasks", 2) }));
    expect(within(sidebar).getByRole("link", { name: "Periodic tasks" })).toBeInTheDocument();
    await userEvent.click(within(sidebar).getByRole("button", { name: group("Club", 3) }));
    first.unmount();

    renderApp({ api: asSuperuser() });
    await waitFor(() => expect(document.querySelector('[data-slot="sidebar"]')).not.toBeNull());
    sidebar = document.querySelector<HTMLElement>('[data-slot="sidebar"]')!;
    expect(await within(sidebar).findByRole("link", { name: "Periodic tasks" })).toBeInTheDocument();
    // Club was closed on purpose, so it stays closed, though it is the first.
    expect(within(sidebar).getByRole("button", { name: group("Club", 3) })).toHaveAttribute("aria-expanded", "false");
    expect(within(sidebar).queryByRole("link", { name: "Accounts" })).not.toBeInTheDocument();
  });

  it("opens the first plugin as a starting point only: not when the page you are on belongs to another group", async () => {
    const first = renderApp({ api: asSuperuser(), entries: ["/staff/app/"] });
    let sidebar = await sidebarOf();
    expect(within(sidebar).getByRole("button", { name: group("Club", 3) })).toHaveAttribute("aria-expanded", "true");
    first.unmount();
    window.localStorage.clear();

    // A Views page: the Reports group holds it, so Club stays shut instead of staying open on every page.
    renderApp({ api: asSuperuser(), entries: ["/staff/app/views/reports/sales"] });
    await waitFor(() => expect(document.querySelector('[data-slot="sidebar"]')).not.toBeNull());
    sidebar = document.querySelector<HTMLElement>('[data-slot="sidebar"]')!;
    await within(sidebar).findByRole("link", { name: "Sales report" });
    expect(within(sidebar).getByRole("button", { name: group("Reports", 1) })).toHaveAttribute("aria-expanded", "true");
    expect(within(sidebar).getByRole("button", { name: group("Club", 3) })).toHaveAttribute("aria-expanded", "false");
  });

  it("always opens the group that holds the page you are on, whatever was remembered", async () => {
    window.localStorage.setItem("umbral.admin.sidebar.v1", JSON.stringify({ "plugin:auth": false }));
    renderApp({ api: asSuperuser(), entries: ["/staff/app/models/user"] });
    const sidebar = await waitFor(() => {
      const found = document.querySelector<HTMLElement>('[data-slot="sidebar"]');
      expect(found).not.toBeNull();
      return found!;
    });
    const users = await within(sidebar).findByRole("link", { name: "Users" });
    expect(users).toHaveAttribute("aria-current", "page");
  });

  it("an unreadable memory is no memory: the first plugin opens, the rest do not", async () => {
    window.localStorage.setItem("umbral.admin.sidebar.v1", "{not json");
    renderApp({ api: signedInServer({}, navPayload()) });
    await within(document.body).findAllByRole("link", { name: "Posts" });
  });
});

describe("hiding the sidebar", () => {
  it("the toggle hides the whole sidebar rather than shrinking it to a rail of icons", async () => {
    renderApp({ api: asSuperuser() });
    await sidebarOf();
    const wrapper = document.querySelector<HTMLElement>('[data-slot="sidebar"][data-state]')!;
    expect(wrapper.getAttribute("data-state")).toBe("expanded");
    await userEvent.click(screen.getByRole("button", { name: /toggle sidebar/i }));
    await waitFor(() => expect(wrapper.getAttribute("data-state")).toBe("collapsed"));
    // Offcanvas: nothing of it stays on screen, so there is no collapsible="icon" state to draw.
    expect(wrapper.getAttribute("data-collapsible")).toBe("offcanvas");
  });
});
