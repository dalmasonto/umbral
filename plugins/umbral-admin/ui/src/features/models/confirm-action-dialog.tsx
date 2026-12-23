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
import { confirmQuestion, countOf } from "@/features/models/actions";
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
  onCancel,
  onConfirm,
}: {
  pending: PendingAction | null;
  noun: string;
  onCancel: () => void;
  onConfirm: () => void;
}) {
  const destructive = pending?.action.variant === "destructive";
  return (
    <AlertDialog open={pending !== null} onOpenChange={(open) => !open && onCancel()}>
      <AlertDialogContent>
        {pending && (
          <>
            <AlertDialogHeader>
              <AlertDialogTitle>{pending.action.label}</AlertDialogTitle>
              <AlertDialogDescription>
                {confirmQuestion(pending.action, pending.count, noun)}
                <span className="mt-2 block font-medium text-foreground">
                  This affects {countOf(pending.count, noun)}
                  {"all_matching" in pending.target ? ", everything that matches the current search and filters" : ""}.
                </span>
              </AlertDialogDescription>
            </AlertDialogHeader>
            <AlertDialogFooter>
              <AlertDialogCancel>Cancel</AlertDialogCancel>
              <AlertDialogAction className={cn(buttonVariants({ variant: destructive ? "destructive" : "default" }))} onClick={onConfirm}>
                {pending.action.label}
              </AlertDialogAction>
            </AlertDialogFooter>
          </>
        )}
      </AlertDialogContent>
    </AlertDialog>
  );
}
