import { middleCut } from "@/features/records/fields/file-facts";

/**
 * A link's text in a row, cut in the MIDDLE when it does not fit: two spans, the first shrinks with an ellipsis and the second, the last 20
 * characters, never does. Cut at the end, a link loses its file name or its video id, the part that tells two links to one site apart. The
 * parent decides what it is (an anchor, a line of text) and sets `flex min-w-0` on itself; the whole link goes in its `title`.
 */
export function LinkSpans({ text }: { text: string }) {
  const [head, tail] = middleCut(text);
  return (
    <>
      <span className="truncate">{head}</span>
      {tail !== "" && <span className="shrink-0">{tail}</span>}
    </>
  );
}
