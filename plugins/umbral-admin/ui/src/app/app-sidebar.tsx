import { useState, type ReactNode } from "react";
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
  SidebarHeader,
  SidebarMenu,
  SidebarMenuButton,
  SidebarMenuItem,
  SidebarMenuSkeleton,
  useSidebar,
} from "@/components/ui/sidebar";
import { UserAvatar } from "@/components/user-avatar";
import { useNav } from "@/app/nav";
import { useChooseTheme } from "@/app/prefs";
import { useBootstrapData, useLogout } from "@/app/session";
import type { NavApp, NavModel, NavViewGroup } from "@/lib/api-types";
import { paths } from "@/lib/links";
import { siteTitle } from "@/lib/branding";
import { isThemeChoice } from "@/lib/theme";
import { useTheme } from "@/lib/theme-provider";
import { cn } from "@/lib/utils";
import { SYSTEM_PAGES } from "@/app/palette-model";
import { SHELL_HEADER_HEIGHT } from "@/app/shell-metrics";
import { readOpenGroups, rememberGroup } from "@/app/sidebar-state";

/** The one place a model's or page's active state is drawn: the accent fill, weight 500, and a marker on the guide rail. */
const ROW = "relative flex h-8 items-center rounded-md px-2 text-[0.8125rem] transition-colors outline-none focus-visible:ring-2 focus-visible:ring-sidebar-ring";
const ROW_IDLE = "text-sidebar-foreground/80 hover:bg-sidebar-accent hover:text-sidebar-accent-foreground";
const ROW_ON = "bg-sidebar-accent font-medium text-sidebar-accent-foreground";

/** A page on a group's guide rail: text only (a generic icon repeated on every row says nothing). */
function TreeItem({ to, active, label }: { to: string; active: boolean; label: string }) {
  return (
    <li>
      <Link to={to} aria-current={active ? "page" : undefined} className={cn(ROW, active ? ROW_ON : ROW_IDLE)}>
        {active && <span aria-hidden="true" className="absolute -left-[0.5625rem] top-1.5 bottom-1.5 w-0.5 rounded-full bg-sidebar-foreground" />}
        <span className="truncate">{label}</span>
      </Link>
    </li>
  );
}

/**
 * A heading with how many pages it holds and a chevron, and its pages hung on a thin rail beneath it. A plugin is one;
 * so are Views and System: the same kind of thing, drawn the same way. Hierarchy comes from size and position, not weight.
 * The group holding the page you are on is always open; otherwise what the person last chose, else `defaultOpen`. A
 * closed group still shows its count.
 */
function TreeGroup({ id, label, count, holdsCurrent, forceOpen, defaultOpen, children }: { id: string; label: string; count: number; holdsCurrent: boolean; forceOpen: boolean; defaultOpen: boolean; children: ReactNode }) {
  const [stored] = useState(() => readOpenGroups()[id]);
  const [chosen, setChosen] = useState<boolean | null>(null);
  const open = forceOpen ? true : (chosen ?? (holdsCurrent || (stored ?? defaultOpen)));
  return (
    <Collapsible
      open={open}
      onOpenChange={(next) => {
        setChosen(next);
        rememberGroup(id, next);
      }}
    >
      <CollapsibleTrigger className="flex h-9 w-full items-center gap-2 rounded-md px-2 text-left text-sm font-medium text-sidebar-foreground outline-none hover:bg-sidebar-accent/60 focus-visible:ring-2 focus-visible:ring-sidebar-ring">
        <span className="truncate">{label}</span>
        <span className="ml-auto text-xs font-normal tabular-nums text-muted-foreground">{count}</span>
        <Icon name={open ? "chevron-down" : "chevron-right"} className="size-3.5 shrink-0 text-muted-foreground" />
      </CollapsibleTrigger>
      <CollapsibleContent>
        <ul className="ml-3 space-y-px border-l border-sidebar-border pb-1 pl-2">{children}</ul>
      </CollapsibleContent>
    </Collapsible>
  );
}

const onModel = (pathname: string, table: string) => pathname === paths.model(table) || pathname.startsWith(`${paths.model(table)}/`);
const matches = (model: NavModel, term: string) => model.label.toLowerCase().includes(term) || model.table.toLowerCase().includes(term);

/**
 * A plugin's models. The first plugin starts open, and so does the one holding the page you are on; the rest start
 * closed and open when you ask, or when the filter finds something in them. Models are never hidden behind "N more":
 * the filter box is how a long list is narrowed.
 */
function ModelGroup({ app, pathname, term, firstGroup }: { app: NavApp; pathname: string; term: string; firstGroup: boolean }) {
  const models = term ? app.models.filter((model) => matches(model, term)) : app.models;
  if (models.length === 0) return null;
  return (
    <TreeGroup id={`plugin:${app.plugin}`} label={app.label} count={models.length} holdsCurrent={app.models.some((model) => onModel(pathname, model.table))} forceOpen={term !== ""} defaultOpen={firstGroup}>
      {models.map((model) => (
        <TreeItem key={model.table} to={paths.model(model.table)} active={onModel(pathname, model.table)} label={model.label} />
      ))}
    </TreeGroup>
  );
}

function ViewGroup({ group, pathname }: { group: NavViewGroup; pathname: string }) {
  return (
    <TreeGroup id={`views:${group.label}`} label={group.label} count={group.views.length} holdsCurrent={group.views.some((view) => pathname === paths.view(view.path))} forceOpen={false} defaultOpen>
      {group.views.map((view) => (
        <TreeItem key={view.path} to={paths.view(view.path)} active={pathname === paths.view(view.path)} label={view.label} />
      ))}
    </TreeGroup>
  );
}

/**
 * The built-in System screens, each behind the capability that opens it. A screen is listed here only once it exists:
 * a link to a page that is not there is a dead end, and so is one to a page the viewer is refused.
 */
const SYSTEM_SCREENS = SYSTEM_PAGES;

/** Lists what this viewer can open, and is absent when that is nothing: one place for everyone, no disabled rows. */
function SystemGroup({ pathname }: { pathname: string }) {
  const { capabilities } = useBootstrapData();
  const screens = SYSTEM_SCREENS.filter((screen) => capabilities[screen.needs]);
  if (screens.length === 0) return null;
  return (
    <TreeGroup id="system" label="System" count={screens.length} holdsCurrent={screens.some((screen) => pathname === screen.to)} forceOpen={false} defaultOpen>
      {screens.map((screen) => (
        <TreeItem key={screen.to} to={screen.to} active={pathname === screen.to} label={screen.label} />
      ))}
    </TreeGroup>
  );
}

/** The Dashboard: the only row with an icon, since it is the one place that is not a list of the same kind of thing. */
function DashboardLink({ active }: { active: boolean }) {
  return (
    <Link
      to={paths.home}
      aria-current={active ? "page" : undefined}
      className={cn(
        // `shrink-0`: the sidebar list is a column that scrolls when the plugins are many, and a flex child may shrink: without it the
        // row was squeezed to 20px whenever the list overflowed.
        "flex h-9 shrink-0 items-center gap-2.5 rounded-md px-2 text-sm font-medium outline-none transition-colors focus-visible:ring-2 focus-visible:ring-sidebar-ring",
        active ? "bg-sidebar-accent text-sidebar-accent-foreground" : "text-sidebar-foreground hover:bg-sidebar-accent hover:text-sidebar-accent-foreground",
      )}
    >
      <Icon name="layout-dashboard" className={cn("size-4 shrink-0", active ? "text-sidebar-accent-foreground" : "text-muted-foreground")} />
      <span className="truncate">Dashboard</span>
    </Link>
  );
}

/** Dashboard, then the plugins, then Views and System: three zones with a rule between, so the list reads as places and not a run of labels. */
function NavBody({ pathname, term }: { pathname: string; term: string }) {
  const nav = useNav();
  const { capabilities } = useBootstrapData();
  const dashboard = <DashboardLink active={pathname === paths.home} />;
  if (nav.isPending) {
    return (
      <>
        {dashboard}
        <div className="mt-2 space-y-1 border-t border-sidebar-border pt-2" aria-hidden="true">
          {Array.from({ length: 5 }, (_, i) => (
            <SidebarMenuSkeleton key={i} />
          ))}
        </div>
      </>
    );
  }
  if (nav.isError) {
    return (
      <>
        {dashboard}
        <div className="p-2">
          <ErrorState error={nav.error} onRetry={() => void nav.refetch()} />
        </div>
      </>
    );
  }
  const apps = nav.data.apps.filter((app) => app.models.length > 0);
  const views = nav.data.views.filter((group) => group.views.length > 0);
  const hasSystem = SYSTEM_SCREENS.some((screen) => capabilities[screen.needs]);
  if (apps.length === 0 && views.length === 0 && !hasSystem) {
    return (
      <>
        {dashboard}
        <p className="px-2 py-2 text-xs text-muted-foreground">Nothing is registered for you to open yet.</p>
      </>
    );
  }
  const anyMatch = apps.some((app) => app.models.some((model) => matches(model, term)));
  // The first plugin opens as a starting point, so it only does when the page you are on is not already in some group: on a
  // Views or System page, or in a later plugin, it would stay open on every page for no reason.
  const pageHasAGroup =
    apps.some((app) => app.models.some((model) => onModel(pathname, model.table))) ||
    views.some((group) => group.views.some((view) => pathname === paths.view(view.path))) ||
    SYSTEM_SCREENS.some((screen) => capabilities[screen.needs] && pathname === screen.to);
  return (
    <>
      {dashboard}
      {apps.length > 0 && (
        <div className="mt-2 space-y-0.5 border-t border-sidebar-border pt-2">
          {apps.map((app, index) => (
            <ModelGroup key={app.plugin} app={app} pathname={pathname} term={term} firstGroup={index === 0 && !pageHasAGroup} />
          ))}
          {term && !anyMatch && <p className="px-2 py-1.5 text-xs text-muted-foreground">No model matches.</p>}
        </div>
      )}
      {(views.length > 0 || hasSystem) && (
        <div className="mt-2 space-y-0.5 border-t border-sidebar-border pt-2">
          {views.map((group) => (
            <ViewGroup key={group.label} group={group} pathname={pathname} />
          ))}
          <SystemGroup pathname={pathname} />
        </div>
      )}
    </>
  );
}

/** Who is signed in, and what belongs to them: the appearance and signing out. */
function UserMenu() {
  const { user } = useBootstrapData();
  const logout = useLogout();
  const { theme, choices } = useTheme();
  const chooseTheme = useChooseTheme();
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
                <span className="truncate text-[0.8125rem] font-medium">{user.username}</span>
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
                <DropdownMenuRadioGroup value={theme} onValueChange={(value) => isThemeChoice(value) && chooseTheme(value)}>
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
    <Sidebar collapsible="offcanvas">
      <SidebarHeader className={cn("shrink-0 flex-row items-center gap-0 border-b border-sidebar-border p-0 px-3", SHELL_HEADER_HEIGHT)}>
        <Link to={paths.home} aria-label="Home" className="flex items-center gap-2.5 px-1">
          <span className="grid size-8 shrink-0 place-items-center rounded-md bg-primary text-primary-foreground">
            <Icon name="layers" className="size-4" />
          </span>
          <span className="min-w-0 leading-tight">
            <span className="block truncate text-sm font-semibold tracking-tight" translate="no">
              {siteTitle(branding)}
            </span>
            {branding.version_label && <span className="block truncate text-xs text-muted-foreground">{branding.version_label}</span>}
          </span>
        </Link>
      </SidebarHeader>

      <div className="shrink-0 px-2 pt-2">
        <label className="flex h-8 items-center gap-2 rounded-md border border-input bg-background px-2.5 text-[0.8125rem] focus-within:ring-2 focus-within:ring-ring">
          <Icon name="search" className="size-3.5 text-muted-foreground" />
          <input
            type="text"
            value={filter}
            onChange={(event) => setFilter(event.target.value)}
            placeholder="Filter models"
            aria-label="Filter models"
            className="w-full bg-transparent placeholder:text-muted-foreground focus:outline-none"
          />
        </label>
      </div>

      <SidebarContent className="gap-0 px-2 py-2">
        <NavBody pathname={pathname} term={term} />
      </SidebarContent>

      <SidebarFooter className="border-t border-sidebar-border p-2">
        <UserMenu />
      </SidebarFooter>
    </Sidebar>
  );
}
