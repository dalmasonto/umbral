import { useQuery } from "@tanstack/react-query";
import { useApi } from "@/app/services";
import type { NavPayload } from "@/lib/api-types";
import { paths } from "@/lib/links";

export const NAV_KEY = ["nav"] as const;

/** What this user may open: models grouped by plugin, and custom views. The server omits what they can't see. */
export function useNav() {
  const api = useApi();
  return useQuery({ queryKey: NAV_KEY, queryFn: () => api.get<NavPayload>("/nav") });
}

/** One place the ⌘K palette can take you. */
export interface NavTarget {
  key: string;
  label: string;
  /** The table name or view path, shown beside the label so similar names can be told apart. */
  detail: string;
  /** The plugin or view group it belongs to. */
  group: string;
  icon: string | null;
  to: string;
}

/** Every model and view in the nav, flattened for search. Nothing is folded away here, unlike the sidebar. */
export function navTargets(nav: NavPayload): NavTarget[] {
  const models = nav.apps.flatMap((app) =>
    app.models.map((model) => ({
      key: `model:${model.table}`,
      label: model.label,
      detail: model.table,
      group: app.label,
      icon: model.icon,
      to: paths.model(model.table),
    })),
  );
  const views = nav.views.flatMap((group) =>
    group.views.map((view) => ({
      key: `view:${view.path}`,
      label: view.label,
      detail: view.path,
      group: group.label,
      icon: view.icon,
      to: paths.view(view.path),
    })),
  );
  return [...models, ...views];
}
