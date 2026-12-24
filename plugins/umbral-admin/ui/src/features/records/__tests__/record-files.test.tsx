import { act, fireEvent, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { FileDescriptor, ModelSchema, RecordDoc } from "@/lib/api-types";
import { envelope, json, modelSchema, postServer, recordDoc, renderApp, schemaField } from "@/__tests__/harness";

const DOC = "/staff/api/models/post/1";
const CREATE = "/staff/api/models/post";
const edit = ["/staff/app/models/post?record=1&mode=edit"];
const create = ["/staff/app/models/post?mode=create"];
const MB = 1024 * 1024;

const descriptor = (over: Partial<FileDescriptor> = {}): FileDescriptor => ({
  key: "uploads/ada.png",
  filename: "ada.png",
  size: 212 * 1024,
  mime: "image/png",
  preview_kind: "image",
  url: "/media/uploads/ada.png",
  thumbnail_url: "/media/uploads/ada.thumb.png",
  language: null,
  width: null,
  height: null,
  ...over,
});
const agreement = descriptor({ key: "uploads/agreement.pdf", filename: "agreement-mbr-01042.pdf", size: 184 * 1024, mime: "application/pdf", preview_kind: "pdf", url: "/media/uploads/agreement.pdf", thumbnail_url: null });

/** A model with an optional image (PNG only, up to 2 KB, as the schema says) and a required file (PDF or PNG, up to 10 MB). */
function schemaWithFiles(): ModelSchema {
  return modelSchema({
    label_singular: "Post",
    fields: [
      schemaField("id", "integer", "number", { primary_key: true, readonly: true }),
      schemaField("title", "text", "text", { required: true }),
      schemaField("photo", "image", "image", { nullable: true, accept: ["image/png"], max_size: 2 * 1024 }),
      schemaField("agreement", "file", "file", { required: true, accept: ["application/pdf", "image/png"], max_size: 10 * MB }),
    ],
  });
}

const saved = (over: Record<string, unknown> = {}): RecordDoc =>
  recordDoc({ record: { id: 1, title: "Hello world", photo: descriptor(), agreement, ...over } });

/** What the server saw for the one write. `formData` is read from a clone, so a test can read it more than once. */
interface Write {
  method: string;
  contentType: string;
  json: Record<string, unknown> | null;
  /** The text part and the file parts as the server parses them (a file's name does not survive the test environment's Request). */
  parts: Record<string, string | File> | null;
  /** The form the browser handed to fetch, with the files exactly as chosen. */
  form: FormData | null;
}

function fileServer(options: { doc?: RecordDoc; refuse?: Response; created?: RecordDoc } = {}) {
  const writes: Write[] = [];
  let current = options.doc ?? saved();
  const api = postServer(undefined, schemaWithFiles());
  const forms: FormData[] = [];
  const through = api.fetchImpl;
  api.fetchImpl = (input, init) => {
    if (init?.body instanceof FormData) forms.push(init.body);
    return through(input, init);
  };
  const record = async (request: Request): Promise<Response> => {
    const contentType = request.headers.get("content-type") ?? "";
    const write: Write = { method: request.method, contentType, json: null, parts: null, form: contentType.startsWith("multipart/form-data") ? (forms.at(-1) ?? null) : null };
    if (contentType.startsWith("multipart/form-data")) {
      write.parts = Object.fromEntries([...(await request.clone().formData()).entries()]);
    } else write.json = (await request.clone().json()) as Record<string, unknown>;
    writes.push(write);
    if (options.refuse) return options.refuse;
    if (request.method === "POST") return json(201, options.created ?? saved());
    const body = write.parts ? (JSON.parse(String(write.parts["body"])) as Record<string, unknown>) : (write.json ?? {});
    current = { ...current, record: { ...current.record, ...body } };
    return json(200, current);
  };
  api.handlers[`GET ${DOC}`] = () => json(200, current);
  api.handlers[`PATCH ${DOC}`] = record;
  api.handlers[`POST ${CREATE}`] = record;
  api.handlers["GET /staff/api/models/post/9"] = () => json(200, recordDoc({ record: { id: 9, title: "Brand new" } }));
  return { api, writes };
}

const pdf = (name = "contract.pdf", size = 100 * 1024) => sized(new File(["%PDF-1.7"], name, { type: "application/pdf" }), size);
/** A file that claims to be `size` bytes without allocating them. */
function sized(file: File, size: number): File {
  Object.defineProperty(file, "size", { value: size });
  return file;
}
const png = (name = "new.png", size = 1024) => sized(new File(["\x89PNG"], name, { type: "image/png" }), size);
/** The field's real input: the label also names the row's group, so the label alone matches two elements. */
const inputOf = (label: RegExp) => screen.getAllByLabelText(label).find((element): element is HTMLInputElement => element instanceof HTMLInputElement && element.type === "file")!;
const choose = (label: RegExp, file: File) => fireEvent.change(inputOf(label), { target: { files: [file] } });
const rowOf = (name: RegExp) => screen.getByRole("group", { name });
const saveButton = () => screen.getByRole("button", { name: /^(Save|Create)$/ });

beforeEach(() => window.localStorage.clear());
afterEach(() => vi.unstubAllGlobals());

describe("a stored file in the edit sheet", () => {
  it("is a row with its name as a link, its type and size, Replace and Remove; a required file offers no Remove", async () => {
    renderApp({ api: fileServer().api, entries: edit });
    expect(await screen.findByRole("link", { name: "ada.png" })).toHaveAttribute("href", "/media/uploads/ada.png");
    const photo = rowOf(/^Photo/);
    expect(within(photo).getByText("PNG, 212 KB")).toBeInTheDocument();
    expect(within(photo).getByRole("button", { name: "Replace" })).toBeInTheDocument();
    expect(within(photo).getByRole("button", { name: "Remove" })).toBeInTheDocument();

    const required = rowOf(/^Agreement/);
    expect(within(required).getByRole("link", { name: "agreement-mbr-01042.pdf" })).toBeInTheDocument();
    expect(within(required).getByText("PDF, 184 KB")).toBeInTheDocument();
    expect(within(required).getByRole("button", { name: "Replace" })).toBeInTheDocument();
    expect(within(required).queryByRole("button", { name: "Remove" })).not.toBeInTheDocument();
  });

  it("a picture that cannot be loaded is the image mark in its tile, and the row keeps its name, facts and actions", async () => {
    renderApp({ api: fileServer().api, entries: edit });
    await screen.findByRole("link", { name: "ada.png" });
    const photo = rowOf(/^Photo/);
    // Still on its way: the picture is drawn and the mark is not.
    const picture = photo.querySelector("img")!;
    expect(picture).toHaveAttribute("src", "/media/uploads/ada.thumb.png");
    expect(photo.querySelector("svg.lucide-image")).toBeNull();

    fireEvent.error(picture);
    expect(photo.querySelector("img")).toBeNull();
    expect(photo.querySelector("svg.lucide-image")).not.toBeNull();
    expect(within(photo).getByRole("link", { name: "ada.png" })).toHaveAttribute("href", "/media/uploads/ada.png");
    expect(within(photo).getByText("PNG, 212 KB")).toBeInTheDocument();
    expect(within(photo).getByRole("button", { name: "Replace" })).toBeInTheDocument();
    expect(within(photo).getByRole("button", { name: "Remove" })).toBeInTheDocument();
  });

  it("says only the type for a file stored with no recorded size, never 0 KB", async () => {
    renderApp({ api: fileServer({ doc: saved({ agreement: { ...agreement, size: null } }) }).api, entries: edit });
    await screen.findByRole("link", { name: "agreement-mbr-01042.pdf" });
    const required = rowOf(/^Agreement/);
    expect(within(required).getByText("PDF")).toBeInTheDocument();
    expect(required).not.toHaveTextContent("KB");
  });
});

describe("choosing a file", () => {
  it("shows it in the row as not yet sent, marks the form changed, and sends it with the record as a file part on Save", async () => {
    const { api, writes } = fileServer();
    renderApp({ api, entries: edit });
    await screen.findByRole("link", { name: "ada.png" });
    expect(saveButton()).toBeDisabled();

    choose(/^Photo/, png("dalmas-ogembo.png", 1500));
    const row = rowOf(/^Photo/);
    expect(await within(row).findByText("dalmas-ogembo.png")).toBeInTheDocument();
    expect(within(row).getByText("PNG, 1.5 KB. Sent when you save.")).toBeInTheDocument();
    expect(within(row).getByRole("button", { name: "Choose another" })).toBeInTheDocument();
    expect(screen.getByRole("status")).toHaveTextContent("Unsaved changes");
    // Nothing is sent until Save: choosing is not uploading.
    expect(writes).toHaveLength(0);

    await userEvent.click(saveButton());
    await waitFor(() => expect(writes).toHaveLength(1));
    const [write] = writes;
    expect(write!.method).toBe("PATCH");
    expect(write!.contentType).toMatch(/^multipart\/form-data; boundary=/);
    const file = write!.form!.get("photo") as File;
    expect(file).toBeInstanceOf(File);
    expect([file.name, file.type]).toEqual(["dalmas-ogembo.png", "image/png"]);
    // And it reached the server as a part named for its field.
    expect((write!.parts!["photo"] as File).type).toBe("image/png");
    // The record's own JSON is the `body` text part, and the file is NOT in it (nor is the untouched required file).
    expect(JSON.parse(String(write!.parts!["body"]))).toEqual({});
    expect(Object.keys(write!.parts!).sort()).toEqual(["body", "photo"]);
  });

  it("on a new record sends the text fields as the body part and the chosen file beside it", async () => {
    const { api, writes } = fileServer();
    renderApp({ api, entries: create });
    await userEvent.type(await screen.findByLabelText(/^Title/), "Brand new");
    choose(/^Agreement/, pdf("contract.pdf"));
    await userEvent.click(saveButton());
    await waitFor(() => expect(writes).toHaveLength(1));
    expect(writes[0]!.method).toBe("POST");
    expect(JSON.parse(String(writes[0]!.parts!["body"]))).toEqual({ title: "Brand new" });
    expect((writes[0]!.form!.get("agreement") as File).name).toBe("contract.pdf");
  });

  it("Remove on a chosen file puts back what the field held, a stored file or nothing", async () => {
    renderApp({ api: fileServer().api, entries: edit });
    await screen.findByRole("link", { name: "ada.png" });
    choose(/^Photo/, png());
    await userEvent.click(within(rowOf(/^Photo/)).getByRole("button", { name: "Remove" }));
    expect(await within(rowOf(/^Photo/)).findByRole("link", { name: "ada.png" })).toBeInTheDocument();
    expect(saveButton()).toBeDisabled();
  });

  it("a file dropped on the row is chosen the same way, and the row shows a ring while one is held over it", async () => {
    renderApp({ api: fileServer().api, entries: edit });
    await screen.findByRole("link", { name: "ada.png" });
    const row = rowOf(/^Photo/);
    const file = png("dropped.png");
    const transfer = { types: ["Files"], files: [file] };
    fireEvent.dragOver(row, { dataTransfer: transfer });
    expect(row).toHaveClass("ring-2");
    fireEvent.drop(row, { dataTransfer: transfer });
    expect(await within(row).findByText("dropped.png")).toBeInTheDocument();
    expect(row).not.toHaveClass("ring-2");
    // Dragging text over the row is not a file and does nothing.
    fireEvent.dragOver(row, { dataTransfer: { types: ["text/plain"], files: [] } });
    expect(row).not.toHaveClass("ring-2");
  });
});

describe("a file refused the moment it is chosen", () => {
  it("too large: says both facts, turns the row to the error border, and Save waits; nothing is sent", async () => {
    const { api, writes } = fileServer();
    renderApp({ api, entries: edit });
    await screen.findByRole("link", { name: "agreement-mbr-01042.pdf" });
    choose(/^Agreement/, pdf("scan-of-everything.pdf", 14 * MB));

    const row = rowOf(/^Agreement/);
    expect(await screen.findByText("This file is 14 MB. The limit is 10 MB.")).toBeInTheDocument();
    expect(row).toHaveClass("border-destructive");
    expect(within(row).getByText("PDF, 14 MB")).toBeInTheDocument();
    expect(saveButton()).toBeDisabled();
    expect(screen.getByRole("button", { name: "More save options" })).toBeDisabled();
    expect(writes).toHaveLength(0);

    // Replaced by one that fits: the reason goes, Save is back.
    choose(/^Agreement/, pdf("small.pdf", 50 * 1024));
    await waitFor(() => expect(screen.queryByText(/The limit is 10 MB/)).not.toBeInTheDocument());
    expect(saveButton()).toBeEnabled();
  });

  it("the wrong type: says what it is and what is accepted, and removing it lets the form save again", async () => {
    renderApp({ api: fileServer().api, entries: edit });
    await screen.findByRole("link", { name: "ada.png" });
    choose(/^Photo/, sized(new File(["PK"], "photos.zip", { type: "application/zip" }), 900));
    expect(await screen.findByText("This is a ZIP file. Accepted: PNG.")).toBeInTheDocument();
    expect(saveButton()).toBeDisabled();
    await userEvent.click(within(rowOf(/^Photo/)).getByRole("button", { name: "Remove" }));
    await waitFor(() => expect(screen.queryByText(/Accepted: PNG/)).not.toBeInTheDocument());
  });
});

describe("a file removed", () => {
  it("is struck through with Undo, and Save sends null for it; Undo puts it back", async () => {
    const { api, writes } = fileServer();
    renderApp({ api, entries: edit });
    await screen.findByRole("link", { name: "ada.png" });
    await userEvent.click(within(rowOf(/^Photo/)).getByRole("button", { name: "Remove" }));
    const row = rowOf(/^Photo/);
    expect(within(row).getByText("ada.png")).toHaveClass("line-through");
    expect(within(row).getByText("Removed when you save.")).toBeInTheDocument();

    await userEvent.click(within(row).getByRole("button", { name: "Undo" }));
    expect(await within(rowOf(/^Photo/)).findByRole("link", { name: "ada.png" })).toBeInTheDocument();
    expect(saveButton()).toBeDisabled();

    await userEvent.click(within(rowOf(/^Photo/)).getByRole("button", { name: "Remove" }));
    await userEvent.click(saveButton());
    await waitFor(() => expect(writes).toHaveLength(1));
    // No file part, so an ordinary JSON write: `null` is how the server is told to clear it.
    expect(writes[0]!.contentType).toBe("application/json");
    expect(writes[0]!.json).toEqual({ photo: null });
  });
});

describe("what the server says about a file", () => {
  it("shows its sentence word for word under the row, and the chosen file stays in the row", async () => {
    const refuse = envelope(422, "validation_failed", "Some fields need attention.", { fields: { photo: ["The file is larger than 2 KB."] }, non_field: [] });
    const { api, writes } = fileServer({ refuse });
    renderApp({ api, entries: edit });
    await screen.findByRole("link", { name: "ada.png" });
    choose(/^Photo/, png("fits-the-browser-check.png", 1800));
    await userEvent.click(saveButton());
    await waitFor(() => expect(writes).toHaveLength(1));

    expect(await screen.findByText("The file is larger than 2 KB.")).toBeInTheDocument();
    expect(within(rowOf(/^Photo/)).getByText("fits-the-browser-check.png")).toBeInTheDocument();
    expect(rowOf(/^Photo/)).toHaveClass("border-destructive");
  });

  it("a required file left empty on create is the server's sentence, not one of the form's: the request is made", async () => {
    const refuse = envelope(422, "validation_failed", "Some fields need attention.", { fields: { agreement: ["This file is required."] }, non_field: [] });
    const { api, writes } = fileServer({ refuse });
    renderApp({ api, entries: create });
    await screen.findAllByText("No file");
    const row = rowOf(/^Agreement/);
    expect(within(row).getByText("PDF or PNG, up to 10 MB. Drop one here, choose it, or paste a link.")).toBeInTheDocument();
    expect(row).toHaveClass("border-dashed");

    await userEvent.type(screen.getByLabelText(/^Title/), "x");
    await userEvent.click(saveButton());
    await waitFor(() => expect(writes).toHaveLength(1));
    expect(await screen.findByText("This file is required.")).toBeInTheDocument();
    expect(rowOf(/^Agreement/)).toHaveClass("border-destructive");
  });

  it("a file the server refused takes focus on the row's own button (W3): the input behind it is hidden and cannot", async () => {
    const refuse = envelope(422, "validation_failed", "Some fields need attention.", { fields: { agreement: ["This file is required."] }, non_field: [] });
    const { api, writes } = fileServer({ refuse });
    renderApp({ api, entries: create });
    await screen.findAllByText("No file");
    await userEvent.type(screen.getByLabelText(/^Title/), "x");
    await userEvent.click(saveButton());
    await waitFor(() => expect(writes).toHaveLength(1));
    await screen.findByText("This file is required.");
    await waitFor(() => expect(within(rowOf(/^Agreement/)).getByRole("button", { name: "Choose file" })).toHaveFocus());
  });
});

describe("a chosen picture", () => {
  const bitmap = { width: 640, height: 480, close: vi.fn() };
  const draw = vi.fn();

  it("is drawn into its tile and its width and height are read from it, with no blob: address (the page's policy forbids one)", async () => {
    vi.stubGlobal("createImageBitmap", vi.fn(async () => bitmap));
    vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue({ drawImage: draw } as unknown as CanvasRenderingContext2D);
    const createObjectURL = vi.fn();
    vi.stubGlobal("URL", Object.assign(URL, { createObjectURL }));

    renderApp({ api: fileServer().api, entries: edit });
    await screen.findByRole("link", { name: "ada.png" });
    choose(/^Photo/, png("dalmas-ogembo.png", 1536));

    expect(await within(rowOf(/^Photo/)).findByText("PNG, 640 by 480, 1.5 KB. Sent when you save.")).toBeInTheDocument();
    expect(draw).toHaveBeenCalledTimes(1);
    // Cropped to a square tile, centred: the long side is cut, not squashed.
    const [, x, y, w, h] = draw.mock.calls[0] as [unknown, number, number, number, number];
    expect(w / h).toBeCloseTo(640 / 480);
    expect(x).toBeLessThan(0);
    expect(y).toBeCloseTo(0);
    expect(createObjectURL).not.toHaveBeenCalled();
    expect(document.querySelector("img[src^='blob:']")).toBeNull();
    await act(async () => undefined);
  });

  it("falls back to the icon and no dimensions when the browser cannot decode it", async () => {
    vi.stubGlobal("createImageBitmap", vi.fn(async () => Promise.reject(new Error("cannot decode"))));
    renderApp({ api: fileServer().api, entries: edit });
    await screen.findByRole("link", { name: "ada.png" });
    choose(/^Photo/, png("odd.png", 1536));
    expect(await within(rowOf(/^Photo/)).findByText("PNG, 1.5 KB. Sent when you save.")).toBeInTheDocument();
  });
});
