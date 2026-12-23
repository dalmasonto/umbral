import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it } from "vitest";
import type { ModelSchema, RecordDoc } from "@/lib/api-types";
import { envelope, json, modelSchema, postServer, recordDoc, renderApp, schemaField } from "@/__tests__/harness";

const DOC = "/staff/api/models/post/1";

function serverWith(schema: ModelSchema, doc: RecordDoc) {
  let current = doc;
  const api = postServer(undefined, schema);
  api.handlers[`GET ${DOC}`] = () => json(200, current);
  api.handlers[`PATCH ${DOC}`] = async (request) => {
    const body = (await request.clone().json()) as Record<string, unknown>;
    current = { ...current, record: { ...current.record, ...body } };
    return json(200, current);
  };
  return api;
}
const patches = (api: ReturnType<typeof serverWith>) => api.requests.filter((r) => r.method === "PATCH");
const edit = ["/staff/app/models/post?record=1&mode=edit"];
const preview = ["/staff/app/models/post?record=1"];
const base = [
  schemaField("id", "integer", "number", { primary_key: true, readonly: true }),
  schemaField("title", "text", "text", { required: true }),
];

beforeEach(() => window.localStorage.clear());

describe("a foreign key", () => {
  const schema = modelSchema({
    label_singular: "Post",
    fields: [...base, schemaField("author", "fk", "fk", { nullable: true, relation: { kind: "fk", table: "authors" } })],
  });
  const doc = recordDoc({ record: { id: 1, title: "Hello world", author: { id: 7, table: "authors", label: "Ada" } } });

  it("is picked by searching the server, and saves as the chosen id", async () => {
    const api = serverWith(schema, doc);
    api.handlers["GET /staff/api/models/post/author/options"] = (request) => {
      const search = new URL(request.url).searchParams.get("search") ?? "";
      const all = [{ value: 7, label: "Ada" }, { value: 9, label: "Grace" }];
      return json(200, { items: all.filter((item) => item.label.toLowerCase().includes(search.toLowerCase())), page: 1, has_more: false });
    };
    renderApp({ api, entries: edit });

    const picker = await screen.findByRole("combobox", { name: /Author/ });
    expect(picker).toHaveTextContent("Ada");
    // The chosen row is a link, so it is never a dead end.
    expect(screen.getByRole("link", { name: "Open Author Ada" })).toHaveAttribute("href", "/staff/app/models/authors?record=7");

    await userEvent.click(picker);
    await userEvent.type(await screen.findByPlaceholderText("Search author…"), "gra");
    // The server does the matching: Ada drops out of the list once the search has gone to it and come back.
    await waitFor(() => expect(screen.queryByRole("option", { name: "Ada" })).not.toBeInTheDocument());
    await userEvent.click(await screen.findByRole("option", { name: "Grace" }));
    expect(screen.getByRole("combobox", { name: /Author/ })).toHaveTextContent("Grace");

    await userEvent.click(screen.getByRole("button", { name: "Save" }));
    await waitFor(() => expect(patches(api)).toHaveLength(1));
    expect(await patches(api)[0]!.json()).toEqual({ author: 9 });
    const searches = api.requests.filter((r) => r.url.includes("/author/options")).map((r) => new URL(r.url).searchParams.get("search"));
    expect(searches).toContain("gra");
  });

  it("a viewer who may not view the related model sees the picker as Restricted, with a lock", async () => {
    const api = serverWith(schema, doc);
    api.handlers["GET /staff/api/models/post/author/options"] = () => envelope(403, "forbidden", "You may not view authors.");
    renderApp({ api, entries: edit });
    await userEvent.click(await screen.findByRole("combobox", { name: /Author/ }));
    const note = await screen.findByTitle("You do not have permission to view the choices.");
    expect(note).toHaveTextContent("Restricted");
    expect(screen.queryByText(/Could not load the choices/)).not.toBeInTheDocument();
  });

  it("a search the related model cannot do says so and offers to clear it, rather than failing", async () => {
    const api = serverWith(schema, doc);
    api.handlers["GET /staff/api/models/post/author/options"] = (request) =>
      new URL(request.url).searchParams.get("search")
        ? envelope(422, "validation_failed", "Fix.", { fields: { search: ["This list cannot be searched."] } })
        : json(200, { items: [{ value: 7, label: "Ada" }], page: 1, page_size: 20, has_more: false });
    renderApp({ api, entries: edit });
    await userEvent.click(await screen.findByRole("combobox", { name: /Author/ }));
    await userEvent.type(await screen.findByPlaceholderText(/Search author/i), "ad");
    expect(await screen.findByText("This list cannot be searched.")).toBeInTheDocument();
    await userEvent.click(screen.getByRole("button", { name: "Clear the search" }));
    expect(await screen.findByRole("option", { name: "Ada" })).toBeInTheDocument();
  });

  it("can be cleared when the column allows null", async () => {
    const api = serverWith(schema, doc);
    renderApp({ api, entries: edit });
    await userEvent.click(await screen.findByRole("button", { name: "Clear Author" }));
    expect(screen.getByRole("combobox", { name: /Author/ })).toHaveTextContent("Select…");
    await userEvent.click(screen.getByRole("button", { name: "Save" }));
    await waitFor(() => expect(patches(api)).toHaveLength(1));
    expect(await patches(api)[0]!.json()).toEqual({ author: null });
  });

  it("a row the viewer may not see is 'Restricted', never a bare id", async () => {
    const hidden = recordDoc({ record: { id: 1, title: "Hello world", author: { id: 8, table: "authors", label: null } } });
    renderApp({ api: serverWith(schema, hidden), entries: preview });
    expect(await screen.findByText("Restricted")).toBeInTheDocument();
    expect(screen.queryByText("8")).not.toBeInTheDocument();
  });
});

describe("a many-to-many field", () => {
  const schema = modelSchema({
    label_singular: "Post",
    fields: [...base, schemaField("tags", "m2m", "m2m", { relation: { kind: "m2m", table: "tags" } })],
  });
  const rust = { id: 1, table: "tags", label: "rust" };
  const web = { id: 2, table: "tags", label: "web" };
  const doc = recordDoc({ record: { id: 1, title: "Hello world" }, m2m: { tags: [rust, web] } });

  it("shows every selected row as a link in the preview", async () => {
    renderApp({ api: serverWith(schema, doc), entries: preview });
    expect(await screen.findByRole("link", { name: "rust" })).toHaveAttribute("href", "/staff/app/models/tags?record=1");
    expect(screen.getByRole("link", { name: "web" })).toBeInTheDocument();
  });

  it("removes and adds rows, and saves the whole selection as ids", async () => {
    const api = serverWith(schema, doc);
    api.handlers["GET /staff/api/models/post/tags/options"] = () =>
      json(200, { items: [{ value: 1, label: "rust" }, { value: 2, label: "web" }, { value: 3, label: "cli" }], page: 1, has_more: false });
    renderApp({ api, entries: edit });

    await userEvent.click(await screen.findByRole("button", { name: "Remove rust" }));
    await userEvent.click(screen.getByRole("combobox", { name: /Tags/ }));
    await userEvent.click(await screen.findByRole("option", { name: "cli" }));
    await userEvent.click(screen.getByRole("button", { name: "Save" }));

    await waitFor(() => expect(patches(api)).toHaveLength(1));
    expect(await patches(api)[0]!.json()).toEqual({ tags: [2, 3] });
  });
});

describe("markdown", () => {
  const schema = modelSchema({ label_singular: "Post", fields: [...base, schemaField("notes", "text", "markdown", { nullable: true })] });
  const doc = recordDoc({ record: { id: 1, title: "Hello world", notes: "## Plan\n\nSome **bold** words and a [link](https://example.com).\n\n<script>window.pwned = true</script>\n\n[bad](javascript:alert(1))" } });

  it("is rendered in the preview, with scripts and javascript: links stripped", async () => {
    const { container } = renderApp({ api: serverWith(schema, doc), entries: preview });
    // The renderer is a code-split chunk (markdown-edit.tsx lazy-imports it): its first load in a cold test process is
    // slow on a busy machine, and one second was not always enough (it failed once with a build running alongside).
    expect(await screen.findByRole("heading", { name: "Plan" }, { timeout: 8000 })).toBeInTheDocument();
    expect(screen.getByText("bold").tagName).toBe("STRONG");
    expect(screen.getByRole("link", { name: "link" })).toHaveAttribute("href", "https://example.com");
    expect(document.querySelector("script[src], dialog script")).toBeNull();
    expect(document.body.innerHTML).not.toContain("window.pwned");
    for (const link of document.querySelectorAll("a")) expect(link.getAttribute("href") ?? "").not.toMatch(/^javascript:/i);
    expect(container).toBeTruthy();
  });

  it("is edited as source with a live preview, and the toolbar formats the selection", async () => {
    const api = serverWith(schema, doc);
    renderApp({ api, entries: edit });
    const source = (await screen.findByRole("textbox", { name: /Notes/ })) as HTMLTextAreaElement;
    await userEvent.clear(source);
    await userEvent.type(source, "make this loud");
    source.setSelectionRange(5, 9);
    await userEvent.click(screen.getByRole("button", { name: "Bold" }));
    await waitFor(() => expect(source).toHaveValue("make **this** loud"));
    expect((await screen.findByLabelText("Rendered preview")).querySelector("strong")?.textContent).toBe("this");

    await userEvent.click(screen.getByRole("button", { name: "Save" }));
    await waitFor(() => expect(patches(api)).toHaveLength(1));
    expect(await patches(api)[0]!.json()).toEqual({ notes: "make **this** loud" });
  });
});

describe("json", () => {
  const schema = modelSchema({ label_singular: "Post", fields: [...base, schemaField("meta", "json", "json", { nullable: true })] });
  const doc = recordDoc({ record: { id: 1, title: "Hello world", meta: { plan: "PRM-A", billing: { method: "mpesa", day: 1 }, flags: ["a", "b"] } } });

  it("is a collapsible tree in the preview: nested levels start closed, and Expand all opens them", async () => {
    renderApp({ api: serverWith(schema, doc), entries: preview });
    const tree = await screen.findByRole("tree", { name: "Meta" });
    expect(within(tree).getByText('"PRM-A"')).toBeInTheDocument();
    expect(within(tree).queryByText('"mpesa"')).not.toBeInTheDocument();

    await userEvent.click(within(tree).getByRole("button", { name: /billing/ }));
    expect(within(tree).getByText('"mpesa"')).toBeInTheDocument();
    await userEvent.click(screen.getByRole("button", { name: "Expand all" }));
    expect(within(tree).getByText('"b"')).toBeInTheDocument();
    await userEvent.click(screen.getByRole("button", { name: "Collapse all" }));
    expect(within(tree).queryByText('"mpesa"')).not.toBeInTheDocument();
  });

  it("Tab indents inside the editor, and Esc then Tab leaves it, so the keyboard is never trapped", async () => {
    renderApp({ api: serverWith(schema, doc), entries: edit });
    const editor = (await screen.findByRole("textbox", { name: "Meta, JSON" })) as HTMLTextAreaElement;
    await userEvent.clear(editor);
    await userEvent.type(editor, "[[");
    await userEvent.keyboard("{Tab}");
    expect(editor).toHaveValue("[  ");
    expect(editor).toHaveFocus();

    await userEvent.keyboard("{Escape}{Tab}");
    expect(editor).not.toHaveFocus();
  });

  it("says where invalid JSON stops, by line and column, and marks that line", async () => {
    renderApp({ api: serverWith(schema, doc), entries: edit });
    const editor = await screen.findByRole("textbox", { name: "Meta, JSON" });
    await userEvent.clear(editor);
    await userEvent.type(editor, '{{"a": 1,{Enter}oops{Enter}}');
    expect(await screen.findByText(/Line 2, column \d+:/)).toBeInTheDocument();
  });

  it("is edited as text with a live validity line and Format, and saves the parsed value", async () => {
    const api = serverWith(schema, doc);
    renderApp({ api, entries: edit });
    const editor = await screen.findByRole("textbox", { name: "Meta, JSON" });
    expect(screen.getByRole("status", { name: "" })).toHaveTextContent("Valid JSON, 3 keys");

    await userEvent.clear(editor);
    await userEvent.type(editor, '{{"a":1}');
    expect(screen.getByRole("button", { name: "Format" })).toBeEnabled();
    await userEvent.click(screen.getByRole("button", { name: "Format" }));
    expect(editor).toHaveValue('{\n  "a": 1\n}');

    await userEvent.click(screen.getByRole("button", { name: "Save" }));
    await waitFor(() => expect(patches(api)).toHaveLength(1));
    expect(await patches(api)[0]!.json()).toEqual({ meta: { a: 1 } });
  });
});

describe("dates, choices and switches", () => {
  const schema = modelSchema({
    label_singular: "Post",
    fields: [
      ...base,
      schemaField("status", "text", "select", { choices: [{ value: "draft", label: "Draft" }, { value: "published", label: "Published" }] }),
      schemaField("pinned", "boolean", "bool"),
      schemaField("published_on", "date", "date", { nullable: true }),
    ],
  });
  const doc = recordDoc({ record: { id: 1, title: "Hello world", status: "draft", pinned: false, published_on: "2026-12-19" } });

  it("a switch, a choice and a date each save their own typed value", async () => {
    const api = serverWith(schema, doc);
    renderApp({ api, entries: edit });

    await userEvent.click(await screen.findByRole("switch", { name: /Pinned/ }));
    await userEvent.click(screen.getByRole("combobox", { name: /Status/ }));
    await userEvent.click(await screen.findByRole("option", { name: "Published" }));
    await userEvent.click(screen.getByRole("button", { name: "Clear Published on" }));
    await userEvent.click(screen.getByRole("button", { name: "Save" }));

    await waitFor(() => expect(patches(api)).toHaveLength(1));
    expect(await patches(api)[0]!.json()).toEqual({ pinned: true, status: "published", published_on: null });
  });
});
