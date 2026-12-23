import { describe, expect, it } from "vitest";

/**
 * House rules that are cheap to break by accident and expensive to find later, checked against the source itself.
 * `branding.brand_color` can override `--primary`, so it is a fill colour (a button, a ring) whose text is the paired
 * `--primary-foreground`, never a text colour on a surface: it can lose contrast there.
 */
const sources = import.meta.glob("/src/**/*.{ts,tsx,css}", { query: "?raw", import: "default", eager: true }) as Record<string, string>;
const app = Object.entries(sources).filter(([path]) => !path.includes("/__tests__/") && !/\.test\.tsx?$/.test(path));

describe("--primary is never a text colour", () => {
  it("finds the sources it is meant to check", () => {
    expect(app.length).toBeGreaterThan(50);
  });

  it("no component writes `text-primary`: primary is a fill (a button, a ring, a dot) with its own foreground", () => {
    const offenders = app.filter(([, source]) => /(?<![\w-])text-primary(?![\w-])/.test(source)).map(([path]) => path);
    expect(offenders).toEqual([]);
  });
});
