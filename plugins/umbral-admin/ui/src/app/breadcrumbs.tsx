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
import { TextLink } from "@/components/entity-link";
import { paths } from "@/lib/links";
import { cn } from "@/lib/utils";

/** The trail is built from the matched routes' `handle.crumb`, and every level but the current page is a link. */
export function Breadcrumbs() {
  const matches = useMatches();
  const nav = useNav().data;
  const crumbs = matches.flatMap((match) => {
    const crumb = (match.handle as RouteHandle | undefined)?.crumb;
    if (!crumb) return [];
    return [{ label: typeof crumb === "function" ? crumb(match, nav) : crumb, to: match.pathname }];
  });

  // Under `sm` the trail is the current page plus a way back to the nearest ancestor (the home icon counts).
  const last = crumbs.at(-1);
  const parent = crumbs.length > 1 ? crumbs[crumbs.length - 2] : last ? { label: "Overview", to: paths.home } : undefined;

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
        <BreadcrumbItem className="max-sm:hidden">
          <BreadcrumbLink asChild>
            <Link to={paths.home} aria-label="Overview" className="grid place-items-center">
              <Icon name="layout-dashboard" className="size-4" />
            </Link>
          </BreadcrumbLink>
        </BreadcrumbItem>
        {crumbs.map((crumb, index) => {
          const current = index === crumbs.length - 1;
          return (
            <Fragment key={crumb.to}>
              <BreadcrumbSeparator className={cn(!current && "max-sm:hidden", current && "max-sm:hidden")} />
              <BreadcrumbItem className={cn("min-w-0", !current && "max-sm:hidden")}>
                {current ? (
                  <BreadcrumbPage className="truncate">{crumb.label}</BreadcrumbPage>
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
