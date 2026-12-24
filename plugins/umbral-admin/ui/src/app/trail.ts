import { useLocation, useMatches } from "react-router";
import { useNav } from "@/app/nav";
import { useNameOfPage } from "@/app/page-name";
import type { RouteHandle } from "@/app/route-handle";
import { useBootstrapData } from "@/app/session";

export interface Crumb {
  label: string;
  /** Where it goes, and the key that tells it from its neighbours. */
  to: string;
  linked: boolean;
  /**
   * A page of its own (a model's list, a record, the audit log), as opposed to a heading that only says where in the sidebar the
   * page lives (a plugin, "System", a group of views). The tab title names pages and leaves the headings out.
   */
  page: boolean;
}

export interface Trail {
  crumbs: Crumb[];
  /** The trail starts at the Dashboard icon, not at its own first crumb (a model's trail starts at its plugin). */
  fromDashboard: boolean;
}

/**
 * The trail from the matched routes: each route's `handle.ancestors` (a model's plugin) and then its own `handle.crumb`. A page
 * that found its address holds nothing says so (`usePageName`), and the trail is then only "Not found": the raw name in the URL
 * (`nope`) is not a place.
 */
export function useTrail(): Trail {
  const matches = useMatches();
  const { pathname } = useLocation();
  const nav = useNav().data;
  const { capabilities } = useBootstrapData();
  const name = useNameOfPage();
  if (name?.notFound) return { crumbs: [{ label: "Not found", to: pathname, linked: false, page: true }], fromDashboard: true };

  const handles = matches.map((match) => match.handle as RouteHandle | undefined);
  const crumbs: Crumb[] = matches.flatMap((match, index) => {
    const handle = handles[index];
    const before = (handle?.ancestors?.(match, nav, capabilities) ?? []).map((ancestor) => ({
      label: ancestor.label,
      to: ancestor.to ?? `#${ancestor.label}`,
      linked: ancestor.to !== undefined,
      page: false,
    }));
    const crumb = handle?.crumb;
    const own = crumb
      ? [{ label: typeof crumb === "function" ? crumb(match, nav) : crumb, to: match.pathname, linked: handle?.crumbLink !== false, page: handle?.crumbLink !== false }]
      : [];
    return [...before, ...own];
  });
  return { crumbs, fromDashboard: !handles.some((handle) => handle?.startsTrail) };
}
