import type { UIMatch } from "react-router";
import type { Capabilities, NavPayload } from "@/lib/api-types";

/** A crumb a route contributes besides its own: `to` is absent for one that names something with no page to go to. */
export interface Ancestor {
  label: string;
  to?: string | undefined;
}

/**
 * What a route says about itself to the shell. `crumb` is its breadcrumb label: a string, or a function when
 * the label depends on the URL (a model's name comes from the nav, which the shell already has).
 */
export interface RouteHandle {
  crumb?: string | ((match: UIMatch, nav: NavPayload | undefined) => string);
  /** False for a crumb that names a section with no page of its own ("System"): shown as text, never a link. */
  crumbLink?: boolean;
  /** Crumbs that come before this route's own (a model's plugin), decided from the nav and what the viewer may open. */
  ancestors?: (match: UIMatch, nav: NavPayload | undefined, capabilities: Capabilities) => Ancestor[];
  /** The trail starts here, not at the Dashboard: a model's trail is "Plugin > Model", as the design draws it, and the Dashboard's own is the word alone (an icon for the place you are in would name it twice). */
  startsTrail?: boolean;
}
