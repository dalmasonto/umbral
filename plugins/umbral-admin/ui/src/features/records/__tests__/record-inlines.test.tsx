import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it } from "vitest";
import type { FileDescriptor, InlineSpec, RecordDoc } from "@/lib/api-types";
import { envelope, json, modelSchema, postServer, recordDoc, renderApp, schemaField } from "@/__tests__/harness";

const DOC = "/staff/api/models/post/1";

const contacts = (over: Partial<InlineSpec> = {}): InlineSpec => ({
  model: "contact",
  fk_field: "post",
  label: "Contacts",
  label_singular: "Contact",
  kind: "tabular",
  extra: 1,
  can_delete: true,
  readonly_fields: [],
  perms: { add: true, change: true, delete: true },
  fields: [
    schemaField("id", "integer", "number", { primary_key: true, readonly: true }),
    schemaField("post", "fk", "fk", { relation: { kind: "fk", table: "post" } }),
    schemaField("name", "text", "text", { required: true }),
    schemaField("phone", "text", "text", { nullable: true }),
  ],
  rows: [
    { id: 7, name: "Beatrice", phone: "0712" },
    { id: 9, name: "Brian", phone: null },
  ],
  ...over,
});

function server(opts: { inline?: InlineSpec; patch?: (body: Record<string, unknown>) => Response | undefined } = {}) {
  const doc: RecordDoc = recordDoc({ inlines: [opts.inline ?? contacts()], reverse: [{ table: "contact", field: "post", label: "Contacts", count: 2 }, { table: "comment", field: "post", label: "Comments", count: 3 }] });
  const api = postServer(undefined, modelSchema({ label_singular: "Post" }));
  api.handlers[`GET ${DOC}`] = () => json(200, doc);
  api.handlers[`PATCH ${DOC}`] = async (request) => {
    const body = (await request.json()) as Record<string, unknown>;
    return opts.patch?.(body) ?? json(200, doc);
  };
  return api;
}
const patches = (api: ReturnType<typeof server>) => api.requests.filter((r) => r.method === "PATCH");
/** A paragraph whose whole text is `text`, links in it included (a sentence with a link in it is not one text node). */
const sentence = (text: string) => screen.getByText((_, element) => element?.tagName === "P" && element.textContent === text);

beforeEach(() => window.localStorage.clear());

const picture: FileDescriptor = { key: "uploads/ada.png", filename: "ada.png", size: 212 * 1024, mime: "image/png", preview_kind: "image", url: "/media/uploads/ada.png", thumbnail_url: "/media/uploads/ada.thumb.png", language: null, width: null, height: null };

describe("inline rows in the preview", () => {
  it("are a table under Related, each row a link, with a way to open them as a list; the same relation is not listed twice", async () => {
    renderApp({ api: server(), entries: ["/staff/app/models/post?record=1"] });
    const dialog = await screen.findByRole("dialog");
    const table = await within(dialog).findByRole("table", { name: "Contacts" });
    expect(within(table).getByRole("link", { name: "Beatrice" })).toHaveAttribute("href", "/staff/app/models/contact?record=7");
    expect(within(table).getByText("0712")).toBeInTheDocument();
    const openAsList = within(dialog).getByRole("link", { name: "Open as a list" });
    expect(openAsList).toHaveAttribute("href", "/staff/app/models/contact?filter_post%5B%5D=1");
    // Comments is a plain reverse relation; Contacts is already the table above, so it is not also a link row.
    expect(within(dialog).getByRole("link", { name: /Comments/ })).toBeInTheDocument();
    expect(within(dialog).queryAllByRole("link", { name: /Contacts/ })).toHaveLength(0);
  });

  /** Product images: a picture first, then the text that names the row. */
  const pictures = (over: Partial<InlineSpec> = {}): InlineSpec =>
    contacts({
      model: "post_image",
      label: "Post images",
      label_singular: "Post image",
      fields: [
        schemaField("id", "integer", "number", { primary_key: true, readonly: true }),
        schemaField("post", "fk", "fk", { relation: { kind: "fk", table: "post" } }),
        schemaField("image", "image", "image", { required: true }),
        schemaField("alt", "text", "text", { nullable: true }),
        schemaField("position", "integer", "number"),
      ],
      rows: [
        { id: 5, image: picture, alt: "Front view", position: 1 },
        { id: 6, image: null, alt: "", position: 2 },
      ],
      ...over,
    });

  it("draws a picture column as its list cell, never \"[object Object]\", and names the row by the first column that is not a file (IN3)", async () => {
    renderApp({ api: server({ inline: pictures() }), entries: ["/staff/app/models/post?record=1"] });
    const dialog = await screen.findByRole("dialog");
    const table = await within(dialog).findByRole("table", { name: "Post images" });
    expect(table.textContent).not.toContain("[object Object]");
    // The stored picture is its thumbnail, in its own column.
    expect(table.querySelector("img")).toHaveAttribute("src", expect.stringContaining("ada.thumb.png"));
    // The link to the row is the text next to it, not the picture.
    expect(within(table).getByRole("link", { name: "Front view" })).toHaveAttribute("href", "/staff/app/models/post_image?record=5");
    // A row with no text and no picture is named by its own id, and a missing picture is a dash.
    expect(within(table).getByRole("link", { name: "#6" })).toHaveAttribute("href", "/staff/app/models/post_image?record=6");
  });

  it("a table of nothing but files starts with a link on the record's own name", async () => {
    const onlyFiles = pictures({
      fields: [
        schemaField("id", "integer", "number", { primary_key: true, readonly: true }),
        schemaField("post", "fk", "fk", { relation: { kind: "fk", table: "post" } }),
        schemaField("image", "image", "image", { required: true }),
        schemaField("scan", "file", "file", { nullable: true }),
      ],
      rows: [{ id: 5, image: picture, scan: null }],
    });
    renderApp({ api: server({ inline: onlyFiles }), entries: ["/staff/app/models/post?record=1"] });
    const table = await within(await screen.findByRole("dialog")).findByRole("table", { name: "Post images" });
    expect(table.textContent).not.toContain("[object Object]");
    expect(within(table).getByRole("link", { name: "#5" })).toHaveAttribute("href", "/staff/app/models/post_image?record=5");
    expect(table.querySelector("img")).toHaveAttribute("src", expect.stringContaining("ada.thumb.png"));
  });
});

describe("editing inline rows", () => {
  const edit = ["/staff/app/models/post?record=1&mode=edit"];

  it("sends only the rows that changed, with their id as the server gave it", async () => {
    const api = server();
    renderApp({ api, entries: edit });
    const phone = await screen.findByLabelText("Phone, Contact 1");
    expect(phone).toHaveValue("0712");
    await userEvent.clear(phone);
    await userEvent.type(phone, "0799");
    await userEvent.click(screen.getByRole("button", { name: "Save" }));

    await waitFor(() => expect(patches(api)).toHaveLength(1));
    expect(await patches(api)[0]!.json()).toEqual({ inlines: { contact: [{ id: 7, phone: "0799" }] } });
  });

  it("adds a row with the button, removes a saved row (undoable), and an untouched blank row is not sent", async () => {
    const api = server();
    renderApp({ api, entries: edit });
    await screen.findByLabelText("Name, Contact 1");
    // `extra: 1` offers one blank row: Contact 3. Add a second, fill it, and remove Brian.
    await userEvent.click(screen.getByRole("button", { name: "Add contact" }));
    await userEvent.type(screen.getByLabelText("Name, Contact 4"), "Carol");
    await userEvent.click(screen.getByRole("button", { name: "Remove Contact 2" }));
    expect(screen.getByText("Contact 2 will be removed when you save.")).toBeInTheDocument();
    await userEvent.click(screen.getByRole("button", { name: "Undo" }));
    expect(screen.queryByText(/will be removed/)).not.toBeInTheDocument();
    await userEvent.click(screen.getByRole("button", { name: "Remove Contact 2" }));
    await userEvent.click(screen.getByRole("button", { name: "Save" }));

    await waitFor(() => expect(patches(api)).toHaveLength(1));
    expect(await patches(api)[0]!.json()).toEqual({ inlines: { contact: [{ id: 9, _delete: true }, { name: "Carol", phone: null }] } });
  });

  it("Remove hands the focus to that row's Undo and Undo hands it back to that row's Remove: never to the sheet (IN5)", async () => {
    renderApp({ api: server(), entries: edit });
    await screen.findByLabelText("Name, Contact 1");
    await userEvent.click(screen.getByRole("button", { name: "Remove Contact 2" }));
    // Contact 2 is the row removed, and its Undo is the one that takes the focus.
    await waitFor(() => expect(screen.getByRole("button", { name: "Undo" })).toHaveFocus());
    expect(screen.getByRole("button", { name: "Undo" }).closest("tr")).toHaveTextContent("Contact 2 will be removed when you save.");

    await userEvent.click(screen.getByRole("button", { name: "Undo" }));
    await waitFor(() => expect(screen.getByRole("button", { name: "Remove Contact 2" })).toHaveFocus());
    // The keyboard does the same on the first row.
    screen.getByRole("button", { name: "Remove Contact 1" }).focus();
    await userEvent.keyboard("{Enter}");
    await waitFor(() => expect(screen.getAllByRole("button", { name: "Undo" })[0]).toHaveFocus());
  });

  it("puts the server's error on the cell it names, and on the row when it is about the row", async () => {
    const api = server({
      patch: () =>
        envelope(422, "validation_failed", "Fix.", { fields: { "inlines.contact.0.phone": ["Not a phone number."], "inlines.contact.1": ["This row belongs to another record."] } }),
    });
    renderApp({ api, entries: edit });
    await userEvent.type(await screen.findByLabelText("Phone, Contact 1"), "x");
    await userEvent.type(screen.getByLabelText("Name, Contact 2"), "!");
    await userEvent.click(screen.getByRole("button", { name: "Save" }));

    const cellError = await screen.findByText("Not a phone number.");
    expect(screen.getByLabelText("Phone, Contact 1")).toHaveAccessibleDescription(/Not a phone number/);
    expect(cellError).toHaveAttribute("role", "alert");
    expect(screen.getByText(/Contact 2: This row belongs to another record\./)).toBeInTheDocument();
  });

  it("focus goes to the cell the server names (W3), and to a field of the record itself before any row", async () => {
    const cell = server({ patch: () => envelope(422, "validation_failed", "Fix.", { fields: { "inlines.contact.0.phone": ["Not a phone number."] } }) });
    renderApp({ api: cell, entries: edit });
    await userEvent.type(await screen.findByLabelText("Phone, Contact 1"), "x");
    await userEvent.click(screen.getByRole("button", { name: "Save" }));
    await screen.findByText("Not a phone number.");
    await waitFor(() => expect(screen.getByLabelText("Phone, Contact 1")).toHaveFocus());
  });

  it("focus goes to a field of the record before any inline row when both are refused", async () => {
    const both = server({
      patch: () => envelope(422, "validation_failed", "Fix.", { fields: { "inlines.contact.0.phone": ["Not a phone number."], title: ["A post with this title already exists."] } }),
    });
    renderApp({ api: both, entries: edit });
    await userEvent.type(await screen.findByLabelText("Phone, Contact 1"), "x");
    await userEvent.click(screen.getByRole("button", { name: "Save" }));
    await screen.findByText("A post with this title already exists.");
    await waitFor(() => expect(screen.getByLabelText(/^Title/)).toHaveFocus());
  });

  it("focus goes to a row's own message when the whole row is refused and no cell is", async () => {
    const row = server({ patch: () => envelope(422, "validation_failed", "Fix.", { fields: { "inlines.contact.1": ["This row belongs to another record."] } }) });
    renderApp({ api: row, entries: edit });
    // The server names a row by its place among the rows SENT, so both rows are changed: the second is `inlines.contact.1`.
    await userEvent.type(await screen.findByLabelText("Phone, Contact 1"), "x");
    await userEvent.type(screen.getByLabelText("Name, Contact 2"), "!");
    await userEvent.click(screen.getByRole("button", { name: "Save" }));
    const message = await screen.findByText(/Contact 2: This row belongs to another record\./);
    await waitFor(() => expect(message).toHaveFocus());
  });

  it("a viewer who may not delete is offered no Remove on saved rows, and one who may not add gets no Add button", async () => {
    const api = server({ inline: contacts({ can_delete: false, perms: { add: false, change: true, delete: false } }) });
    renderApp({ api, entries: edit });
    await screen.findByLabelText("Phone, Contact 1");
    expect(screen.queryByRole("button", { name: /Remove Contact/ })).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Add contact" })).not.toBeInTheDocument();
  });

  describe("when a new row needs a picture or a file that a child row cannot carry (gaps8 #111)", () => {
    const withPhoto = (kind: "image" | "file" = "image", over: Parameters<typeof schemaField>[3] = {}, specOver: Partial<InlineSpec> = {}) =>
      contacts({
        fields: [...contacts().fields, schemaField("photo", kind, kind, { required: true, ...over })],
        rows: [
          { id: 7, name: "Beatrice", phone: "0712", photo: null },
          { id: 9, name: "Brian", phone: null, photo: null },
        ],
        ...specOver,
      });

    it("offers no Add and no blank row, says where to add one, and still edits and removes the rows that are there", async () => {
      const api = server({ inline: withPhoto() });
      renderApp({ api, entries: edit });
      const phone = await screen.findByLabelText("Phone, Contact 1");
      expect(screen.queryByRole("button", { name: "Add contact" })).not.toBeInTheDocument();
      // `extra: 1` would have offered a third row to type in; a row nobody can finish is not offered.
      expect(screen.queryByLabelText("Name, Contact 3")).not.toBeInTheDocument();
      expect(sentence("Contacts need a picture, so add them from the list.")).toBeInTheDocument();
      // "the list" is the way there, the same link the heading has, so it is at hand where the person reads the sentence.
      const openAsList = screen.getByRole("link", { name: "Open as a list" });
      expect(screen.getByRole("link", { name: "the list" })).toHaveAttribute("href", openAsList.getAttribute("href"));

      await userEvent.clear(phone);
      await userEvent.type(phone, "0799");
      await userEvent.click(screen.getByRole("button", { name: "Remove Contact 2" }));
      await userEvent.click(screen.getByRole("button", { name: "Save" }));
      await waitFor(() => expect(patches(api)).toHaveLength(1));
      expect(await patches(api)[0]!.json()).toEqual({ inlines: { contact: [{ id: 7, phone: "0799" }, { id: 9, _delete: true }] } });
    });

    it("asks for a file when the column is a file, not a picture", async () => {
      renderApp({ api: server({ inline: withPhoto("file") }), entries: edit });
      await screen.findByLabelText("Phone, Contact 1");
      expect(sentence("Contacts need a file, so add them from the list.")).toBeInTheDocument();
    });

    it("on a record that is not saved yet there is no list to go to, so the sentence says to save first and carries no link", async () => {
      const api = postServer(undefined, modelSchema({ label_singular: "Post", inlines: [withPhoto()] }));
      renderApp({ api, entries: ["/staff/app/models/post?mode=create"] });
      await waitFor(() => expect(sentence("Contacts need a picture. Save the post first, then add them from its list.")).toBeInTheDocument());
      expect(screen.queryByRole("link", { name: "the list" })).not.toBeInTheDocument();
      expect(screen.queryByRole("link", { name: "Open as a list" })).not.toBeInTheDocument();
      expect(screen.queryByRole("button", { name: "Add contact" })).not.toBeInTheDocument();
    });

    it("controls: an optional picture, a column the server fills in, or a viewer who may not add change nothing about the Add button or the line", async () => {
      const optional = renderApp({ api: server({ inline: withPhoto("image", { required: false, nullable: true }) }), entries: edit });
      await screen.findByLabelText("Phone, Contact 1");
      expect(screen.getByRole("button", { name: "Add contact" })).toBeInTheDocument();
      expect(screen.getByLabelText("Name, Contact 3")).toBeInTheDocument();
      expect(screen.queryByText(/so add them from the list/)).not.toBeInTheDocument();
      optional.unmount();

      const filledIn = renderApp({ api: server({ inline: withPhoto("image", { readonly: true, readonly_on_create: true }) }), entries: edit });
      await screen.findByLabelText("Phone, Contact 1");
      expect(screen.getByRole("button", { name: "Add contact" })).toBeInTheDocument();
      filledIn.unmount();

      // Someone who may not add is told nothing about adding.
      renderApp({ api: server({ inline: withPhoto("image", {}, { perms: { add: false, change: true, delete: true } }) }), entries: edit });
      await screen.findByLabelText("Phone, Contact 1");
      expect(screen.queryByRole("button", { name: "Add contact" })).not.toBeInTheDocument();
      expect(screen.queryByText(/so add them from the list/)).not.toBeInTheDocument();
    });

    it("a refused save whose only error is on a cell with no input moves focus to the row's line, as it does to a refused field", async () => {
      const api = server({
        inline: withPhoto(),
        patch: () => envelope(422, "validation_failed", "Fix.", { fields: { "inlines.contact.0.photo": ["This file is required."] } }),
      });
      renderApp({ api, entries: edit });
      await userEvent.type(await screen.findByLabelText("Phone, Contact 1"), "x");
      await userEvent.click(screen.getByRole("button", { name: "Save" }));

      const line = (await screen.findByText(/Contact 1: Photo: This file is required\./)).closest("td")!;
      await waitFor(() => expect(line).toHaveFocus());
    });

    it("an error the server names on a cell that has no input is said on the row's own line, never dropped", async () => {
      const api = server({
        inline: withPhoto(),
        patch: () => envelope(422, "validation_failed", "Fix.", { fields: { "inlines.contact.0.photo": ["This field is required."], "inlines.contact.0.phone": ["Not a phone number."] } }),
      });
      renderApp({ api, entries: edit });
      await userEvent.type(await screen.findByLabelText("Phone, Contact 1"), "x");
      await userEvent.click(screen.getByRole("button", { name: "Save" }));

      // The cell with an input keeps its own error under it; the one with none is on the row's line, once.
      expect(await screen.findByText("Not a phone number.")).toHaveAttribute("role", "alert");
      const line = screen.getByText(/Contact 1: Photo: This field is required\./);
      expect(line.closest("td")).toHaveAttribute("role", "alert");
      expect(line).not.toHaveTextContent("Not a phone number.");
    });
  });

  it("leaving with an inline edit unsaved asks first", async () => {
    renderApp({ api: server(), entries: edit });
    await userEvent.type(await screen.findByLabelText("Phone, Contact 1"), "5");
    await userEvent.click(within(await screen.findByRole("dialog")).getByRole("button", { name: "Close" }));
    expect(await screen.findByRole("alertdialog")).toBeInTheDocument();
  });

  it("Keep editing, and Escape, put the focus back on the Close that asked (FC1)", async () => {
    renderApp({ api: server(), entries: edit });
    await userEvent.type(await screen.findByLabelText("Phone, Contact 1"), "5");
    const close = () => within(screen.getByRole("dialog")).getByRole("button", { name: "Close" });
    await userEvent.click(close());
    await userEvent.click(within(await screen.findByRole("alertdialog")).getByRole("button", { name: "Keep editing" }));
    await waitFor(() => expect(screen.queryByRole("alertdialog")).not.toBeInTheDocument());
    await waitFor(() => expect(close()).toHaveFocus());

    await userEvent.keyboard("{Enter}");
    await screen.findByRole("alertdialog");
    await userEvent.keyboard("{Escape}");
    await waitFor(() => expect(screen.queryByRole("alertdialog")).not.toBeInTheDocument());
    await waitFor(() => expect(close()).toHaveFocus());
  });
});
