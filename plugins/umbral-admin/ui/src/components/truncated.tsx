import { cn } from "@/lib/utils";

/**
 * A value kept to one line in a LIST cell: cut with an ellipsis at 32 characters, and its full text in `title` (or the `title` given,
 * for a value that is longer than is worth putting in a tooltip). A list cell has room to spare, so a character cap is right there. A
 * table WIDGET must not use it: its card can be narrower than 32 characters of text plus its other columns, so a fixed cap pushed the
 * Total column out of a 304px card (D7). A widget table cuts its text column to the card instead (`w-full max-w-0`, see `TableBody`).
 */
export function Truncated({ text, className, title }: { text: string; className?: string; title?: string }) {
  return (
    <span className={cn("block max-w-[32ch] truncate", className)} title={title ?? text}>
      {text}
    </span>
  );
}
