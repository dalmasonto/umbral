import { Navigate, useSearchParams } from "react-router";
import { AuthBackdrop } from "@/features/login/auth-backdrop";
import { SignInForm } from "@/features/login/sign-in-form";
import { Icon } from "@/components/icon";
import { ThemeMenu } from "@/components/theme-menu";
import { useTabTitle } from "@/app/document-title";
import { useLogin, useSession } from "@/app/session";
import { safeNext } from "@/lib/links";

/**
 * Staff sign-in, as a page. The form and its states (wrong credentials, blank fields, too many attempts, any other
 * failure) are `SignInForm`'s, which the "Your session ended" dialog uses too.
 */
export function LoginPage() {
  // TODO(gaps8 #120): the site's title is not known before sign-in (the 401 and the page's bootstrap meta carry only the three paths), so the
  // tab says only "Sign in" and this screen's brand reads "umbral admin". The proper fix lives in plugins/umbral-admin/src/spa.rs: the injected meta (line 70) gains `siteTitle`.
  useTabTitle("Sign in");
  const session = useSession();
  const login = useLogin();
  const [params] = useSearchParams();
  const next = safeNext(params.get("next"));

  if (session.data?.status === "authenticated") return <Navigate to={next} replace />;

  return (
    <main className="relative min-h-svh w-full overflow-hidden bg-background px-5 py-8 text-foreground sm:px-8">
      <AuthBackdrop />

      <div className="relative z-10 mx-auto flex w-full max-w-5xl items-center justify-between">
        <div className="flex items-center gap-2.5">
          <span className="grid size-7 place-items-center rounded-md bg-primary text-primary-foreground">
            <Icon name="layers" className="size-4" />
          </span>
          <span className="text-sm font-semibold tracking-tight" translate="no">
            umbral admin
          </span>
        </div>
        <ThemeMenu />
      </div>

      <section className="relative z-10 mx-auto my-20 w-full max-w-md sm:my-28">
        <div className="space-y-6 rounded-xl border border-border bg-card/95 p-7 shadow-2xl sm:p-8">
          <div className="space-y-1.5">
            <h1 className="text-xl font-semibold tracking-tight">Sign in</h1>
            <p className="text-sm text-muted-foreground">Enter your staff credentials to continue.</p>
          </div>
          <SignInForm login={login} />
        </div>
      </section>
    </main>
  );
}
