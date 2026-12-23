export interface TextEdit {
  text: string;
  start: number;
  end: number;
}

/** Start of the line containing `index`, and the end of the line containing `index`. */
function lineStart(text: string, index: number): number {
  return text.lastIndexOf("\n", index - 1) + 1;
}
function lineEnd(text: string, index: number): number {
  const newline = text.indexOf("\n", index);
  return newline === -1 ? text.length : newline;
}

/**
 * What Tab and Shift+Tab do in a code box. A caret with Tab inserts one indent; a selection (or Shift+Tab) indents
 * or outdents every line it touches, and keeps the same text selected so the key can be pressed again.
 */
export function indentEdit(text: string, start: number, end: number, outdent: boolean, unit = "  "): TextEdit {
  if (start === end && !outdent) {
    return { text: text.slice(0, start) + unit + text.slice(end), start: start + unit.length, end: start + unit.length };
  }
  // A selection that ends at the very start of a line does not include that line.
  const lastIndex = end > start && text[end - 1] === "\n" ? end - 1 : end;
  const from = lineStart(text, start);
  const to = lineEnd(text, lastIndex);
  const lines = text.slice(from, to).split("\n");
  let firstDelta = 0;
  let totalDelta = 0;
  const next = lines.map((line, index) => {
    let changed = line;
    if (!outdent) changed = unit + line;
    else if (line.startsWith(unit)) changed = line.slice(unit.length);
    else changed = line.replace(/^ {1,2}|^\t/, "");
    const delta = changed.length - line.length;
    if (index === 0) firstDelta = delta;
    totalDelta += delta;
    return changed;
  });
  return {
    text: text.slice(0, from) + next.join("\n") + text.slice(to),
    start: Math.max(from, start + firstDelta),
    end: end + totalDelta,
  };
}

/** 1-based line and column of a character offset. */
export function locate(text: string, position: number): { line: number; column: number } {
  const before = text.slice(0, Math.max(0, Math.min(position, text.length)));
  const line = before.split("\n").length;
  return { line, column: position - (before.lastIndexOf("\n") + 1) + 1 };
}
