/**
 * The preferences belong to the account: the theme, whether the sidebar is collapsed, the row density and the columns hidden on each list are in
 * the bootstrap and change through `PATCH /prefs`. Each screen test changes one on a server that really keeps them, loads the page again with no
 * memory of the first, and reads it back. The refused and updated answers are the contract fixtures (`prefs.refused`, `prefs.updated`).
 */
import { act, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it } from "vitest";
import { applyPrefsChange, undoPrefsChange } from "@/app/prefs";
import { body } from "@/__tests__/fixtures";
import { json, mockApi, renderApp, signedInServer, unauthenticated } from "@/__tests__/harness";
import type { Prefs } from "@/lib/api-types";

const prefs = (over: Partial<Prefs> = {}): Prefs => ({ theme: "system", density: "compact", sidebar_collapsed: false, hidden_columns: {}, ...over });

describe("applying a change the way the server does", () => {
  it("changes only what it names, and replaces (not merges) a named table's hidden columns", () => {
    const now = prefs({ hidden_columns: { post: ["views"], comment: ["body"] } });
    expect(applyPrefsChange(now, { theme: "dark" })).toEqual({ ...now, theme: "dark" });
    expect(applyPrefsChange(now, { hidden_columns: { post: ["status"] } }).hidden_columns).toEqual({ post: ["status"], comment: ["body"] });
    expect(applyPrefsChange(now, { hidden_columns: { post: [] } }).hidden_columns).toEqual({ post: [], comment: ["body"] });
    expect(applyPrefsChange(now, { density: "comfortable", sidebar_collapsed: true })).toEqual({ ...now, density: "comfortable", sidebar_collapsed: true });
  });
});

describe("putting back a change that was not saved", () => {
  it("restores exactly the keys it touched, and leaves what changed meanwhile alone", () => {
    const before = prefs({ theme: "light", hidden_columns: { post: ["views"] } });
    const change = { theme: "dark" as const, hidden_columns: { post: ["status"], comment: ["body"] } };
    // Meanwhile another change went through: the sidebar collapsed, and another table's column was hidden.
    const now = prefs({ theme: "dark", sidebar_collapsed: true, hidden_columns: { post: ["status"], comment: ["body"], user: ["email"] } });
    expect(undoPrefsChange(now, before, change)).toEqual(prefs({ theme: "light", sidebar_collapsed: true, hidden_columns: { post: ["views"], user: ["email"] } }));
  });

  it("a key it did not touch stays as it is now, even if it differs from before", () => {
    const before = prefs({ density: "compact" });
    const now = prefs({ density: "comfortable", theme: "dark" });
    expect(undoPrefsChange(now, before, { theme: "dark" })).toEqual(prefs({ density: "comfortable", theme: "system" }));
  });
});

const chooseTheme = async (name: "Light" | "Dark" | "System") => {
  await userEvent.click(await screen.findByRole("button", { name: "Change theme" }));
  await userEvent.click(await screen.findByRole("menuitemradio", { name }));
};
const sidebarState = () => document.querySelector<HTMLElement>('[data-slot="sidebar"][data-state]')!.getAttribute("data-state");

beforeEach(() => {
  window.localStorage.clear();
  document.documentElement.classList.remove("dark");
  document.documentElement.removeAttribute("data-theme");
});

describe("the theme", () => {
  it("applies at once, is saved to the account with the CSRF token, and is what a browser with no memory of this one shows", async () => {
    const api = signedInServer();
    const first = renderApp({ api });
    await screen.findByRole("heading", { name: "Dashboard" });
    await chooseTheme("Dark");

    await waitFor(() => expect(document.documentElement).toHaveClass("dark"));
    await waitFor(() => expect(api.account.patches).toEqual([{ theme: "dark" }]));
    const request = api.requests.find((r) => r.method === "PATCH")!;
    expect(request.headers.get("X-CSRF-Token")).toBe("session-token");
    first.unmount();

    window.localStorage.clear();
    document.documentElement.classList.remove("dark");
    renderApp({ api });
    await screen.findByRole("heading", { name: "Dashboard" });
    await waitFor(() => expect(document.documentElement).toHaveClass("dark"));
  });

  it("the account's choice wins over this browser's copy of it", async () => {
    const api = signedInServer();
    api.account.prefs = prefs({ theme: "dark" });
    window.localStorage.setItem("umbral-admin-theme", JSON.stringify({ theme: "light" }));
    renderApp({ api });
    await screen.findByRole("heading", { name: "Dashboard" });
    await waitFor(() => expect(document.documentElement).toHaveClass("dark"));
    // And the copy the next first paint reads follows it.
    expect(JSON.parse(window.localStorage.getItem("umbral-admin-theme")!)).toEqual({ theme: "dark" });
  });

  it("the account menu's Appearance saves it too", async () => {
    const api = signedInServer();
    renderApp({ api });
    await userEvent.click(await screen.findByRole("button", { name: "Account menu for alice" }));
    await userEvent.click(await screen.findByRole("menuitem", { name: "Appearance" }));
    await userEvent.click(await screen.findByRole("menuitemradio", { name: "Dark" }));
    await waitFor(() => expect(api.account.patches).toEqual([{ theme: "dark" }]));
    await waitFor(() => expect(document.documentElement).toHaveClass("dark"));
  });

  it("a refused save puts the theme back, and says what the server said", async () => {
    const api = signedInServer();
    api.account.refuseWith(() => json(422, body("prefs.refused")));
    renderApp({ api });
    await screen.findByRole("heading", { name: "Dashboard" });
    await chooseTheme("Dark");

    expect(await screen.findByText(/Could not save that setting: .*Must be one of: light, dark, system\./)).toBeInTheDocument();
    await waitFor(() => expect(document.documentElement).not.toHaveClass("dark"));
    expect(JSON.parse(window.localStorage.getItem("umbral-admin-theme")!)).toEqual({ theme: "system" });
  });

  it("the server's answer, not the request, is what stands", async () => {
    const api = signedInServer();
    const answer = body<Prefs>("prefs.updated");
    expect(answer.theme).toBe("light");
    api.account.refuseWith(() => json(200, answer));
    renderApp({ api });
    await screen.findByRole("heading", { name: "Dashboard" });
    await chooseTheme("Dark");
    await waitFor(() => expect(api.account.patches).toHaveLength(1));
    // It went dark for the moment the request was out, and settles on the light the server answered with.
    await waitFor(() => expect(document.documentElement).not.toHaveClass("dark"));
  });

  it("signed out there is no account: the choice stays in this browser and nothing is sent", async () => {
    const api = mockApi({ "GET /staff/api/bootstrap": () => unauthenticated() });
    renderApp({ api, entries: ["/staff/app/login"] });
    await chooseTheme("Dark");
    expect(document.documentElement).toHaveClass("dark");
    expect(JSON.parse(window.localStorage.getItem("umbral-admin-theme")!)).toEqual({ theme: "dark" });
    expect(api.requests.filter((r) => r.method === "PATCH")).toHaveLength(0);
  });
});

describe("while a save is out", () => {
  it("every change already shows, before the server has answered", async () => {
    const api = signedInServer();
    renderApp({ api });
    await screen.findByRole("heading", { name: "Dashboard" });
    const release = api.account.hold();
    await chooseTheme("Dark");
    await userEvent.click(screen.getByRole("button", { name: /toggle sidebar/i }));
    await waitFor(() => expect(api.account.patches).toHaveLength(2));
    // Neither request has been answered, and the screen is already as asked.
    expect(api.account.prefs.theme).toBe("system");
    await waitFor(() => expect(document.documentElement).toHaveClass("dark"));
    await waitFor(() => expect(sidebarState()).toBe("collapsed"));
    release();
    await waitFor(() => expect(api.account.prefs).toMatchObject({ theme: "dark", sidebar_collapsed: true }));
    expect(document.documentElement).toHaveClass("dark");
    expect(sidebarState()).toBe("collapsed");
  });
});

describe("the sidebar", () => {
  it("collapsing it is saved to the account, and a fresh load opens it collapsed", async () => {
    const api = signedInServer();
    const first = renderApp({ api });
    await screen.findByRole("heading", { name: "Dashboard" });
    expect(sidebarState()).toBe("expanded");
    await userEvent.click(screen.getByRole("button", { name: /toggle sidebar/i }));
    await waitFor(() => expect(sidebarState()).toBe("collapsed"));
    await waitFor(() => expect(api.account.patches).toEqual([{ sidebar_collapsed: true }]));
    first.unmount();

    renderApp({ api });
    await screen.findByRole("heading", { name: "Dashboard" });
    expect(sidebarState()).toBe("collapsed");
    await userEvent.click(screen.getByRole("button", { name: /toggle sidebar/i }));
    await waitFor(() => expect(api.account.patches.at(-1)).toEqual({ sidebar_collapsed: false }));
  });

  it("a save that fails opens it again", async () => {
    const api = signedInServer();
    api.account.refuseWith(() => json(500, { error: { code: "server_error", message: "Could not write." } }));
    renderApp({ api });
    await screen.findByRole("heading", { name: "Dashboard" });
    await userEvent.click(screen.getByRole("button", { name: /toggle sidebar/i }));
    expect(await screen.findByText("Could not save that setting: Could not write.")).toBeInTheDocument();
    await waitFor(() => expect(sidebarState()).toBe("expanded"));
  });
});

describe("two changes in a row", () => {
  it("one refused does not undo the other that was saved", async () => {
    const api = signedInServer();
    renderApp({ api });
    await screen.findByRole("heading", { name: "Dashboard" });
    api.account.refuseWith(() => json(500, { error: { code: "server_error", message: "Nope." } }));
    await chooseTheme("Dark");
    await screen.findByText("Could not save that setting: Nope.");
    api.account.refuseWith(undefined);
    await userEvent.click(screen.getByRole("button", { name: /toggle sidebar/i }));
    await waitFor(() => expect(api.account.prefs.sidebar_collapsed).toBe(true));
    // The theme the server refused is not what shows; the sidebar it accepted is.
    await act(async () => undefined);
    expect(document.documentElement).not.toHaveClass("dark");
    expect(sidebarState()).toBe("collapsed");
  });
});
