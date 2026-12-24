import { Fragment } from "react";
import { Link } from "react-router";
import { Icon } from "@/components/icon";
import {
  Breadcrumb,
  BreadcrumbItem,
  BreadcrumbLink,
  BreadcrumbList,
  BreadcrumbPage,
  BreadcrumbSeparator,
} from "@/components/ui/breadcrumb";
import { useTrail } from "@/app/trail";
import { TextLink } from "@/components/entity-link";
import { paths } from "@/lib/links";
import { cn } from "@/lib/utils";

/**
 * The trail (`useTrail`, the same one the tab title reads): every level but the current page is a link, except one that has
 * nowhere to go (a plugin crumb for someone who may not open the Plugins screen is plain text: a link that ends in "not
 * allowed" is a dead end).
 */
export function Breadcrumbs() {
  const { crumbs, fromDashboard } = useTrail();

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
