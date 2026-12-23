import { cn } from "@/lib/utils";

/**
 * A value kept to one line: cut with an ellipsis at 32 characters, and its full text in `title` (or the `title` given, for a value
 * that is longer than is worth putting in a tooltip). Used by every table in the admin, so a long value never wraps and makes its
 * row taller than the others.
 */
export function Truncated({ text, className, title }: { text: string; className?: string; title?: string }) {
  return (
    <span className={cn("block max-w-[32ch] truncate", className)} title={title ?? text}>
      {text}
    </span>
  );
}
