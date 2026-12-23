/** What a JSON text is, for the status line under the editor and for deciding whether Save may go ahead. */
export type JsonStatus =
  | { valid: true; summary: string; value: unknown }
  | { valid: false; message: string; line: number | null };

const plural = (count: number, one: string, many: string) => `${count} ${count === 1 ? one : many}`;

/** "5 keys", "3 items", or the scalar's type for a bare value. */
export function summarize(value: unknown): string {
  if (Array.isArray(value)) return plural(value.length, "item", "items");
  if (value !== null && typeof value === "object") return plural(Object.keys(value).length, "key", "keys");
  return value === null ? "null" : typeof value;
}

/** The 1-based line a `JSON.parse` error points at, when the engine says where (`... at position 42` / `line 3 column 5`). */
function errorLine(text: string, message: string): number | null {
  const lineMatch = /line (\d+)/i.exec(message);
  if (lineMatch) return Number(lineMatch[1]);
  const position = /position (\d+)/i.exec(message);
  if (position) return text.slice(0, Number(position[1])).split("\n").length;
  return null;
}

export function inspectJson(text: string): JsonStatus {
  if (text.trim() === "") return { valid: true, summary: "Empty", value: undefined };
  try {
    const value: unknown = JSON.parse(text);
    return { valid: true, summary: summarize(value), value };
  } catch (error) {
    const message = error instanceof Error ? error.message : "could not parse";
    return { valid: false, message, line: errorLine(text, message) };
  }
}

/** Re-indent valid JSON with two spaces; text that does not parse is returned unchanged (nothing is guessed at). */
export function formatJson(text: string): string {
  const status = inspectJson(text);
  return status.valid && status.value !== undefined ? JSON.stringify(status.value, null, 2) : text;
}
