import { locate } from "@/features/records/fields/code-tools";

/** What a JSON text is, for the status line under the editor and for deciding whether Save may go ahead. */
export type JsonStatus =
  | { valid: true; summary: string; value: unknown }
  | { valid: false; message: string; line: number | null; column: number | null };

const plural = (count: number, one: string, many: string) => `${count} ${count === 1 ? one : many}`;

/** "5 keys", "3 items", or the scalar's type for a bare value. */
export function summarize(value: unknown): string {
  if (Array.isArray(value)) return plural(value.length, "item", "items");
  if (value !== null && typeof value === "object") return plural(Object.keys(value).length, "key", "keys");
  return value === null ? "null" : typeof value;
}

/**
 * Where a `JSON.parse` error is, when the engine says: newer engines give `(line 3 column 4)`, older ones only
 * `at position 42`, which is turned into a line and column here. The parenthetical is stripped from the message
 * so the line and column are shown once, by us.
 */
function describeError(text: string, raw: string): { message: string; line: number | null; column: number | null } {
  const both = /\(line (\d+) column (\d+)\)/i.exec(raw);
  const message = raw.replace(/\s*\(line \d+ column \d+\)/i, "").replace(/\s+in JSON at position \d+/i, "").replace(/\s+at position \d+/i, "");
  if (both) return { message, line: Number(both[1]), column: Number(both[2]) };
  const position = /position (\d+)/i.exec(raw);
  if (position) return { message, ...locate(text, Number(position[1])) };
  return { message, line: null, column: null };
}

export function inspectJson(text: string): JsonStatus {
  if (text.trim() === "") return { valid: true, summary: "Empty", value: undefined };
  try {
    const value: unknown = JSON.parse(text);
    return { valid: true, summary: summarize(value), value };
  } catch (error) {
    return { valid: false, ...describeError(text, error instanceof Error ? error.message : "could not parse") };
  }
}

/** Re-indent valid JSON with two spaces; text that does not parse is returned unchanged (nothing is guessed at). */
export function formatJson(text: string): string {
  const status = inspectJson(text);
  return status.valid && status.value !== undefined ? JSON.stringify(status.value, null, 2) : text;
}
