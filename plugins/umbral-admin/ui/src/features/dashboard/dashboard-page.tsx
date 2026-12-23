import { useUser } from "@/app/session";

/** The Overview screen. The widget grid (`kind` → component) replaces this once the dashboard endpoints land. */
export function DashboardPage() {
  const user = useUser();
  return (
    <div className="space-y-1.5 p-6">
      <h1 className="text-2xl font-semibold tracking-tight">Overview</h1>
      <p className="text-sm text-muted-foreground">Signed in as {user.username}.</p>
    </div>
  );
}
