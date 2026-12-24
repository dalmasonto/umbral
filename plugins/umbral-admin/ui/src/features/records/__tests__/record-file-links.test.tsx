import { fireEvent, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { FileDescriptor, FileInvalid, FileLink, ModelSchema, RecordDoc } from "@/lib/api-types";
import { envelope, json, modelSchema, postServer, recordDoc, renderApp, schemaField } from "@/__tests__/harness";

// A link in place of an upload, for a file or image field (`#1719`, the design page /admin/file-links): pasted, given, saved as typed and never fetched.
const DOC = "/staff/api/models/post/1";
const CREATE = "/staff/api/models/post";
const edit = ["/staff/app/models/post?record=1&mode=edit"];
const create = ["/staff/app/models/post?mode=create"];

const link = (url: string): FileLink => ({ kind: "link", url, host: new URL(url).host });
const AGREEMENT = link("https://files.club.example/agreements/agreement-mbr-01042.pdf");
const stored: FileDescriptor = { key: "uploads/ada.png", filename: "ada.png", size: 212 * 1024, mime: "image/png", preview_kind: "image", url: "/media/uploads/ada.png", thumbnail_url: "/media/uploads/ada.thumb.png", language: null, width: null, height: null };
const OLD: FileInvalid = { kind: "invalid", value: "/static/members/old/wanjiru-kamau.png" };

/** `agreement` takes a link, `photo` is an image that takes one, `contract` is a file whose model turned links off, `badge` is required. */
function schema(over: { required?: boolean } = {}): ModelSchema {
  return modelSchema({
    label_singular: "Post",
    fields: [
      schemaField("id", "integer", "number", { primary_key: true, readonly: true }),
      schemaField("title", "text", "text", { required: true }),
      schemaField("agreement", "file", "file", { nullable: true, required: over.required ?? false, accept: ["application/pdf"], max_size: 10 * 1024 * 1024 }),
      schemaField("photo", "image", "image", { nullable: true }),
      schemaField("contract", "file", "file", { nullable: true, takes_link: false }),
    ],
  });
}

const saved = (over: Record<string, unknown> = {}): RecordDoc => recordDoc({ record: { id: 1, title: "Hello world", agreement: null, photo: null, contract: null, ...over } });

interface Write {
  method: string;
  contentType: string;
  /** The JSON body, or the `body` part of a multipart write. */
  body: Record<string, unknown>;
}

function linkServer(options: { doc?: RecordDoc; refuse?: Response; required?: boolean } = {}) {
  const writes: Write[] = [];
  let current = options.doc ?? saved();
  const api = postServer(undefined, schema({ required: options.required ?? false }));
  const record = async (request: Request): Promise<Response> => {
    const contentType = request.headers.get("content-type") ?? "";
    let body: Record<string, unknown>;
    if (contentType.startsWith("multipart/form-data")) body = JSON.parse(String((await request.clone().formData()).get("body"))) as Record<string, unknown>;
    else body = (await request.clone().json()) as Record<string, unknown>;
    writes.push({ method: request.method, contentType, body });
    if (options.refuse) return options.refuse;
    // The server turns a link it was given into the descriptor a read sends back.
    const read = Object.fromEntries(Object.entries(body).map(([name, value]) => [name, typeof value === "string" && value.startsWith("https://") ? link(value) : value]));
    current = { ...current, record: { ...current.record, ...read } };
    return json(request.method === "POST" ? 201 : 200, current);
  };
  api.handlers[`GET ${DOC}`] = () => json(200, current);
  api.handlers[`PATCH ${DOC}`] = record;
  api.handlers[`POST ${CREATE}`] = record;
  api.handlers["GET /staff/api/models/post/9"] = () => json(200, recordDoc({ record: { id: 9, title: "Brand new" } }));
  return { api, writes };
}

const rowOf = (name: RegExp) => screen.getByRole("group", { name });
const box = () => screen.getByLabelText("Link to the file") as HTMLInputElement;
const saveButton = () => screen.getByRole("button", { name: /^(Save|Create)$/ });
const sheet = () => screen.getByRole("dialog");
/** Types a link into the open box and presses Enter. */
const give = async (text: string) => {
  await userEvent.clear(box());
  await userEvent.type(box(), `${text}{Enter}`);
};

beforeEach(() => window.localStorage.clear());
afterEach(() => vi.unstubAllGlobals());

describe("an empty file field that takes a link", () => {
  it("offers Choose file and, more quietly, Paste link, and says so in its hint; a field that does not take one offers only the file", async () => {
    renderApp({ api: linkServer().api, entries: edit });
    await screen.findAllByText("No file");
    const agreement = rowOf(/^Agreement/);
    expect(within(agreement).getByRole("button", { name: "Choose file" })).toBeInTheDocument();
    expect(within(agreement).getByRole("button", { name: "Paste link" })).toBeInTheDocument();
    expect(within(agreement).getByText("PDF, up to 10 MB. Drop one here, choose it, or paste a link.")).toBeInTheDocument();

    const contract = rowOf(/^Contract/);
    expect(within(contract).getByRole("button", { name: "Choose file" })).toBeInTheDocument();
    expect(within(contract).queryByRole("button", { name: "Paste link" })).not.toBeInTheDocument();
    expect(within(contract).getByText("Drop one here or choose it.")).toBeInTheDocument();
  });
});

describe("the tile of an empty field", () => {
  it("is 56px on an image field and 40px on a file field, as in every other state (FF1)", async () => {
    renderApp({ api: linkServer().api, entries: edit });
    await screen.findAllByText("No file");
    const tile = (name: RegExp) => within(rowOf(name)).getByText("No file").parentElement!.parentElement!.querySelector("svg.lucide-upload")!.parentElement!;
    expect(tile(/^Photo/)).toHaveClass("size-14");
    expect(tile(/^Photo/)).not.toHaveClass("size-10");
    expect(tile(/^Agreement/)).toHaveClass("size-10");
    expect(tile(/^Agreement/)).not.toHaveClass("size-14");
  });
});

describe("pasting a link", () => {
  it("opens a box that takes the place of the two lines and has the focus, and Cancel puts the row back", async () => {
    renderApp({ api: linkServer().api, entries: edit });
    await screen.findAllByText("No file");
    await userEvent.click(within(rowOf(/^Agreement/)).getByRole("button", { name: "Paste link" }));

    expect(box()).toHaveFocus();
    expect(box()).toHaveAttribute("type", "url");
    expect(within(rowOf(/^Agreement/)).queryByText("No file")).not.toBeInTheDocument();
    await userEvent.click(within(rowOf(/^Agreement/)).getByRole("button", { name: "Cancel" }));
    expect(within(rowOf(/^Agreement/)).getByText("No file")).toBeInTheDocument();
    expect(screen.queryByLabelText("Link to the file")).not.toBeInTheDocument();
  });

  it("Escape puts the row back as it was and does NOT close the sheet; Enter uses the link and does NOT submit the form", async () => {
    const { api, writes } = linkServer();
    renderApp({ api, entries: edit });
    await screen.findAllByText("No file");
    await userEvent.click(within(rowOf(/^Agreement/)).getByRole("button", { name: "Paste link" }));
    await userEvent.type(box(), "https://files.club.example/a.pdf{Escape}");
    expect(screen.queryByLabelText("Link to the file")).not.toBeInTheDocument();
    expect(within(rowOf(/^Agreement/)).getByText("No file")).toBeInTheDocument();
    expect(sheet()).toBeInTheDocument();

    await userEvent.click(within(rowOf(/^Agreement/)).getByRole("button", { name: "Paste link" }));
    await give("https://files.club.example/a.pdf");
    expect(within(rowOf(/^Agreement/)).getByText("Link to another site. Saved as typed, nothing is downloaded.")).toBeInTheDocument();
    expect(writes).toHaveLength(0);
  });

  it.each([
    ["http://files.club.example/agreement.pdf", "The link must start with https://"],
    ["javascript:alert(1)", "The link must start with https://"],
    ["example.com/a.pdf", "The link must start with https://"],
    ["https://", "This is not a link."],
    ["https://user:secret@files.club.example/a.pdf", "The link must not contain a user name or password."],
    ["https://files.club.example/a b.pdf", "The link must not contain spaces or control characters."],
  ])("%s is refused at once with the server's own sentence, and nothing is given until the shape is right", async (typed, sentence) => {
    renderApp({ api: linkServer().api, entries: edit });
    await screen.findAllByText("No file");
    await userEvent.click(within(rowOf(/^Agreement/)).getByRole("button", { name: "Paste link" }));
    await userEvent.type(box(), typed);
    await userEvent.click(within(rowOf(/^Agreement/)).getByRole("button", { name: "Use link" }));

    expect(await screen.findByText(sentence)).toBeInTheDocument();
    expect(screen.getByRole("alert")).toHaveTextContent(sentence);
    expect(box()).toHaveValue(typed);
    expect(box()).toHaveAttribute("aria-invalid", "true");
    expect(rowOf(/^Agreement/)).toHaveClass("border-destructive");
    // Still the box, still what was typed: nothing was given.
    expect(within(rowOf(/^Agreement/)).queryByRole("button", { name: "Change link" })).not.toBeInTheDocument();
  });

  it("a link that was refused is mended in place: typing again clears the sentence, and a good one is used", async () => {
    renderApp({ api: linkServer().api, entries: edit });
    await screen.findAllByText("No file");
    await userEvent.click(within(rowOf(/^Agreement/)).getByRole("button", { name: "Paste link" }));
    await userEvent.type(box(), "http://files.club.example/a.pdf");
    await userEvent.click(within(rowOf(/^Agreement/)).getByRole("button", { name: "Use link" }));
    await screen.findByText("The link must start with https://");
    // The fix is made in the box, so the focus is in it (not left on "Use link", one Shift+Tab away).
    expect(box()).toHaveFocus();

    await userEvent.type(box(), "{Backspace}");
    expect(screen.queryByText("The link must start with https://")).not.toBeInTheDocument();
    await give("https://files.club.example/a.pdf");
    expect(within(rowOf(/^Agreement/)).getByRole("button", { name: "Change link" })).toBeInTheDocument();
  });
});

describe("a link given and not saved yet", () => {
  it("is plain text with its address cut in the middle, 'Link to another site', Change link and Remove: not a link until the record is saved", async () => {
    renderApp({ api: linkServer().api, entries: edit });
    await screen.findAllByText("No file");
    await userEvent.click(within(rowOf(/^Agreement/)).getByRole("button", { name: "Paste link" }));
    await give(AGREEMENT.url);

    const row = rowOf(/^Agreement/);
    expect(row.querySelector(`[title='${AGREEMENT.url}']`)!.textContent).toBe("files.club.example/agreements/agreement-mbr-01042.pdf");
    expect(within(row).queryByRole("link")).not.toBeInTheDocument();
    expect(within(row).getByRole("button", { name: "Change link" })).toBeInTheDocument();
    expect(within(row).getByRole("button", { name: "Remove" })).toBeInTheDocument();
    expect(row).toHaveClass("border-solid");
  });

  it("marks the form as changed, and Save sends the link as the plain string in a JSON body, never as a file part", async () => {
    const { api, writes } = linkServer();
    renderApp({ api, entries: edit });
    await screen.findAllByText("No file");
    await userEvent.click(within(rowOf(/^Agreement/)).getByRole("button", { name: "Paste link" }));
    await give(AGREEMENT.url);
    await userEvent.click(saveButton());

    await waitFor(() => expect(writes).toHaveLength(1));
    expect(writes[0]!.contentType).toContain("application/json");
    expect(writes[0]!.body).toEqual({ agreement: AGREEMENT.url });
  });

  it("Change link opens the box with the link in it, and Remove gives it up: what the field held comes back", async () => {
    renderApp({ api: linkServer().api, entries: edit });
    await screen.findAllByText("No file");
    await userEvent.click(within(rowOf(/^Agreement/)).getByRole("button", { name: "Paste link" }));
    await give(AGREEMENT.url);

    await userEvent.click(within(rowOf(/^Agreement/)).getByRole("button", { name: "Change link" }));
    expect(box()).toHaveValue(AGREEMENT.url);
    await userEvent.click(within(rowOf(/^Agreement/)).getByRole("button", { name: "Cancel" }));
    // Cancel leaves the given link where it was.
    expect(within(rowOf(/^Agreement/)).getByRole("button", { name: "Change link" })).toBeInTheDocument();

    await userEvent.click(within(rowOf(/^Agreement/)).getByRole("button", { name: "Remove" }));
    expect(within(rowOf(/^Agreement/)).getByText("No file")).toBeInTheDocument();
  });

  it("a given link over a stored file puts the file back when it is removed", async () => {
    renderApp({ api: linkServer({ doc: saved({ photo: stored }) }).api, entries: edit });
    await screen.findByRole("link", { name: "ada.png" });
    await userEvent.click(within(rowOf(/^Photo/)).getByRole("button", { name: "Replace" }));
    await userEvent.click(await screen.findByRole("menuitem", { name: "Paste a link" }));
    expect(box()).toHaveValue("");
    await give("https://cdn.club.example/members/dalmas-ogembo.png");
    await userEvent.click(within(rowOf(/^Photo/)).getByRole("button", { name: "Remove" }));
    expect(within(rowOf(/^Photo/)).getByRole("link", { name: "ada.png" })).toBeInTheDocument();
  });
});

describe("a saved link", () => {
  it("is a link that opens in a new tab and tells the other site nothing, with the whole address on hover and 'Link to another site' under it", async () => {
    renderApp({ api: linkServer({ doc: saved({ agreement: AGREEMENT }) }).api, entries: edit });
    const anchor = await within(await screen.findByRole("dialog")).findByRole("link", { name: /files\.club\.example/ });
    expect(anchor).toHaveAttribute("href", AGREEMENT.url);
    expect(anchor).toHaveAttribute("target", "_blank");
    expect(anchor.getAttribute("rel")).toContain("noopener");
    expect(anchor.getAttribute("rel")).toContain("noreferrer");
    expect(anchor).toHaveAttribute("title", AGREEMENT.url);
    expect(anchor.textContent).toBe("files.club.example/agreements/agreement-mbr-01042.pdf");
    expect(within(rowOf(/^Agreement/)).getByText("Link to another site")).toBeInTheDocument();
  });

  it("is never a picture, in an image field too: the tile keeps the link mark at the image field's own 56px", async () => {
    renderApp({ api: linkServer({ doc: saved({ photo: link("https://cdn.club.example/members/dalmas-ogembo.png") }) }).api, entries: edit });
    await screen.findByRole("link", { name: /cdn\.club\.example/ });
    const photo = rowOf(/^Photo/);
    expect(photo.querySelector("img")).toBeNull();
    expect(photo.querySelector("svg.lucide-link")!.parentElement).toHaveClass("size-14");
  });

  it("Replace offers the two ways in; Paste a link opens the box with the link in it, so a typing mistake is a small edit", async () => {
    const { api, writes } = linkServer({ doc: saved({ agreement: AGREEMENT }) });
    renderApp({ api, entries: edit });
    await screen.findByRole("link", { name: /files\.club\.example/ });
    await userEvent.click(within(rowOf(/^Agreement/)).getByRole("button", { name: "Replace" }));
    expect(await screen.findByRole("menuitem", { name: "Choose a file" })).toBeInTheDocument();
    await userEvent.click(screen.getByRole("menuitem", { name: "Paste a link" }));

    expect(box()).toHaveValue(AGREEMENT.url);
    await give("https://files.club.example/agreements/agreement-mbr-01043.pdf");
    await userEvent.click(saveButton());
    await waitFor(() => expect(writes).toHaveLength(1));
    expect(writes[0]!.body).toEqual({ agreement: "https://files.club.example/agreements/agreement-mbr-01043.pdf" });
  });

  it("Remove strikes it through until Save, with Undo, and Save clears it with null", async () => {
    const { api, writes } = linkServer({ doc: saved({ agreement: AGREEMENT }) });
    renderApp({ api, entries: edit });
    await screen.findByRole("link", { name: /files\.club\.example/ });
    await userEvent.click(within(rowOf(/^Agreement/)).getByRole("button", { name: "Remove" }));
    const row = rowOf(/^Agreement/);
    expect(within(row).getByText("files.club.example/agreements/agreement-mbr-01042.pdf")).toHaveClass("line-through");
    expect(within(row).getByText("Removed when you save.")).toBeInTheDocument();

    await userEvent.click(within(row).getByRole("button", { name: "Undo" }));
    expect(within(rowOf(/^Agreement/)).getByRole("link", { name: /files\.club\.example/ })).toBeInTheDocument();
    await userEvent.click(within(rowOf(/^Agreement/)).getByRole("button", { name: "Remove" }));
    await userEvent.click(saveButton());
    await waitFor(() => expect(writes).toHaveLength(1));
    expect(writes[0]!.body).toEqual({ agreement: null });
  });

  it("Remove hands the focus to Undo and Undo hands it back to Remove: the focus never drops to the sheet (FF2)", async () => {
    renderApp({ api: linkServer({ doc: saved({ agreement: AGREEMENT }) }).api, entries: edit });
    await screen.findByRole("link", { name: /files\.club\.example/ });
    await userEvent.click(within(rowOf(/^Agreement/)).getByRole("button", { name: "Remove" }));
    await waitFor(() => expect(within(rowOf(/^Agreement/)).getByRole("button", { name: "Undo" })).toHaveFocus());

    await userEvent.click(within(rowOf(/^Agreement/)).getByRole("button", { name: "Undo" }));
    await waitFor(() => expect(within(rowOf(/^Agreement/)).getByRole("button", { name: "Remove" })).toHaveFocus());
  });

  it("the same for a stored file, and the keyboard does the same (Enter on Remove, Enter on Undo)", async () => {
    renderApp({ api: linkServer({ doc: saved({ photo: stored }) }).api, entries: edit });
    await screen.findByRole("link", { name: "ada.png" });
    within(rowOf(/^Photo/)).getByRole("button", { name: "Remove" }).focus();
    await userEvent.keyboard("{Enter}");
    await waitFor(() => expect(within(rowOf(/^Photo/)).getByRole("button", { name: "Undo" })).toHaveFocus());
    await userEvent.keyboard("{Enter}");
    await waitFor(() => expect(within(rowOf(/^Photo/)).getByRole("button", { name: "Remove" })).toHaveFocus());
  });

  it("removing a draft link (not saved yet) leaves the focus in the row, on the control that gives one again", async () => {
    renderApp({ api: linkServer().api, entries: edit });
    await screen.findAllByText("No file");
    await userEvent.click(within(rowOf(/^Agreement/)).getByRole("button", { name: "Paste link" }));
    await give(AGREEMENT.url);
    await userEvent.click(within(rowOf(/^Agreement/)).getByRole("button", { name: "Remove" }));
    await waitFor(() => expect(within(rowOf(/^Agreement/)).getByRole("button", { name: "Paste link" })).toHaveFocus());
  });

  it("a required field that holds one has no Remove: a link counts as a value", async () => {
    renderApp({ api: linkServer({ doc: saved({ agreement: AGREEMENT }), required: true }).api, entries: edit });
    await screen.findByRole("link", { name: /files\.club\.example/ });
    const row = rowOf(/^Agreement/);
    expect(within(row).getByRole("button", { name: "Replace" })).toBeInTheDocument();
    expect(within(row).queryByRole("button", { name: "Remove" })).not.toBeInTheDocument();
  });

  it("on a field whose model turned links off it is still shown and can be removed, and Replace opens the chooser straight away, with no menu", async () => {
    const click = vi.spyOn(HTMLInputElement.prototype, "click").mockImplementation(() => undefined);
    renderApp({ api: linkServer({ doc: saved({ contract: AGREEMENT }) }).api, entries: edit });
    await screen.findByRole("link", { name: /files\.club\.example/ });
    const row = rowOf(/^Contract/);
    await userEvent.click(within(row).getByRole("button", { name: "Replace" }));
    expect(click).toHaveBeenCalled();
    expect(screen.queryByRole("menuitem")).not.toBeInTheDocument();
    expect(within(row).getByRole("button", { name: "Remove" })).toBeInTheDocument();
    expect(within(row).queryByRole("button", { name: "Paste link" })).not.toBeInTheDocument();
    click.mockRestore();
  });

  it("a chosen file replaces it, and removing the chosen file puts the link back", async () => {
    renderApp({ api: linkServer({ doc: saved({ agreement: AGREEMENT }) }).api, entries: edit });
    await screen.findByRole("link", { name: /files\.club\.example/ });
    const input = screen.getAllByLabelText(/^Agreement/).find((el): el is HTMLInputElement => el instanceof HTMLInputElement && el.type === "file")!;
    fireEvent.change(input, { target: { files: [new File(["%PDF-1.7"], "contract.pdf", { type: "application/pdf" })] } });
    expect(await within(rowOf(/^Agreement/)).findByText("contract.pdf")).toBeInTheDocument();
    expect(within(rowOf(/^Agreement/)).queryByRole("link")).not.toBeInTheDocument();
    await userEvent.click(within(rowOf(/^Agreement/)).getByRole("button", { name: "Remove" }));
    expect(within(rowOf(/^Agreement/)).getByRole("link", { name: /files\.club\.example/ })).toBeInTheDocument();
  });
});

describe("a stored value that is neither a file nor a link", () => {
  it("is shown as it is stored, in muted text with its reason under it, and is never a link or a picture, whatever it looks like", async () => {
    renderApp({ api: linkServer({ doc: saved({ photo: OLD, agreement: { kind: "invalid", value: "http://img.example.com/hedy.png" } }) }).api, entries: edit });
    await screen.findByText("Not a valid file or link.", { selector: "div" }).catch(() => undefined);
    const photo = rowOf(/^Photo/);
    expect(await within(photo).findByText("Not a valid file or link.")).toBeInTheDocument();
    expect(photo.querySelector(`[title='${OLD.value}']`)!.textContent).toBe(OLD.value);
    expect(photo.querySelector(`[title='${OLD.value}']`)).toHaveClass("text-muted-foreground");
    expect(photo.querySelector("img, a")).toBeNull();
    // The border is the ordinary one: nothing is wrong with the form.
    expect(photo).not.toHaveClass("border-destructive");
    // Even one that looks like a link is text.
    expect(within(rowOf(/^Agreement/)).queryByRole("link")).not.toBeInTheDocument();
  });

  it("saving the record without touching it leaves it alone: it is not sent", async () => {
    const { api, writes } = linkServer({ doc: saved({ photo: OLD }) });
    renderApp({ api, entries: edit });
    await within(await screen.findByRole("dialog")).findByText("Not a valid file or link.");
    await userEvent.clear(screen.getByLabelText(/^Title/));
    await userEvent.type(screen.getByLabelText(/^Title/), "Edited");
    await userEvent.click(saveButton());
    await waitFor(() => expect(writes).toHaveLength(1));
    expect(writes[0]!.body).toEqual({ title: "Edited" });
  });

  it("Replace works, Paste a link opens the box EMPTY, and Remove clears it with null", async () => {
    const { api, writes } = linkServer({ doc: saved({ photo: OLD }) });
    renderApp({ api, entries: edit });
    await within(await screen.findByRole("dialog")).findByText("Not a valid file or link.");
    await userEvent.click(within(rowOf(/^Photo/)).getByRole("button", { name: "Replace" }));
    await userEvent.click(await screen.findByRole("menuitem", { name: "Paste a link" }));
    expect(box()).toHaveValue("");
    await userEvent.click(within(rowOf(/^Photo/)).getByRole("button", { name: "Cancel" }));

    await userEvent.click(within(rowOf(/^Photo/)).getByRole("button", { name: "Remove" }));
    await userEvent.click(saveButton());
    await waitFor(() => expect(writes).toHaveLength(1));
    expect(writes[0]!.body).toEqual({ photo: null });
  });
});

describe("what the server says about a link", () => {
  it("is shown word for word under the row, and the link stays in the row", async () => {
    const sentence = "This field does not take a link.";
    const refuse = envelope(422, "validation_failed", "Some fields need attention.", { fields: { agreement: [sentence] }, non_field: [] });
    renderApp({ api: linkServer({ refuse }).api, entries: edit });
    await screen.findAllByText("No file");
    await userEvent.click(within(rowOf(/^Agreement/)).getByRole("button", { name: "Paste link" }));
    await give(AGREEMENT.url);
    await userEvent.click(saveButton());

    expect(await screen.findByText(sentence)).toBeInTheDocument();
    expect(rowOf(/^Agreement/)).toHaveClass("border-destructive");
    expect(within(rowOf(/^Agreement/)).getByRole("button", { name: "Change link" })).toBeInTheDocument();
    expect(rowOf(/^Agreement/).querySelector(`[title='${AGREEMENT.url}']`)!.textContent).toBe("files.club.example/agreements/agreement-mbr-01042.pdf");
  });
});

describe("a link on a new record", () => {
  it("counts as the value of a required file: the request is made, with the link in the body", async () => {
    const { api, writes } = linkServer({ required: true });
    renderApp({ api, entries: create });
    await screen.findAllByText("No file");
    await userEvent.type(screen.getByLabelText(/^Title/), "x");
    await userEvent.click(within(rowOf(/^Agreement/)).getByRole("button", { name: "Paste link" }));
    await give(AGREEMENT.url);
    await userEvent.click(saveButton());

    await waitFor(() => expect(writes).toHaveLength(1));
    expect(writes[0]!.method).toBe("POST");
    expect(writes[0]!.body["agreement"]).toBe(AGREEMENT.url);
  });
});
