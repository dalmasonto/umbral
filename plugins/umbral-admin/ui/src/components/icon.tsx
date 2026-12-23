import { useEffect, useState } from "react";
import type { LucideProps } from "lucide-react";
import { CURATED_ICONS } from "@/lib/icons-curated";
import type { IconComponent } from "@/lib/icons-all";

/** `file-text` / `File_Text` / ` FILE-TEXT ` → `FileText`; `null` when it cannot be a Lucide name. */
export function toPascalName(name: string): string | null {
  const kebab = name.trim().toLowerCase().replaceAll("_", "-").replaceAll(" ", "-");
  if (!/^[a-z0-9]+(-[a-z0-9]+)*$/.test(kebab)) return null;
  return kebab
    .split("-")
    .map((part) => part.charAt(0).toUpperCase() + part.slice(1))
    .join("");
}

type AllIcons = typeof import("@/lib/icons-all");
let allIcons: AllIcons | null = null;
let allIconsLoading: Promise<AllIcons> | null = null;

function loadAllIcons(): Promise<AllIcons> {
  allIconsLoading ??= import("@/lib/icons-all").then((module) => (allIcons = module));
  return allIconsLoading;
}

const warned = new Set<string>();
function warnUnknown(name: string): void {
  if (warned.has(name)) return;
  warned.add(name);
  console.warn(`umbral admin: "${name}" is not a Lucide icon name; showing the fallback icon instead.`);
}

/** Test hook: forget which unknown names were already reported. */
export function resetIconWarnings(): void {
  warned.clear();
}

export interface IconProps extends Omit<LucideProps, "ref" | "name"> {
  /** A Lucide icon name as the server sends it (`file-text`). Missing or unknown shows the fallback. */
  name: string | null | undefined;
  /** Shown when `name` is missing or not a Lucide icon. Must itself be a curated icon. */
  fallback?: string;
}

function curated(name: string): IconComponent | undefined {
  const pascal = toPascalName(name);
  return pascal === null ? undefined : (CURATED_ICONS[pascal] as IconComponent | undefined);
}

export function Icon({ name, fallback = "circle-help", ...props }: IconProps) {
  const pascal = name ? toPascalName(name) : null;
  const sync = name ? curated(name) : undefined;
  const needsLibrary = pascal !== null && sync === undefined;
  const [library, setLibrary] = useState<AllIcons | null>(allIcons);

  useEffect(() => {
    if (needsLibrary && library === null) {
      let live = true;
      void loadAllIcons().then((module) => live && setLibrary(module));
      return () => {
        live = false;
      };
    }
  }, [needsLibrary, library]);

  const Fallback = curated(fallback) ?? CURATED_ICONS.CircleHelp!;
  if (!name || pascal === null) {
    if (name) warnUnknown(name);
    return <Fallback {...props} />;
  }
  if (sync) {
    const Resolved = sync;
    return <Resolved {...props} />;
  }
  if (library === null) {
    // The library chunk is loading: reserve the icon's box so the layout does not jump. An empty <svg>
    // sized by attributes (not a `style`), so nothing here depends on the CSP's style rules.
    return <svg aria-hidden="true" className={props.className} width={props.size ?? 16} height={props.size ?? 16} />;
  }
  const Found = library.lookupIcon(pascal);
  if (!Found) {
    warnUnknown(name);
    return <Fallback {...props} />;
  }
  return <Found {...props} />;
}
