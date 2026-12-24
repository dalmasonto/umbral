import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { ModelAction } from "@/lib/api-types";
import { envelope, json, listPayload, listRequests, modelSchema, postServer, renderApp, setNarrowViewport } from "@/__tests__/harness";

const action = (key: string, over: Partial<ModelAction> = {}): ModelAction => ({
  key,
  label: key.charAt(0).toUpperCase() + key.slice(1),
  icon: null,
  variant: "default",
  scope: "both",
  confirm: null,
  requires_confirm: false,
  permission: null,
  builtin: false,
  ...over,
});

const ACTIONS = [
  action("view", { label: "Open", scope: "row", builtin: true }),
  action("edit", { scope: "row", builtin: true }),
  action("delete", { variant: "danger", builtin: true }),
  action("archive", { icon: "archive" }),
  action("export", { scope: "bulk", icon: "download" }),
];

const ARCHIVE = "POST /staff/api/models/post/actions/archive";
const EXPORT = "POST /staff/api/models/post/actions/export";
const DELETE = "POST /staff/api/models/post/actions/delete";
const toastResult = (message: string, matched = 1) => json(200, { result: { kind: "toast", level: "success", message }, matched });

function server(extra: Record<string, (r: Request) => Response> = {}, total = 2) {
  const api = postServer(
    () =>
      json(
        200,
        listPayload({
          page: { page: 1, page_size: 25, total, total_pages: Math.ceil(total / 25) },
          row_actions: { "1": ["view", "edit", "delete", "archive"], "2": ["view", "edit"] },
        }),
      ),
    modelSchema({ actions: ACTIONS }),
  );
  Object.assign(api.handlers, extra);
  return api;
}
const posts = (api: ReturnType<typeof server>, key: string) =>
  api.requests.filter((r) => r.method === "POST" && new URL(r.url).pathname.endsWith(`/actions/${key}`));

const openMenu = async (label: string) => userEvent.click(await screen.findByRole("button", { name: `Actions for ${label}` }));
const table = () => screen.findByRole("table", { name: "Posts" });

beforeEach(() => window.localStorage.clear());
afterEach(() => vi.restoreAllMocks());

describe("the row menu", () => {
  it("offers exactly what the server listed for that row, destructive last", async () => {
    renderApp({ api: server(), entries: ["/staff/app/models/post"] });
    await table();

    await openMenu("Hello world");
    const first = await screen.findAllByRole("menuitem");
    expect(first.map((el) => el.textContent)).toEqual(["Open", "Edit", "Archive", "Delete"]);
    await userEvent.keyboard("{Escape}");

    await openMenu("Second post");
    expect((await screen.findAllByRole("menuitem")).map((el) => el.textContent)).toEqual(["Open", "Edit"]);
  });

  it("Open and Edit put the record in the URL and run nothing on the server", async () => {
    const api = server();
    const { router } = renderApp({ api, entries: ["/staff/app/models/post"] });
    await table();

    await openMenu("Hello world");
    await userEvent.click(await screen.findByRole("menuitem", { name: "Edit" }));
    await waitFor(() => expect(router.state.location.search).toBe("?record=1&mode=edit"));
    expect(api.requests.filter((r) => r.method === "POST")).toHaveLength(0);
  });

  it("runs an action that needs no question straight away, with the CSRF token, then refreshes the list", async () => {
    const api = server({ [ARCHIVE]: () => toastResult("Archived 1 post.") });
    renderApp({ api, entries: ["/staff/app/models/post"] });
    await table();
    const before = listRequests(api).length;

    await openMenu("Hello world");
    await userEvent.click(await screen.findByRole("menuitem", { name: "Archive" }));

    expect(await screen.findByText("Archived 1 post.")).toBeInTheDocument();
    const [request] = posts(api, "archive");
    expect(request!.headers.get("X-CSRF-Token")).toBe("session-token");
    expect(await request!.json()).toEqual({ ids: ["1"] });
    await waitFor(() => expect(listRequests(api).length).toBeGreaterThan(before));
  });
});

describe("asking first", () => {
  it("a destructive action asks, and Cancel runs nothing", async () => {
    const api = server({ [DELETE]: () => toastResult("Deleted.") });
    renderApp({ api, entries: ["/staff/app/models/post"] });
    await table();

    await openMenu("Hello world");
    await userEvent.click(await screen.findByRole("menuitem", { name: "Delete" }));

    const dialog = await screen.findByRole("alertdialog");
    // The built-in Delete names the record and says what Delete does to this model (here: gone for good).
    expect(within(dialog).getByText("Delete Hello world?")).toBeInTheDocument();
    expect(within(dialog).getByText("This can't be undone.")).toBeInTheDocument();
    // The button names the action, in the destructive tone; never "OK" or "Yes".
    expect(within(dialog).getByRole("button", { name: "Delete" })).toHaveClass("bg-destructive");
    await userEvent.click(within(dialog).getByRole("button", { name: "Cancel" }));
    await waitFor(() => expect(screen.queryByRole("alertdialog")).not.toBeInTheDocument());
    expect(posts(api, "delete")).toHaveLength(0);
  });

  it("a custom action the server marks danger asks first even with no confirm text, and with no flag at all", async () => {
    const purge = action("purge", { variant: "danger", confirm: null, requires_confirm: false, icon: "flame" });
    const api = postServer(
      () => json(200, listPayload({ row_actions: { "1": ["view", "edit", "purge"], "2": ["view"] } })),
      modelSchema({ actions: [...ACTIONS, purge] }),
    );
    api.handlers["POST /staff/api/models/post/actions/purge"] = () => toastResult("Purged.");
    renderApp({ api, entries: ["/staff/app/models/post"] });
    await table();

    await openMenu("Hello world");
    await userEvent.click(await screen.findByRole("menuitem", { name: "Purge" }));
    const dialog = await screen.findByRole("alertdialog");
    // The action alone is the question, the scope is the body, and nothing claims it cannot be undone.
    expect(within(dialog).getByText("Purge?")).toBeInTheDocument();
    expect(within(dialog).getByText("This applies to Hello world.")).toBeInTheDocument();
    expect(within(dialog).queryByText(/undone/)).not.toBeInTheDocument();
    expect(posts(api, "purge")).toHaveLength(0);
    await userEvent.click(within(dialog).getByRole("button", { name: "Purge" }));
    expect(await screen.findByText("Purged.")).toBeInTheDocument();
  });

  it("an action that brought its own question keeps it, and still says how many it touches", async () => {
    const api = server({ [ARCHIVE]: () => toastResult("Archived.") });
    api.handlers["GET /staff/api/models/post/schema"] = () => json(200, modelSchema({ actions: [action("archive", { confirm: "Archive this post for everyone?", requires_confirm: true })] }));
    renderApp({ api, entries: ["/staff/app/models/post"] });
    await table();
    await openMenu("Hello world");
    await userEvent.click(await screen.findByRole("menuitem", { name: "Archive" }));
    const dialog = await screen.findByRole("alertdialog");
    expect(within(dialog).getByText("Archive this post for everyone?")).toBeInTheDocument();
    expect(within(dialog).getByText(/This affects 1 record/)).toBeInTheDocument();
  });

  it("on a model whose deletes go to the Trash, the built-in Delete says so instead of 'can't be undone'", async () => {
    const api = postServer(
      () => json(200, listPayload({ row_actions: { "1": ["view", "edit", "delete"], "2": ["view"] }, soft_delete: true })),
      modelSchema({ actions: ACTIONS, soft_delete: true }),
    );
    renderApp({ api, entries: ["/staff/app/models/post"] });
    await screen.findByRole("table", { name: "Posts" });
    await openMenu("Hello world");
    await userEvent.click(await screen.findByRole("menuitem", { name: "Delete" }));
    const dialog = await screen.findByRole("alertdialog");
    expect(within(dialog).getByText("Delete Hello world?")).toBeInTheDocument();
    expect(within(dialog).getByText("It moves to Trash and can be restored.")).toBeInTheDocument();
    expect(within(dialog).queryByText(/undone/)).not.toBeInTheDocument();
  });

  it("confirming runs it", async () => {
    const api = server({ [DELETE]: () => toastResult("Deleted 1 post.") });
    renderApp({ api, entries: ["/staff/app/models/post"] });
    await table();

    await openMenu("Hello world");
    await userEvent.click(await screen.findByRole("menuitem", { name: "Delete" }));
    await userEvent.click(within(await screen.findByRole("alertdialog")).getByRole("button", { name: "Delete" }));

    expect(await screen.findByText("Deleted 1 post.")).toBeInTheDocument();
    expect(await posts(api, "delete")[0]!.json()).toEqual({ ids: ["1"] });
  });

  it("an action's own confirm text is the question", async () => {
    const api = server({ [ARCHIVE]: () => toastResult("Archived.") });
    api.handlers["GET /staff/api/models/post/schema"] = () =>
      json(200, modelSchema({ actions: ACTIONS.map((a) => (a.key === "archive" ? { ...a, confirm: "Archive this post and hide it from readers?" } : a)) }));
    renderApp({ api, entries: ["/staff/app/models/post"] });
    await table();

    await openMenu("Hello world");
    await userEvent.click(await screen.findByRole("menuitem", { name: "Archive" }));
    expect(within(await screen.findByRole("alertdialog")).getByText(/Archive this post and hide it from readers\?/)).toBeInTheDocument();
  });
});

describe("closing a confirmation gives the focus back (FC1)", () => {
  const ask = async (opener: () => Promise<void>) => {
    await opener();
    return within(await screen.findByRole("alertdialog"));
  };

  it("from the bulk bar: Cancel, and Escape, put the focus back on the button that asked", async () => {
    renderApp({ api: server(), entries: ["/staff/app/models/post"] });
    await table();
    await userEvent.click(screen.getByRole("checkbox", { name: "Select Hello world" }));
    const bar = await screen.findByRole("toolbar");
    const delete1 = within(bar).getByRole("button", { name: "Delete" });

    const dialog = await ask(() => userEvent.click(delete1));
    await userEvent.click(dialog.getByRole("button", { name: "Cancel" }));
    await waitFor(() => expect(screen.queryByRole("alertdialog")).not.toBeInTheDocument());
    expect(within(await screen.findByRole("toolbar")).getByRole("button", { name: "Delete" })).toHaveFocus();

    // By keyboard alone: Enter on the button opens it, Escape closes it, and the focus is where it was.
    within(screen.getByRole("toolbar")).getByRole("button", { name: "Delete" }).focus();
    await userEvent.keyboard("{Enter}");
    await screen.findByRole("alertdialog");
    await userEvent.keyboard("{Escape}");
    await waitFor(() => expect(screen.queryByRole("alertdialog")).not.toBeInTheDocument());
    expect(within(screen.getByRole("toolbar")).getByRole("button", { name: "Delete" })).toHaveFocus();
  });

  it("from a row's menu: the focus goes back to that row's \"Actions for\" button, not to the menu item that is gone", async () => {
    renderApp({ api: server(), entries: ["/staff/app/models/post"] });
    await table();
    await openMenu("Hello world");
    await userEvent.click(await screen.findByRole("menuitem", { name: "Delete" }));
    await userEvent.click(within(await screen.findByRole("alertdialog")).getByRole("button", { name: "Cancel" }));
    await waitFor(() => expect(screen.queryByRole("alertdialog")).not.toBeInTheDocument());
    await waitFor(() => expect(screen.getByRole("button", { name: "Actions for Hello world" })).toHaveFocus());
  });
});

describe("tick boxes are drawn only when something can be done to several rows (MF4)", () => {
  // A read-only model (the framework's own media ledger), or a person who may only view: the only action is View, which is for one row.
  const readOnly = () =>
    postServer(
      () => json(200, listPayload({ row_actions: { "1": ["view"], "2": ["view"] } })),
      modelSchema({ perms: { view: true, add: false, change: false, delete: false }, actions: [action("view", { scope: "row", builtin: true })] }),
    );

  it("a list whose only action is for one row has no tick boxes, in the table or in the cards, and its rows still open", async () => {
    renderApp({ api: readOnly(), entries: ["/staff/app/models/post"] });
    const table = await screen.findByRole("table", { name: "Posts" });
    expect(within(table).queryByRole("checkbox")).not.toBeInTheDocument();
    expect(screen.queryByRole("toolbar")).not.toBeInTheDocument();
    await userEvent.click(within(table).getByRole("link", { name: "Hello world" }));
    expect(await screen.findByRole("dialog")).toBeInTheDocument();
  });

  it("the same on a phone, where each row is a card", async () => {
    const restore = setNarrowViewport();
    try {
      renderApp({ api: readOnly(), entries: ["/staff/app/models/post"] });
      const cards = await screen.findByRole("list", { name: "Posts" });
      expect(within(cards).getAllByRole("listitem").length).toBeGreaterThan(0);
      expect(screen.queryByRole("checkbox")).not.toBeInTheDocument();
    } finally {
      restore();
    }
  });

  it("control: one action that applies to several rows brings the tick boxes back, in both layouts", async () => {
    const withExport = () =>
      postServer(() => json(200, listPayload({ row_actions: { "1": ["view"], "2": ["view"] } })), modelSchema({ actions: [action("view", { scope: "row", builtin: true }), action("export", { scope: "bulk" })] }));
    const wide = renderApp({ api: withExport(), entries: ["/staff/app/models/post"] });
    const table = await screen.findByRole("table", { name: "Posts" });
    expect(within(table).getByRole("checkbox", { name: "Select all rows on this page" })).toBeInTheDocument();
    expect(within(table).getByRole("checkbox", { name: "Select Hello world" })).toBeInTheDocument();
    wide.unmount();

    const restore = setNarrowViewport();
    try {
      renderApp({ api: withExport(), entries: ["/staff/app/models/post"] });
      await screen.findByRole("list", { name: "Posts" });
      expect(screen.getByRole("checkbox", { name: "Select Hello world" })).toBeInTheDocument();
    } finally {
      restore();
    }
  });
});

describe("the bulk bar", () => {
  it("appears with the count when rows are ticked, offers the bulk actions, and clears when they are not", async () => {
    renderApp({ api: server(), entries: ["/staff/app/models/post"] });
    await table();
    expect(screen.queryByRole("toolbar")).not.toBeInTheDocument();

    await userEvent.click(screen.getByRole("checkbox", { name: "Select all rows on this page" }));
    const bar = await screen.findByRole("toolbar", { name: "Actions for the selected rows" });
    expect(within(bar).getByText("2 selected")).toBeInTheDocument();
    // Bulk and both-scoped actions; never the single-record Open and Edit.
    expect(within(bar).getAllByRole("button").map((b) => b.textContent)).toEqual(["Clear", "Archive", "Export", "Delete"]);
    // Delete is a danger action: last, apart from the others, in the destructive tone.
    expect(within(bar).getByRole("button", { name: "Delete" })).toHaveClass("bg-destructive");

    await userEvent.click(within(bar).getByRole("button", { name: "Clear" }));
    expect(screen.queryByRole("toolbar")).not.toBeInTheDocument();
  });

  it("runs an action over the ticked rows, then clears the selection", async () => {
    const api = server({ [ARCHIVE]: () => toastResult("Archived 2 posts.", 2) });
    renderApp({ api, entries: ["/staff/app/models/post"] });
    await table();

    await userEvent.click(screen.getByRole("checkbox", { name: "Select Hello world" }));
    await userEvent.click(screen.getByRole("checkbox", { name: "Select Second post" }));
    await userEvent.click(within(await screen.findByRole("toolbar")).getByRole("button", { name: "Archive" }));

    expect(await screen.findByText("Archived 2 posts.")).toBeInTheDocument();
    expect(await posts(api, "archive")[0]!.json()).toEqual({ ids: ["1", "2"] });
    await waitFor(() => expect(screen.queryByRole("toolbar")).not.toBeInTheDocument());
  });

  it("'all that match' is sent as the filters it was made under, not as a list of ids", async () => {
    const api = server({ [ARCHIVE]: () => toastResult("Archived 2,814 posts.", 2814) }, 2814);
    renderApp({ api, entries: ["/staff/app/models/post?search=hello&filter_status=draft"] });
    await table();

    await userEvent.click(screen.getByRole("checkbox", { name: "Select all rows on this page" }));
    await userEvent.click(await screen.findByRole("button", { name: "Select all 2,814 that match" }));
    const bar = await screen.findByRole("toolbar");
    expect(within(bar).getByText("2,814 selected")).toBeInTheDocument();

    await userEvent.click(within(bar).getByRole("button", { name: "Archive" }));
    expect(await screen.findByText("Archived 2,814 posts.")).toBeInTheDocument();
    expect(await posts(api, "archive")[0]!.json()).toEqual({
      all_matching: { search: "hello", filters: { status: ["draft"] }, trash: false },
    });
  });

  it("one ticked row is named in the question about it, as the row's own menu names it; two rows are counted (DL1)", async () => {
    renderApp({ api: server(), entries: ["/staff/app/models/post"] });
    await table();
    await userEvent.click(screen.getByRole("checkbox", { name: "Select Hello world" }));
    await userEvent.click(within(await screen.findByRole("toolbar")).getByRole("button", { name: "Delete" }));
    expect(within(await screen.findByRole("alertdialog")).getByText("Delete Hello world?")).toBeInTheDocument();
    await userEvent.click(within(screen.getByRole("alertdialog")).getByRole("button", { name: "Cancel" }));

    await userEvent.click(screen.getByRole("checkbox", { name: "Select Second post" }));
    await userEvent.click(within(await screen.findByRole("toolbar")).getByRole("button", { name: "Delete" }));
    expect(within(await screen.findByRole("alertdialog")).getByText("Delete 2 posts?")).toBeInTheDocument();
  });

  it("a destructive action over everything that matches says so, with the size of it", async () => {
    renderApp({ api: server({}, 2814), entries: ["/staff/app/models/post"] });
    await table();
    await userEvent.click(screen.getByRole("checkbox", { name: "Select all rows on this page" }));
    await userEvent.click(await screen.findByRole("button", { name: "Select all 2,814 that match" }));
    await userEvent.click(within(await screen.findByRole("toolbar")).getByRole("button", { name: "Delete" }));

    const dialog = await screen.findByRole("alertdialog");
    expect(within(dialog).getByText("Delete all 2,814 posts that match?")).toBeInTheDocument();
    expect(within(dialog).getByText("This can't be undone.")).toBeInTheDocument();
  });
});

describe("what an action answers", () => {
  it("a download is saved under the name the server gave it", async () => {
    const created = vi.fn(() => "blob:export");
    vi.stubGlobal("URL", Object.assign(URL, { createObjectURL: created, revokeObjectURL: vi.fn() }));
    const saved: string[] = [];
    vi.spyOn(HTMLAnchorElement.prototype, "click").mockImplementation(function (this: HTMLAnchorElement) {
      saved.push(this.download);
    });
    const api = server({
      [EXPORT]: () =>
        new Response("id,title\n1,Hello\n", { status: 200, headers: { "Content-Type": "text/csv", "Content-Disposition": 'attachment; filename="posts.csv"' } }),
    });
    renderApp({ api, entries: ["/staff/app/models/post"] });
    await table();

    await userEvent.click(screen.getByRole("checkbox", { name: "Select all rows on this page" }));
    await userEvent.click(within(await screen.findByRole("toolbar")).getByRole("button", { name: "Export" }));

    expect(await screen.findByText("Export: downloaded posts.csv.")).toBeInTheDocument();
    expect(saved).toEqual(["posts.csv"]);
    expect(created).toHaveBeenCalledTimes(1);
  });

  it("open_record opens that record's Sheet, on its own model's list", async () => {
    const api = server({ [ARCHIVE]: () => json(200, { result: { kind: "open_record", table: "invoice", id: "0f8fad5b" }, matched: 1 }) });
    const { router } = renderApp({ api, entries: ["/staff/app/models/post"] });
    await table();

    await openMenu("Hello world");
    await userEvent.click(await screen.findByRole("menuitem", { name: "Archive" }));
    await waitFor(() => expect(router.state.location.pathname).toBe("/staff/app/models/invoice"));
    expect(router.state.location.search).toBe("?record=0f8fad5b");
  });

  it("a failure shows the server's own explanation, including the 10,000-row limit", async () => {
    const api = server({
      [ARCHIVE]: () =>
        envelope(422, "validation_failed", "Please fix the errors below.", { non_field: ["More than 10,000 rows match; narrow the filter."] }),
    }, 20_000);
    renderApp({ api, entries: ["/staff/app/models/post"] });
    await table();

    await userEvent.click(screen.getByRole("checkbox", { name: "Select all rows on this page" }));
    await userEvent.click(await screen.findByRole("button", { name: "Select all 20,000 that match" }));
    await userEvent.click(within(await screen.findByRole("toolbar")).getByRole("button", { name: "Archive" }));

    expect(await screen.findByText("Archive failed: More than 10,000 rows match; narrow the filter.")).toBeInTheDocument();
  });

  it("a refused action says it was refused", async () => {
    const api = server({ [ARCHIVE]: () => envelope(403, "forbidden", "You may not archive posts.") });
    renderApp({ api, entries: ["/staff/app/models/post"] });
    await table();
    await openMenu("Hello world");
    await userEvent.click(await screen.findByRole("menuitem", { name: "Archive" }));
    expect(await screen.findByText("Archive failed: You may not archive posts.")).toBeInTheDocument();
  });
});

describe("the pencil", () => {
  it("is one click to edit a row, and only on rows the server says may be edited", async () => {
    const api = postServer(() => json(200, listPayload({ row_actions: { "1": ["view", "edit"], "2": ["view"] } })), modelSchema({ actions: ACTIONS }));
    const { router } = renderApp({ api, entries: ["/staff/app/models/post"] });
    await table();

    const pencil = screen.getByRole("link", { name: "Edit Hello world" });
    expect(pencil).toHaveAttribute("href", "/staff/app/models/post?record=1&mode=edit");
    expect(screen.queryByRole("link", { name: "Edit Second post" })).not.toBeInTheDocument();
    await userEvent.click(pencil);
    await waitFor(() => expect(router.state.location.search).toBe("?record=1&mode=edit"));
  });
});

describe("a refused confirmation", () => {
  it("keeps the dialog open with the server's reason, and removes nothing; Cancel closes it", async () => {
    const api = server({ [DELETE]: () => envelope(409, "conflict", "This post is referenced by 3 comments.") });
    renderApp({ api, entries: ["/staff/app/models/post"] });
    await table();

    await openMenu("Hello world");
    await userEvent.click(await screen.findByRole("menuitem", { name: "Delete" }));
    const dialog = await screen.findByRole("alertdialog");
    await userEvent.click(within(dialog).getByRole("button", { name: "Delete" }));

    expect(await within(dialog).findByRole("alert")).toHaveTextContent("Delete failed: This post is referenced by 3 comments.");
    expect(screen.getByRole("alertdialog")).toBeInTheDocument();
    // The failure belongs in the dialog the person is looking at, not also in a toast behind it.
    expect(screen.queryByText(/Delete failed/, { selector: "[data-sonner-toast] *" })).not.toBeInTheDocument();
    await userEvent.click(within(dialog).getByRole("button", { name: "Cancel" }));
    await waitFor(() => expect(screen.queryByRole("alertdialog")).not.toBeInTheDocument());
    expect(posts(api, "delete")).toHaveLength(1);
  });

  it("closes by itself when the action succeeds", async () => {
    const api = server({ [DELETE]: () => toastResult("Deleted 1 post.") });
    renderApp({ api, entries: ["/staff/app/models/post"] });
    await table();
    await openMenu("Hello world");
    await userEvent.click(await screen.findByRole("menuitem", { name: "Delete" }));
    await userEvent.click(within(await screen.findByRole("alertdialog")).getByRole("button", { name: "Delete" }));
    expect(await screen.findByText("Deleted 1 post.")).toBeInTheDocument();
    await waitFor(() => expect(screen.queryByRole("alertdialog")).not.toBeInTheDocument());
  });
});
