/**
 * A tiny strict runtime checker for the Data API's contract fixtures (`src/__contracts__/*.json`, written by the
 * server's own generator from real responses). A TypeScript interface is erased at runtime, so it cannot tell a
 * fixture that has an extra field, a missing field or a value outside an enum from one that matches: this can.
 *
 * Strictness is the point. An UNKNOWN key is a problem (the server started sending something the SPA does not know
 * about), a MISSING required key is a problem (the SPA reads something the server no longer sends), and so is a value of
 * the wrong type or outside an enum. `obj<T>` is generic over the SPA's own type so that adding a key to the type fails
 * the build until the checker for it is updated: the two cannot drift apart silently.
 * (Under `__tests__`, so it is not an input to the embedded-dist staleness hash.)
 */
export type Problems = string[];
export type Check = (value: unknown, path: string, out: Problems) => void;

const kindOf = (value: unknown): string => (value === null ? "null" : Array.isArray(value) ? "array" : typeof value);
const show = (value: unknown): string => (typeof value === "string" ? JSON.stringify(value) : kindOf(value) === "object" || kindOf(value) === "array" ? kindOf(value) : String(value));

export const str: Check = (value, path, out) => {
  if (typeof value !== "string") out.push(`${path}: expected a string, got ${show(value)}`);
};
export const num: Check = (value, path, out) => {
  if (typeof value !== "number" || !Number.isFinite(value)) out.push(`${path}: expected a number, got ${show(value)}`);
};
export const bool: Check = (value, path, out) => {
  if (typeof value !== "boolean") out.push(`${path}: expected a boolean, got ${show(value)}`);
};
export const nul: Check = (value, path, out) => {
  if (value !== null) out.push(`${path}: expected null, got ${show(value)}`);
};
/** Anything at all: the SPA treats the value as opaque (a record's cell, a default). */
export const any: Check = () => undefined;

/** One of these exact values (an enum). */
export const lit =
  (...allowed: Array<string | number | boolean>): Check =>
  (value, path, out) => {
    if (!allowed.includes(value as never)) out.push(`${path}: ${show(value)} is not one of ${allowed.map((v) => JSON.stringify(v)).join(", ")}`);
  };

/** The keys of an enum written as a record, so TypeScript fails the build when the union gains a member nobody listed. */
export const members = <T extends string>(record: Record<T, true>): Check => lit(...(Object.keys(record) as T[]));

export const nullable =
  (inner: Check): Check =>
  (value, path, out) => {
    if (value !== null) inner(value, path, out);
  };

export const arr =
  (inner: Check): Check =>
  (value, path, out) => {
    if (!Array.isArray(value)) return void out.push(`${path}: expected an array, got ${show(value)}`);
    value.forEach((item, index) => inner(item, `${path}[${index}]`, out));
  };

/** An object whose keys are data (a table name, a primary key), every value checked the same way. */
export const dict =
  (inner: Check): Check =>
  (value, path, out) => {
    if (kindOf(value) !== "object") return void out.push(`${path}: expected an object, got ${show(value)}`);
    for (const [key, item] of Object.entries(value as Record<string, unknown>)) inner(item, `${path}.${key}`, out);
  };

/** Any of these, for a value whose type is a union without a tag (an id is a number or a string). */
export const either =
  (...alternatives: Check[]): Check =>
  (value, path, out) => {
    for (const alternative of alternatives) {
      const scratch: Problems = [];
      alternative(value, path, scratch);
      if (scratch.length === 0) return;
    }
    out.push(`${path}: ${show(value)} matches none of the ${alternatives.length} allowed shapes`);
  };

/**
 * An object with exactly these keys. `shape` must name EVERY key of `T` (a missing one is a type error); the keys in
 * `optional` may be absent from the value (it is the type's `?`), every other key must be present.
 */
export function obj<T extends object>(shape: { [K in keyof T]-?: Check }, optional: ReadonlyArray<keyof T> = []): Check {
  const known = shape as Record<string, Check>;
  const mayBeAbsent = new Set<string>(optional as readonly string[]);
  return (value, path, out) => {
    if (kindOf(value) !== "object") return void out.push(`${path}: expected an object, got ${show(value)}`);
    const record = value as Record<string, unknown>;
    for (const key of Object.keys(record)) if (!(key in known)) out.push(`${path}.${key}: unknown field (the server sends it, the SPA's type does not name it)`);
    for (const [key, check] of Object.entries(known)) {
      if (!(key in record)) {
        if (!mayBeAbsent.has(key)) out.push(`${path}.${key}: missing (the SPA reads it, the server did not send it)`);
        continue;
      }
      check(record[key], `${path}.${key}`, out);
    }
  };
}

/** A union tagged by one key (`kind`): the tag picks the checker, and an unknown tag is a problem of its own. */
export const tagged =
  (tag: string, variants: Record<string, Check>): Check =>
  (value, path, out) => {
    if (kindOf(value) !== "object") return void out.push(`${path}: expected an object, got ${show(value)}`);
    const name = (value as Record<string, unknown>)[tag];
    const variant = typeof name === "string" ? variants[name] : undefined;
    if (!variant) return void out.push(`${path}.${tag}: ${show(name)} is not one of ${Object.keys(variants).join(", ")}`);
    variant(value, path, out);
  };

/** Run a checker over a value; the problems, each starting with where. Empty means it matches. */
export function problemsOf(check: Check, value: unknown, root = "$"): Problems {
  const out: Problems = [];
  check(value, root, out);
  return out;
}
