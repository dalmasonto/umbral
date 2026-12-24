import { useEffect } from "react";
import { useNameOfPage } from "@/app/page-name";
import { useBootstrapData } from "@/app/session";
import { useTrail, type Trail } from "@/app/trail";
import { siteTitle } from "@/lib/branding";

/**
 * What the browser tab, the history and a bookmark call a page: the trail read backwards, then the site ("Acme Widget ·
 * Products · Shop"). The trail's headings (a plugin, "System") say where a page sits in the sidebar, which a tab does not
 * need, so only its pages count. `named` is the page's own word for itself when it has one (a record's label, where the
 * route only has "#5").
 */
export function tabTitle(trail: Trail, named: string | undefined, site: string): string {
  const pages = trail.crumbs.filter((crumb) => crumb.page).map((crumb) => crumb.label).reverse();
  if (named !== undefined && pages.length > 0) pages[0] = named;
  return [...pages, site].join(" · ");
}

/** Sets the tab's title. The one place `document.title` is written. */
export function useTabTitle(title: string) {
  useEffect(() => {
    document.title = title;
  }, [title]);
}

/** The signed-in frame names the tab after the page the router is on (`useTrail`, so the breadcrumbs and the tab can not disagree). */
export function useDocumentTitle() {
  const trail = useTrail();
  const named = useNameOfPage()?.title;
  const { branding } = useBootstrapData();
  useTabTitle(tabTitle(trail, named, siteTitle(branding)));
}
