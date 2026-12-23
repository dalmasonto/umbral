import { useEffect, useId, useRef, useState, type FormEvent } from "react";
import { Navigate, useSearchParams } from "react-router";
import { AuthBackdrop } from "@/features/login/auth-backdrop";
import { Icon } from "@/components/icon";
import { ThemeMenu } from "@/components/theme-menu";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { useLogin, useSession } from "@/app/session";
import { isApiError } from "@/lib/api";
import { safeNext } from "@/lib/links";
import { useCountdown } from "@/lib/use-countdown";

function FieldError({ id, messages }: { id: string; messages: string[] | undefined }) {
  if (!messages?.length) return null;
  return (
    <p id={id} className="text-xs text-destructive">
      {messages.join(" ")}
    </p>
  );
}

/**
 * Staff sign-in. The states are the design's: wrong credentials (one generic message, password cleared,
 * username kept), blank fields (inline, from the server's 422), too many attempts (a countdown that disables
 * the button), and any other failure (message above the form, form stays filled).
 */
export function LoginPage() {
  const session = useSession();
  const login = useLogin();
  const [params] = useSearchParams();
  const next = safeNext(params.get("next"));
  const [username, setUsername] = useState("");
  const [password, setPassword] = useState("");
  const [reveal, setReveal] = useState(false);
  const passwordRef = useRef<HTMLInputElement>(null);
  const ids = { username: useId(), password: useId() };

  const error = login.error;
  const apiError = isApiError(error) ? error : null;
  const rateLimited = apiError?.code === "rate_limited";
  const wait = useCountdown(rateLimited ? apiError.retryAfter : undefined, error);
  const fieldErrors = apiError?.code === "validation_failed" ? apiError.fields : {};

  // A wrong password clears the password and puts the cursor back in it; the username stays.
  useEffect(() => {
    if (apiError?.code === "invalid_credentials") {
      setPassword("");
      passwordRef.current?.focus();
    }
  }, [apiError]);

  if (session.data?.status === "authenticated") return <Navigate to={next} replace />;

  let banner: string | null = null;
  if (rateLimited && apiError?.retryAfter !== undefined) {
    banner = wait > 0 ? `Too many sign-in attempts. Try again in ${wait} s.` : "You can try signing in again now.";
  } else if (apiError?.code === "validation_failed") {
    banner = apiError.nonField.join(" ") || null;
  } else if (error) {
    banner = error.message;
  }

  const onSubmit = (event: FormEvent) => {
    event.preventDefault();
    if (login.isPending || wait > 0) return;
    login.mutate({ username: username.trim(), password });
  };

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

          {banner && (
            <div
              role="alert"
              className="flex items-center gap-2 rounded-lg border border-destructive/35 bg-destructive/10 px-3.5 py-2.5 text-xs text-destructive"
            >
              <Icon name="circle-alert" className="size-4 shrink-0" />
              <span>{banner}</span>
            </div>
          )}

          <form onSubmit={onSubmit} noValidate className="space-y-4">
            <div className="space-y-1.5">
              <Label htmlFor={ids.username}>Username or email</Label>
              <Input
                id={ids.username}
                name="username"
                autoComplete="username"
                autoFocus
                required
                value={username}
                onChange={(e) => setUsername(e.target.value)}
                aria-invalid={fieldErrors.username ? true : undefined}
                aria-describedby={fieldErrors.username ? `${ids.username}-error` : undefined}
              />
              <FieldError id={`${ids.username}-error`} messages={fieldErrors.username} />
            </div>

            <div className="space-y-1.5">
              <Label htmlFor={ids.password}>Password</Label>
              <div className="relative flex items-center">
                <Input
                  id={ids.password}
                  ref={passwordRef}
                  name="password"
                  type={reveal ? "text" : "password"}
                  autoComplete="current-password"
                  required
                  className="pr-16"
                  value={password}
                  onChange={(e) => setPassword(e.target.value)}
                  aria-invalid={fieldErrors.password ? true : undefined}
                  aria-describedby={fieldErrors.password ? `${ids.password}-error` : undefined}
                />
                <button
                  type="button"
                  onClick={() => setReveal((v) => !v)}
                  aria-label={reveal ? "Hide password" : "Show password"}
                  aria-pressed={reveal}
                  className="absolute right-2 rounded px-2 py-1 text-xs text-muted-foreground hover:bg-accent hover:text-foreground"
                >
                  {reveal ? "Hide" : "Show"}
                </button>
              </div>
              <FieldError id={`${ids.password}-error`} messages={fieldErrors.password} />
            </div>

            <Button type="submit" className="w-full" disabled={login.isPending || wait > 0}>
              {login.isPending ? (
                <>
                  <Icon name="loader-circle" className="size-4 animate-spin" />
                  Signing in…
                </>
              ) : wait > 0 ? (
                `Try again in ${wait} s`
              ) : (
                "Sign in"
              )}
            </Button>
          </form>
        </div>
      </section>
    </main>
  );
}
