import type { RouteObject } from "react-router";
import type { NavPayload } from "@/lib/api-types";
import { AppShell } from "@/app/app-shell";
import type { RouteHandle } from "@/app/route-handle";
import { RequireAuth } from "@/app/session";
import { DashboardPage } from "@/features/dashboard/dashboard-page";
import { ModelListPage } from "@/features/models/model-list-page";
import { RecordPage } from "@/features/records/record-page";
import { AuditPage } from "@/features/audit/audit-page";
import { DatabasesPage } from "@/features/system/databases-page";
import { SchemaPage } from "@/features/system/schema-page";
import { ViewsPage } from "@/features/system/views-page";
import { PluginsPage } from "@/features/system/plugins-page";
import { LoginPage } from "@/features/login/login-page";
import { NotFoundPage } from "@/features/not-found/not-found-page";
import { ViewPage } from "@/features/views/view-page";
import { paths } from "@/lib/links";

/** The nav entry for a view's slug, which is where its name and its group come from. */
const viewOf = (nav: NavPayload | undefined, path: string) => nav?.views.flatMap((group) => group.views).find((view) => view.path === path);

/**
 * Paths are relative to the router's basename (`<admin_base>/app`). View screens are added as they are built;
 * until then their URLs fall through to the not-found state rather than to a placeholder.
 */
export const routes: RouteObject[] = [
  { path: "/login", element: <LoginPage /> },
  {
    element: (
      <RequireAuth>
        <AppShell />
      </RequireAuth>
    ),
    children: [
      { index: true, element: <DashboardPage />, handle: { crumb: "Dashboard", startsTrail: true } satisfies RouteHandle },
      {
        path: "models/:table",
        handle: {
          crumb: (match, nav) =>
            nav?.apps.flatMap((app) => app.models).find((model) => model.table === match.params.table)?.label ??
            String(match.params.table),
          // "Club > Memberships": the plugin leads, and names its page for someone who may open it.
          startsTrail: true,
          ancestors: (match, nav, capabilities) => {
            const app = nav?.apps.find((candidate) => candidate.models.some((model) => model.table === match.params.table));
            return app ? [{ label: app.label, to: capabilities.system ? paths.plugin(app.plugin) : undefined }] : [];
          },
        } satisfies RouteHandle,
        children: [
          { index: true, element: <ModelListPage /> },
          { path: ":id", element: <RecordPage />, handle: { crumb: (match) => `#${String(match.params.id)}` } satisfies RouteHandle },
        ],
      },
      {
        path: "system",
        handle: { crumb: "System", crumbLink: false } satisfies RouteHandle,
        children: [
          { index: true, element: <NotFoundPage /> },
          { path: "audit", element: <AuditPage />, handle: { crumb: "Audit log" } satisfies RouteHandle },
          { path: "plugins", element: <PluginsPage />, handle: { crumb: "Plugins" } satisfies RouteHandle },
          { path: "databases", element: <DatabasesPage />, handle: { crumb: "Databases" } satisfies RouteHandle },
          { path: "schema", element: <SchemaPage />, handle: { crumb: "Schema" } satisfies RouteHandle },
          { path: "views", element: <ViewsPage />, handle: { crumb: "Database views" } satisfies RouteHandle },
        ],
      },
      // Not linked from anywhere: a page for the browser check of the content security policy (see its docs).
      { path: "csp-probe", lazy: async () => ({ Component: (await import("@/features/csp-probe/csp-probe-page")).default }), handle: { crumb: "CSP probe" } satisfies RouteHandle },
      {
        // An app's own page: the sidebar lists it under its group, the group is a heading with no page of its own.
        path: "views/*",
        element: <ViewPage />,
        handle: {
          crumb: (match, nav) => viewOf(nav, String(match.params["*"] ?? ""))?.label ?? String(match.params["*"] ?? ""),
          ancestors: (match, nav) => {
            const group = nav?.views.find((candidate) => candidate.views.some((view) => view.path === String(match.params["*"] ?? "")));
            return group ? [{ label: group.label }] : [];
          },
        } satisfies RouteHandle,
      },
      { path: "*", element: <NotFoundPage />, handle: { crumb: "Not found" } satisfies RouteHandle },
    ],
  },
];
