import { screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it } from "vitest";
import { json, modelSchema, postServer, recordDoc, renderApp, schemaField } from "@/__tests__/harness";

const create = ["/staff/app/models/post?mode=create"];
const edit = ["/staff/app/models/post?record=1&mode=edit"];

// `handle` is a `noedit` column: given a value once, when the record is made. The server says so in two flags.
const schema = modelSchema({
  label_singular: "Post",
  fields: [
    schemaField("id", "integer", "number", { primary_key: true, readonly: true, readonly_on_create: true }),
    schemaField("handle", "text", "text", { required: true, readonly: true, readonly_on_create: false }),
    schemaField("title", "text", "text"),
    schemaField("stamp", "text", "text", { readonly: true, readonly_on_create: true }),
  ],
});

function server() {
  const writes: Array<{ method: string; body: Record<string, unknown> }> = [];
  const api = postServer(undefined, schema);
  api.handlers["GET /staff/api/models/post/1"] = () => json(200, recordDoc({ record: { id: 1, handle: "hopper", title: "Grace", stamp: "2026-12-19" } }));
  api.handlers["GET /staff/api/models/post/9"] = () => json(200, recordDoc({ label: "Made", record: { id: 9, handle: "hopper", title: "Grace", stamp: "x" } }));
  api.handlers["POST /staff/api/models/post"] = async (request) => {
    writes.push({ method: "POST", body: (await request.json()) as Record<string, unknown> });
    return json(201, recordDoc({ label: "Made", link: { id: 9, table: "post", label: "Made" }, record: { id: 9, handle: "hopper", title: "Grace", stamp: "x" } }));
  };
  return { api, writes };
}

beforeEach(() => window.localStorage.clear());

describe("a write-once column on the screens", () => {
  it("the create form takes it as an input that says it cannot be changed afterwards, and sends it; a column the server fills in is not offered", async () => {
    const { api, writes } = server();
    renderApp({ api, entries: create });
    const handle = await screen.findByLabelText(/^Handle/);
    expect(handle).toBeEnabled();
    expect(screen.getByText("Cannot be changed after it is created.")).toBeInTheDocument();
    // Read-only on create too (`readonly_on_create: true`): not a field of the form.
    expect(screen.queryByLabelText(/^Stamp/)).not.toBeInTheDocument();

    await userEvent.type(handle, "hopper");
    await userEvent.click(screen.getByRole("button", { name: "Create" }));
    await waitFor(() => expect(writes).toHaveLength(1));
    // `title` is a plain text column left empty; the point is `handle` goes, and the key and the filled-in column do not.
    expect(writes[0]!.body).toMatchObject({ handle: "hopper" });
    expect(Object.keys(writes[0]!.body)).not.toContain("stamp");
    expect(Object.keys(writes[0]!.body)).not.toContain("id");
  });

  it("the edit form shows it as read-only, with no input and no hint", async () => {
    renderApp({ api: server().api, entries: edit });
    await screen.findByLabelText(/^Title/);
    expect(screen.queryByLabelText(/^Handle/)).not.toBeInTheDocument();
    expect(screen.queryByText("Cannot be changed after it is created.")).not.toBeInTheDocument();
    // Still on the screen, read-only, with its value.
    expect(screen.getByText("hopper")).toBeInTheDocument();
  });
});
