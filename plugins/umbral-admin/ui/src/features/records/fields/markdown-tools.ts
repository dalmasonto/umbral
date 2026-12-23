export type MarkdownFormat = "bold" | "italic" | "code" | "link" | "heading" | "list";

export interface Edit {
  text: string;
  /** The selection after the edit, so the next keystroke goes where the person expects. */
  start: number;
  end: number;
}

const WRAP: Record<"bold" | "italic" | "code", [string, string]> = {
  bold: ["**", "**"],
  italic: ["_", "_"],
  code: ["`", "`"],
};

/** Start of the line `index` is on, and the end of the line `index` is on. */
function lineBounds(text: string, start: number, end: number): [number, number] {
  const from = text.lastIndexOf("\n", start - 1) + 1;
  const newline = text.indexOf("\n", end);
  return [from, newline === -1 ? text.length : newline];
}

/**
 * Apply a toolbar button to the textarea's selection. Wrapping toggles (pressing Bold on bold text unbolds it), and
 * heading/list prefix every selected line. Pure, so the toolbar is tested without a browser.
 */
export function applyMarkdownFormat(text: string, start: number, end: number, format: MarkdownFormat): Edit {
  if (format === "bold" || format === "italic" || format === "code") {
    const [open, close] = WRAP[format];
    const selected = text.slice(start, end);
    const wrapped = text.slice(Math.max(0, start - open.length), start) === open && text.slice(end, end + close.length) === close;
    if (wrapped) {
      return { text: text.slice(0, start - open.length) + selected + text.slice(end + close.length), start: start - open.length, end: end - open.length };
    }
    return { text: text.slice(0, start) + open + selected + close + text.slice(end), start: start + open.length, end: end + open.length };
  }

  if (format === "link") {
    const selected = text.slice(start, end) || "text";
    const inserted = `[${selected}](https://)`;
    // Leave the address selected: the label is already what the person wrote.
    const urlStart = start + selected.length + 3;
    return { text: text.slice(0, start) + inserted + text.slice(end), start: urlStart, end: urlStart + "https://".length };
  }

  const [from, to] = lineBounds(text, start, end);
  const lines = text.slice(from, to).split("\n");
  const prefix = format === "heading" ? "## " : "- ";
  const allPrefixed = lines.every((line) => line.startsWith(prefix));
  const next = lines.map((line) => (allPrefixed ? line.slice(prefix.length) : line.startsWith(prefix) ? line : prefix + line)).join("\n");
  return { text: text.slice(0, from) + next + text.slice(to), start: from, end: from + next.length };
}
