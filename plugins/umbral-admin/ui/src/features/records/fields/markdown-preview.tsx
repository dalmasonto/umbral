import type { ComponentProps } from "react";
import Markdown from "react-markdown";
import rehypeSanitize from "rehype-sanitize";
import remarkGfm from "remark-gfm";
import { TEXT_LINK } from "@/components/entity-link";
import { cn } from "@/lib/utils";

type El<T extends keyof React.JSX.IntrinsicElements> = ComponentProps<T>;

/**
 * Markdown to HTML, sanitized: the user's text can never put a script, an event handler or a `javascript:` link on
 * the page, because the parsed tree is cleaned by `rehype-sanitize` before it is rendered (and nothing is injected as
 * a raw HTML string). It is its own module so the markdown parser is only downloaded when a record has a markdown
 * field. Elements are styled here with the design tokens rather than a typography plugin.
 */
const components = {
  h1: (props: El<"h1">) => <h3 className="mt-4 text-lg font-semibold first:mt-0" {...props} />,
  h2: (props: El<"h2">) => <h3 className="mt-4 text-base font-semibold first:mt-0" {...props} />,
  h3: (props: El<"h3">) => <h4 className="mt-3 text-sm font-semibold first:mt-0" {...props} />,
  h4: (props: El<"h4">) => <h5 className="mt-3 text-sm font-semibold first:mt-0" {...props} />,
  p: (props: El<"p">) => <p className="mt-3 first:mt-0" {...props} />,
  ul: (props: El<"ul">) => <ul className="mt-2 list-disc space-y-1 pl-5 first:mt-0" {...props} />,
  ol: (props: El<"ol">) => <ol className="mt-2 list-decimal space-y-1 pl-5 first:mt-0" {...props} />,
  blockquote: (props: El<"blockquote">) => <blockquote className="mt-3 border-l-2 border-border pl-3 text-muted-foreground" {...props} />,
  a: ({ href, ...props }: El<"a">) => <a href={href} target="_blank" rel="noreferrer noopener" className={TEXT_LINK} {...props} />,
  code: (props: El<"code">) => <code className="rounded bg-muted px-1 py-0.5 font-mono text-xs" {...props} />,
  pre: (props: El<"pre">) => <pre className="mt-3 overflow-x-auto rounded-md border border-border bg-muted/40 p-3 font-mono text-xs [&_code]:bg-transparent [&_code]:p-0" {...props} />,
  table: (props: El<"table">) => <table className="mt-3 w-full border-collapse text-left text-sm" {...props} />,
  th: (props: El<"th">) => <th className="border-b border-border px-2 py-1 font-medium" {...props} />,
  td: (props: El<"td">) => <td className="border-b border-border px-2 py-1" {...props} />,
  hr: () => <hr className="my-4 border-border" />,
  img: ({ alt, src }: El<"img">) => <img alt={alt ?? ""} src={src} className="mt-3 max-h-80 rounded-md border border-border" />,
};

export default function MarkdownPreview({ source, className }: { source: string; className?: string }) {
  return (
    <div className={cn("text-sm leading-6 text-foreground", className)}>
      <Markdown remarkPlugins={[remarkGfm]} rehypePlugins={[rehypeSanitize]} components={components}>
        {source}
      </Markdown>
    </div>
  );
}
