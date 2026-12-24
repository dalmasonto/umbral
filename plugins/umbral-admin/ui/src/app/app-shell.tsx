import { Outlet } from "react-router";
import { Icon } from "@/components/icon";
import { ThemeMenu } from "@/components/theme-menu";
import { Button } from "@/components/ui/button";
import { SidebarInset, SidebarProvider, SidebarTrigger } from "@/components/ui/sidebar";
import { AppSidebar } from "@/app/app-sidebar";
import { Breadcrumbs } from "@/app/breadcrumbs";
import { useDocumentTitle } from "@/app/document-title";
import { cn } from "@/lib/utils";
import { PaletteProvider, usePalette } from "@/app/palette";
import { SHELL_HEADER_HEIGHT } from "@/app/shell-metrics";
import { usePrefsUpdate } from "@/app/prefs";
import { useBootstrapData } from "@/app/session";
import { ThemeSync } from "@/app/theme-sync";

function TopBar() {
  const { setOpen } = usePalette();
  return (
    <header className={cn("sticky top-0 z-30 flex shrink-0 items-center gap-3 border-b border-border bg-background/95 px-5 lg:px-8", SHELL_HEADER_HEIGHT)}>
      <SidebarTrigger className="-ml-1" />
      <Breadcrumbs />
      <div className="ml-auto flex items-center gap-2">
        <Button
          variant="outline"
          aria-label="Search"
          onClick={() => setOpen(true)}
          className="h-9 gap-2 px-2.5 text-muted-foreground max-md:w-9 max-md:px-0 md:w-80 md:justify-between"
        >
          <span className="flex min-w-0 items-center gap-2">
            <Icon name="search" className="size-4 shrink-0" />
            <span className="hidden truncate font-normal md:inline">Search records, models and pages</span>
          </span>
          <kbd className="hidden shrink-0 rounded border border-border bg-muted px-1.5 font-sans text-xs md:inline">⌘K</kbd>
        </Button>
        <ThemeMenu />
      </div>
    </header>
  );
}

/** The signed-in frame: sidebar (from the nav), top bar (breadcrumbs, theme), the ⌘K palette, and the routed screen. */
export function AppShell() {
  const { prefs } = useBootstrapData();
  const update = usePrefsUpdate();
  useDocumentTitle();
  return (
    <PaletteProvider>
      {/* Viewport-tall, with only the content pane scrolling: the document itself never scrolls. That keeps
          the modal dialogs' scroll-lock (which injects a <style>) with nothing to do, so a strict CSP that
          blocks it costs nothing. */}
      {/* Whether the sidebar is collapsed is the account's (it follows the person to every device), so the account is what says it is open. */}
      <ThemeSync />
      <SidebarProvider open={!prefs.sidebar_collapsed} onOpenChange={(open) => update({ sidebar_collapsed: !open })} className="h-svh min-h-0 overflow-hidden">
        <AppSidebar />
        <SidebarInset className="scrollbar-themed min-h-0 overflow-y-auto">
          <TopBar />
          <main className="mx-auto w-full min-w-0 max-w-7xl flex-1 px-5 py-6 lg:px-8 lg:py-8">
            <Outlet />
          </main>
        </SidebarInset>
      </SidebarProvider>
    </PaletteProvider>
  );
}
