import { useState } from "react";
import { Link, useLocation } from "react-router";
import { toast } from "sonner";
import { Icon } from "@/components/icon";
import { ErrorState } from "@/components/states";
import { Button } from "@/components/ui/button";
import {
  Sidebar,
  SidebarContent,
  SidebarFooter,
  SidebarGroup,
  SidebarGroupContent,
  SidebarGroupLabel,
  SidebarHeader,
  SidebarMenu,
  SidebarMenuBadge,
  SidebarMenuButton,
  SidebarMenuItem,
  SidebarMenuSkeleton,
  SidebarRail,
} from "@/components/ui/sidebar";
import { UserAvatar } from "@/components/user-avatar";
import { useNav } from "@/app/nav";
import { usePalette } from "@/app/palette";
import { useBootstrapData, useLogout } from "@/app/session";
import type { NavApp, NavViewGroup } from "@/lib/api-types";
import { paths } from "@/lib/links";

/** Models shown before the rest fold behind "N more models…" (⌘K still reaches every one). */
const MODELS_SHOWN = 8;

function NavItem({ to, active, icon, fallback, label, count }: {
  to: string;
  active: boolean;
  icon: string | null;
  fallback: string;
  label: string;
  count?: number | null;
}) {
  return (
    <SidebarMenuItem>
      <SidebarMenuButton asChild isActive={active}>
        <Link to={to} aria-current={active ? "page" : undefined}>
          <Icon name={icon} fallback={fallback} className="size-4" />
          <span className="truncate">{label}</span>
        </Link>
      </SidebarMenuButton>
      {typeof count === "number" && <SidebarMenuBadge>{count.toLocaleString()}</SidebarMenuBadge>}
    </SidebarMenuItem>
  );
}

function ModelGroup({ app, pathname }: { app: NavApp; pathname: string }) {
  const [expanded, setExpanded] = useState(false);
  const isActive = (table: string) => pathname === paths.model(table) || pathname.startsWith(`${paths.model(table)}/`);
  const hidden = app.models.slice(MODELS_SHOWN);
  // Never hide the page the user is on.
  const open = expanded || hidden.some((model) => isActive(model.table));
  const shown = open ? app.models : app.models.slice(0, MODELS_SHOWN);

  return (
    <SidebarGroup>
      <SidebarGroupLabel className="uppercase tracking-wider">{app.label}</SidebarGroupLabel>
      <SidebarGroupContent>
        <SidebarMenu>
          {shown.map((model) => (
            <NavItem
              key={model.table}
              to={paths.model(model.table)}
              active={isActive(model.table)}
              icon={model.icon}
              fallback="table-2"
              label={model.label}
              count={model.count}
            />
          ))}
          {hidden.length > 0 && (
            <SidebarMenuItem>
              <SidebarMenuButton className="text-muted-foreground" onClick={() => setExpanded((value) => !value)}>
                <Icon name={open ? "chevron-up" : "chevron-down"} className="size-4" />
                <span>{open ? "Show fewer models" : `${hidden.length} more models…`}</span>
              </SidebarMenuButton>
            </SidebarMenuItem>
          )}
        </SidebarMenu>
      </SidebarGroupContent>
    </SidebarGroup>
  );
}

function ViewGroup({ group, pathname }: { group: NavViewGroup; pathname: string }) {
  return (
    <SidebarGroup>
      <SidebarGroupLabel>{group.label}</SidebarGroupLabel>
      <SidebarGroupContent>
        <SidebarMenu>
          {group.views.map((view) => (
            <NavItem
              key={view.path}
              to={paths.view(view.path)}
              active={pathname === paths.view(view.path)}
              icon={view.icon}
              fallback="layout-grid"
              label={view.label}
            />
          ))}
        </SidebarMenu>
      </SidebarGroupContent>
    </SidebarGroup>
  );
}

function NavBody({ pathname }: { pathname: string }) {
  const nav = useNav();
  if (nav.isPending) {
    return (
      <SidebarGroup>
        <SidebarMenu>
          {Array.from({ length: 5 }, (_, i) => (
            <SidebarMenuItem key={i}>
              <SidebarMenuSkeleton showIcon />
            </SidebarMenuItem>
          ))}
        </SidebarMenu>
      </SidebarGroup>
    );
  }
  if (nav.isError) {
    return (
      <div className="p-2">
        <ErrorState error={nav.error} onRetry={() => void nav.refetch()} />
      </div>
    );
  }
  const apps = nav.data.apps.filter((app) => app.models.length > 0);
  const views = nav.data.views.filter((group) => group.views.length > 0);
  if (apps.length === 0 && views.length === 0) {
    return <p className="px-4 py-2 text-xs text-muted-foreground">Nothing is registered for you to open yet.</p>;
  }
  return (
    <>
      {apps.map((app) => (
        <ModelGroup key={app.plugin} app={app} pathname={pathname} />
      ))}
      {views.map((group) => (
        <ViewGroup key={group.label} group={group} pathname={pathname} />
      ))}
    </>
  );
}

function UserFooter() {
  const { user } = useBootstrapData();
  const logout = useLogout();
  const role = user.is_superuser ? "Superuser" : user.is_staff ? "Staff" : "User";
  return (
    <div className="flex items-center gap-2">
      <UserAvatar avatar={user.avatar} />
      <div className="min-w-0 flex-1 leading-tight">
        <div className="truncate text-sm font-medium">{user.username}</div>
        <div className="truncate text-xs text-muted-foreground">{role}</div>
      </div>
      <Button
        variant="outline"
        size="icon"
        aria-label="Sign out"
        title="Sign out"
        disabled={logout.isPending}
        onClick={() => logout.mutate(undefined, { onError: (error) => toast.error(`Could not sign out: ${error.message}`) })}
      >
        <Icon name="log-out" className="size-4" />
      </Button>
    </div>
  );
}

export function AppSidebar() {
  const { branding } = useBootstrapData();
  const { setOpen } = usePalette();
  // `useLocation` is relative to the router's basename, so these compare against `paths.*` directly.
  const { pathname } = useLocation();
  return (
    <Sidebar>
      <SidebarHeader className="gap-3 border-b border-sidebar-border p-3">
        <div className="flex items-center gap-2.5 px-1">
          <span className="grid size-7 place-items-center rounded-md bg-primary text-primary-foreground">
            <Icon name="layers" className="size-4" />
          </span>
          <span className="min-w-0 leading-none">
            <span className="block truncate text-sm font-semibold tracking-tight" translate="no">
              {branding.site_title || "umbral admin"}
            </span>
            {branding.version_label && (
              <span className="block truncate font-mono text-xs text-muted-foreground">{branding.version_label}</span>
            )}
          </span>
        </div>
        <button
          type="button"
          onClick={() => setOpen(true)}
          className="flex w-full items-center justify-between rounded-md border border-input bg-background px-2.5 py-1.5 text-xs text-muted-foreground hover:border-ring hover:text-foreground"
        >
          <span className="flex items-center gap-2">
            <Icon name="search" className="size-3.5" />
            Search…
          </span>
          <kbd className="rounded border border-border bg-muted px-1.5 py-0.5 font-mono text-xs">⌘K</kbd>
        </button>
      </SidebarHeader>

      <SidebarContent>
        <SidebarGroup>
          <SidebarGroupContent>
            <SidebarMenu>
              <NavItem to={paths.home} active={pathname === paths.home} icon="layout-dashboard" fallback="layout-dashboard" label="Overview" />
            </SidebarMenu>
          </SidebarGroupContent>
        </SidebarGroup>
        <NavBody pathname={pathname} />
      </SidebarContent>

      <SidebarFooter className="border-t border-sidebar-border p-3">
        <UserFooter />
      </SidebarFooter>
      <SidebarRail />
    </Sidebar>
  );
}
