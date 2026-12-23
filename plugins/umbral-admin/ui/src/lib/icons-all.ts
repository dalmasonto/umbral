/**
 * The whole Lucide library, in its own lazily-loaded chunk. `Icon` imports this only when the server names
 * an icon that is not in icons-curated.ts, so the ~2,200-icon library costs nothing on the first paint and
 * any valid Lucide name still works (the spec: icon = Lucide name string).
 */
import * as lucide from "lucide-react";
import type { ComponentType } from "react";
import type { LucideProps } from "lucide-react";

export type IconComponent = ComponentType<LucideProps>;

/** An icon component, by its PascalCase export name (`FileText`); `undefined` for anything else. */
export function lookupIcon(pascalName: string): IconComponent | undefined {
  const candidate: unknown = (lucide as unknown as Record<string, unknown>)[pascalName];
  // Icons are forwardRef objects; the library's helpers (`createLucideIcon`) are functions and the
  // `icons` map is a plain object, so neither can be mistaken for an icon.
  return typeof candidate === "object" && candidate !== null && "$$typeof" in candidate
    ? (candidate as IconComponent)
    : undefined;
}
