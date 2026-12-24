import { describe, expect, it } from "vitest";
import { schemaField } from "@/__tests__/harness";
import { ApiError } from "@/lib/api";
import type { InlineSpec } from "@/lib/api-types";
import {
  blankRow,
  buildInlinePayload,
  canAddInlineRows,
  editableInlineColumns,
  initialInlines,
  inlinesChanged,
  requiredFileColumns,
  sortInlineErrors,
  undrawnFieldErrors,
  type InlineValues,
} from "@/features/records/inlines/inline-state";

const spec = (over: Partial<InlineSpec> = {}): InlineSpec => ({
  model: "contact",
  fk_field: "membership",
  label: "Emergency contacts",
  label_singular: "Emergency contact",
  kind: "tabular",
  extra: 1,
  can_delete: true,
  readonly_fields: ["created"],
  perms: { add: true, change: true, delete: true },
  fields: [
    schemaField("id", "integer", "number", { primary_key: true, readonly: true }),
    schemaField("membership", "fk", "fk", { relation: { kind: "fk", table: "membership" } }),
    schemaField("name", "text", "text", { required: true }),
    schemaField("phone", "text", "text", { nullable: true }),
    schemaField("created", "datetime", "datetime-local", { readonly: true }),
  ],
  rows: [
    { id: 7, name: "Beatrice", phone: "0712", created: "2026-12-19T06:12:04Z" },
    { id: 9, name: "Brian", phone: null, created: "2026-12-19T06:12:04Z" },
  ],
  ...over,
});

describe("which columns an inline edits", () => {
  it("never the key or the foreign key back to the parent, nor a read-only or listed-read-only column", () => {
    expect(editableInlineColumns(spec()).map((f) => f.name)).toEqual(["name", "phone"]);
  });

  it("not a file or an image: the multipart write names a file by the record's own field, so a child row cannot carry one (gaps8 #111)", () => {
    const withFiles = spec({
      fields: [
        ...spec().fields,
        schemaField("scan", "file", "file", { nullable: true }),
        schemaField("portrait", "image", "image", { nullable: true }),
      ],
    });
    expect(editableInlineColumns(withFiles).map((f) => f.name)).toEqual(["name", "phone"]);
  });
});

describe("an inline whose new rows could never be completed here", () => {
  const withPicture = (over: Parameters<typeof schemaField>[3] = {}, kind: "image" | "file" = "image") =>
    spec({ fields: [...spec().fields, schemaField("photo", kind, kind, { required: true, ...over })] });

  it("a required file or image column is one a new row must fill in and cannot be given here (gaps8 #111)", () => {
    expect(requiredFileColumns(withPicture()).map((f) => f.name)).toEqual(["photo"]);
    expect(requiredFileColumns(withPicture({}, "file")).map((f) => f.name)).toEqual(["photo"]);
    expect(canAddInlineRows(withPicture())).toBe(false);
  });

  it("controls: an optional picture, a required column of another kind, a column the server fills in, and a read-only one do not stop new rows", () => {
    expect(canAddInlineRows(spec())).toBe(true);
    expect(canAddInlineRows(withPicture({ required: false, nullable: true }))).toBe(true);
    expect(canAddInlineRows(withPicture({ in_form: false }))).toBe(true);
    expect(canAddInlineRows(withPicture({ readonly: true, readonly_on_create: true }))).toBe(true);
    expect(canAddInlineRows({ ...withPicture(), readonly_fields: ["photo"] })).toBe(true);
    expect(canAddInlineRows(spec({ fields: [...spec().fields, schemaField("email", "text", "text", { required: true })] }))).toBe(true);
  });

  it("offers no blank rows either, so nothing in the editor can be typed into that the server would have to refuse", () => {
    const opened = initialInlines([withPicture()]);
    expect(opened["contact"]!.map((r) => r.id)).toEqual(["7", "9"]);
  });
});

describe("a write-once column in a child row", () => {
  const withOnce = () =>
    spec({
      fields: [...spec().fields, schemaField("code", "text", "text", { required: true, readonly: true, readonly_on_create: false })],
      rows: [{ id: 7, name: "Beatrice", phone: "0712", code: "B-1", created: "2026-12-19T06:12:04Z" }],
      extra: 0,
    });

  it("is an input on a new row and read-only on a saved one", () => {
    expect(editableInlineColumns(withOnce(), "create").map((f) => f.name)).toEqual(["name", "phone", "code"]);
    expect(editableInlineColumns(withOnce(), "edit").map((f) => f.name)).toEqual(["name", "phone"]);
  });

  it("is sent with a new row and left out when a saved row changes", () => {
    const specs = [withOnce()];
    const opened = initialInlines(specs);
    const added: InlineValues = { contact: [...opened["contact"]!, { ...blankRow(specs[0]!), values: { name: "Carol", phone: "", code: "C-9" } }] };
    expect(buildInlinePayload(specs, opened, added).body["contact"]).toEqual([{ name: "Carol", phone: null, code: "C-9" }]);

    const edited: InlineValues = { contact: opened["contact"]!.map((row) => ({ ...row, values: { ...row.values, name: "Bea" } })) };
    expect(buildInlinePayload(specs, opened, edited).body["contact"]).toEqual([{ id: 7, name: "Bea" }]);
  });
});

describe("opening", () => {
  it("has the saved rows plus the blank rows the model offers, only when adding is allowed", () => {
    const opened = initialInlines([spec()]);
    expect(opened["contact"]!.map((r) => r.id)).toEqual(["7", "9", null]);
    const noAdd = initialInlines([spec({ perms: { add: false, change: true, delete: true } })]);
    expect(noAdd["contact"]!.map((r) => r.id)).toEqual(["7", "9"]);
  });

  it("an untouched blank row is not a change, so offering one costs nothing", () => {
    const opened = initialInlines([spec()]);
    expect(inlinesChanged([spec()], opened, structuredClone(opened))).toBe(false);
  });
});

describe("what is sent", () => {
  const specs = [spec()];
  const initial = initialInlines(specs);
  const clone = (): InlineValues => structuredClone(initial);

  it("nothing when nothing changed", () => {
    expect(buildInlinePayload(specs, initial, clone()).body).toEqual({});
  });

  it("a changed saved row sends its id and only the changed fields", () => {
    const now = clone();
    now["contact"]![0]!.values["phone"] = "0799";
    const { body, sent } = buildInlinePayload(specs, initial, now);
    expect(body).toEqual({ contact: [{ id: 7, phone: "0799" }] });
    expect(sent).toEqual({ contact: ["row:7"] });
    expect(inlinesChanged(specs, initial, now)).toBe(true);
  });

  it("a removed saved row sends _delete; a removed new row sends nothing", () => {
    const now = clone();
    now["contact"]![1]!.deleted = true;
    expect(buildInlinePayload(specs, initial, now).body).toEqual({ contact: [{ id: 9, _delete: true }] });
    const withNew = clone();
    withNew["contact"]![2]!.values["name"] = "Typed";
    withNew["contact"]![2]!.deleted = true;
    expect(buildInlinePayload(specs, initial, withNew).body).toEqual({});
  });

  it("will not send a delete the viewer may not make", () => {
    const locked = [spec({ can_delete: false })];
    const now = structuredClone(initialInlines(locked));
    now["contact"]![1]!.deleted = true;
    expect(buildInlinePayload(locked, initialInlines(locked), now).body).toEqual({});
  });

  it("a filled-in new row is sent whole; its position is remembered for the server's errors", () => {
    const now = clone();
    const added = blankRow(specs[0]!);
    added.values["name"] = "Carol";
    now["contact"]!.push(added);
    now["contact"]![0]!.values["name"] = "Beatrice O.";
    const { body, sent } = buildInlinePayload(specs, initial, now);
    expect(body["contact"]).toEqual([{ id: 7, name: "Beatrice O." }, { name: "Carol", phone: null }]);
    expect(sent["contact"]).toEqual(["row:7", added.key]);
  });
});

describe("a 422 about inline rows", () => {
  const error = (fields: Record<string, string[]>) =>
    new ApiError({ status: 422, code: "validation_failed", message: "Fix.", fields });

  it("lands on the row by its position in what was sent, under the cell or on the row", () => {
    const sent = { contact: ["row:7", "new:3"] };
    const { errors, unplaced } = sortInlineErrors(error({ "inlines.contact.1.name": ["Required."], "inlines.contact.0": ["Not yours."] }), sent);
    expect(errors.byRow["new:3"]).toEqual({ byField: { name: ["Required."] }, row: [] });
    expect(errors.byRow["row:7"]).toEqual({ byField: {}, row: ["Not yours."] });
    expect(unplaced).toEqual([]);
  });

  it("never drops an error it cannot place", () => {
    const { unplaced } = sortInlineErrors(error({ "inlines.contact.5.name": ["Required."], "inlines.other.0": ["No."] }), { contact: ["row:7"] });
    expect(unplaced).toEqual(["inlines.contact.5.name: Required.", "inlines.other.0: No."]);
  });
});

describe("what the server said about a cell with no input", () => {
  it("is a sentence for the row's own line, under the column's label; a name the child does not have is still said", () => {
    const withPhoto = spec({ fields: [...spec().fields, schemaField("photo", "image", "image", { required: true })] });
    const sentences = undrawnFieldErrors(withPhoto, { photo: ["This field is required."], ghost: ["Nope.", "Never."], name: ["Taken."] }, new Set(["name"]));
    expect(sentences).toEqual(["Photo: This field is required.", "ghost: Nope. Never."]);
  });

  it("is nothing when every cell it names shows its own error", () => {
    expect(undrawnFieldErrors(spec(), { name: ["Taken."] }, new Set(["name", "phone"]))).toEqual([]);
  });
});
