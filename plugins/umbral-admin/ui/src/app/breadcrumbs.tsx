import { Fragment } from "react";
import { Link, useMatches } from "react-router";
import { Icon } from "@/components/icon";
import {
  Breadcrumb,
  BreadcrumbItem,
  BreadcrumbLink,
  BreadcrumbList,
  BreadcrumbPage,
  BreadcrumbSeparator,
} from "@/components/ui/breadcrumb";
import { useNav } from "@/app/nav";
import type { RouteHandle } from "@/app/route-handle";
import { useBootstrapData } from "@/app/session";
import { TextLink } from "@/components/entity-link";
import { paths } from "@/lib/links";
import { cn } from "@/lib/utils";

interface Crumb {
  label: string;
  /** Where it goes, and the key that tells it from its neighbours. */
  to: string;
  linked: boolean;
}

/**
 * The trail is built from the matched routes: each route's `handle.ancestors` (a model's plugin) and then its own
 * `handle.crumb`. Every level but the current page is a link, except one that has nowhere to go (a plugin crumb for someone
 * who may not open the Plugins screen is plain text: a link that ends in "not allowed" is a dead end).
 */
export function Breadcrumbs() {
  const matches = useMatches();
  const nav = useNav().data;
  const { capabilities } = useBootstrapData();
  const handles = matches.map((match) => match.handle as RouteHandle | undefined);
  const crumbs: Crumb[] = matches.flatMap((match, index) => {
    const handle = handles[index];
    const before = (handle?.ancestors?.(match, nav, capabilities) ?? []).map((ancestor) => ({ label: ancestor.label, to: ancestor.to ?? `#${ancestor.label}`, linked: ancestor.to !== undefined }));
    const crumb = handle?.crumb;
    const own = crumb ? [{ label: typeof crumb === "function" ? crumb(match, nav) : crumb, to: match.pathname, linked: handle?.crumbLink !== false }] : [];
    return [...before, ...own];
  });
  const fromDashboard = !handles.some((handle) => handle?.startsTrail);

  // Under `sm` the trail is the current page plus a way back to the nearest ancestor that has a page to go to.
  const parent = crumbs.slice(0, -1).reverse().find((crumb) => crumb.linked);

  return (
    <Breadcrumb className="min-w-0">
      <BreadcrumbList className="flex-nowrap">
        {parent && (
          <BreadcrumbItem className="sm:hidden">
            <BreadcrumbLink asChild>
              <Link to={parent.to} aria-label={`Back to ${parent.label}`} title={`Back to ${parent.label}`} className="-mx-1 grid size-8 place-items-center rounded-md hover:bg-accent">
                <Icon name="chevron-left" className="size-4" />
              </Link>
            </BreadcrumbLink>
          </BreadcrumbItem>
        )}
        {fromDashboard && (
          <BreadcrumbItem className="max-sm:hidden">
            <BreadcrumbLink asChild>
              <Link to={paths.home} aria-label="Dashboard" className="grid place-items-center">
                <Icon name="layout-dashboard" className="size-4" />
              </Link>
            </BreadcrumbLink>
          </BreadcrumbItem>
        )}
        {crumbs.map((crumb, index) => {
          const current = index === crumbs.length - 1;
          return (
            <Fragment key={crumb.to}>
              {(fromDashboard || index > 0) && <BreadcrumbSeparator className="max-sm:hidden" />}
              <BreadcrumbItem className={cn("min-w-0", !current && "max-sm:hidden")}>
                {current ? (
                  <BreadcrumbPage className="truncate">{crumb.label}</BreadcrumbPage>
                ) : !crumb.linked ? (
                  <span className="truncate text-muted-foreground">{crumb.label}</span>
                ) : (
                  <BreadcrumbLink asChild>
                    <TextLink to={crumb.to} className="truncate">
                      {crumb.label}
                    </TextLink>
                  </BreadcrumbLink>
                )}
              </BreadcrumbItem>
            </Fragment>
          );
        })}
      </BreadcrumbList>
    </Breadcrumb>
  );
}
