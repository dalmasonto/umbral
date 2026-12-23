import { Outlet } from "react-router";

/** The signed-in frame. Becomes the sidebar + top bar shell next; for now it only hosts the routed screen. */
export function AppShell() {
  return (
    <div className="min-h-svh">
      <Outlet />
    </div>
  );
}
