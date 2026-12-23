import { SignInForm } from "@/features/login/sign-in-form";
import { AlertDialog, AlertDialogContent, AlertDialogDescription, AlertDialogHeader, AlertDialogTitle } from "@/components/ui/alert-dialog";
import type { useLogin } from "@/app/session";
import type { SessionUser } from "@/lib/api-types";

/**
 * "Your session ended": a request answered 401 while someone was working. The page stays where it is, behind this, so
 * a form being edited keeps its values; signing back in (here, not on another page) carries on from the same screen.
 * It cannot be dismissed: nothing behind it would work, and a dialog that closed would only be met by the next 401.
 */
export function SessionEndedDialog({ user, login }: { user: SessionUser; login: ReturnType<typeof useLogin> }) {
  return (
    <AlertDialog open>
      <AlertDialogContent onEscapeKeyDown={(event) => event.preventDefault()}>
        <AlertDialogHeader>
          <AlertDialogTitle>Your session ended</AlertDialogTitle>
          <AlertDialogDescription>Sign in again to continue. You&apos;ll come back to this page, and the form you were editing keeps its values.</AlertDialogDescription>
        </AlertDialogHeader>
        <div className="space-y-4">
          <SignInForm login={login} defaultUsername={user.username} />
        </div>
      </AlertDialogContent>
    </AlertDialog>
  );
}
