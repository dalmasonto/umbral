import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it } from "vitest";
import { envelope, json, modelSchema, postServer, recordDoc, renderApp } from "@/__tests__/harness";

// A list filtered by exactly one value of a link column opens "New" with that value chosen (IN1): the child rows of one record are added to that record.
const RESOLVE = "GET /staff/api/models/post/author/options/resolve";

function server(resolve: (ids: string[]) => Response = (ids) => json(200, { items: ids.includes("7") ? [{ value: 7, label: "Ada" }] : [] })) {
  const writes: Array<Record<string, unknown>> = [];
  // `author` is a link to `authors` stored as a bigint, as the server describes an integer key.
  const base = modelSchema();
  const api = postServer(undefined, { ...base, fields: base.fields.map((field) => (field.name === "author" ? { ...field, type: "bigint" } : field)) });
  api.handlers[RESOLVE] = (request) => resolve(new URL(request.url).searchParams.getAll("ids[]"));
  api.handlers["POST /staff/api/models/post"] = async (request) => {
    writes.push((await request.json()) as Record<string, unknown>);
    return json(201, recordDoc({ label: "Made", link: { id: 9, table: "post", label: "Made" }, record: { id: 9, title: "Hello", status: "draft", views: 0, author: { id: 7, table: "authors", label: "Ada" }, published_at: null } }));
  };
  api.handlers["GET /staff/api/models/post/9"] = () => json(200, recordDoc({ label: "Made", record: { id: 9, title: "Hello" } }));
  return { api, writes };
}
const resolves = (api: ReturnType<typeof server>["api"]) => api.requests.filter((request) => request.url.includes("/author/options/resolve"));
const newPost = (filters: string) => [`/staff/app/models/post?${filters}&mode=create`];
const dialog = async () => within(await screen.findByRole("dialog"));
const create = async (sheet: Awaited<ReturnType<typeof dialog>>) => {
  await userEvent.type(await sheet.findByLabelText(/^Title/), "Hello");
  await userEvent.click(sheet.getByRole("button", { name: "Create" }));
};

beforeEach(() => window.localStorage.clear());

describe("New from a list filtered by one value of a link column", () => {
  it("opens with that record chosen, by name, and the new record is made for it", async () => {
    const { api, writes } = server();
    renderApp({ api, entries: newPost("filter_author%5B%5D=7") });
    const sheet = await dialog();
    expect(await sheet.findByText("Ada")).toBeInTheDocument();
    await create(sheet);
    await waitFor(() => expect(writes).toHaveLength(1));
    expect(writes[0]).toMatchObject({ title: "Hello", author: 7 });
  });

  it("is a form that has not been changed: leaving it asks nothing", async () => {
    renderApp({ api: server().api, entries: newPost("filter_author%5B%5D=7") });
    const sheet = await dialog();
    await sheet.findByText("Ada");
    await userEvent.click(sheet.getByRole("button", { name: "Close" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());
    expect(screen.queryByRole("alertdialog")).not.toBeInTheDocument();
  });

  it("controls: two values, a column that is not a link, and no filter at all fill nothing in and ask nothing", async () => {
    for (const filters of ["filter_author%5B%5D=7&filter_author%5B%5D=8", "filter_status%5B%5D=draft", "search=x"]) {
      const { api, writes } = server();
      const view = renderApp({ api, entries: newPost(filters) });
      const sheet = await dialog();
      await create(sheet);
      await waitFor(() => expect(writes).toHaveLength(1));
      expect(Object.keys(writes[0]!)).not.toContain("author");
      // Nothing was asked for one chosen record (the list's own chip may ask for the two it is filtered by).
      expect(resolves(api).filter((request) => new URL(request.url).searchParams.getAll("ids[]").length === 1)).toHaveLength(0);
      view.unmount();
    }
  });

  it("a viewer who may not see the related model still gets the value, and the field says Restricted", async () => {
    const { api, writes } = server(() => envelope(403, "forbidden", "No."));
    renderApp({ api, entries: newPost("filter_author%5B%5D=7") });
    const sheet = await dialog();
    expect(await sheet.findByText("Restricted")).toBeInTheDocument();
    await create(sheet);
    await waitFor(() => expect(writes).toHaveLength(1));
    expect(writes[0]).toMatchObject({ author: 7 });
  });

  it("an id that names no row fills nothing in", async () => {
    const { api, writes } = server(() => json(200, { items: [] }));
    renderApp({ api, entries: newPost("filter_author%5B%5D=7") });
    const sheet = await dialog();
    await sheet.findByLabelText(/^Title/);
    await create(sheet);
    await waitFor(() => expect(writes).toHaveLength(1));
    expect(Object.keys(writes[0]!)).not.toContain("author");
    expect(sheet.queryByText("Restricted")).not.toBeInTheDocument();
  });
});
