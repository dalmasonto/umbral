import type { UIMatch } from "react-router";
import type { NavPayload } from "@/lib/api-types";

/**
 * What a route says about itself to the shell. `crumb` is its breadcrumb label: a string, or a function when
 * the label depends on the URL (a model's name comes from the nav, which the shell already has).
 */
export interface RouteHandle {
  crumb?: string | ((match: UIMatch, nav: NavPayload | undefined) => string);
  /** False for a crumb that names a section with no page of its own ("System"): shown as text, never a link. */
  crumbLink?: boolean;
}
