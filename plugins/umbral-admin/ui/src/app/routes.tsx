import type { RouteObject } from "react-router";
import { AppShell } from "@/app/app-shell";
import type { RouteHandle } from "@/app/route-handle";
import { RequireAuth } from "@/app/session";
import { DashboardPage } from "@/features/dashboard/dashboard-page";
import { LoginPage } from "@/features/login/login-page";
import { NotFoundPage } from "@/features/not-found/not-found-page";

/**
 * Paths are relative to the router's basename (`<admin_base>/app`). Model, record and view screens are added
 * as they are built; until then their URLs fall through to the not-found state rather than to a placeholder.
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
      { index: true, element: <DashboardPage />, handle: { crumb: "Overview" } satisfies RouteHandle },
      { path: "*", element: <NotFoundPage />, handle: { crumb: "Not found" } satisfies RouteHandle },
    ],
  },
];
