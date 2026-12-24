import { useRef } from "react";
import type { Blocker } from "react-router";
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
import { useFocusReturn } from "@/components/use-focus-return";

/**
 * "Discard your changes?", shown while the router is holding a navigation (see `useLeaveGuard`). Keep editing
 * (the button, Esc, a click outside) cancels the navigation; Discard lets it through. The two answers are kept
 * apart on purpose: the dialog also reports "closed" after Discard, and that must not undo the choice.
 */
/** `what` says what would be lost, in one sentence that ends with the fact that it is not saved. */
export function DiscardDialog({ blocker, what }: { blocker: Blocker; what: string }) {
  const discarding = useRef(false);
  const returnFocus = useFocusReturn();
  return (
    <AlertDialog
      open={blocker.state === "blocked"}
      onOpenChange={(open) => {
        if (open) return;
        if (discarding.current) discarding.current = false;
        else if (blocker.state === "blocked") blocker.reset();
      }}
    >
      <AlertDialogContent {...returnFocus}>
        <AlertDialogHeader>
          <AlertDialogTitle>Discard your changes?</AlertDialogTitle>
          <AlertDialogDescription>{what}</AlertDialogDescription>
        </AlertDialogHeader>
        <AlertDialogFooter>
          <AlertDialogCancel>Keep editing</AlertDialogCancel>
          <AlertDialogAction
            className={buttonVariants({ variant: "destructive" })}
            onClick={() => {
              discarding.current = true;
              if (blocker.state === "blocked") blocker.proceed();
            }}
          >
            Discard
          </AlertDialogAction>
        </AlertDialogFooter>
      </AlertDialogContent>
    </AlertDialog>
  );
}
