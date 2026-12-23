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

describe("what the audit and system fixtures pin that the SPA relies on", () => {
  type Entry = { after_unavailable: boolean; erased: boolean; actor: unknown; changes: Array<Record<string, unknown>>; fields: string[] };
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

  it("a secret field is `{field, redacted: true}` and carries no value", () => {
    const withheld = entry("audit.detail_after_unavailable").changes.find((change) => "redacted" in change)!;
    expect(withheld).toEqual({ field: expect.any(String), redacted: true });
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
