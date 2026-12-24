import { cleanup, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { ModelAction, ModelSchema, RecordDoc } from "@/lib/api-types";
import { bootstrapPayload, envelope, json, modelSchema, postServer, recordDoc, renderApp, schemaField } from "@/__tests__/harness";

const DOC = "/staff/api/models/post/1";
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
  action("publish", { icon: "send" }),
];

/** A server that keeps the record, the way the real one does: a PATCH changes it and the next GET shows the change. */
function recordServer(options: { doc?: RecordDoc; schema?: ModelSchema; patch?: (body: Record<string, unknown>) => Response | undefined } = {}) {
  let current = options.doc ?? recordDoc();
  const api = postServer(undefined, options.schema ?? modelSchema({ label_singular: "Post", actions: ACTIONS }));
  api.handlers[`GET ${DOC}`] = () => json(200, current);
  api.handlers[`PATCH ${DOC}`] = async (request) => {
    const body = (await request.clone().json()) as Record<string, unknown>;
    const refused = options.patch?.(body);
    if (refused) return refused;
    current = { ...current, record: { ...current.record, ...body } };
    return json(200, current);
  };
  return api;
}
const writes = (api: ReturnType<typeof recordServer>, method: string) => api.requests.filter((r) => r.method === method && new URL(r.url).pathname.startsWith("/staff/api/models/post/"));
const sheet = () => screen.findByRole("dialog");

beforeEach(() => window.localStorage.clear());
afterEach(() => vi.restoreAllMocks());

describe("previewing a record", () => {
  const withPublish = () => recordDoc({ row_actions: ["view", "edit", "delete", "publish"] });

  it("opens from a link, shows every value the way its field draws it, and every relation is a link", async () => {
    renderApp({ api: recordServer(), entries: ["/staff/app/models/post?record=1"] });
    const dialog = await sheet();

    expect(await within(dialog).findByRole("heading", { name: "Hello world" })).toBeInTheDocument();
    expect(within(dialog).getByText("1,200")).toBeInTheDocument();
    expect(within(dialog).getByText("Published")).toBeInTheDocument();
    expect(within(dialog).getByRole("link", { name: "Ada" })).toHaveAttribute("href", "/staff/app/models/authors?record=7");
    // A reverse relation opens that model's list filtered to this record, with how many there are.
    const related = within(dialog).getByRole("link", { name: /Comments/ });
    expect(related).toHaveAttribute("href", "/staff/app/models/comment?filter_post%5B%5D=1");
    expect(related).toHaveTextContent("2");
  });

  it("names each related list by the model's own label in running text, keeping an acronym's capitals", async () => {
    const doc = recordDoc({
      reverse: [
        { table: "coupon_product", field: "post", label: "Coupon products", count: 4 },
        { table: "api_token", field: "post", label: "API tokens", count: 1 },
      ],
    });
    renderApp({ api: recordServer({ doc }), entries: ["/staff/app/models/post?record=1"] });
    const dialog = await sheet();
    // The model's label, read as a sentence: its first letter goes down, an acronym is left alone (toLowerCase() made it "api tokens").
    expect(await within(dialog).findByRole("link", { name: /Coupon products/ })).toHaveTextContent("View coupon products for this post");
    expect(within(dialog).getByRole("link", { name: /API tokens/ })).toHaveTextContent("View API tokens for this post");
  });

  it("opening a row in the list puts the record in the URL, and closing it leaves the list as it was", async () => {
    const { router } = renderApp({ api: recordServer(), entries: ["/staff/app/models/post?search=hello"] });
    await userEvent.click(await screen.findByRole("link", { name: "Hello world" }));
    await sheet();
    const opened = new URLSearchParams(router.state.location.search);
    expect([opened.get("record"), opened.get("search")]).toEqual(["1", "hello"]);

    // The header's X and the footer's Close do the same thing.
    await userEvent.click(within(await sheet()).getAllByRole("button", { name: "Close" })[0]!);
    await waitFor(() => expect(router.state.location.search).toBe("?search=hello"));
  });

  describe("closing the sheet puts focus back on the row that opened it (K1)", () => {
    // While the sheet is open the list behind it is aria-hidden, so it is looked up by its address, not by its accessible name.
    const rowLink = () => document.querySelector<HTMLAnchorElement>('a[href$="?record=1"]')!;
    const open = async () => {
      const view = renderApp({ api: recordServer(), entries: ["/staff/app/models/post"] });
      await userEvent.click(await screen.findByRole("link", { name: "Hello world" }));
      await sheet();
      return view;
    };

    it("after Esc, from the preview", async () => {
      await open();
      await userEvent.keyboard("{Escape}");
      await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());
      await waitFor(() => expect(rowLink()).toHaveFocus());
    });

    it("after Close, from the preview", async () => {
      await open();
      await userEvent.click(within(await sheet()).getAllByRole("button", { name: "Close" })[0]!);
      await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());
      await waitFor(() => expect(rowLink()).toHaveFocus());
    });

    it("after Esc, from the editor the preview was switched into", async () => {
      await open();
      await userEvent.keyboard("e");
      await screen.findByLabelText(/^Title/);
      await userEvent.keyboard("{Escape}");
      await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());
      await waitFor(() => expect(rowLink()).toHaveFocus());
    });

    it("on the row that stands for the same record when the link that had focus was replaced by a new element", async () => {
      // The rows are drawn again while the sheet is open (a refetch after a save elsewhere), so the element that had focus is gone: the
      // focus goes to the link that now stands for the same record, not to the page. The replacement is made by hand, here, because
      // React keeps an unchanged row's element and the test has to be about the case where it does not.
      await open();
      const old = rowLink();
      old.replaceWith(old.cloneNode(true));
      expect(old.isConnected).toBe(false);
      await userEvent.click(within(await sheet()).getAllByRole("button", { name: "Close" })[0]!);
      await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());
      await waitFor(() => expect(rowLink()).toHaveFocus());
      expect(rowLink()).not.toBe(old);
    });

    it("a record opened from a link on another screen has no row that opened it: focus goes to the record's own row on the list behind", async () => {
      // Designer, 2026-12-24: the actor's name in the audit list opens the user's sheet; on close focus fell to <body>. There is no opener to
      // return to (it was on another screen), so the page the sheet was over takes it: the row for the same record.
      renderApp({ api: recordServer(), entries: ["/staff/app/models/post?record=1"] });
      await sheet();
      await userEvent.keyboard("{Escape}");
      await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());
      await waitFor(() => expect(rowLink()).toHaveFocus());
    });

    it("and to the page heading when that record is not on the page behind", async () => {
      const api = recordServer();
      api.handlers["GET /staff/api/models/post/99"] = () => json(200, recordDoc({ label: "Far away", record: { id: 99, title: "Far away", status: "draft", views: 0, author: null, published_at: null } }));
      api.handlers["GET /staff/api/models/post/99/history"] = () => json(200, { table: "post", id: "99", entries: [], page: { page: 1, page_size: 5, total: 0, total_pages: 1 } });
      renderApp({ api, entries: ["/staff/app/models/post?record=99"] });
      await sheet();
      await userEvent.keyboard("{Escape}");
      await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());
      await waitFor(() => expect(screen.getByRole("heading", { level: 1, name: /Posts/ })).toHaveFocus());
    });
  });

  it("'e' switches to editing, and does nothing while you are typing", async () => {
    const { router } = renderApp({ api: recordServer(), entries: ["/staff/app/models/post?record=1"] });
    await within(await sheet()).findByRole("heading", { name: "Hello world" });
    await userEvent.keyboard("e");
    await waitFor(() => expect(router.state.location.search).toBe("?record=1&mode=edit"));
    const title = await screen.findByLabelText(/^Title/);
    await userEvent.type(title, "e");
    expect(router.state.location.search).toBe("?record=1&mode=edit");
  });

  it("a viewer who cannot change the record is offered no Edit", async () => {
    const doc = recordDoc({ perms: { view: true, add: false, change: false, delete: false }, row_actions: ["view"] });
    const { router } = renderApp({ api: recordServer({ doc }), entries: ["/staff/app/models/post?record=1"] });
    const dialog = await sheet();
    await within(dialog).findByRole("heading", { name: "Hello world" });
    expect(within(dialog).queryByRole("button", { name: "Edit" })).not.toBeInTheDocument();
    await userEvent.keyboard("e");
    expect(router.state.location.search).toBe("?record=1");
  });

  it("says so when the record does not exist, and when you may not see it", async () => {
    const missing = recordServer();
    missing.handlers[`GET ${DOC}`] = () => envelope(404, "not_found", "No such post.");
    const first = renderApp({ api: missing, entries: ["/staff/app/models/post?record=1"] });
    const gone = within(await sheet());
    expect(await gone.findByText("This post doesn't exist")).toBeInTheDocument();
    expect(gone.getByText("It may have been deleted, or the link is wrong.")).toBeInTheDocument();
    expect(gone.getByRole("link", { name: "Back to posts" })).toHaveAttribute("href", "/staff/app/models/post");
    // The audit log is offered only to someone who may read it, and it opens on this record.
    expect(gone.queryByRole("link", { name: "Search the audit log" })).not.toBeInTheDocument();
    first.unmount();

    const audited = recordServer({ schema: modelSchema({ label_singular: "Post", audited: true }) });
    audited.handlers[`GET ${DOC}`] = () => envelope(404, "not_found", "No such post.");
    audited.handlers["GET /staff/api/bootstrap"] = () => json(200, bootstrapPayload({ capabilities: { audit_log: true, system: false } }));
    renderApp({ api: audited, entries: ["/staff/app/models/post?record=1"] });
    expect(await within(await sheet()).findByRole("link", { name: "Search the audit log" })).toHaveAttribute("href", "/staff/app/system/audit?model=post&row=1");
    cleanup();

    // A model that is not audited has nothing in the audit store to search: no link, even for someone who may read it.
    const unaudited = recordServer();
    unaudited.handlers[`GET ${DOC}`] = () => envelope(404, "not_found", "No such post.");
    unaudited.handlers["GET /staff/api/bootstrap"] = () => json(200, bootstrapPayload({ capabilities: { audit_log: true, system: false } }));
    renderApp({ api: unaudited, entries: ["/staff/app/models/post?record=1"] });
    expect(await within(await sheet()).findByText("This post doesn't exist")).toBeInTheDocument();
    expect(within(await sheet()).queryByRole("link", { name: "Search the audit log" })).not.toBeInTheDocument();
    cleanup();

    const hidden = recordServer();
    hidden.handlers[`GET ${DOC}`] = () => envelope(403, "forbidden", "You may not view posts.");
    renderApp({ api: hidden, entries: ["/staff/app/models/post?record=1"] });
    expect(await within(await sheet()).findByText("You don't have access to this")).toBeInTheDocument();
  });

  it("runs a custom action on the record from the Actions menu", async () => {
    const api = recordServer({ doc: withPublish() });
    api.handlers["POST /staff/api/models/post/actions/publish"] = () => json(200, { result: { kind: "toast", level: "success", message: "Published." }, matched: 1 });
    renderApp({ api, entries: ["/staff/app/models/post?record=1"] });
    const dialog = await sheet();
    await userEvent.click(await within(dialog).findByRole("button", { name: /Actions/ }));
    await userEvent.click(await screen.findByRole("menuitem", { name: "Publish" }));

    expect(await screen.findByText("Published.")).toBeInTheDocument();
    const [request] = api.requests.filter((r) => r.method === "POST" && r.url.endsWith("/actions/publish"));
    expect(await request!.json()).toEqual({ ids: ["1"] });
  });
});

describe("editing a record", () => {
  const edit = ["/staff/app/models/post?record=1&mode=edit"];

  it("sends only the field that changed, then shows the saved record", async () => {
    const api = recordServer();
    const { router } = renderApp({ api, entries: edit });
    const title = await screen.findByLabelText(/^Title/);
    expect(title).toHaveValue("Hello world");
    expect(screen.queryByText("Unsaved changes")).not.toBeInTheDocument();

    await userEvent.clear(title);
    await userEvent.type(title, "Hello again");
    expect(await screen.findByText("Unsaved changes")).toBeInTheDocument();
    await userEvent.click(screen.getByRole("button", { name: "Save" }));

    expect(await screen.findByText("Saved.")).toBeInTheDocument();
    const [patch] = writes(api, "PATCH");
    expect(patch!.headers.get("X-CSRF-Token")).toBe("session-token");
    expect(await patch!.json()).toEqual({ title: "Hello again" });
    await waitFor(() => expect(router.state.location.search).toBe("?record=1"));
    expect(await within(await sheet()).findByText("Hello again")).toBeInTheDocument();
  });

  it("puts the server's validation message under the field it is about, and leaves the form as typed", async () => {
    const api = recordServer({ patch: () => envelope(422, "validation_failed", "Please fix the errors below.", { fields: { title: ["A post with this title already exists."] } }) });
    renderApp({ api, entries: edit });
    const title = await screen.findByLabelText(/^Title/);
    await userEvent.clear(title);
    await userEvent.type(title, "Taken");
    await userEvent.click(screen.getByRole("button", { name: "Save" }));

    const message = await screen.findByText("A post with this title already exists.");
    expect(message).toHaveAttribute("role", "alert");
    expect(title).toHaveAttribute("aria-invalid", "true");
    expect(title).toHaveAccessibleDescription(/already exists/);
    expect(title).toHaveValue("Taken");
    // Fixing the value takes the stale message away.
    await userEvent.type(title, "!");
    expect(screen.queryByText("A post with this title already exists.")).not.toBeInTheDocument();
  });

  it("summarises a refused save at the top: how many fields need attention, and what is wrong with the record as a whole", async () => {
    const api = recordServer({
      patch: () =>
        envelope(422, "validation_failed", "Fix it.", {
          fields: { title: ["A post with this title already exists."], views: ["Enter a number between 1 and 500."] },
          non_field: ["A post can have only one draft per author."],
        }),
    });
    renderApp({ api, entries: edit });
    await userEvent.type(await screen.findByLabelText(/^Title/), "x");
    await userEvent.click(screen.getByRole("button", { name: "Save" }));

    const summary = (await screen.findByText("2 fields need attention")).closest("[role=alert]")!;
    expect(summary).toHaveTextContent("A post can have only one draft per author.");
    // Each message is also under its own control.
    expect(screen.getByLabelText(/^Title/)).toHaveAccessibleDescription(/already exists/);
    expect(screen.getByLabelText(/^Views/)).toHaveAccessibleDescription(/between 1 and 500/);
    // Fixing a field takes it out of the count.
    await userEvent.type(screen.getByLabelText(/^Title/), "!");
    expect(await screen.findByText("1 field needs attention")).toBeInTheDocument();
  });

  it("shows what the server said about a field this form does not have, instead of dropping it", async () => {
    const api = recordServer({ patch: () => envelope(422, "validation_failed", "Fix it.", { fields: { slug: ["Slug is reserved."] }, non_field: ["Dates overlap."] }) });
    renderApp({ api, entries: edit });
    await userEvent.type(await screen.findByLabelText(/^Title/), "x");
    await userEvent.click(screen.getByRole("button", { name: "Save" }));
    const alert = await screen.findByText("Dates overlap.");
    expect(alert.closest("[role=alert]")).toHaveTextContent("slug: Slug is reserved.");
  });

  it("asks before throwing away edits, and Keep editing keeps them", async () => {
    const { router } = renderApp({ api: recordServer(), entries: edit });
    const title = await screen.findByLabelText(/^Title/);
    await userEvent.type(title, " more");

    await userEvent.click(within(await sheet()).getByRole("button", { name: "Close" }));
    const ask = await screen.findByRole("alertdialog");
    expect(within(ask).getByText("Discard your changes?")).toBeInTheDocument();
    // It says what would be lost: how many fields, on which record.
    expect(within(ask).getByText("You changed 1 field on Hello world. They are not saved.")).toBeInTheDocument();
    await userEvent.click(within(ask).getByRole("button", { name: "Keep editing" }));
    await waitFor(() => expect(screen.queryByRole("alertdialog")).not.toBeInTheDocument());
    expect(router.state.location.search).toBe("?record=1&mode=edit");
    expect(screen.getByLabelText(/^Title/)).toHaveValue("Hello world more");
  });

  it("Discard closes the Sheet; Esc asks too", async () => {
    const { router } = renderApp({ api: recordServer(), entries: edit });
    await userEvent.type(await screen.findByLabelText(/^Title/), " more");

    await userEvent.keyboard("{Escape}");
    const ask = await screen.findByRole("alertdialog");
    await userEvent.click(within(ask).getByRole("button", { name: "Discard" }));
    await waitFor(() => expect(router.state.location.search).toBe(""));
    await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());
  });

  it("closes without asking when nothing was changed", async () => {
    const { router } = renderApp({ api: recordServer(), entries: edit });
    await screen.findByLabelText(/^Title/);
    await userEvent.click(within(await sheet()).getByRole("button", { name: "Close" }));
    await waitFor(() => expect(router.state.location.search).toBe(""));
    expect(screen.queryByRole("alertdialog")).not.toBeInTheDocument();
  });

  it("JSON that does not parse is flagged on the field as you type, and Save waits until it does", async () => {
    const schema = modelSchema({
      label_singular: "Post",
      fields: [
        schemaField("id", "integer", "number", { primary_key: true, readonly: true }),
        schemaField("title", "text", "text", { required: true }),
        schemaField("meta", "json", "json", { nullable: true }),
      ],
    });
    const doc = recordDoc({ record: { id: 1, title: "Hello world", meta: { a: 1 } } });
    const api = recordServer({ doc, schema });
    renderApp({ api, entries: edit });

    const editor = await screen.findByRole("textbox", { name: "Meta, JSON" });
    expect(editor).toHaveValue('{\n  "a": 1\n}');
    await userEvent.clear(editor);
    await userEvent.type(editor, "{{oops");
    expect(await screen.findByText(/Valid JSON|Not valid|Expected|Unexpected|Line/i, { selector: "[role=status]" })).toBeInTheDocument();
    // The field says where it stops; Save, its menu and Ctrl+S all wait, so nothing unparsed is ever sent.
    expect(screen.getByRole("button", { name: "Save" })).toBeDisabled();
    expect(screen.getByRole("button", { name: "More save options" })).toBeDisabled();
    await userEvent.keyboard("{Control>}s{/Control}");
    expect(writes(api, "PATCH")).toHaveLength(0);

    // Fixing it re-arms Save.
    await userEvent.clear(editor);
    await userEvent.type(editor, "{{\"a\": 2}");
    await waitFor(() => expect(screen.getByRole("button", { name: "Save" })).toBeEnabled());
  });
});

describe("creating a record", () => {
  it("the list offers New, which opens a blank form; Create sends the filled fields and shows the new record", async () => {
    const api = recordServer();
    api.handlers["POST /staff/api/models/post"] = () => json(201, recordDoc({ label: "Brand new", link: { id: 9, table: "post", label: "Brand new" }, record: { id: 9, title: "Brand new", status: "draft", views: 0, author: null, published_at: null } }));
    api.handlers["GET /staff/api/models/post/9"] = () => json(200, recordDoc({ label: "Brand new", record: { id: 9, title: "Brand new", status: "draft", views: 0, author: null, published_at: null } }));
    const { router } = renderApp({ api, entries: ["/staff/app/models/post"] });

    await userEvent.click(await screen.findByRole("button", { name: "New post" }));
    const dialog = await sheet();
    expect(within(dialog).getByRole("heading", { name: "New post" })).toBeInTheDocument();
    expect(router.state.location.search).toBe("?mode=create");
    expect(await screen.findByLabelText(/^Title/)).toHaveValue("");

    await userEvent.type(screen.getByLabelText(/^Title/), "Brand new");
    await userEvent.click(screen.getByRole("button", { name: "Create" }));

    expect(await screen.findByText("Created the post.")).toBeInTheDocument();
    const [post] = api.requests.filter((r) => r.method === "POST" && new URL(r.url).pathname === "/staff/api/models/post");
    expect(await post!.json()).toEqual({ title: "Brand new", published_at: null });
    await waitFor(() => expect(router.state.location.search).toBe("?record=9"));
    expect(await within(await sheet()).findByRole("heading", { name: "Brand new" })).toBeInTheDocument();
  });

  it("a user who may not add sees no New button, and a pasted create link says why", async () => {
    const schema = modelSchema({ label_singular: "Post", perms: { view: true, add: false, change: true, delete: true } });
    const first = renderApp({ api: recordServer({ schema }), entries: ["/staff/app/models/post"] });
    await screen.findByRole("table", { name: "Posts" });
    expect(screen.queryByRole("button", { name: "New post" })).not.toBeInTheDocument();
    first.unmount();

    renderApp({ api: recordServer({ schema }), entries: ["/staff/app/models/post?mode=create"] });
    expect(await within(await sheet()).findByText("You don't have access to this")).toBeInTheDocument();
  });
});

describe("deleting from the form", () => {
  it("asks first, then removes the record and closes without a 'discard changes' question", async () => {
    const api = recordServer();
    api.handlers["POST /staff/api/models/post/actions/delete"] = () => json(200, { result: { kind: "toast", level: "success", message: "Deleted 1 post." }, matched: 1 });
    const { router } = renderApp({ api, entries: ["/staff/app/models/post?record=1&mode=edit"] });
    await userEvent.type(await screen.findByLabelText(/^Title/), " (edited)");

    await userEvent.click(screen.getByRole("button", { name: "Delete" }));
    const ask = await screen.findByRole("alertdialog");
    expect(within(ask).getByText("Delete Hello world?")).toBeInTheDocument();
    expect(within(ask).getByText("This can't be undone.")).toBeInTheDocument();
    await userEvent.click(within(ask).getByRole("button", { name: "Delete" }));

    expect(await screen.findByText("Deleted 1 post.")).toBeInTheDocument();
    await waitFor(() => expect(router.state.location.search).toBe(""));
    expect(screen.queryByText("Discard your changes?")).not.toBeInTheDocument();
  });
});
