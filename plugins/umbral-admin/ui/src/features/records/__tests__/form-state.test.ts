import { describe, expect, it } from "vitest";
import { modelSchema, schemaField } from "@/__tests__/harness";
import { ApiError } from "@/lib/api";
import type { ModelSchema, RecordDoc } from "@/lib/api-types";
import { buildPayload, changedFields, editableFields, initialValues, readOnlyFields, sortServerErrors } from "@/features/records/form-state";

const schema: ModelSchema = modelSchema({
  password_field: "pw",
  fields: [
    schemaField("id", "integer", "number", { primary_key: true, readonly: true }),
    schemaField("title", "text", "text", { required: true }),
    schemaField("views", "integer", "number"),
    schemaField("subtitle", "text", "text", { nullable: true }),
    schemaField("meta", "json", "json", { nullable: true }),
    schemaField("pw", "text", "text"),
    schemaField("created", "datetime", "datetime-local", { readonly: true }),
    schemaField("source", "text", "text", { in_form: false }),
    schemaField("token", "text", "text", { in_form: false }),
  ],
});

const doc: RecordDoc = {
  table: "post",
  pk: "id",
  soft_delete: false,
  record: { id: 7, title: "Hello", views: 40, subtitle: null, meta: { a: 1 }, created: "2026-12-19T06:12:04Z", source: "web" },
  label: "Hello",
  link: { id: 7, table: "post", label: "Hello" },
  m2m: {},
  reverse: [],
  perms: { view: true, add: true, change: true, delete: true },
  row_actions: ["view", "edit", "delete"],
};

describe("a write-once (noedit) column", () => {
  // `handle` is given a value when the record is made and never again: read-only on a record that exists, an input on the form that makes one.
  const once = modelSchema({
    fields: [
      schemaField("id", "integer", "number", { primary_key: true, readonly: true, readonly_on_create: true }),
      schemaField("handle", "text", "text", { required: true, readonly: true, readonly_on_create: false }),
      schemaField("display", "text", "text"),
      schemaField("stamp", "text", "text", { readonly: true, readonly_on_create: true }),
    ],
  });

  it("is an input on the create form and read-only on the edit form", () => {
    expect(editableFields(once, "create").map((f) => f.name)).toEqual(["handle", "display"]);
    expect(editableFields(once, "edit").map((f) => f.name)).toEqual(["display"]);
    // The default is the edit form, which is what every existing caller means.
    expect(editableFields(once).map((f) => f.name)).toEqual(["display"]);
  });

  it("is sent on create and never on update", () => {
    const blank = initialValues(once, null);
    expect(Object.keys(blank)).toEqual(["handle", "display"]);
    expect(buildPayload(once, blank, { ...blank, handle: "hopper", display: "Grace" }, true).body).toEqual({ handle: "hopper", display: "Grace" });

    const saved = { ...doc, record: { id: 1, handle: "hopper", display: "Grace", stamp: "x" } };
    const opened = initialValues(once, saved);
    expect(Object.keys(opened)).toEqual(["display"]);
    expect(buildPayload(once, opened, { ...opened, display: "Grace H." }, false).body).toEqual({ display: "Grace H." });
  });

  it("an older server that does not send readonly_on_create is read as: the same as readonly", () => {
    const old = modelSchema({
      fields: [schemaField("id", "integer", "number", { primary_key: true, readonly: true }), schemaField("handle", "text", "text", { readonly: true }), schemaField("display", "text", "text")],
    });
    expect(editableFields(old, "create").map((f) => f.name)).toEqual(["display"]);
  });
});

describe("which fields are editable", () => {
  it("excludes the key, read-only and non-form columns, and the password column", () => {
    expect(editableFields(schema).map((f) => f.name)).toEqual(["title", "views", "subtitle", "meta"]);
  });

  it("shows the rest read-only, except what the server withheld", () => {
    // `token` is not in the record: it is a secret column the API never returns.
    expect(readOnlyFields(schema, doc).map((f) => f.name)).toEqual(["created", "source"]);
  });
});

describe("what a form opens with", () => {
  it("is the saved record's values as form values", () => {
    expect(initialValues(schema, doc)).toEqual({ title: "Hello", views: "40", subtitle: "", meta: '{\n  "a": 1\n}' });
  });

  it("is the schema's defaults for a new record", () => {
    const withDefault = { ...schema, fields: schema.fields.map((f) => (f.name === "views" ? { ...f, default: 5 } : f)) };
    expect(initialValues(withDefault, null)).toEqual({ title: "", views: "5", subtitle: "", meta: "" });
  });
});

describe("what gets sent", () => {
  const initial = initialValues(schema, doc);

  it("an existing record sends only what changed, so untouched fields are never rewritten", () => {
    const edited = { ...initial, views: "41" };
    expect(changedFields(editableFields(schema), initial, edited).map((f) => f.name)).toEqual(["views"]);
    expect(buildPayload(schema, initial, edited, false)).toEqual({ body: { views: 41 }, files: {}, errors: {} });
    expect(buildPayload(schema, initial, initial, false)).toEqual({ body: {}, files: {}, errors: {} });
  });

  it("clearing a nullable field sends null, and typing JSON sends it parsed", () => {
    const edited = { ...initial, meta: "", subtitle: "Sub" };
    expect(buildPayload(schema, initial, edited, false).body).toEqual({ meta: null, subtitle: "Sub" });
  });

  it("JSON that does not parse blocks that field and sends nothing for it", () => {
    const { body, errors } = buildPayload(schema, initial, { ...initial, meta: "{oops" }, false);
    expect(body).toEqual({});
    expect(errors.meta?.[0]).toMatch(/^Not valid JSON/);
  });

  it("a new record sends every field that has a value and leaves out what the server should default", () => {
    const blank = initialValues(schema, null);
    const { body } = buildPayload(schema, blank, { ...blank, title: "New" }, true);
    // `views` is required-less but non-null: empty means "leave it out"; `subtitle`/`meta` are nullable: null.
    expect(body).toEqual({ title: "New", subtitle: null, meta: null });
  });
});

describe("a 422", () => {
  const error = (fields: Record<string, string[]>, nonField: string[] = []) =>
    new ApiError({ status: 422, code: "validation_failed", message: "Please fix the errors below.", fields, nonField });

  it("puts a message under its control, and anything else at the top, named", () => {
    const sorted = sortServerErrors(error({ title: ["Required."], mystery: ["Bad."] }, ["Dates overlap."]), editableFields(schema));
    expect(sorted.byField).toEqual({ title: ["Required."] });
    expect(sorted.general).toEqual(["Dates overlap.", "mystery: Bad."]);
  });

  it("never swallows an error that came with no detail", () => {
    expect(sortServerErrors(error({}), editableFields(schema)).general).toEqual(["Please fix the errors below."]);
  });
});

describe("the write-only password", () => {
  const withPassword = (passwordField: string | null, entry = schemaField("password", "text", "password", { write_only: true })) =>
    modelSchema({
      password_field: passwordField,
      fields: [schemaField("id", "integer", "number", { primary_key: true, readonly: true }), schemaField("title", "text", "text"), entry],
    });

  it("is a field of the form, while the stored hash column is not", () => {
    const hashed = modelSchema({
      password_field: "password_hash",
      fields: [
        schemaField("id", "integer", "number", { primary_key: true, readonly: true }),
        schemaField("password_hash", "text", "text"),
        schemaField("password", "text", "password", { write_only: true }),
      ],
    });
    expect(editableFields(hashed).map((f) => f.name)).toEqual(["password"]);
  });

  it("is still a field when the column it stands for has the same name", () => {
    expect(editableFields(withPassword("password")).map((f) => f.name)).toEqual(["title", "password"]);
  });

  it("is never a read-only detail, and is empty when the form opens", () => {
    const record = withPassword("password_hash");
    expect(readOnlyFields(record, { ...doc, record: { id: 1, title: "Hello", password: "$argon2id$leaked" } }).map((f) => f.name)).toEqual([]);
    expect(initialValues(record, doc)).toEqual({ title: "Hello", password: "" });
  });

  it("is in the request only when typed, on create and on edit alike", () => {
    const record = withPassword("password_hash");
    const initial = initialValues(record, doc);
    expect(buildPayload(record, initial, { ...initial, title: "x" }, false).body).toEqual({ title: "x" });
    expect(buildPayload(record, initial, { ...initial, password: "correct horse" }, false).body).toEqual({ password: "correct horse" });
    expect(buildPayload(record, initialValues(record, null), { title: "new", password: "" }, true).body).toEqual({ title: "new" });
    expect(buildPayload(record, initialValues(record, null), { title: "new", password: "correct horse" }, true).body).toEqual({ title: "new", password: "correct horse" });
  });
});
