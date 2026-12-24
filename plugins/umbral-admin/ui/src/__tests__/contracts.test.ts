/**
 * The Data API's contract fixtures, read as the SPA reads them. `src/__contracts__/*.json` are REAL responses written
 * by the server's own generator (`{ request, status, body }`), so this is the one place where the SPA's types meet
 * what the server actually serializes. A fixture with a field the SPA does not name, one missing a field the SPA
 * reads, a value outside an enum, or a status the SPA does not expect fails here, before it fails a user.
 *
 * Every fixture must have a consumer below and every consumer a fixture: a new fixture nobody reads, or a consumer
 * whose fixture was deleted, is a failure and not a silent pass.
 */
import { describe, expect, it } from "vitest";
import { problemsOf, type Check } from "@/__tests__/contract";
import * as shape from "@/__tests__/contract-schemas";
import { fixture, fixtureNames } from "@/__tests__/fixtures";

const files = fixtureNames();

/** fixture name → what the SPA expects of its body (and the status it expects it under). */
const CONSUMERS: Record<string, { status: number; check: Check }> = {
  "action.run": { status: 200, check: shape.runActionResponse },
  "action.run_all_matching": { status: 200, check: shape.runActionResponse },
  "action.run_refused": { status: 422, check: shape.errorEnvelope },
  "audit.detail": { status: 200, check: shape.auditEntry },
  "audit.detail_after_unavailable": { status: 200, check: shape.auditEntry },
  "audit.detail_created": { status: 200, check: shape.auditEntry },
  "audit.detail_erased": { status: 200, check: shape.auditEntry },
  "audit.detail_unattributed": { status: 200, check: shape.auditEntry },
  "audit.detail_withheld": { status: 200, check: shape.auditEntry },
  "audit.forbidden": { status: 403, check: shape.errorEnvelope },
  "audit.list": { status: 200, check: shape.auditList },
  "audit.no_actor": { status: 200, check: shape.auditList },
  "audit.not_found": { status: 404, check: shape.errorEnvelope },
  "audit.refused": { status: 422, check: shape.errorEnvelope },
  "bootstrap.anonymous": { status: 401, check: shape.errorEnvelope },
  "bootstrap.signed_in": { status: 200, check: shape.bootstrap },
  "dashboard.catalog": { status: 200, check: shape.dashboardCatalog },
  "dashboard.catalog_arranged": { status: 200, check: shape.dashboardCatalog },
  "dashboard.data": { status: 200, check: shape.widgetData },
  "dashboard.days": { status: 200, check: shape.widgetData },
  "dashboard.widget_bar_horizontal": { status: 200, check: shape.widgetData },
  "dashboard.widget_card_href": { status: 200, check: shape.widgetData },
  "dashboard.widget_card_uncountable": { status: 200, check: shape.widgetData },
  "dashboard.widget_card_unreadable": { status: 200, check: shape.widgetData },
  "dashboard.widget_feed_no_actor": { status: 200, check: shape.widgetData },
  "dashboard.widget_line_area": { status: 200, check: shape.widgetData },
  "dashboard.widget_radial_error": { status: 200, check: shape.widgetData },
  "dashboard.widget_radial_ok": { status: 200, check: shape.widgetData },
  "dashboard.widget_radial_warning": { status: 200, check: shape.widgetData },
  "dashboard.widget_table_label": { status: 200, check: shape.widgetData },
  "dashboard.days_one_day": { status: 200, check: shape.widgetData },
  "dashboard.days_refused": { status: 422, check: shape.errorEnvelope },
  "dashboard.layout_refused": { status: 422, check: shape.errorEnvelope },
  "dashboard.layout_section_refused": { status: 422, check: shape.errorEnvelope },
  "dashboard.layout_saved": { status: 200, check: shape.layoutSaved },
  "dashboard.window": { status: 200, check: shape.widgetData },
  "dashboard.window_refused": { status: 422, check: shape.errorEnvelope },
  "error.conflict": { status: 409, check: shape.errorEnvelope },
  "error.csrf_failed": { status: 403, check: shape.errorEnvelope },
  "error.forbidden": { status: 403, check: shape.errorEnvelope },
  history: { status: 200, check: shape.history },
  "list.filtered": { status: 200, check: shape.listResponse },
  "list.page_1": { status: 200, check: shape.listResponse },
  "list.page_2": { status: 200, check: shape.listResponse },
  "list.unknown_filter": { status: 422, check: shape.errorEnvelope },
  nav: { status: 200, check: shape.nav },
  options: { status: 200, check: shape.relationOptions },
  "options.resolve": { status: 200, check: shape.relationResolved },
  "record.create": { status: 201, check: shape.recordDoc },
  "prefs.updated": { status: 200, check: shape.prefs },
  "prefs.refused": { status: 422, check: shape.errorEnvelope },
  "record.file_created": { status: 201, check: shape.recordDocWithFiles("avatar", "badge") },
  "record.file_descriptor": { status: 200, check: shape.recordDocWithFiles("avatar", "badge") },
  "record.file_link": { status: 200, check: shape.recordDocWithFileValues("avatar", "badge") },
  "record.file_invalid": { status: 200, check: shape.recordDocWithFileValues("avatar", "badge") },
  "record.link_refused": { status: 422, check: shape.errorEnvelope },
  "record.inline_files": { status: 200, check: shape.recordDocWithInlineFiles("cfolderfile", "file") },
  "record.inline_file_created": { status: 201, check: shape.recordDocWithInlineFiles("cfolderfile", "file") },
  "record.inline_file_refused": { status: 422, check: shape.errorEnvelope },
  "schema.audited_model": { status: 200, check: shape.modelSchema },
  "record.file_required": { status: 422, check: shape.errorEnvelope },
  "record.password_created": { status: 201, check: shape.recordDoc },
  "record.password_updated": { status: 200, check: shape.recordDoc },
  "record.password_weak": { status: 422, check: shape.errorEnvelope },
  "record.password_mismatch": { status: 422, check: shape.errorEnvelope },
  "record.upload_refused": { status: 422, check: shape.errorEnvelope },
  "record.upload_type_refused": { status: 422, check: shape.errorEnvelope },
  "schema.file_field": { status: 200, check: shape.modelSchema },
  "schema.password_field": { status: 200, check: shape.modelSchema },
  "upload.editor_image": { status: 201, check: shape.uploadedFile },
  "record.create_invalid": { status: 422, check: shape.errorEnvelope },
  "record.detail": { status: 200, check: shape.recordDoc },
  "record.not_found": { status: 404, check: shape.errorEnvelope },
  "record.update": { status: 200, check: shape.recordDoc },
  "schema.cpost": { status: 200, check: shape.modelSchema },
  "schema.graph": { status: 200, check: shape.schemaGraph },
  "schema.model_ctpost": { status: 200, check: shape.schemaModel },
  "schema.views": { status: 200, check: shape.schemaViews },
  "search.results": { status: 200, check: shape.searchResponse },
  "search.too_short": { status: 200, check: shape.searchResponse },
  "system.databases": { status: 200, check: shape.systemDatabases },
  "system.forbidden": { status: 403, check: shape.errorEnvelope },
  "system.migrations": { status: 200, check: shape.systemMigrations },
  "system.plugins": { status: 200, check: shape.systemPlugins },
  // No screen reads the per-model TypeScript yet: this pins the server's shape for when one does.
  "typescript.ctpost": { status: 200, check: shape.modelTypescript },
  "views.forbidden": { status: 403, check: shape.errorEnvelope },
  "views.not_found": { status: 404, check: shape.errorEnvelope },
  "views.sales": { status: 200, check: shape.customView },
};

describe("the contract fixtures", () => {
  it("exist: an empty directory would make every other test here pass by testing nothing", () => {
    expect(files.length, "no fixtures under src/__contracts__: merge feat/admin-api, which carries them").toBeGreaterThan(0);
  });

  it("each has a consumer here, and each consumer has a fixture", () => {
    expect(files.filter((name) => !(name in CONSUMERS)), "fixtures nothing in the SPA reads").toEqual([]);
    expect(Object.keys(CONSUMERS).filter((name) => !files.includes(name)), "consumers whose fixture is gone").toEqual([]);
  });

  describe.each(Object.entries(CONSUMERS).filter(([name]) => files.includes(name)))("%s", (name, expected) => {
    it(`is a ${expected.status} the SPA reads, field for field`, () => {
      const loaded = fixture(name);
      expect(loaded.status).toBe(expected.status);
      expect(problemsOf(expected.check, loaded.body)).toEqual([]);
    });
  });
});

describe("the checker bites", () => {
  // Each of these changes a REAL fixture one way and expects the SPA's checker to say so. Without them, a checker that
  // passed everything would also pass the fixtures above.
  const signedIn = () => fixture("bootstrap.signed_in").body as Record<string, unknown> & { prefs: Record<string, unknown> };

  it("names a field the server sends and the SPA's type does not", () => {
    const body = signedIn();
    body["surprise"] = 1;
    expect(problemsOf(shape.bootstrap, body)).toEqual([expect.stringContaining("$.surprise: unknown field")]);
  });

  it("names a field the SPA reads and the server did not send", () => {
    const body = signedIn();
    delete body["capabilities"];
    expect(problemsOf(shape.bootstrap, body)).toEqual([expect.stringContaining("$.capabilities: missing")]);
  });

  it("names a value outside an enum, and a value of the wrong type", () => {
    const body = signedIn();
    body.prefs["theme"] = "blue";
    body.prefs["sidebar_collapsed"] = "yes";
    expect(problemsOf(shape.bootstrap, body)).toEqual([
      expect.stringContaining('$.prefs.theme: "blue" is not one of'),
      expect.stringContaining("$.prefs.sidebar_collapsed: expected a boolean"),
    ]);
  });

  it("names a payload kind the SPA cannot draw, instead of passing it", () => {
    const body = fixture("dashboard.data").body as { payload: { kind: string } };
    body.payload.kind = "sankey";
    expect(problemsOf(shape.widgetData, body)).toEqual(expect.arrayContaining([expect.stringContaining("$.payload.kind")]));
  });

  it("a key the type marks optional may be absent without being a missing field", () => {
    const body = fixture("record.detail").body as { inlines?: unknown };
    delete body.inlines;
    expect(problemsOf(shape.recordDoc, body)).toEqual([]);
  });

  it("a read's file may have no known size and an upload's may not: the two descriptors differ on exactly that", () => {
    const read = fixture("record.file_descriptor").body as { record: { avatar: { size: number | null } } };
    expect(read.record.avatar.size, "the fixture is the case itself: a file stored before the storage plugin was installed").toBeNull();
    expect(problemsOf(shape.recordDocWithFiles("avatar", "badge"), read)).toEqual([]);

    const upload = fixture("upload.editor_image").body as { size: number | null };
    expect(problemsOf(shape.uploadedFile, upload)).toEqual([]);
    upload.size = null;
    expect(problemsOf(shape.uploadedFile, upload)).toEqual([expect.stringContaining("$.size: expected a number")]);
  });

  it("a file column named in a record check is held to the descriptor: a read whose file lost a key is named", () => {
    const body = fixture("record.file_descriptor").body as { record: { avatar: Record<string, unknown> } };
    delete body.record.avatar["filename"];
    expect(problemsOf(shape.recordDocWithFiles("avatar", "badge"), body)).toEqual([expect.stringContaining("$.record.avatar.filename: missing")]);
  });
});

describe("what the fixtures pin that the SPA relies on", () => {
  it("a saved layout: `span` is the size in force and differs from `default_span` for a widget that was resized", () => {
    const entries = fixture("dashboard.catalog_arranged").body as Array<{ key: string; span: unknown; default_span: unknown }>;
    expect(entries.some((entry) => JSON.stringify(entry.span) !== JSON.stringify(entry.default_span))).toBe(true);
    // An unsaved one reports the same size twice.
    const plain = fixture("dashboard.catalog").body as Array<{ span: unknown; default_span: unknown }>;
    expect(plain.every((entry) => JSON.stringify(entry.span) === JSON.stringify(entry.default_span))).toBe(true);
  });

  it("a one-day pick is valid: the same day is both ends, asked and answered", () => {
    const one = fixture("dashboard.days_one_day");
    const query = new URL(one.request.replace(/^GET /, "http://x")).searchParams;
    expect(query.get("start")).toBe(query.get("end"));
    const range = (one.body as { filters: Array<{ active_start: string; active_end: string }> }).filters[0]!;
    expect(range.active_start).toBe(range.active_end);
    expect(range.active_start).toBe(query.get("start"));
  });

  it("a time window comes back as instants with an offset, which is what the control shows", () => {
    const filters = (fixture("dashboard.window").body as { filters: Array<{ active_start: string; active_end: string }> }).filters;
    for (const value of [filters[0]!.active_start, filters[0]!.active_end]) {
      expect(value).toMatch(/^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(\.\d+)?(Z|[+-]\d{2}:\d{2})$/);
      expect(Number.isNaN(new Date(value).getTime())).toBe(false);
    }
  });

  it("a refused window or day is a 422 keyed `start` and/or `end`, and a refused layout is keyed `layout[i]`", () => {
    for (const name of ["dashboard.window_refused", "dashboard.days_refused"]) {
      const keys = Object.keys((fixture(name).body as { error: { fields: object } }).error.fields);
      expect(keys.length, name).toBeGreaterThan(0);
      expect(keys.every((key) => key === "start" || key === "end"), name).toBe(true);
    }
    const layout = Object.keys((fixture("dashboard.layout_refused").body as { error: { fields: object } }).error.fields);
    expect(layout.every((key) => /^layout\[\d+\]$/.test(key))).toBe(true);
  });

  it("every error is the same envelope: a snake_case code and a message, and 422 alone carries fields", () => {
    for (const name of fixtureNames().filter((n) => fixture(n).status >= 400)) {
      const { error } = fixture(name).body as { error: { code: string; message: string; fields?: object } };
      expect(error.code, name).toMatch(/^[a-z][a-z_]*$/);
      expect(error.message.length, name).toBeGreaterThan(0);
      if (fixture(name).status !== 422) expect(error.fields, name).toBeUndefined();
    }
  });
});

describe("what the file and label fixtures pin that the SPA relies on", () => {
  /** Every `url` and `thumbnail_url` in a fixture body, wherever it sits (a record's value, an `uploaded` descriptor, the editor's answer). */
  const urlsIn = (value: unknown): string[] =>
    Array.isArray(value)
      ? value.flatMap(urlsIn)
      : value !== null && typeof value === "object"
        ? Object.entries(value).flatMap(([key, item]) => ((key === "url" || key === "thumbnail_url") && typeof item === "string" ? [item] : urlsIn(item)))
        : [];

  /** A path on this origin, under the admin's files route, with an expiry and a signature: the shape a stored file's address has. */
  const signedSameOrigin = (url: string) => /^\/admin\/api\/files\/[^?]+\?exp=[^&]+&sig=.+$/.test(url) && !/^[a-z][a-z0-9+.-]*:|^\/\//i.test(url);

  it("a stored file's address is a signed path on this origin, never another site's: the policy would block a picture from one", () => {
    for (const name of ["record.file_descriptor", "record.file_created", "upload.editor_image"]) {
      const urls = urlsIn(fixture(name).body);
      expect(urls.length, `${name} carries a url`).toBeGreaterThan(0);
      for (const url of urls) expect(signedSameOrigin(url), `${name}: ${url}`).toBe(true);
    }
  });

  it("the address check refuses another site's, a protocol-relative one, an unsigned one and an unexpiring one", () => {
    for (const bad of ["https://cdn.test/uploads/ada.png", "//cdn.test/uploads/ada.png", "/admin/api/files/uploads/ada.png", "/admin/api/files/uploads/ada.png?sig=abc", "/media/uploads/ada.png?exp=1&sig=abc"]) {
      expect(signedSameOrigin(bad), bad).toBe(false);
    }
    expect(signedSameOrigin("/admin/api/files/uploads/ada.png?exp=1800&sig=abc")).toBe(true);
  });

  /** What a link descriptor must be for the SPA to draw it as an anchor and never a picture: an https address, and the host the server read from it, lower-cased and in its ASCII form. */
  const linkProblems = (link: { url: string; host: string }): string[] => {
    const out: string[] = [];
    if (!link.url.startsWith("https://")) out.push(`url is not https: ${link.url}`);
    try {
      if (new URL(link.url).host !== link.host) out.push(`host ${link.host} is not the address's own host ${new URL(link.url).host}`);
    } catch {
      out.push(`url does not parse: ${link.url}`);
    }
    if (link.host !== link.host.toLowerCase() || /[^\x00-\x7f]/.test(link.host)) out.push(`host is not lower-cased ASCII: ${link.host}`);
    return out;
  };

  /** Every `{ kind: "link" }` object anywhere in a fixture body, with where it was found. */
  const linksIn = (value: unknown, path = "$"): Array<{ at: string; link: { url: string; host: string } }> =>
    Array.isArray(value)
      ? value.flatMap((item, index) => linksIn(item, `${path}[${index}]`))
      : value !== null && typeof value === "object"
        ? (value as { kind?: unknown }).kind === "link"
          ? [{ at: path, link: value as { url: string; host: string } }]
          : Object.entries(value).flatMap(([key, item]) => linksIn(item, `${path}.${key}`))
        : [];

  it("a link is an https address with the host the server read from it, lower-cased and ASCII, wherever a column carries one", () => {
    let found = 0;
    for (const name of ["record.file_link", "record.inline_files", "record.inline_file_created"]) {
      const links = linksIn(fixture(name).body);
      expect(links.length, `${name} carries a link`).toBeGreaterThan(0);
      for (const { at, link } of links) expect(linkProblems(link), `${name} ${at}`).toEqual([]);
      found += links.length;
    }
    expect(found).toBeGreaterThanOrEqual(4);
  });

  it("the link check names an address that is not https, a host that is not the address's own, and a host that is not lower-cased ASCII", () => {
    expect(linkProblems({ url: "http://img.example.com/a.png", host: "img.example.com" })[0]).toMatch(/not https/);
    expect(linkProblems({ url: "https://img.example.com/a.png", host: "cdn.example.com" })[0]).toMatch(/is not the address's own host/);
    expect(linkProblems({ url: "https://Img.Example.com/a.png", host: "Img.Example.com" }).join(" ")).toMatch(/lower-cased ASCII|own host/);
    expect(linkProblems({ url: "https://img.example.com/a.png", host: "img.example.com" })).toEqual([]);
  });

  it("a value that is neither a file nor a link is carried as `invalid` with the text as stored, never as a link, even when it looks like one", () => {
    const record = (fixture("record.file_invalid").body as { record: Record<string, { kind: string; value: string }> }).record;
    expect(record["avatar"]).toEqual({ kind: "invalid", value: "http://img.example.com/hedy.png" });
    expect(record["badge"]!.kind).toBe("invalid");
    expect(linksIn(fixture("record.file_invalid").body)).toEqual([]);
  });

  it("the three file shapes are all in the inline fixture, so the list cell is read against each", () => {
    const rows = (fixture("record.inline_files").body as { inlines: Array<{ rows: Array<{ file: { kind?: string; key?: string } }> }> }).inlines[0]!.rows;
    expect(rows.map((row) => row.file.kind ?? (row.file.key ? "stored" : "?")).sort()).toEqual(["invalid", "link", "stored"]);
  });

  it("the primary key's label is `ID`, as it is drawn in a list header and in the audit trail", () => {
    const schema = fixture("schema.cpost").body as { fields: Array<{ name: string; label: string; primary_key: boolean }> };
    expect(schema.fields.find((field) => field.primary_key)!.label).toBe("ID");
    const created = fixture("audit.detail_created").body as { fields: string[]; field_labels: string[] };
    expect(created.field_labels[created.fields.indexOf("id")]).toBe("ID");
  });
});

describe("what the audit and system fixtures pin that the SPA relies on", () => {
  type Entry = { after_unavailable: boolean; erased: boolean; actor: unknown; changes: Array<Record<string, unknown> & { field: string; label: string }>; fields: string[]; field_labels: string[] };
  const entry = (name: string) => fixture(name).body as Entry;

  it("an event whose new values were not recorded has `after` ABSENT on its shown changes, never null", () => {
    const unavailable = entry("audit.detail_after_unavailable");
    expect(unavailable.after_unavailable).toBe(true);
    const shown = unavailable.changes.filter((change) => !("redacted" in change));
    expect(shown.length).toBeGreaterThan(0);
    for (const change of shown) {
      expect("before" in change).toBe(true);
      expect("after" in change).toBe(false);
    }
    // And no ordinary event says so.
    for (const name of ["audit.detail", "audit.detail_created", "audit.detail_unattributed", "audit.detail_withheld"]) expect(entry(name).after_unavailable, name).toBe(false);
  });

  it("an erased event has no fields and no flag: erasure wins", () => {
    const erased = entry("audit.detail_erased");
    expect(erased.erased).toBe(true);
    expect(erased.after_unavailable).toBe(false);
    expect(erased.changes).toEqual([]);
    expect(erased.fields).toEqual([]);
  });

  it("a secret field is `{field, label, redacted: true}` and carries no value", () => {
    const withheld = entry("audit.detail_after_unavailable").changes.find((change) => "redacted" in change)!;
    // Exact: a `before` or an `after` on a secret field would be a leak, so any key beyond these three fails this.
    expect(withheld).toEqual({ field: expect.any(String), label: expect.any(String), redacted: true });
  });

  /** What is wrong with an event's labels: not one per field, or a change that carries another field's label. */
  const labelProblems = (event: Pick<Entry, "fields" | "field_labels" | "changes">): string[] => [
    ...(event.field_labels.length === event.fields.length ? [] : [`${event.field_labels.length} labels for ${event.fields.length} fields`]),
    ...event.changes.filter((change) => change.label !== event.field_labels[event.fields.indexOf(change.field)]).map((change) => `${change.field} is labelled "${change.label}"`),
  ];

  it("every event names its fields by label, in the same order as `fields`, and each change carries the label of its own field", () => {
    const rows = (fixture("audit.list").body as { rows: Array<{ fields: string[]; field_labels: string[] }> }).rows;
    expect(rows.length).toBeGreaterThan(0);
    for (const row of rows) expect(row.field_labels).toHaveLength(row.fields.length);

    const details = files.filter((file) => file.startsWith("audit.detail"));
    expect(details.length).toBeGreaterThan(0);
    for (const name of details) expect(labelProblems(entry(name)), name).toEqual([]);
  });

  it("the label check names a count that does not match and a change that carries another field's label", () => {
    const created = entry("audit.detail_created");
    expect(labelProblems({ ...created, field_labels: created.field_labels.slice(1) })[0]).toMatch(/labels for \d+ fields/);
    const swapped = { ...created, field_labels: [...created.field_labels].reverse() };
    expect(labelProblems(swapped).join(" ")).toMatch(/is labelled/);
  });

  it("an event with nobody signed in has a null actor, and the no_actor list is all of them", () => {
    expect(entry("audit.detail_unattributed").actor).toBeNull();
    const rows = (fixture("audit.no_actor").body as { rows: Array<{ actor: unknown }> }).rows;
    expect(rows.length).toBeGreaterThan(0);
    expect(rows.every((row) => row.actor === null)).toBe(true);
  });

  it("a refused audit request names every refused parameter in one answer", () => {
    const fields = Object.keys((fixture("audit.refused").body as { error: { fields: object } }).error.fields).sort();
    expect(fields).toEqual(["actor", "no_actor", "start"]);
  });

  it("the system plugins name each model's target, so a trail table is never a dead link: the core audit trail is `audit`, another trail table `none`", () => {
    const plugins = (fixture("system.plugins").body as { plugins: Array<{ models: Array<{ table: string; target?: string }> }> }).plugins;
    const targets = new Map(plugins.flatMap((plugin) => plugin.models.map((model) => [model.table, model.target] as const)));
    expect(targets.get("umbral_audit")).toBe("audit");
    expect(targets.get("admin_audit_log")).toBe("none");
    // Every model reference on the screen says where it goes: none is left to a table-name guess.
    expect([...targets.values()].every((value) => value === "model" || value === "audit" || value === "none")).toBe(true);
  });
});
