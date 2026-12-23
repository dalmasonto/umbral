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


describe("records in the search dialog", () => {
  const SEARCH = "GET /staff/api/search";
  const hit = (table: string, id: string, label: string, model_label: string) => ({ table, id, label, model_label });
  const found = (...results: ReturnType<typeof hit>[]) => json(200, { results, truncated: false });
  const searches = (api: ReturnType<typeof signedInServer>) => api.requests.filter((r) => new URL(r.url).pathname === "/staff/api/search").map((r) => new URL(r.url).searchParams.get("q"));
  const withSearch = (handler: () => Response | Promise<Response>) => signedInServer({ [SEARCH]: handler }, many);
  /** A promise settled by hand, so a test decides when the server answers. */
  const later = () => {
    let resolve!: (response: Response) => void;
    const promise = new Promise<Response>((r) => (resolve = r));
    return { promise, resolve };
  };

  it("shows a record the server found between the models and 'Search in', named by what it is, and opens it", async () => {
    const api = withSearch(() => found(hit("invoices", "7", "INV-2291", "Invoice")));
    const { router } = renderApp({ api, entries: ["/staff/app/"] });
    await screen.findByRole("heading", { name: "Dashboard" });
    const dialog = await openPalette();
    await userEvent.type(within(dialog).getByPlaceholderText(/search records/i), "inv");

    const row = await within(dialog).findByRole("option", { name: /INV-2291/ });
    // On the right it says what it is (the model), never a table name.
    expect(row).toHaveTextContent("Invoice");
    expect(row).not.toHaveTextContent("invoices");
    const headings = [...dialog.querySelectorAll("[cmdk-group-heading]")].map((heading) => heading.textContent);
    expect(headings).toEqual(["Models and pages", "Records"]);
    expect(within(dialog).getByRole("status")).toHaveTextContent(/\d+ results?/);

    await userEvent.click(row);
    await waitFor(() => expect(router.state.location.pathname).toBe("/staff/app/models/invoices"));
    expect(new URLSearchParams(router.state.location.search).get("record")).toBe("7");
  });

  it("asks the server once, for what was typed, after a pause: not once per keystroke", async () => {
    const api = withSearch(() => found());
    renderApp({ api, entries: ["/staff/app/"] });
    await screen.findByRole("heading", { name: "Dashboard" });
    const dialog = await openPalette();
    await userEvent.type(within(dialog).getByPlaceholderText(/search records/i), "invoice");
    await waitFor(() => expect(searches(api)).toEqual(["invoice"]));
  });

  it("does not ask for a single character, and does not hold a place for records it is not looking for", async () => {
    const api = withSearch(() => found(hit("invoices", "7", "INV-2291", "Invoice")));
    renderApp({ api, entries: ["/staff/app/"] });
    await screen.findByRole("heading", { name: "Dashboard" });
    const dialog = await openPalette();
    await userEvent.type(within(dialog).getByPlaceholderText(/search records/i), "i");
    // Wait past the pause: the request would have gone by now.
    await new Promise((resolve) => setTimeout(resolve, 350));
    expect(searches(api)).toEqual([]);
    expect(dialog.querySelector('[aria-busy="true"]')).toBeNull();
    expect(within(dialog).queryByText("Records")).not.toBeInTheDocument();
  });

  it("holds the Records group's place while the server answers, and does not say 'Nothing matches' until it has", async () => {
    const answer = later();
    renderApp({ api: withSearch(() => answer.promise), entries: ["/staff/app/"] });
    await screen.findByRole("heading", { name: "Dashboard" });
    const dialog = await openPalette();
    await userEvent.type(within(dialog).getByPlaceholderText(/search records/i), "zzq");

    await waitFor(() => expect(dialog.querySelector('[aria-busy="true"]')).not.toBeNull());
    expect(within(dialog).getByText("Records")).toBeInTheDocument();
    expect(within(dialog).getByRole("status")).toHaveTextContent("Searching records");
    expect(within(dialog).queryByText(/nothing matches/i)).not.toBeInTheDocument();

    answer.resolve(found());
    expect(await within(dialog).findByText("Nothing matches “zzq”")).toBeInTheDocument();
    expect(dialog.querySelector('[aria-busy="true"]')).toBeNull();
  });

  it("says the records could not be searched and leaves the models and pages working", async () => {
    const api = withSearch(() => json(500, { error: { code: "server_error", message: "boom" } }));
    const { router } = renderApp({ api, entries: ["/staff/app/"] });
    await screen.findByRole("heading", { name: "Dashboard" });
    const dialog = await openPalette();
    await userEvent.type(within(dialog).getByPlaceholderText(/search records/i), "memb");

    expect(await within(dialog).findByText("Records could not be searched.")).toBeInTheDocument();
    // It is not a reason to say nothing was found, and the instant groups still open their model.
    expect(within(dialog).queryByText(/nothing matches/i)).not.toBeInTheDocument();
    await userEvent.click(within(dialog).getByRole("option", { name: /memberships/i }));
    await waitFor(() => expect(router.state.location.pathname).toBe("/staff/app/models/memberships"));
  });

  it("never shows a slow answer for an older query under a newer one", async () => {
    const slow = later();
    const api = signedInServer(
      {
        [SEARCH]: (request) => {
          const q = new URL(request.url).searchParams.get("q");
          return q === "inv" ? slow.promise : Promise.resolve(found(hit("invites", "3", "peter@example.test", "Invite")));
        },
      },
      many,
    );
    renderApp({ api, entries: ["/staff/app/"] });
    await screen.findByRole("heading", { name: "Dashboard" });
    const dialog = await openPalette();
    const input = within(dialog).getByPlaceholderText(/search records/i);
    await userEvent.type(input, "inv");
    await waitFor(() => expect(searches(api)).toEqual(["inv"]));
    await userEvent.type(input, "i");
    expect(await within(dialog).findByRole("option", { name: /peter@example\.test/ })).toBeInTheDocument();

    // The older answer arrives last, and carries a record that does not match what is on screen now.
    slow.resolve(found(hit("invoices", "7", "INV-OLD", "Invoice")));
    await new Promise((resolve) => setTimeout(resolve, 50));
    expect(within(dialog).queryByRole("option", { name: /INV-OLD/ })).not.toBeInTheDocument();
    expect(within(dialog).getByRole("option", { name: /peter@example\.test/ })).toBeInTheDocument();
  });
});
