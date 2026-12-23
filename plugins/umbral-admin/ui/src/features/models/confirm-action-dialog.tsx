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
import { countOf, defaultQuestion } from "@/features/models/actions";
import { formatNumber } from "@/lib/format";
import type { BulkTarget } from "@/features/models/selection";

export interface PendingAction {
  action: ModelAction;
  target: BulkTarget;
  /** How many rows it will run against (for "all matching", the size of the whole result set). */
  count: number;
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
  return (
    <AlertDialog open={pending !== null} onOpenChange={(open) => !open && onCancel()}>
      <AlertDialogContent>
        {pending && (
          <>
            <AlertDialogHeader>
              {pending.action.confirm !== null ? (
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
                  {/* No wording of its own (a `danger` action): the default, the same for every action. */}
                  <AlertDialogTitle>{defaultQuestion(pending.action, pending.count, noun)}</AlertDialogTitle>
                  <AlertDialogDescription>
                    This can&apos;t be undone.
                    {"all_matching" in pending.target ? ` This applies to all ${formatNumber(pending.count)} ${noun} that match.` : ""}
                  </AlertDialogDescription>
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
