import {
  AlertDialog,
  AlertDialogAction,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
} from "@/components/ui/alert-dialog";
import { buttonVariants } from "@/components/ui/button";
import type { ModelAction } from "@/lib/api-types";
import { cn } from "@/lib/utils";
import { countOf, defaultWording } from "@/features/models/actions";
import type { BulkTarget } from "@/features/models/selection";
import { useFocusReturn } from "@/components/use-focus-return";

export interface PendingAction {
  action: ModelAction;
  target: BulkTarget;
  /** How many rows it will run against (for "all matching", the size of the whole result set). */
  count: number;
  /** What the one record is called, for a question about a single record. */
  subject?: string | undefined;
  /** Deleted records go to the Trash and can be restored, which the built-in Delete says. */
  softDelete: boolean;
}

/**
 * Asks before an action runs. It always says how many rows are affected, even when the action brought its own
 * question, and a destructive action is drawn as one: the confirm button is red, and Cancel is the default.
 */
export function ConfirmActionDialog({
  pending,
  noun,
  busy = false,
  error = null,
  onCancel,
  onConfirm,
}: {
  pending: PendingAction | null;
  noun: string;
  /** The action is running: Confirm is off and the dialog stays open until it answers. */
  busy?: boolean;
  /** Why the action was refused, shown here with nothing changed. */
  error?: string | null;
  onCancel: () => void;
  onConfirm: () => void;
}) {
  const destructive = pending?.action.variant === "danger";
  const returnFocus = useFocusReturn();
  return (
    <AlertDialog open={pending !== null} onOpenChange={(open) => !open && onCancel()}>
      <AlertDialogContent {...returnFocus}>
        {pending && (
          <>
            <AlertDialogHeader>
              {pending.action.confirm !== null && !(pending.action.builtin && pending.action.key === "delete") ? (
                <>
                  {/* The developer's own question, with how many rows it will touch. */}
                  <AlertDialogTitle>{pending.action.label}</AlertDialogTitle>
                  <AlertDialogDescription>
                    {pending.action.confirm}
                    <span className="mt-2 block font-medium text-foreground">
                      This affects {countOf(pending.count, noun)}
                      {"all_matching" in pending.target ? ", everything that matches the current search and filters" : ""}.
                    </span>
                  </AlertDialogDescription>
                </>
              ) : (
                <>
                  {(() => {
                    const words = defaultWording(pending.action, {
                      count: pending.count,
                      noun,
                      subject: pending.subject,
                      everything: "all_matching" in pending.target,
                      softDelete: pending.softDelete,
                    });
                    return (
                      <>
                        <AlertDialogTitle>{words.title}</AlertDialogTitle>
                        <AlertDialogDescription>{words.body}</AlertDialogDescription>
                      </>
                    );
                  })()}
                </>
              )}
            </AlertDialogHeader>
            {error && (
              <p role="alert" className="rounded-md border border-destructive/30 bg-destructive/10 p-3 text-sm text-destructive">
                {error}
              </p>
            )}
            <AlertDialogFooter>
              <AlertDialogCancel>Cancel</AlertDialogCancel>
              <AlertDialogAction
                disabled={busy}
                className={cn(buttonVariants({ variant: destructive ? "destructive" : "default" }))}
                onClick={(event) => {
                  // Keep the dialog open until the server has answered: a refusal is shown in it.
                  event.preventDefault();
                  onConfirm();
                }}
              >
                {pending.action.label}
              </AlertDialogAction>
            </AlertDialogFooter>
          </>
        )}
      </AlertDialogContent>
    </AlertDialog>
  );
}
