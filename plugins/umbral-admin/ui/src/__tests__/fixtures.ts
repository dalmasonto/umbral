/**
 * The Data API's contract fixtures (`src/__contracts__/*.json`: `{ request, status, body }`, real responses written by
 * the server's own generator), loaded through Vite so they work in any test environment.
 * (Under `__tests__`, so it is not an input to the embedded-dist staleness hash.)
 */
export interface Fixture {
  /** What was asked, as the generator describes it: `PUT /admin/api/dashboard/layout (bad entries)`. */
  request: string;
  status: number;
  body: unknown;
}

const modules = import.meta.glob("../__contracts__/*.json", { eager: true, import: "default" }) as Record<string, Fixture>;
const byName = new Map(Object.entries(modules).map(([path, value]) => [path.replace(/^.*\/(.*)\.json$/, "$1"), value]));

/** Every fixture's name (`dashboard.days_one_day`), sorted. */
export const fixtureNames = (): string[] => [...byName.keys()].sort();

/** A fresh copy, so one test changing a body cannot leak into the next. */
export function fixture(name: string): Fixture {
  const found = byName.get(name);
  if (!found) throw new Error(`no contract fixture "${name}" under src/__contracts__`);
  return JSON.parse(JSON.stringify(found)) as Fixture;
}

/** The body of a fixture, typed by the caller (who is saying what the SPA reads it as). */
export const body = <T>(name: string): T => fixture(name).body as T;
