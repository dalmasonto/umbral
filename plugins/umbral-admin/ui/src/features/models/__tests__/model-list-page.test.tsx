import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it } from "vitest";
import type { ModelAction } from "@/lib/api-types";
import { bootstrapPayload, envelope, json, listPayload, listRequests, modelSchema, postServer, renderApp } from "@/__tests__/harness";

afterEach(() => window.localStorage.clear());

const open = (path = "/staff/app/models/post") => path;
const findTable = () => screen.findByRole("table", { name: "Posts" });

describe("the list", () => {
  it("shows the model's header and its rows, typed", async () => {
    renderApp({ api: postServer(), entries: [open()] });

    const heading = await screen.findByRole("heading", { name: /Posts/ });
    await waitFor(() => expect(heading).toHaveTextContent("2")); // the count arrives with the rows
    // The plugin, by the nav's label: in the sidebar's tree, in the trail above the page and in the page's own subtitle.
    expect(screen.getByText(/in the/, { selector: "p" })).toHaveTextContent("Model post in the Blog plugin");
    const table = await findTable();

    const first = within(table).getByRole("row", { name: "Hello world" });
    expect(within(first).getByText("1,200")).toBeInTheDocument(); // grouped number
    expect(within(first).getByText("Published")).toHaveClass("text-success"); // the model's badge
    expect(within(first).getByRole("link", { name: "Ada" })).toHaveAttribute("href", "/staff/app/models/authors?record=7");
    // Shown in the viewer's own zone, so the text depends on where the test runs (the DAY too, at UTC+14).
    // The element's own `datetime` is the exact instant, whatever the zone.
    expect(first.querySelector("time")).toHaveAttribute("datetime", "2026-12-20T10:00:00.000Z");

    const second = within(table).getByRole("row", { name: "Second post" });
    expect(within(second).getByText("Restricted")).toBeInTheDocument(); // an author the viewer may not see
    expect(within(second).getByLabelText("No value")).toBeInTheDocument(); // an unpublished date: null, not empty
  });

  it("weighs the page by role: a 20px title, a quiet 14px count, and column headings that recede behind the rows", async () => {
    renderApp({ api: postServer(), entries: [open()] });

    const heading = await screen.findByRole("heading", { name: /Posts/ });
    expect(heading).toHaveClass("text-xl", "font-semibold");
    await waitFor(() => expect(heading).toHaveTextContent("2"));
    expect(within(heading).getByText("2")).toHaveClass("text-sm", "text-muted-foreground");
    // The rows are what the page is for, so the headings are small and muted; the rows keep the ink.
    const table = await findTable();
    const column = within(table).getByRole("columnheader", { name: /Views/ });
    expect(column).toHaveClass("text-xs", "font-medium", "text-muted-foreground");
    expect(column.className).not.toContain("text-foreground");
  });

  it("the breadcrumb names the model, from the nav", async () => {
    renderApp({ api: postServer(), entries: [open()] });
    await findTable();
    const trail = screen.getByRole("navigation", { name: "breadcrumb" });
    expect(within(trail).getByText("Posts", { selector: '[aria-current="page"]' })).toBeInTheDocument();
  });

  it("asks the server for the first page at the model's own page size", async () => {
    const api = postServer(undefined, modelSchema({ list: { ...modelSchema().list, per_page: 50 } }));
    renderApp({ api, entries: [open()] });
    await findTable();
    expect(Object.fromEntries(listRequests(api)[0]!)).toEqual({ page: "1", page_size: "50" });
  });
});

describe("the header's buttons", () => {
  const as = (capabilities: { audit_log: boolean; system: boolean }) => {
    const api = postServer();
    api.handlers["GET /staff/api/bootstrap"] = () => json(200, bootstrapPayload({ capabilities }));
    return api;
  };
  // The header's last child holds its actions (the first holds the title and its subtitle, which names the plugin).
  const labels = () => [...screen.getByRole("heading", { name: /Posts/ }).closest("header")!.lastElementChild!.querySelectorAll("a, button")].map((control) => control.textContent);

  it("are Schema, History and New, in that order, for someone who may use all three", async () => {
    renderApp({ api: as({ audit_log: true, system: true }), entries: [open()] });
    await findTable();
    expect(labels()).toEqual(["Schema", "History", "New record"]);
    // (The sidebar's System group has a Schema link of its own: this is the one in the page's header.)
    const actions = screen.getByRole("heading", { name: /Posts/ }).closest("header")!.lastElementChild as HTMLElement;
    expect(within(actions).getByRole("link", { name: "Schema" })).toHaveAttribute("href", "/staff/app/system/schema?model=post");
  });

  it("leave out Schema for someone who may not open the System screens, and keep the rest", async () => {
    renderApp({ api: as({ audit_log: true, system: false }), entries: [open()] });
    await findTable();
    expect(labels()).toEqual(["History", "New record"]);
  });
});

describe("the History button", () => {
  const viewing = (audit_log: boolean) => {
    const api = postServer();
    api.handlers["GET /staff/api/bootstrap"] = () => json(200, bootstrapPayload({ capabilities: { audit_log, system: false } }));
    return api;
  };

  it("opens the audit log for this model, for someone who may read it", async () => {
    renderApp({ api: viewing(true), entries: [open()] });
    await findTable();
    expect(screen.getByRole("link", { name: "History" })).toHaveAttribute("href", "/staff/app/system/audit?model=post");
  });

  it("is not drawn for anyone else: a link that ends in 'not allowed' is a dead end", async () => {
    renderApp({ api: viewing(false), entries: [open()] });
    await findTable();
    expect(screen.queryByRole("link", { name: "History" })).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "History" })).not.toBeInTheDocument();
    // The rest of the header is unaffected.
    expect(screen.getByRole("button", { name: "New record" })).toBeInTheDocument();
  });
});

describe("states", () => {
  it("a model with no records says so", async () => {
    const api = postServer(() => json(200, listPayload({ rows: [], page: { page: 1, page_size: 25, total: 0, total_pages: 0 } })));
    renderApp({ api, entries: [open()] });
    expect(await screen.findByText("No posts yet")).toBeInTheDocument();
  });

  it("an empty model says what will be listed and offers to create the first record, if the viewer may", async () => {
    const empty = () => json(200, listPayload({ rows: [], page: { page: 1, page_size: 25, total: 0, total_pages: 0 }, row_actions: {} }));
    const first = renderApp({ api: postServer(empty), entries: [open()] });
    expect(await screen.findByText("Posts you create will be listed here.")).toBeInTheDocument();
    // The create button is in the header and in the empty state: the second is the one in the state.
    const state = screen.getByText("No posts yet").closest("div")!.parentElement!;
    expect(within(state).getByRole("button", { name: "New record" })).toBeInTheDocument();
    first.unmount();

    const noAdd = modelSchema({ perms: { view: true, add: false, change: false, delete: false } });
    renderApp({ api: postServer(empty, noAdd), entries: [open()] });
    expect(await screen.findByText("They will be listed here as they are added.")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: /^New / })).not.toBeInTheDocument();
  });

  it("no matches for a search offers to clear it, and clearing asks again without it", async () => {
    const api = postServer((query) =>
      query.get("search") === "zzz"
        ? json(200, listPayload({ rows: [], page: { page: 1, page_size: 25, total: 0, total_pages: 0 } }))
        : json(200, listPayload()),
    );
    renderApp({ api, entries: [open("/staff/app/models/post?search=zzz")] });
    expect(await screen.findByText("No posts match these filters")).toBeInTheDocument();
    expect(screen.getByText("Remove a filter or change the search to see more.")).toBeInTheDocument();

    // It names what it clears: here only a search is on.
    // (The search box has its own × with the same name: this is the one with words in it, under the message.)
    await userEvent.click(screen.getAllByRole("button", { name: "Clear search" }).find((button) => button.textContent === "Clear search")!);
    expect(await findTable()).toBeInTheDocument();
    expect(listRequests(api).at(-1)!.has("search")).toBe(false);
  });

  it("the empty state's button names what it clears: the filters, the search, or both", async () => {
    const nothing = () => json(200, listPayload({ rows: [], page: { page: 1, page_size: 25, total: 0, total_pages: 0 } }));
    const filters = renderApp({ api: postServer(nothing), entries: [open("/staff/app/models/post?filter_status%5B%5D=draft")] });
    await screen.findByText("No posts match these filters");
    expect(screen.getByRole("button", { name: "Clear filters" })).toBeInTheDocument();
    filters.unmount();

    const both = renderApp({ api: postServer(nothing), entries: [open("/staff/app/models/post?filter_status%5B%5D=draft&search=zzz")] });
    await screen.findByText("No posts match these filters");
    const clear = screen.getByRole("button", { name: "Clear search and filters" });
    await userEvent.click(clear);
    await waitFor(() => expect(both.router.state.location.search).toBe(""));
  });

  it("a failing list is an error with a retry, and the toolbar stays usable", async () => {
    let calls = 0;
    const api = postServer(() => (++calls === 1 ? envelope(500, "internal", "The database is unavailable.") : json(200, listPayload())));
    renderApp({ api, entries: [open()] });

    // What failed, and a sentence of the product's own: the server's message can carry driver detail.
    expect(await screen.findByText("Posts could not be loaded")).toBeInTheDocument();
    expect(screen.getByText("The server returned an error.")).toBeInTheDocument();
    expect(screen.queryByText("The database is unavailable.")).not.toBeInTheDocument();
    expect(screen.getByRole("searchbox", { name: "Search this list" })).toBeInTheDocument();
    await userEvent.click(screen.getByRole("button", { name: /try again/i }));
    expect(await findTable()).toBeInTheDocument();
  });

  it("a failing list says the filters are kept, when there are some", async () => {
    const api = postServer(() => envelope(500, "internal", "The database is unavailable."));
    renderApp({ api, entries: [open("/staff/app/models/post?filter_status[]=draft")] });
    expect(await screen.findByText("The server returned an error. Your filters are kept.")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Remove the Status filter" })).toBeInTheDocument();
  });

  it("a model the user may not view is a 403 screen, not an empty table", async () => {
    const api = postServer();
    api.handlers["GET /staff/api/models/post/schema"] = () => envelope(403, "forbidden", "You may not view posts.");
    renderApp({ api, entries: [open()] });
    expect(await screen.findByText("You don't have access to this")).toBeInTheDocument();
    expect(screen.getByText("You may not view posts.")).toBeInTheDocument();
  });

  it("an unknown model is a not-found screen", async () => {
    const api = postServer();
    api.handlers["GET /staff/api/models/post/schema"] = () => envelope(404, "not_found", "No such model.");
    renderApp({ api, entries: [open()] });
    // The one Not found screen (an h1, and the breadcrumb says so too), in the admin's own words and not the server's.
    expect(await screen.findByRole("heading", { level: 1, name: "Not found" })).toBeInTheDocument();
    expect(screen.getByText("There is nothing at this address.")).toBeInTheDocument();
    expect(screen.queryByText("No such model.")).not.toBeInTheDocument();
  });

  it("the trash tab is only there for a soft-delete model, and asks for the trash", async () => {
    const api = postServer(() => json(200, listPayload({ trash: true })), modelSchema({ soft_delete: true }));
    renderApp({ api, entries: [open()] });
    await findTable();
    await userEvent.click(screen.getByRole("tab", { name: "Trash" }));
    await waitFor(() => expect(listRequests(api).at(-1)!.get("trash")).toBe("1"));
  });

  it("has no trash tab for a model that is deleted for good", async () => {
    renderApp({ api: postServer(), entries: [open()] });
    await findTable();
    expect(screen.queryByRole("tab", { name: "Trash" })).not.toBeInTheDocument();
  });
});

describe("searching, filtering, sorting and paging all go through the URL", () => {
  it("typing searches after a pause, with the page back at 1", async () => {
    const api = postServer();
    const { router } = renderApp({ api, entries: [open("/staff/app/models/post?page=3")] });
    await findTable();

    await userEvent.type(screen.getByRole("searchbox", { name: "Search this list" }), "ada");

    await waitFor(() => expect(listRequests(api).at(-1)!.get("search")).toBe("ada"));
    expect(listRequests(api).at(-1)!.get("page")).toBe("1");
    expect(router.state.location.search).toContain("search=ada");
  });

  it("a filter ticked in the Filter menu becomes a chip, and its × removes it", async () => {
    const api = postServer();
    const { router } = renderApp({ api, entries: [open()] });
    await findTable();

    await userEvent.click(screen.getByRole("button", { name: /^Filter/ }));
    await userEvent.click(await screen.findByRole("checkbox", { name: /Draft/ }));

    await waitFor(() => expect(listRequests(api).at(-1)!.getAll("filter_status[]")).toEqual(["draft"]));
    const chip = screen.getByRole("button", { name: "Remove the Status filter" });
    expect(chip.parentElement).toHaveTextContent("StatusDraft");

    expect(new URLSearchParams(router.state.location.search).getAll("filter_status[]")).toEqual(["draft"]);

    await userEvent.keyboard("{Escape}");
    // One chip: its × is the way to remove it, and there is no "Clear filters" beside a single one.
    expect(screen.queryByRole("button", { name: "Clear filters" })).not.toBeInTheDocument();
    await userEvent.click(chip);
    // The unfiltered list is still cached, so going back to it asks the server nothing: check what the user sees.
    await waitFor(() => expect(router.state.location.search).not.toContain("filter_status"));
    expect(screen.queryByRole("button", { name: "Remove the Status filter" })).not.toBeInTheDocument();
  });

  it("reads a facet's values as the server sends them (the stored text), labelled from the model's own choices", async () => {
    const api = postServer(() => json(200, listPayload({ facets: [{ field: "status", label: "Status", type: "text", values: ["draft", "published", "archived"] }] })));
    renderApp({ api, entries: [open()] });
    await findTable();
    await userEvent.click(screen.getByRole("button", { name: /^Filter/ }));
    // A choice reads as its label; a value the model has no label for reads as it is stored.
    expect(await screen.findByRole("checkbox", { name: "Draft" })).toBeInTheDocument();
    expect(screen.getByRole("checkbox", { name: "Published" })).toBeInTheDocument();
    expect(screen.getByRole("checkbox", { name: "archived" })).toBeInTheDocument();
  });

  it("says when a facet's values could not be read, rather than showing none", async () => {
    const api = postServer(() => json(200, listPayload({ facets: [{ field: "status", label: "Status", type: "text", values: null }] })));
    renderApp({ api, entries: [open()] });
    await findTable();
    await userEvent.click(screen.getByRole("button", { name: /^Filter/ }));
    expect(await screen.findByText("The values could not be loaded.")).toBeInTheDocument();
    // (The table's own row checkboxes are outside the menu.)
    expect(within(screen.getByRole("dialog")).queryByRole("checkbox")).not.toBeInTheDocument();
  });

  it("clicking a column header sorts ascending, then descending, then not at all", async () => {
    const api = postServer();
    const { router } = renderApp({ api, entries: [open()] });
    await findTable();
    const header = () => screen.getByRole("button", { name: "Views" });
    const column = () => screen.getByRole("columnheader", { name: /Views/ });

    await userEvent.click(header());
    await waitFor(() => expect(listRequests(api).at(-1)!.get("sort")).toBe("views"));
    expect(listRequests(api).at(-1)!.get("order")).toBe("asc");
    expect(column()).toHaveAttribute("aria-sort", "ascending");

    await userEvent.click(header());
    await waitFor(() => expect(listRequests(api).at(-1)!.get("order")).toBe("desc"));
    expect(column()).toHaveAttribute("aria-sort", "descending");

    // Back to unsorted is the first view again, still cached: no new request, but the URL and header say so.
    await userEvent.click(header());
    await waitFor(() => expect(router.state.location.search).not.toContain("sort"));
    expect(column()).toHaveAttribute("aria-sort", "none");
  });

  it("pages forward and back, and says which rows are showing", async () => {
    const api = postServer((query) =>
      json(
        200,
        listPayload({ page: { page: Number(query.get("page")), page_size: 25, total: 60, total_pages: 3 } }),
      ),
    );
    renderApp({ api, entries: [open()] });
    expect(await screen.findByText("Showing 1–25 of 60")).toBeInTheDocument();

    await userEvent.click(screen.getByRole("button", { name: "Next page" }));
    expect(await screen.findByText("Showing 26–50 of 60")).toBeInTheDocument();
    expect(listRequests(api).at(-1)!.get("page")).toBe("2");

    await userEvent.click(screen.getByRole("button", { name: "Previous page" }));
    expect(await screen.findByText("Showing 1–25 of 60")).toBeInTheDocument();
  });

  it("a page beyond the last one offers a way back instead of an empty table", async () => {
    const api = postServer(() => json(200, listPayload({ rows: [], page: { page: 9, page_size: 25, total: 60, total_pages: 3 } })));
    renderApp({ api, entries: [open("/staff/app/models/post?page=9")] });
    await userEvent.click(await screen.findByRole("button", { name: "Back to the first page" }));
    await waitFor(() => expect(listRequests(api).at(-1)!.get("page")).toBe("1"));
  });
});

describe("selecting", () => {
  const manyRows = () =>
    json(200, listPayload({ page: { page: 1, page_size: 25, total: 2814, total_pages: 113 } }));
  // Tick boxes are drawn only when some action applies to several rows (MF4): the server always sends the built-in Delete for a model that can be edited.
  const bulkDelete: ModelAction = { key: "delete", label: "Delete", icon: null, variant: "danger", scope: "both", confirm: null, requires_confirm: false, permission: null, builtin: true };
  const deletable = () => modelSchema({ actions: [bulkDelete] });

  it("ticking the page offers to select every match, and clearing it goes back to the page", async () => {
    renderApp({ api: postServer(manyRows, deletable()), entries: [open()] });
    await findTable();

    await userEvent.click(screen.getByRole("checkbox", { name: "Select all rows on this page" }));
    expect(await screen.findByRole("status")).toHaveTextContent("All 2 posts on this page are selected.");

    await userEvent.click(screen.getByRole("button", { name: "Select all 2,814 that match" }));
    expect(screen.getByRole("status")).toHaveTextContent("All 2,814 posts that match are selected.");

    await userEvent.click(screen.getByRole("button", { name: "Clear selection" }));
    expect(screen.queryByRole("status")).not.toBeInTheDocument();
    expect(screen.getByRole("checkbox", { name: "Select Hello world" })).not.toBeChecked();
  });

  it("a new search starts a new selection", async () => {
    renderApp({ api: postServer(undefined, deletable()), entries: [open()] });
    await findTable();
    await userEvent.click(screen.getByRole("checkbox", { name: "Select Hello world" }));
    expect(screen.getByRole("checkbox", { name: "Select Hello world" })).toBeChecked();

    await userEvent.type(screen.getByRole("searchbox", { name: "Search this list" }), "x{Enter}");
    await waitFor(() => expect(screen.getByRole("checkbox", { name: "Select Hello world" })).not.toBeChecked());
  });

  it("no banner when the whole result already fits on the page", async () => {
    renderApp({ api: postServer(undefined, deletable()), entries: [open()] });
    await findTable();
    await userEvent.click(screen.getByRole("checkbox", { name: "Select all rows on this page" }));
    expect(screen.queryByRole("status")).not.toBeInTheDocument();
  });
});

describe("display preferences", () => {
  /** Row density and the columns shown live in one View menu; this opens it. */
  const openView = async () => {
    await userEvent.click(screen.getByRole("button", { name: "View options" }));
    return screen.findByRole("menu");
  };

  it("hiding a column removes it and saves it to the account: a fresh load, from anywhere, starts with it hidden", async () => {
    const api = postServer();
    const first = renderApp({ api, entries: [open()] });
    const table = await findTable();
    expect(within(table).getByRole("columnheader", { name: /Views/ })).toBeInTheDocument();

    await openView();
    await userEvent.click(await screen.findByRole("menuitemcheckbox", { name: "Views" }));

    expect(within(table).queryByRole("columnheader", { name: /Views/ })).not.toBeInTheDocument();
    await waitFor(() => expect(api.account.patches).toEqual([{ hidden_columns: { post: ["views"] } }]));
    expect(window.localStorage.getItem("umbral-admin:table:post")).toBeNull();
    first.unmount();

    // Another browser, no memory of this one: the account is what remembers.
    window.localStorage.clear();
    renderApp({ api, entries: [open()] });
    expect(within(await findTable()).queryByRole("columnheader", { name: /Views/ })).not.toBeInTheDocument();
  });

  it("each list has its own hidden columns", async () => {
    const api = postServer();
    api.account.prefs = { ...api.account.prefs, hidden_columns: { comment: ["views"] } };
    renderApp({ api, entries: [open()] });
    expect(within(await findTable()).getByRole("columnheader", { name: /Views/ })).toBeInTheDocument();
  });

  it("starts with the columns and the density the account holds", async () => {
    const api = postServer();
    api.account.prefs = { ...api.account.prefs, hidden_columns: { post: ["views"] }, density: "comfortable" };
    renderApp({ api, entries: [open()] });
    const table = await findTable();
    expect(within(table).queryByRole("columnheader", { name: /Views/ })).not.toBeInTheDocument();
    await openView();
    expect(screen.getByRole("menuitemradio", { name: "Comfortable" })).toBeChecked();
  });

  it("opens compact until someone picks otherwise, and then the account keeps their choice", async () => {
    const api = postServer();
    const first = renderApp({ api, entries: [open()] });
    const table = await findTable();
    await openView();
    expect(screen.getByRole("menuitemradio", { name: "Compact" })).toBeChecked();
    // Compact rows are the tighter padding on the cells themselves. (An open menu hides the page behind it from the tree.)
    const cell = () => within(within(table).getByRole("row", { name: "Hello world", hidden: true })).getAllByRole("cell", { hidden: true })[1]!;
    expect(cell()).toHaveClass("py-1.5");

    await userEvent.click(screen.getByRole("menuitemradio", { name: "Comfortable" }));
    expect(cell()).toHaveClass("py-3");
    // Choosing keeps the menu open, so a column can be ticked in the same visit.
    expect(screen.getByRole("menu")).toBeInTheDocument();
    await waitFor(() => expect(api.account.patches).toEqual([{ density: "comfortable" }]));
    first.unmount();

    renderApp({ api, entries: [open()] });
    await findTable();
    await openView();
    expect(screen.getByRole("menuitemradio", { name: "Comfortable" })).toBeChecked();
  });

  it("a column the list no longer has is not sent back: the server would refuse it, and the whole change with it", async () => {
    const api = postServer();
    api.account.prefs = { ...api.account.prefs, hidden_columns: { post: ["views", "renamed_long_ago"] } };
    renderApp({ api, entries: [open()] });
    await findTable();
    await openView();
    await userEvent.click(await screen.findByRole("menuitemcheckbox", { name: "Status" }));
    await waitFor(() => expect(api.account.patches).toEqual([{ hidden_columns: { post: ["views", "status"] } }]));
  });

  it("never lets the last column be hidden", async () => {
    const api = postServer();
    api.account.prefs = { ...api.account.prefs, hidden_columns: { post: ["status", "views", "author", "published_at"] } };
    renderApp({ api, entries: [open()] });
    await findTable();
    await openView();
    expect(await screen.findByRole("menuitemcheckbox", { name: "Title" })).toHaveAttribute("aria-disabled", "true");
  });

  it("a refused save puts the list back as it was, and says why", async () => {
    const api = postServer();
    api.account.refuseWith(() => envelope(422, "validation_failed", "Some fields need attention.", { fields: { "hidden_columns.post": ["Unknown column `views`."] } }));
    renderApp({ api, entries: [open()] });
    const table = await findTable();
    await openView();
    await userEvent.click(await screen.findByRole("menuitemcheckbox", { name: "Views" }));
    expect(await screen.findByText("Could not save that setting: Unknown column `views`.")).toBeInTheDocument();
    await waitFor(() => expect(within(table).getByRole("columnheader", { name: /Views/, hidden: true })).toBeInTheDocument());
  });
});

describe("opening a record", () => {
  it("a click on a row puts the record in the URL, keeping the list's own state", async () => {
    const api = postServer();
    const { router } = renderApp({ api, entries: [open("/staff/app/models/post?search=hello&page=1")] });
    const table = await findTable();

    await userEvent.click(within(within(table).getByRole("row", { name: "Second post" })).getByText("0"));

    await waitFor(() => expect(router.state.location.search).toContain("record=2"));
    expect(router.state.location.search).toContain("search=hello");
    // The Sheet is modal, so the list behind it is hidden from assistive tech while it is open: query it as hidden.
    expect(within(table).getByRole("row", { name: "Second post", hidden: true })).toHaveAttribute("aria-current", "true");
  });
});

describe("the toolbar's two lines", () => {
  const FILTERED = "/staff/app/models/post?filter_status%5B%5D=draft&filter_author%5B%5D=7&search=hello";
  const chipsLine = () => screen.getByRole("button", { name: "Remove the Status filter" }).closest("div")!;

  it("with nothing applied it is one line: search, Filter and View, and no second line", async () => {
    renderApp({ api: postServer(), entries: [open()] });
    await findTable();
    expect(screen.getByRole("button", { name: "View options" })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Clear filters" })).not.toBeInTheDocument();
    expect(document.querySelector('[class*="px-3"][class*="pb-3"][class*="flex-wrap"]')).toBeNull();
  });

  it("puts the applied filters on a line of their own, so the controls never wrap and the chips wrap from the left", async () => {
    renderApp({ api: postServer(), entries: [open(FILTERED)] });
    await findTable();
    const line = chipsLine();
    expect(line).toHaveClass("flex-wrap");
    expect(line.className).not.toMatch(/ml-auto|justify-between/);
    // The controls line holds search, Filter and View and does not wrap.
    const first = screen.getByRole("searchbox", { name: "Search this list" }).closest("div[class*='gap-2']")!;
    expect(first.className).not.toContain("flex-wrap");
    expect(first).toContainElement(screen.getByRole("button", { name: "View options" }));
    expect(first).not.toContainElement(screen.getByRole("button", { name: "Remove the Status filter" }));
  });

  it("counts filtered fields on the Filter button, which is how many chips there are", async () => {
    renderApp({ api: postServer(), entries: [open("/staff/app/models/post?filter_status%5B%5D=draft&filter_status%5B%5D=published&filter_author%5B%5D=7")] });
    await findTable();
    // Two values in one field are one filter; with the author that is two chips.
    expect(screen.getByRole("button", { name: /^Filter/ })).toHaveTextContent("2");
    expect(screen.getAllByRole("button", { name: /^Remove the .* filter$/ })).toHaveLength(2);
  });

  it("offers 'Clear filters' from two chips, which clears the filters and leaves the search alone", async () => {
    const { router } = renderApp({ api: postServer(), entries: [open(FILTERED)] });
    await findTable();
    await userEvent.click(screen.getByRole("button", { name: "Clear filters" }));
    await waitFor(() => expect(router.state.location.search).not.toContain("filter_"));
    expect(new URLSearchParams(router.state.location.search).get("search")).toBe("hello");
    expect(screen.queryByRole("button", { name: "Clear filters" })).not.toBeInTheDocument();
  });

  it("the search box clears itself with its own ×, now, and keeps focus", async () => {
    const api = postServer();
    const { router } = renderApp({ api, entries: [open("/staff/app/models/post?search=hello")] });
    await findTable();
    const box = screen.getByRole("searchbox", { name: "Search this list" });
    expect(box).toHaveValue("hello");
    await userEvent.click(screen.getByRole("button", { name: "Clear search" }));
    expect(box).toHaveValue("");
    expect(box).toHaveFocus();
    await waitFor(() => expect(new URLSearchParams(router.state.location.search).has("search")).toBe(false));
    // With nothing typed there is nothing to clear.
    expect(screen.queryByRole("button", { name: "Clear search" })).not.toBeInTheDocument();
  });
});

describe("a filter chip", () => {
  const DRAFT = "/staff/app/models/post?filter_status%5B%5D=draft";

  it("opens its field's choices where it sits, the same ones Filter shows, and a change reaches the list", async () => {
    const api = postServer();
    const { router } = renderApp({ api, entries: [open(DRAFT)] });
    await findTable();

    // The name is the button; the × beside it is the other.
    const name = screen.getAllByRole("button").find((button) => button.textContent === "StatusDraft")!;
    expect(name).toHaveAttribute("aria-haspopup", "dialog");
    await userEvent.click(name);
    const published = await screen.findByRole("checkbox", { name: /Published/ });
    expect(screen.getByRole("checkbox", { name: /Draft/ })).toBeChecked();
    expect(published).not.toBeChecked();

    await userEvent.click(published);
    await waitFor(() => expect(listRequests(api).at(-1)!.getAll("filter_status[]").sort()).toEqual(["draft", "published"]));
    expect(new URLSearchParams(router.state.location.search).getAll("filter_status[]").sort()).toEqual(["draft", "published"]);
    // Two values in one field are still one chip, and the Filter badge still says one.
    expect(screen.getAllByRole("button", { name: /^Remove the .* filter$/ })).toHaveLength(1);
    expect(screen.getByRole("button", { name: /^Filter/ })).toHaveTextContent("1");
  });

  it("is only a button once there are choices to open: before the list answers its name is plain text, never a button that does nothing", async () => {
    let answer!: (response: Response) => void;
    const pending = new Promise<Response>((resolve) => (answer = resolve));
    const api = postServer(() => pending as unknown as Response);
    renderApp({ api, entries: [open(DRAFT)] });

    // The chip is drawn from the address, so it is there at once, with the schema's name for the field.
    const remove = await screen.findByRole("button", { name: "Remove the Status filter" });
    expect(remove.parentElement).toHaveTextContent("Status");
    expect(screen.queryByRole("button", { name: /^StatusDraft/ })).not.toBeInTheDocument();
    answer(json(200, listPayload()));
    await findTable();
    expect(screen.getAllByRole("button").some((button) => button.textContent === "StatusDraft")).toBe(true);
  });

  it("keeps a long list of values to one line, with every value in its tooltip", async () => {
    renderApp({ api: postServer(), entries: [open("/staff/app/models/post?filter_status%5B%5D=draft&filter_status%5B%5D=published&filter_status%5B%5D=archived")] });
    await findTable();
    const name = screen.getAllByRole("button").find((button) => button.textContent?.startsWith("Status"))!;
    expect(name.querySelector(".truncate")).toHaveClass("max-w-56", "font-medium");
    // As the chip reads each value: the model's own label where it has one ("archived" has none in this schema).
    expect(name).toHaveAttribute("title", "Draft, Published, archived");
  });
});
