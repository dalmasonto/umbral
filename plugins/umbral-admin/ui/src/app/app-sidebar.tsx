import { useState } from "react";
import { Link, useLocation } from "react-router";
import { toast } from "sonner";
import { Icon } from "@/components/icon";
import { ErrorState } from "@/components/states";
import { Collapsible, CollapsibleContent, CollapsibleTrigger } from "@/components/ui/collapsible";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuSeparator,
  DropdownMenuSub,
  DropdownMenuSubContent,
  DropdownMenuSubTrigger,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import {
  Sidebar,
  SidebarContent,
  SidebarFooter,
  SidebarGroup,
  SidebarGroupContent,
  SidebarGroupLabel,
  SidebarHeader,
  SidebarMenu,
  SidebarMenuButton,
  SidebarMenuItem,
  SidebarMenuSkeleton,
  SidebarRail,
  useSidebar,
} from "@/components/ui/sidebar";
import { UserAvatar } from "@/components/user-avatar";
import { useNav } from "@/app/nav";
import { useBootstrapData, useLogout } from "@/app/session";
import type { Capabilities, NavApp, NavModel, NavViewGroup } from "@/lib/api-types";
import { paths } from "@/lib/links";
import { isThemeChoice } from "@/lib/theme";
import { useTheme } from "@/lib/theme-provider";
import { cn } from "@/lib/utils";
import { SHELL_HEADER_HEIGHT } from "@/app/shell-metrics";

function NavItem({ to, active, icon, fallback, label }: { to: string; active: boolean; icon: string | null; fallback: string; label: string }) {
  return (
    <SidebarMenuItem>
      <SidebarMenuButton asChild isActive={active} tooltip={label}>
        <Link to={to} aria-current={active ? "page" : undefined}>
          <Icon name={icon} fallback={fallback} className="size-4" />
          <span className="truncate">{label}</span>
        </Link>
      </SidebarMenuButton>
    </SidebarMenuItem>
  );
}

const onModel = (pathname: string, table: string) => pathname === paths.model(table) || pathname.startsWith(`${paths.model(table)}/`);
const matches = (model: NavModel, term: string) => model.label.toLowerCase().includes(term) || model.table.toLowerCase().includes(term);

/**
 * A plugin's models, collapsible. The first plugin starts open and so does the one holding the page you are on;
 * the rest start closed and open when you ask, or when the filter finds something in them. Models are never hidden
 * behind "N more": the filter box is how a long list is narrowed.
 */
function ModelGroup({ app, pathname, term, firstGroup }: { app: NavApp; pathname: string; term: string; firstGroup: boolean }) {
  const holdsCurrent = app.models.some((model) => onModel(pathname, model.table));
  const [chosen, setChosen] = useState<boolean | null>(null);
  const models = term ? app.models.filter((model) => matches(model, term)) : app.models;
  if (models.length === 0) return null;
  const open = term ? true : (chosen ?? (firstGroup || holdsCurrent));

  return (
    <Collapsible open={open} onOpenChange={setChosen} asChild>
      <SidebarGroup className="py-1">
        <SidebarGroupLabel asChild className="text-xs">
          <CollapsibleTrigger className="w-full justify-between hover:text-sidebar-foreground">
            {app.label}
            <Icon name={open ? "chevron-down" : "chevron-right"} className="size-3.5" />
          </CollapsibleTrigger>
        </SidebarGroupLabel>
        <CollapsibleContent>
          <SidebarGroupContent>
            <SidebarMenu>
              {models.map((model) => (
                <NavItem key={model.table} to={paths.model(model.table)} active={onModel(pathname, model.table)} icon={model.icon} fallback="table-2" label={model.label} />
              ))}
            </SidebarMenu>
          </SidebarGroupContent>
        </CollapsibleContent>
      </SidebarGroup>
    </Collapsible>
  );
}

function ViewGroup({ group, pathname }: { group: NavViewGroup; pathname: string }) {
  return (
    <SidebarGroup className="border-t border-sidebar-border py-2">
      <SidebarGroupLabel className="text-xs">{group.label}</SidebarGroupLabel>
      <SidebarGroupContent>
        <SidebarMenu>
          {group.views.map((view) => (
            <NavItem key={view.path} to={paths.view(view.path)} active={pathname === paths.view(view.path)} icon={view.icon} fallback="layout-grid" label={view.label} />
          ))}
        </SidebarMenu>
      </SidebarGroupContent>
    </SidebarGroup>
  );
}

/**
 * The built-in System screens, each behind the capability that opens it. A screen is listed here only once it exists:
 * a link to a page that is not there is a dead end, and so is one to a page the viewer is refused.
 */
const SYSTEM_SCREENS: Array<{ to: string; label: string; icon: string; needs: keyof Capabilities }> = [
  { to: paths.audit, label: "Audit log", icon: "history", needs: "audit_log" },
  { to: paths.schema, label: "Schema", icon: "workflow", needs: "system" },
  { to: paths.databaseViews, label: "Database views", icon: "layers", needs: "system" },
  { to: paths.databases, label: "Databases", icon: "database", needs: "system" },
  { to: paths.plugins, label: "Plugins", icon: "package", needs: "system" },
];

/** Lists what this viewer can open, and is absent when that is nothing: one place for everyone, no disabled rows. */
function SystemGroup({ pathname }: { pathname: string }) {
  const { capabilities } = useBootstrapData();
  const screens = SYSTEM_SCREENS.filter((screen) => capabilities[screen.needs]);
  if (screens.length === 0) return null;
  return (
    <SidebarGroup className="border-t border-sidebar-border py-2">
      <SidebarGroupLabel className="text-xs">System</SidebarGroupLabel>
      <SidebarGroupContent>
        <SidebarMenu>
          {screens.map((screen) => (
            <NavItem key={screen.to} to={screen.to} active={pathname === screen.to} icon={screen.icon} fallback="layout-grid" label={screen.label} />
          ))}
        </SidebarMenu>
      </SidebarGroupContent>
    </SidebarGroup>
  );
}

function NavBody({ pathname, term }: { pathname: string; term: string }) {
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
  const anyMatch = apps.some((app) => app.models.some((model) => matches(model, term)));
  return (
    <>
      <div className="border-t border-sidebar-border pt-1">
        {apps.map((app, index) => (
          <ModelGroup key={app.plugin} app={app} pathname={pathname} term={term} firstGroup={index === 0} />
        ))}
        {term && !anyMatch && <p className="px-4 py-2 text-xs text-muted-foreground">No model matches.</p>}
      </div>
      {views.map((group) => (
        <ViewGroup key={group.label} group={group} pathname={pathname} />
      ))}
    </>
  );
}

/** Who is signed in, and what belongs to them: the appearance and signing out. */
function UserMenu() {
  const { user } = useBootstrapData();
  const logout = useLogout();
  const { theme, choices, setTheme } = useTheme();
  const { isMobile } = useSidebar();
  const role = user.is_superuser ? "Superuser" : user.is_staff ? "Staff" : "User";

  return (
    <SidebarMenu>
      <SidebarMenuItem>
        <DropdownMenu>
          <DropdownMenuTrigger asChild>
            <SidebarMenuButton size="lg" aria-label={`Account menu for ${user.username}`} className="data-[state=open]:bg-sidebar-accent">
              <UserAvatar avatar={user.avatar} />
              <div className="grid min-w-0 flex-1 text-left leading-tight">
                <span className="truncate text-sm font-medium">{user.username}</span>
                <span className="truncate text-xs text-muted-foreground">{role}</span>
              </div>
              <Icon name="chevrons-up-down" className="size-3.5 text-muted-foreground" />
            </SidebarMenuButton>
          </DropdownMenuTrigger>
          <DropdownMenuContent side={isMobile ? "bottom" : "right"} align="end" className="w-60">
            <DropdownMenuLabel className="font-normal">
              <div className="truncate font-medium">{user.username}</div>
              {user.email && <div className="truncate text-xs text-muted-foreground">{user.email}</div>}
            </DropdownMenuLabel>
            <DropdownMenuSeparator />
            <DropdownMenuSub>
              <DropdownMenuSubTrigger>
                <Icon name="palette" className="size-4 text-muted-foreground" />
                Appearance
              </DropdownMenuSubTrigger>
              <DropdownMenuSubContent>
                <DropdownMenuRadioGroup value={theme} onValueChange={(value) => isThemeChoice(value) && setTheme(value)}>
                  {choices.map((choice) => (
                    <DropdownMenuRadioItem key={choice.value} value={choice.value}>
                      <Icon name={choice.icon} className="size-4 text-muted-foreground" />
                      {choice.label}
                    </DropdownMenuRadioItem>
                  ))}
                </DropdownMenuRadioGroup>
              </DropdownMenuSubContent>
            </DropdownMenuSub>
            <DropdownMenuItem
              disabled={logout.isPending}
              onSelect={() => logout.mutate(undefined, { onError: (error) => toast.error(`Could not sign out: ${error.message}`) })}
            >
              <Icon name="log-out" className="size-4 text-muted-foreground" />
              Sign out
            </DropdownMenuItem>
          </DropdownMenuContent>
        </DropdownMenu>
      </SidebarMenuItem>
    </SidebarMenu>
  );
}

export function AppSidebar() {
  const { branding } = useBootstrapData();
  // `useLocation` is relative to the router's basename, so these compare against `paths.*` directly.
  const { pathname } = useLocation();
  const [filter, setFilter] = useState("");
  const term = filter.trim().toLowerCase();

  return (
    <Sidebar collapsible="icon">
      <SidebarHeader className={cn("shrink-0 flex-row items-center gap-0 border-b border-sidebar-border p-0 px-3", SHELL_HEADER_HEIGHT)}>
        <Link to={paths.home} aria-label="Home" className="flex items-center gap-2.5 px-1">
          <span className="grid size-8 shrink-0 place-items-center rounded-md bg-primary text-primary-foreground">
            <Icon name="layers" className="size-4" />
          </span>
          <span className="min-w-0 leading-tight group-data-[collapsible=icon]:hidden">
            <span className="block truncate text-sm font-semibold tracking-tight" translate="no">
              {branding.site_title || "umbral admin"}
            </span>
            {branding.version_label && <span className="block truncate text-xs text-muted-foreground">{branding.version_label}</span>}
          </span>
        </Link>
      </SidebarHeader>

      <div className="shrink-0 p-2 group-data-[collapsible=icon]:hidden">
        <label className="flex h-8 items-center gap-2 rounded-md border border-input bg-background px-2 text-sm focus-within:ring-2 focus-within:ring-ring">
          <Icon name="search" className="size-3.5 text-muted-foreground" />
          <input
            type="text"
            value={filter}
            onChange={(event) => setFilter(event.target.value)}
            placeholder="Filter models"
            aria-label="Filter models"
            className="w-full bg-transparent text-sm placeholder:text-muted-foreground focus:outline-none"
          />
        </label>
      </div>

      <SidebarContent>
        <SidebarGroup className="py-1">
          <SidebarGroupContent>
            <SidebarMenu>
              <NavItem to={paths.home} active={pathname === paths.home} icon="layout-dashboard" fallback="layout-dashboard" label="Dashboard" />
            </SidebarMenu>
          </SidebarGroupContent>
        </SidebarGroup>
        <NavBody pathname={pathname} term={term} />
        <SystemGroup pathname={pathname} />
      </SidebarContent>

      <SidebarFooter className="border-t border-sidebar-border p-2">
        <UserMenu />
      </SidebarFooter>
      <SidebarRail />
    </Sidebar>
  );
}
