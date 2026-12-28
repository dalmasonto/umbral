import { describe, expect, it } from "vitest";
import { BootstrapError, readBootstrap } from "../bootstrap";

function docWith(meta: string): Document {
  return new DOMParser().parseFromString(`<!doctype html><head>${meta}</head><body></body>`, "text/html");
}

const tag = (json: string) => `<meta name="umbral-admin" content="${json.replaceAll('"', "&quot;")}">`;

describe("readBootstrap", () => {
  it("reads the three bases, strips trailing slashes, and reads optional siteTitle", () => {
    const doc = docWith(
      tag('{"adminBase":"/staff/","appBase":"/staff","apiBase":"/staff/api","siteTitle":"Acme"}'),
    );
    expect(readBootstrap(doc)).toEqual({
      adminBase: "/staff",
      appBase: "/staff",
      apiBase: "/staff/api",
      siteTitle: "Acme",
    });
  });

  it("omits siteTitle when absent or empty", () => {
    const doc = docWith(tag('{"adminBase":"/staff","appBase":"/staff","apiBase":"/staff/api","siteTitle":""}'));
    expect(readBootstrap(doc)).toEqual({
      adminBase: "/staff",
      appBase: "/staff",
      apiBase: "/staff/api",
    });
  });

  it("keeps an empty appBase when the SPA is served at the root", () => {
    const doc = docWith(tag('{"adminBase":"/admin","appBase":"/","apiBase":"/admin/api"}'));
    expect(readBootstrap(doc).appBase).toBe("");
  });

  it("fails loudly when the tag is missing", () => {
    expect(() => readBootstrap(docWith(""))).toThrow(BootstrapError);
  });

  it("fails loudly on invalid JSON", () => {
    expect(() => readBootstrap(docWith(tag("{nope")))).toThrow(/not valid JSON/);
  });

  it("fails loudly when a field is missing", () => {
    expect(() => readBootstrap(docWith(tag('{"adminBase":"/admin","appBase":"/admin"}')))).toThrow(
      /"apiBase"/,
    );
  });
});
