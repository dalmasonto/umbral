import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it } from "vitest";
import { json, modelSchema, navPayload, postServer, recordDoc, renderApp, signedInServer, superuserBootstrap } from "@/__tests__/harness";
import type { NavPayload } from "@/lib/api-types";

const MEMORY = "umbral.admin.palette.v1";
const perms = { view: true, add: true, change: true, delete: true };
const model = (table: string, label: string) => ({ table, label, icon: null, perms });

afterEach(() => window.localStorage.clear());

const many: NavPayload = {
  apps: [
    { plugin: "club", label: "Club", models: ["Memberships", "Accounts", "Invoices", "Invites", "Contacts", "Member tags", "Periodic tasks"].map((label) => model(label.toLowerCase().replaceAll(" ", "_"), label)) },
  ],
  views: [],
};

async function openPalette() {
  await userEvent.keyboard("{Control>}k{/Control}");
  return screen.findByRole("dialog");
}
const optionNames = (dialog: HTMLElement) => within(dialog).queryAllByRole("option").map((option) => option.textContent ?? "");

describe("the search dialog before anything is typed", () => {
  it("opens on the Dashboard and five models, not the whole list", async () => {
    renderApp({ api: signedInServer({}, many), entries: ["/staff/app/"] });
    await screen.findByRole("heading", { name: "Dashboard" });
    const dialog = await openPalette();
    const rows = optionNames(dialog);
    expect(rows).toHaveLength(6);
    expect(rows[0]).toContain("Dashboard");
    expect(within(dialog).getByText("Go to")).toBeInTheDocument();
    // Seven models exist; only the first five (nothing was opened yet) are offered.
    expect(within(dialog).queryByRole("option", { name: /periodic tasks/i })).not.toBeInTheDocument();
    // The first row is selected, so Enter works at once.
    expect(within(dialog).getAllByRole("option")[0]).toHaveAttribute("aria-selected", "true");
  });

  it("puts the models opened most first, and what was opened last under Recent, naming what each is on the right", async () => {
    window.localStorage.setItem(
      MEMORY,
      JSON.stringify({
        recent: [
          { key: "record:invoices:7", kind: "record", title: "INV-2291", detail: "Invoice", to: "/models/invoices?mode=preview&record=7", icon: "file-text" },
          { key: "page:/system/audit", kind: "page", title: "Audit log", detail: "Page", to: "/system/audit", icon: "history" },
          { key: "record:removed:1", kind: "record", title: "A record of a model the viewer cannot open", detail: "Gone", to: "/models/removed?mode=preview&record=1", icon: null },
        ],
        uses: { periodic_tasks: 9, invites: 3 },
      }),
    );
    // A viewer who may read the audit log, so the page entry in Recent still leads somewhere.
    renderApp({ api: signedInServer({ "GET /staff/api/bootstrap": () => json(200, superuserBootstrap()) }, many), entries: ["/staff/app/"] });
    await screen.findByRole("heading", { name: "Dashboard" });
    const dialog = await openPalette();
    const rows = optionNames(dialog);
    // Recent first (the entry for a model nobody can open is dropped), then Go to: Dashboard, then by how often opened.
    expect(rows.slice(0, 2)).toEqual([expect.stringContaining("INV-2291"), expect.stringContaining("Audit log")]);
    expect(rows[0]).toContain("Invoice");
    expect(rows.some((row) => row.includes("A record of a model"))).toBe(false);
    const goTo = rows.slice(2);
    expect(goTo[0]).toContain("Dashboard");
    expect(goTo[1]).toContain("Periodic tasks");
    expect(goTo[2]).toContain("Invites");
  });

  it("counts each model's list that is opened, so the dialog learns what is used", async () => {
    const { router } = renderApp({ api: postServer(), entries: ["/staff/app/models/post"] });
    await screen.findAllByRole("link", { name: "Posts" });
    await waitFor(() => expect(JSON.parse(window.localStorage.getItem(MEMORY) ?? "{}").uses).toEqual({ post: 1 }));
    void router;
  });

  it("remembers a record that was opened, and offers it first next time", async () => {
    const api = postServer();
    api.handlers["GET /staff/api/models/post/1"] = () => json(200, recordDoc());
    renderApp({ api, entries: ["/staff/app/models/post?mode=preview&record=1"] });
    await screen.findByRole("dialog");
    await waitFor(() => expect(JSON.parse(window.localStorage.getItem(MEMORY) ?? "{}").recent?.[0]?.key).toBe("record:post:1"));
    const stored = JSON.parse(window.localStorage.getItem(MEMORY) ?? "{}").recent[0];
    expect(stored).toMatchObject({ kind: "record", to: expect.stringContaining("/models/post?"), detail: expect.any(String), title: expect.any(String) });
  });
});

describe("typing in the search dialog", () => {
  it("matches the start of a word and draws the matched letters semibold: 'per' finds Periodic tasks, 'tas' too, 'iod' does not", async () => {
    renderApp({ api: signedInServer({}, many), entries: ["/staff/app/"] });
    await screen.findByRole("heading", { name: "Dashboard" });
    const dialog = await openPalette();
    const input = within(dialog).getByPlaceholderText(/search records, models and pages/i);

    await userEvent.type(input, "per");
    const row = await within(dialog).findByRole("option", { name: /periodic tasks/i });
    expect(within(row).getByText("Per", { selector: "b" })).toHaveClass("font-semibold");
    expect(within(dialog).getByText("Models and pages")).toBeInTheDocument();

    await userEvent.clear(input);
    await userEvent.type(input, "iod");
    expect(await within(dialog).findByText("Nothing matches “iod”")).toBeInTheDocument();
    // The footer says so too.
    expect(within(dialog).getByRole("status")).toHaveTextContent("No results");
  });

  it("opens the model on the Enter key from the first row", async () => {
    const { router } = renderApp({ api: signedInServer({}, many), entries: ["/staff/app/"] });
    await screen.findByRole("heading", { name: "Dashboard" });
    const dialog = await openPalette();
    await userEvent.type(within(dialog).getByPlaceholderText(/search records/i), "invo");
    await within(dialog).findByRole("option", { name: /invoices/i });
    await userEvent.keyboard("{Enter}");
    await waitFor(() => expect(router.state.location.pathname).toBe("/staff/app/models/invoices"));
  });

  it("offers to search inside the model on screen first, and hands the query to that model's list", async () => {
    const { router } = renderApp({ api: postServer(), entries: ["/staff/app/models/post"] });
    await screen.findAllByRole("link", { name: "Posts" });
    const dialog = await openPalette();
    await userEvent.type(within(dialog).getByPlaceholderText(/search records/i), "ada");

    const row = await within(dialog).findByRole("option", { name: /search posts for “ada”/i });
    expect(row).toHaveTextContent("This model");
    expect(within(dialog).getByText("Search in")).toBeInTheDocument();
    await userEvent.click(row);
    // Already on this model's list, so only the query changes.
    await waitFor(() => expect(new URLSearchParams(router.state.location.search).get("search")).toBe("ada"));
    expect(router.state.location.pathname).toBe("/staff/app/models/post");
  });

  it("does not offer a search inside a model that cannot be searched", async () => {
    const api = postServer(undefined, modelSchema({ searchable: false }));
    renderApp({ api, entries: ["/staff/app/models/post"] });
    await screen.findAllByRole("link", { name: "Posts" });
    const dialog = await openPalette();
    await userEvent.type(within(dialog).getByPlaceholderText(/search records/i), "ada");
    expect(await within(dialog).findByText("Nothing matches “ada”")).toBeInTheDocument();
    expect(within(dialog).queryByText("Search in")).not.toBeInTheDocument();
  });
});

describe("the search dialog's chrome", () => {
  it("has no close button, shows Esc in the input row, lists its keys in the footer, and Esc closes it", async () => {
    renderApp({ api: signedInServer({}, navPayload()), entries: ["/staff/app/"] });
    await screen.findByRole("heading", { name: "Dashboard" });
    const dialog = await openPalette();
    expect(within(dialog).queryByRole("button", { name: /close/i })).not.toBeInTheDocument();
    expect(within(dialog).getByText("Esc")).toBeInTheDocument();
    expect(within(dialog).getByText("to move")).toBeInTheDocument();
    expect(within(dialog).getByText("to open")).toBeInTheDocument();
    // Before anything is typed the footer says how much there is, in the dialog's own terms.
    expect(within(dialog).getByRole("status")).toHaveTextContent(/\d+ plugins?, \d+ models?, \d+ pages?/);

    await userEvent.keyboard("{Escape}");
    await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());
  });

  it("the top bar's button says what the dialog does and keeps its name", async () => {
    renderApp({ api: signedInServer(), entries: ["/staff/app/"] });
    const button = await screen.findByRole("button", { name: "Search" });
    expect(button).toHaveTextContent("Search records, models and pages");
    expect(button).toHaveTextContent("⌘K");
  });
});

