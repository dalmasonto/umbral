import { Outlet } from "react-router";
import { Icon } from "@/components/icon";
import { ThemeMenu } from "@/components/theme-menu";
import { Button } from "@/components/ui/button";
import { SidebarInset, SidebarProvider, SidebarTrigger } from "@/components/ui/sidebar";
import { AppSidebar } from "@/app/app-sidebar";
import { Breadcrumbs } from "@/app/breadcrumbs";
import { PaletteProvider, usePalette } from "@/app/palette";
import { useBootstrapData } from "@/app/session";

function TopBar() {
  const { setOpen } = usePalette();
  return (
    <header className="sticky top-0 z-30 flex h-14 shrink-0 items-center gap-3 border-b border-border bg-background/95 px-5 lg:px-8">
      <SidebarTrigger className="-ml-1" />
      <Breadcrumbs />
      <div className="ml-auto flex items-center gap-2">
        <Button variant="outline" size="icon" className="lg:hidden" aria-label="Search" onClick={() => setOpen(true)}>
          <Icon name="search" className="size-4" />
        </Button>
        <ThemeMenu />
      </div>
    </header>
  );
}

/** The signed-in frame: sidebar (from the nav), top bar (breadcrumbs, theme), the ⌘K palette, and the routed screen. */
export function AppShell() {
  const { prefs } = useBootstrapData();
  return (
    <PaletteProvider>
      {/* Viewport-tall, with only the content pane scrolling: the document itself never scrolls. That keeps
          the modal dialogs' scroll-lock (which injects a <style>) with nothing to do, so a strict CSP that
          blocks it costs nothing. */}
      <SidebarProvider defaultOpen={!prefs.sidebar_collapsed} className="h-svh min-h-0 overflow-hidden">
        <AppSidebar />
        <SidebarInset className="min-h-0 overflow-y-auto">
          <TopBar />
          <main className="mx-auto w-full min-w-0 max-w-7xl flex-1 px-5 py-6 lg:px-8 lg:py-8">
            <Outlet />
          </main>
        </SidebarInset>
      </SidebarProvider>
    </PaletteProvider>
  );
}
