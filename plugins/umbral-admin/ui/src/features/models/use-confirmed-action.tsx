import { useState } from "react";
import { ConfirmActionDialog, type PendingAction } from "@/features/models/confirm-action-dialog";
import { describeActionError, needsConfirm } from "@/features/models/actions";
import { useActionRunner } from "@/features/models/use-action-runner";
import type { BulkTarget } from "@/features/models/selection";
import type { ModelAction } from "@/lib/api-types";

/**
 * Run a model action, asking first when it needs asking (a destructive one, or one with its own question). The
 * confirm dialog stays open while the action runs and shows the server's own explanation if it is refused (a delete
 * the database will not allow, say), leaving the records untouched; an action that needs no question reports a
 * failure as a toast instead. The list's row menu and bulk bar and the record Sheet all go through this one path.
 */
export function useConfirmedAction({ table, noun, softDelete, onSuccess }: { table: string; noun: string; softDelete: boolean; onSuccess?: (action: ModelAction, target: BulkTarget) => void }) {
  const runner = useActionRunner({ table, noun, ...(onSuccess ? { onSuccess } : {}) });
  const [pending, setPending] = useState<PendingAction | null>(null);
  const [error, setError] = useState<string | null>(null);

  /** `subject` is what a single record is called, for the question about it. */
  const request = (action: ModelAction, target: BulkTarget, count: number, subject?: string) => {
    if (needsConfirm(action)) {
      setError(null);
      setPending({ action, target, count, subject, softDelete });
    } else {
      runner.mutate({ action, target });
    }
  };

  const confirm = () => {
    if (!pending) return;
    runner.mutate(
      { action: pending.action, target: pending.target, inDialog: true },
      {
        onSuccess: () => setPending(null),
        onError: (failure) => setError(`${pending.action.label} failed: ${describeActionError(failure)}`),
      },
    );
  };

  const dialog = (
    <ConfirmActionDialog
      pending={pending}
      noun={noun}
      busy={runner.isPending}
      error={error}
      onCancel={() => {
        setPending(null);
        setError(null);
      }}
      onConfirm={confirm}
    />
  );
  return { request, dialog, busy: runner.isPending };
}

