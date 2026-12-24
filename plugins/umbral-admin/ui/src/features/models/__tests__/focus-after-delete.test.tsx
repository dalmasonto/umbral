/**
 * W2: after a delete focus lands on the list, not on the page. A keyboard user who deletes a row (from its menu, from the bulk bar, from the
 * record's sheet) had focus on a control that leaves with the row; it used to fall to `<body>` and they started again from the top of the page.
 * Every test here deletes rows on a server that really forgets them, lets the list redraw, and reads `document.activeElement`.
 */
import { act, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { modelKeys } from "@/features/models/api";
import type { ModelAction } from "@/lib/api-types";
import { json, listPayload, modelSchema, postServer, recordDoc, renderApp, setNarrowViewport } from "@/__tests__/harness";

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
];

const rowOf = (id: number, title: string) => ({ id, title, status: "draft", views: 0, author: null, published_at: null });
const NAMES: Record<number, string> = { 1: "Alpha", 2: "Bravo", 3: "Charlie", 4: "Delta" };

/** A server that forgets what is deleted, and whose list answer can be held back to show what happens while the list is out of date. */
function server({ ids = [1, 2, 3], perms }: { ids?: number[]; perms?: { add: boolean } } = {}) {
  let live = [...ids];
  let gate: Promise<void> | null = null;
  /** Answers still to give with the rows as they were before the delete (a slow replica), though with other data in them. */
  let stale: number[] | null = null;
  const api = postServer(
    async () => {
      if (gate) await gate;
      const shown = stale ?? live;
      return json(
        200,
        listPayload({
          rows: shown.map((id) => ({ ...rowOf(id, NAMES[id]!), views: stale ? 5 : 0 })),
          page: { page: 1, page_size: 25, total: shown.length, total_pages: 1 },
          row_actions: Object.fromEntries(shown.map((id) => [String(id), ["view", "edit", "delete"]])),
        }),
      );
    },
    modelSchema({ label_singular: "Post", actions: ACTIONS, ...(perms ? { perms: { view: true, add: perms.add, change: true, delete: true } } : {}) }),
  );
  api.handlers["POST /staff/api/models/post/actions/delete"] = async (request) => {
    const target = (await request.json()) as { ids?: string[]; all_matching?: unknown };
    live = target.ids ? live.filter((id) => !target.ids!.includes(String(id))) : [];
    return json(200, { result: { kind: "toast", level: "success", message: "Deleted." }, matched: target.ids?.length ?? 0 });
  };
  for (const id of ids) {
    api.handlers[`GET /staff/api/models/post/${id}`] = () =>
      json(200, recordDoc({ label: NAMES[id]!, record: { id, title: NAMES[id], status: "draft", views: 0, author: null, published_at: null }, row_actions: ["view", "edit", "delete"] }));
    api.handlers[`GET /staff/api/models/post/${id}/history`] = () => json(200, { table: "post", id: String(id), entries: [], page: { page: 1, page_size: 5, total: 0, total_pages: 1 } });
  }
  return {
    ...api,
    /** The next answers still list the rows deleted so far (with other data in them), until `fresh()`. */
    stalely: () => {
      stale = [...live];
    },
    fresh: () => {
      stale = null;
    },
    /** From now on the list does not answer until `release()`. */
    hold: () => {
      let release!: () => void;
      gate = new Promise<void>((resolve) => (release = resolve));
      return () => {
        gate = null;
        release();
      };
    },
  };
}

const list = () => screen.findByRole("table", { name: "Posts" });
const link = (name: string) => screen.findByRole("link", { name });
const rowMenu = async (name: string) => userEvent.click(await screen.findByRole("button", { name: `Actions for ${name}` }));
const confirmDelete = async () => {
  const dialog = await screen.findByRole("alertdialog");
  await userEvent.click(within(dialog).getByRole("button", { name: "Delete" }));
  await waitFor(() => expect(screen.queryByRole("alertdialog")).not.toBeInTheDocument());
};
const deleteFromMenu = async (name: string) => {
  await rowMenu(name);
  await userEvent.click(await screen.findByRole("menuitem", { name: "Delete" }));
  await confirmDelete();
};
const gone = (name: string) => waitFor(() => expect(screen.queryByRole("link", { name })).not.toBeInTheDocument());

beforeEach(() => window.localStorage.clear());
afterEach(() => vi.restoreAllMocks());

describe("after deleting a row from its menu", () => {
  it("focus is on the name link of the row that took its place", async () => {
    renderApp({ api: server(), entries: ["/staff/app/models/post"] });
    await list();
    await deleteFromMenu("Bravo");
    await gone("Bravo");
    await waitFor(() => expect(screen.getByRole("link", { name: "Charlie" })).toHaveFocus());
  });

  it("focus is on the row above when the deleted row was the last one", async () => {
    renderApp({ api: server(), entries: ["/staff/app/models/post"] });
    await list();
    await deleteFromMenu("Charlie");
    await gone("Charlie");
    await waitFor(() => expect(screen.getByRole("link", { name: "Bravo" })).toHaveFocus());
  });

  it("focus is on the first row when the first one was deleted", async () => {
    renderApp({ api: server(), entries: ["/staff/app/models/post"] });
    await list();
    await deleteFromMenu("Alpha");
    await gone("Alpha");
    await waitFor(() => expect(screen.getByRole("link", { name: "Bravo" })).toHaveFocus());
  });

  it("focus is on 'New post' when no row is left (the header's, the first of the two on the page)", async () => {
    renderApp({ api: server({ ids: [1] }), entries: ["/staff/app/models/post"] });
    await list();
    await deleteFromMenu("Alpha");
    await screen.findByText("No posts yet");
    const [header, empty] = screen.getAllByRole("button", { name: /New post/ });
    await waitFor(() => expect(header).toHaveFocus());
    expect(empty).not.toHaveFocus();
  });

  it("focus is on the page heading when no row is left and the viewer may not add one", async () => {
    renderApp({ api: server({ ids: [1], perms: { add: false } }), entries: ["/staff/app/models/post"] });
    await list();
    expect(screen.queryByRole("button", { name: /New post/ })).not.toBeInTheDocument();
    await deleteFromMenu("Alpha");
    await screen.findByText("No posts yet");
    await waitFor(() => expect(screen.getByRole("heading", { level: 1, name: /Posts/ })).toHaveFocus());
  });

  it("focus follows even when the list is slow to redraw: it goes where it belongs once the rows have changed, not before", async () => {
    const api = server();
    renderApp({ api, entries: ["/staff/app/models/post"] });
    await list();
    const release = api.hold();
    await deleteFromMenu("Bravo");
    // The list still shows the old rows, and nothing has been moved yet.
    expect(screen.getByRole("link", { name: "Bravo" })).toBeInTheDocument();
    expect(screen.getByRole("link", { name: "Charlie" })).not.toHaveFocus();
    release();
    await gone("Bravo");
    await waitFor(() => expect(screen.getByRole("link", { name: "Charlie" })).toHaveFocus());
  });

  it("a redraw that still has the deleted row does not use the expectation up", async () => {
    const api = server();
    const { services } = renderApp({ api, entries: ["/staff/app/models/post"] });
    await list();
    // The first answer after the delete still lists Bravo (with other data in it): the rows were redrawn, but not the ones that matter.
    api.stalely();
    await deleteFromMenu("Bravo");
    expect(await screen.findAllByText("5")).toHaveLength(3);
    expect(screen.getByRole("link", { name: "Bravo" })).not.toHaveFocus();
    api.fresh();
    await act(async () => {
      await services.queryClient.invalidateQueries({ queryKey: modelKeys.all("post") });
    });
    await gone("Bravo");
    await waitFor(() => expect(screen.getByRole("link", { name: "Charlie" })).toHaveFocus());
  });

  it("a person who moved focus while the list redrew keeps it where they put it", async () => {
    const api = server();
    renderApp({ api, entries: ["/staff/app/models/post"] });
    await list();
    const release = api.hold();
    await deleteFromMenu("Bravo");
    const search = screen.getByRole("searchbox", { name: "Search this list" });
    await userEvent.click(search);
    release();
    await gone("Bravo");
    expect(search).toHaveFocus();
  });

  it("an expectation is dropped when the person moves to another search before the list answers", async () => {
    const api = server();
    const { router } = renderApp({ api, entries: ["/staff/app/models/post"] });
    await list();
    const release = api.hold();
    await deleteFromMenu("Bravo");
    await act(async () => {
      await router.navigate("/models/post?search=a");
    });
    release();
    await gone("Bravo");
    expect(document.activeElement).toBe(document.body);
  });
});

describe("after deleting from the bulk bar", () => {
  it("focus is on the row that took the place of the first row deleted", async () => {
    renderApp({ api: server({ ids: [1, 2, 3, 4] }), entries: ["/staff/app/models/post"] });
    await list();
    await userEvent.click(screen.getByRole("checkbox", { name: "Select Bravo" }));
    await userEvent.click(screen.getByRole("checkbox", { name: "Select Charlie" }));
    await userEvent.click(within(screen.getByRole("toolbar", { name: "Actions for the selected rows" })).getByRole("button", { name: "Delete" }));
    await confirmDelete();
    await gone("Bravo");
    // Alpha, Delta: Delta took Bravo's place.
    await waitFor(() => expect(screen.getByRole("link", { name: "Delta" })).toHaveFocus());
  });

  it("focus is on the row above the first one deleted when the deleted rows were the last ones", async () => {
    renderApp({ api: server({ ids: [1, 2, 3, 4] }), entries: ["/staff/app/models/post"] });
    await list();
    await userEvent.click(screen.getByRole("checkbox", { name: "Select Charlie" }));
    await userEvent.click(screen.getByRole("checkbox", { name: "Select Delta" }));
    await userEvent.click(within(screen.getByRole("toolbar", { name: "Actions for the selected rows" })).getByRole("button", { name: "Delete" }));
    await confirmDelete();
    await gone("Charlie");
    await waitFor(() => expect(screen.getByRole("link", { name: "Bravo" })).toHaveFocus());
  });

  it("focus is on 'New post' after everything is deleted", async () => {
    renderApp({ api: server(), entries: ["/staff/app/models/post"] });
    await list();
    await userEvent.click(screen.getByRole("checkbox", { name: "Select all rows on this page" }));
    await userEvent.click(within(screen.getByRole("toolbar", { name: "Actions for the selected rows" })).getByRole("button", { name: "Delete" }));
    await confirmDelete();
    await screen.findByText("No posts yet");
    await waitFor(() => expect(screen.getAllByRole("button", { name: /New post/ })[0]).toHaveFocus());
  });
});

describe("after deleting the record shown in the sheet", () => {
  const openBravo = async () => {
    await userEvent.click(await link("Bravo"));
    return screen.findByRole("dialog");
  };

  it("from the preview: the sheet closes and focus is on the row that took its place", async () => {
    renderApp({ api: server(), entries: ["/staff/app/models/post"] });
    const dialog = await openBravo();
    await userEvent.click(await within(dialog).findByRole("button", { name: /Actions/ }));
    await userEvent.click(await screen.findByRole("menuitem", { name: "Delete" }));
    await confirmDelete();
    await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());
    await gone("Bravo");
    await waitFor(() => expect(screen.getByRole("link", { name: "Charlie" })).toHaveFocus());
  });

  it("from the edit form: the same", async () => {
    renderApp({ api: server(), entries: ["/staff/app/models/post?record=2&mode=edit"] });
    const dialog = await screen.findByRole("dialog");
    await userEvent.click(await within(dialog).findByRole("button", { name: "Delete" }));
    await confirmDelete();
    await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());
    await gone("Bravo");
    await waitFor(() => expect(screen.getByRole("link", { name: "Charlie" })).toHaveFocus());
  });
});

describe("on a narrow screen, where rows are cards", () => {
  it("focus is on the card's name link", async () => {
    const restore = setNarrowViewport();
    try {
      renderApp({ api: server(), entries: ["/staff/app/models/post"] });
      await screen.findByRole("list", { name: "Posts" });
      await deleteFromMenu("Bravo");
      await gone("Bravo");
      await waitFor(() => expect(screen.getByRole("link", { name: "Charlie" })).toHaveFocus());
    } finally {
      restore();
    }
  });
});
