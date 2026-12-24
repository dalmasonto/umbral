import { screen, within } from "@testing-library/react";
import { beforeEach, describe, expect, it } from "vitest";
import { json, listPayload, modelSchema, recordDoc, renderApp, schemaField, signedInServer } from "@/__tests__/harness";

// The Media files table keeps the uploading user's primary key in `owner` (a text column). Designer #19012: "User 1", and "No owner" muted for a
// file nobody owns. The rule is the SPA's only table-and-column rule (gaps8 #129 replaces it), so a table that merely has an `owner` column is untouched.
function server(table: string) {
  const text = (name: string, label: string) => ({ key: name, label, kind: "text" as const, type: "text", sortable: true, align: "left" as const, width: null });
  const schema = modelSchema({
    table,
    label: "Files",
    label_singular: "File",
    perms: { view: true, add: false, change: false, delete: false },
    fields: [schemaField("id", "integer", "number", { primary_key: true, readonly: true }), schemaField("filename", "text", "text"), schemaField("owner", "text", "text", { nullable: true })],
    list: { display: ["filename", "owner"], filters: [], search_fields: [], ordering: [], per_page: 25, inline_edit: [], column_widths: {} },
    badges: {},
  });
  const rows = [
    { id: 1, filename: "a.png", owner: "1" },
    { id: 2, filename: "b.pdf", owner: null },
  ];
  return signedInServer({
    [`GET /staff/api/models/${table}/schema`]: () => json(200, schema),
    [`GET /staff/api/models/${table}`]: () =>
      json(200, listPayload({ columns: [text("filename", "Filename"), text("owner", "Owner")], rows, facets: [], row_actions: { "1": ["view"], "2": ["view"] }, searchable: false })),
    [`GET /staff/api/models/${table}/1`]: () =>
      json(200, recordDoc({ table, label: "a.png", link: { id: 1, table, label: "a.png" }, record: rows[0]!, perms: { view: true, add: false, change: false, delete: false }, row_actions: ["view"] })),
  });
}

beforeEach(() => window.localStorage.clear());

describe("the Owner of a media file", () => {
  it("reads 'User 1' in the list and 'No owner', muted, for a file nobody owns", async () => {
    renderApp({ api: server("media_file"), entries: ["/staff/app/models/media_file"] });
    const table = await screen.findByRole("table", { name: "Files" });
    const first = within(within(table).getByRole("row", { name: /a\.png/ }));
    expect(first.getByText("User 1")).toBeInTheDocument();
    expect(first.queryByText("1")).not.toBeInTheDocument();
    const second = within(within(table).getByRole("row", { name: /b\.pdf/ }));
    expect(second.getByText("No owner")).toHaveClass("text-muted-foreground");
  });

  it("reads the same on the sheet", async () => {
    renderApp({ api: server("media_file"), entries: ["/staff/app/models/media_file?record=1"] });
    const sheet = within(await screen.findByRole("dialog"));
    const owner = (await sheet.findByText("Owner")).nextElementSibling!;
    expect(owner).toHaveTextContent("User 1");
  });

  it("control: another table with a column called owner is drawn as it is", async () => {
    renderApp({ api: server("note"), entries: ["/staff/app/models/note"] });
    const table = await screen.findByRole("table", { name: "Files" });
    const first = within(within(table).getByRole("row", { name: /a\.png/ }));
    expect(first.queryByText("User 1")).not.toBeInTheDocument();
    expect(first.getByText("1")).toBeInTheDocument();
    expect(within(table).queryByText("No owner")).not.toBeInTheDocument();
  });
});
