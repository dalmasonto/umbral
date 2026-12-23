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
import { paths } from "@/lib/links";

/** The trail is built from the matched routes' `handle.crumb`, and every level but the current page is a link. */
export function Breadcrumbs() {
  const matches = useMatches();
  const nav = useNav().data;
  const crumbs = matches.flatMap((match) => {
    const crumb = (match.handle as RouteHandle | undefined)?.crumb;
    if (!crumb) return [];
    return [{ label: typeof crumb === "function" ? crumb(match, nav) : crumb, to: match.pathname }];
  });

  return (
    <Breadcrumb className="min-w-0">
      <BreadcrumbList className="flex-nowrap">
        <BreadcrumbItem>
          <BreadcrumbLink asChild>
            <Link to={paths.home} aria-label="Overview" className="grid place-items-center">
              <Icon name="layout-dashboard" className="size-4" />
            </Link>
          </BreadcrumbLink>
        </BreadcrumbItem>
        {crumbs.map((crumb, index) => (
          <Fragment key={crumb.to}>
            <BreadcrumbSeparator />
            <BreadcrumbItem className="min-w-0">
              {index === crumbs.length - 1 ? (
                <BreadcrumbPage className="truncate">{crumb.label}</BreadcrumbPage>
              ) : (
                <BreadcrumbLink asChild>
                  <Link to={crumb.to} className="truncate">
                    {crumb.label}
                  </Link>
                </BreadcrumbLink>
              )}
            </BreadcrumbItem>
          </Fragment>
        ))}
      </BreadcrumbList>
    </Breadcrumb>
  );
}
