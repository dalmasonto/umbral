import { describe, expect, it } from "vitest";
import { schemaField } from "@/__tests__/harness";
import type { FieldKind, RecordRef, SchemaField } from "@/lib/api-types";
import { emptyFormValue, isGivenLink, sameFormValue, toApiValue, toFormValue } from "@/features/records/field-codecs";
import type { FileDescriptor, FileInvalid, FileLink } from "@/lib/api-types";

const field = (kind: FieldKind, extra: Partial<SchemaField> = {}) => schemaField("f", "text", kind, extra);
const ok = (value: unknown) => ({ ok: true, value });
const ada: RecordRef = { id: 7, table: "authors", label: "Ada" };

describe("numbers", () => {
  it("are text in the form, so '1.' can be typed, and numbers on the wire", () => {
    const f = field("number");
    expect(toFormValue(f, 40)).toBe("40");
    expect(toFormValue(f, null)).toBe("");
    expect(toApiValue(f, "40")).toEqual(ok(40));
    expect(toApiValue(f, "-1.5")).toEqual(ok(-1.5));
  });

  it("empty is null for a nullable field and 'leave it out' for a required one, so the server's default or 422 decides", () => {
    expect(toApiValue(field("number", { nullable: true }), "")).toEqual(ok(null));
    expect(toApiValue(field("number"), "")).toEqual(ok(undefined));
  });

  it("refuses text that is not a number instead of sending NaN", () => {
    expect(toApiValue(field("number"), "12abc")).toEqual({ ok: false, message: "Enter a number." });
  });
});

describe("text", () => {
  it("null shows as empty and empty saves as null only where null is allowed", () => {
    expect(toFormValue(field("text"), null)).toBe("");
    expect(toApiValue(field("text", { nullable: true }), "")).toEqual(ok(null));
    expect(toApiValue(field("text"), "")).toEqual(ok(""));
    expect(toApiValue(field("textarea"), "hello")).toEqual(ok("hello"));
  });

  it("shows a value of an unexpected type as text rather than throwing", () => {
    expect(toFormValue(field("text"), 12)).toBe("12");
    expect(toFormValue(field("text"), { a: 1 })).toBe('{"a":1}');
  });
});

describe("booleans, choices", () => {
  it("keep a boolean a boolean, and null (unknown) distinct from false", () => {
    expect(toFormValue(field("bool"), true)).toBe(true);
    expect(toFormValue(field("bool", { nullable: true }), null)).toBeNull();
    expect(toApiValue(field("bool"), false)).toEqual(ok(false));
  });

  it("give a number choice back as a number, since the control only holds text", () => {
    const f = field("select", { choices: [{ value: 1, label: "Low" }, { value: 2, label: "High" }] });
    expect(toFormValue(f, 2)).toBe("2");
    expect(toApiValue(f, "2")).toEqual(ok(2));
    expect(toApiValue(f, "")).toEqual(ok(undefined));
  });
});

describe("dates and times", () => {
  it("pass a date and a time through as the server wrote them", () => {
    expect(toFormValue(field("date"), "2026-12-19")).toBe("2026-12-19");
    expect(toApiValue(field("date"), "2026-12-19")).toEqual(ok("2026-12-19"));
    expect(toFormValue(field("time"), "09:12:04")).toBe("09:12:04");
  });

  it("show a datetime as the viewer's wall clock and send the same instant back, whatever the zone", () => {
    const f = field("datetime-local", { nullable: true });
    const shown = toFormValue(f, "2026-12-19T06:12:04Z");
    expect(shown).toMatch(/^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}$/);
    const back = toApiValue(f, shown);
    // Seconds are not editable in the control, so what comes back is the same minute.
    expect(back).toEqual(ok(new Date(String(shown)).toISOString()));
    expect(new Date(String((back as { value: string }).value)).getTime()).toBe(new Date("2026-12-19T06:12:00Z").getTime());
  });

  it("refuses a datetime that is not one, and sends null when cleared on a nullable field", () => {
    expect(toApiValue(field("datetime-local"), "tomorrow")).toEqual({ ok: false, message: "Enter a valid date and time." });
    expect(toApiValue(field("datetime-local", { nullable: true }), "")).toEqual(ok(null));
    expect(toFormValue(field("datetime-local"), null)).toBe("");
  });
});

describe("relations", () => {
  const author = field("fk", { relation: { kind: "fk", table: "authors" }, nullable: true });

  it("a foreign key keeps the link the server named and saves as its id", () => {
    expect(toFormValue(author, ada)).toEqual(ada);
    expect(toApiValue(author, ada)).toEqual(ok(7));
    expect(toApiValue(author, null)).toEqual(ok(null));
  });

  it("a bare id from the server becomes an unlabelled link rather than being lost", () => {
    expect(toFormValue(author, 7)).toEqual({ id: 7, table: "authors", label: null });
  });

  it("many-to-many holds links from the record's m2m map and saves as ids; clearing sends []", () => {
    const tags = field("m2m", { relation: { kind: "m2m", table: "tags" } });
    const rust: RecordRef = { id: 1, table: "tags", label: "rust" };
    expect(toFormValue(tags, undefined, [rust])).toEqual([rust]);
    expect(toApiValue(tags, [rust])).toEqual(ok([1]));
    expect(toApiValue(tags, [])).toEqual(ok([]));
  });
});

describe("json", () => {
  it("is pretty text in the form, parsed on the way out, and blocked with a message when it does not parse", () => {
    const f = field("json", { nullable: true });
    expect(toFormValue(f, { a: 1 })).toBe('{\n  "a": 1\n}');
    expect(toApiValue(f, '{"a": 1}')).toEqual(ok({ a: 1 }));
    expect(toApiValue(f, "")).toEqual(ok(null));
    const bad = toApiValue(f, "{oops");
    expect(bad.ok).toBe(false);
    expect((bad as { message: string }).message).toMatch(/^Not valid JSON: /);
  });
});

describe("files", () => {
  it("are shown but never rewritten by a save", () => {
    expect(toApiValue(field("file"), null)).toEqual(ok(undefined));
  });
});

describe("a link in a file or image field", () => {
  const link: FileLink = { kind: "link", url: "https://files.club.example/agreements/a.pdf", host: "files.club.example" };
  const invalid: FileInvalid = { kind: "invalid", value: "/static/old.png" };
  const stored: FileDescriptor = { key: "uploads/ada.png", filename: "ada.png", size: 1, mime: "image/png", preview_kind: "image", url: "/media/ada.png", thumbnail_url: null, language: null, width: null, height: null };

  it("is read as the server sent it, a stored file, a link or a value that is neither, for a file and an image alike", () => {
    for (const kind of ["file", "image"] as const) {
      expect(toFormValue(field(kind), link)).toBe(link);
      expect(toFormValue(field(kind), invalid)).toBe(invalid);
      expect(toFormValue(field(kind), stored)).toBe(stored);
      expect(toFormValue(field(kind), null)).toBeNull();
    }
  });

  it("a link given is the plain string in the body, in place of a file part: the record keeps it as typed", () => {
    expect(toApiValue(field("file"), { link: "https://files.club.example/a.pdf", replaces: null })).toEqual(ok("https://files.club.example/a.pdf"));
    expect(toApiValue(field("image"), { link: "https://cdn.club.example/p.png", replaces: stored })).toEqual(ok("https://cdn.club.example/p.png"));
  });

  it("a saved link, a value that is neither and a stored file are left out of a save: untouched means unchanged", () => {
    expect(toApiValue(field("file"), link)).toEqual(ok(undefined));
    expect(toApiValue(field("file"), invalid)).toEqual(ok(undefined));
    expect(toApiValue(field("file"), stored)).toEqual(ok(undefined));
  });

  it("removing a link, or a value that is neither, clears it: null in the body", () => {
    expect(toApiValue(field("file"), { removed: link })).toEqual(ok(null));
    expect(toApiValue(field("file"), { removed: invalid })).toEqual(ok(null));
  });

  it("is told apart from a chosen file and from a removed one", () => {
    const given = { link: "https://x.example/a", replaces: null };
    expect(isGivenLink(given)).toBe(true);
    expect(isGivenLink(link)).toBe(false);
    expect(isGivenLink({ removed: link })).toBe(false);
    expect(isGivenLink(null)).toBe(false);
  });

  it("is the same thing to the person when it is the same link, value or file, not the same object", () => {
    expect(sameFormValue({ ...link }, link)).toBe(true);
    expect(sameFormValue({ ...link, url: "https://other.example/x" }, link)).toBe(false);
    expect(sameFormValue({ ...invalid }, invalid)).toBe(true);
    expect(sameFormValue({ kind: "invalid", value: "/static/else.png" }, invalid)).toBe(false);
    expect(sameFormValue({ link: "https://a.example/x", replaces: null }, { link: "https://a.example/x", replaces: stored })).toBe(true);
    expect(sameFormValue({ link: "https://a.example/x", replaces: null }, { link: "https://a.example/y", replaces: null })).toBe(false);
    expect(sameFormValue({ removed: link }, { removed: { ...link } })).toBe(true);
    expect(sameFormValue({ removed: link }, { removed: invalid })).toBe(false);
    // A link and a stored file are never the same value, nor is a link the same as one given for the same address that has not been saved.
    expect(sameFormValue(link, stored)).toBe(false);
    expect(sameFormValue(link, { link: link.url, replaces: link })).toBe(false);
  });
});

describe("blank forms", () => {
  it("start from the schema's default, or empty", () => {
    expect(emptyFormValue(field("number", { default: 5 }))).toBe("5");
    expect(emptyFormValue(field("bool", { default: true }))).toBe(true);
    expect(emptyFormValue(field("text"))).toBe("");
    expect(emptyFormValue(field("m2m"))).toEqual([]);
  });
});

describe("telling whether something changed", () => {
  it("compares relations by what they point at, and lists in order", () => {
    expect(sameFormValue(ada, { ...ada, label: "Ada Lovelace" })).toBe(true);
    expect(sameFormValue(ada, { id: 8, table: "authors", label: "Ada" })).toBe(false);
    expect(sameFormValue([ada], [{ ...ada }])).toBe(true);
    expect(sameFormValue([ada], [])).toBe(false);
    expect(sameFormValue("a", "a")).toBe(true);
    expect(sameFormValue("", null)).toBe(false);
  });
});

describe("a write-only password", () => {
  const f = field("password", { write_only: true, nullable: true });

  it("never loads a value, whatever the record holds under the name", () => {
    expect(toFormValue(f, "$argon2id$v=19$leaked")).toBe("");
    expect(toFormValue(f, undefined)).toBe("");
    expect(emptyFormValue(f)).toBe("");
  });

  it("is sent only when something was typed: empty is left out, even for a nullable column, because '' is refused and null would be a clear", () => {
    expect(toApiValue(f, "")).toEqual(ok(undefined));
    expect(toApiValue(f, null)).toEqual(ok(undefined));
    expect(toApiValue(f, "correct horse")).toEqual(ok("correct horse"));
  });

  it("is sent exactly as typed: no trimming, since a password may begin or end with a space", () => {
    expect(toApiValue(f, "  spaced  ")).toEqual(ok("  spaced  "));
  });
});
