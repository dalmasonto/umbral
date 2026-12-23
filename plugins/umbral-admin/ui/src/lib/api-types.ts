/**
 * Response shapes of the admin JSON API, as pinned by the backend (Codex, #1692; room message 16265).
 * Field names are the server's own snake_case: these types describe the wire, so a rename on either side
 * is a compile error here rather than a silent `undefined` in a screen.
 */
import type { Csrf } from "@/lib/api";

export interface Avatar {
  /** Null unless `AdminBranding::user_avatar_field` is set; fall back to `monogram`. */
  url: string | null;
  monogram: string;
}

export interface SessionUser {
  /** Numeric or string/uuid: the primary key type of the user model. */
  id: number | string;
  username: string;
  email: string;
  is_staff: boolean;
  is_superuser: boolean;
  avatar: Avatar;
}

export interface Perms {
  /** False when no PermissionsPlugin is installed (staff-only gating). */
  enforced: boolean;
  /** True for a superuser, or when permissions are not enforced. */
  all: boolean;
  /** Sorted codenames the user holds when `all` is false, e.g. `blog.view_post`. */
  codenames: string[];
}

export interface Prefs {
  theme: "light" | "dark" | "system";
  density: "comfortable" | "compact";
  sidebar_collapsed: boolean;
}

export interface Branding {
  site_title: string;
  site_description: string;
  brand_color: string;
  version_label: string | null;
}

/** `GET /bootstrap`, and the body of a successful `POST /login`. */
export interface BootstrapPayload {
  admin_base: string;
  api_base: string;
  user: SessionUser;
  perms: Perms;
  csrf: Csrf;
  prefs: Prefs;
  branding: Branding;
}

export interface ModelPerms {
  view: boolean;
  add: boolean;
  change: boolean;
  delete: boolean;
}

export interface NavModel {
  table: string;
  label: string;
  /** A Lucide icon name, if the model declared one. */
  icon: string | null;
  perms: ModelPerms;
  /** Present only with `?counts=1`; null when that table's COUNT failed server-side. */
  count?: number | null;
}

export interface NavApp {
  plugin: string;
  label: string;
  models: NavModel[];
}

export interface NavView {
  /** The view's identity: no slashes at the ends, e.g. `reports/sales`. */
  path: string;
  label: string;
  icon: string | null;
}

export interface NavViewGroup {
  label: string;
  views: NavView[];
}

/** `GET /nav`. Entries the user cannot see are absent, never disabled. */
export interface NavPayload {
  apps: NavApp[];
  views: NavViewGroup[];
}
