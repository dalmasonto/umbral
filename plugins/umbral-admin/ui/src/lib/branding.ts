import type { Branding } from "@/lib/api-types";

/** The name the admin goes by: the site's own title, or the product's when the site did not set one. One definition, so the sidebar and the tab cannot name it differently. */
export const siteTitle = (branding: Pick<Branding, "site_title">): string => branding.site_title || "umbral admin";
