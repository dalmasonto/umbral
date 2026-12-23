import { useState } from "react";
import { ConfirmActionDialog, type PendingAction } from "@/features/models/confirm-action-dialog";
import { needsConfirm } from "@/features/models/actions";
import { useActionRunner } from "@/features/models/use-action-runner";
import type { ModelAction, ModelSchema } from "@/lib/api-types";

/**
 * Run a model action on ONE record from its Sheet: the same confirm-then-run path as the list's row menu (a
 * destructive action asks first), aimed at this record's id. `onDeleted` fires when the action that ran was
 * `delete`, because then there is no record left to show.
 */
export function useRecordActions({ schema, id, onDeleted }: { schema: ModelSchema; id: string; onDeleted: () => void }) {
  const noun = schema.label.toLowerCase();
  const runner = useActionRunner({
    table: schema.table,
    noun,
    onSuccess: (action) => {
      if (action.key === "delete") onDeleted();
    },
  });
  const [pending, setPending] = useState<PendingAction | null>(null);

  const request = (action: ModelAction) => {
    const target = { ids: [id] };
    if (needsConfirm(action)) setPending({ action, target, count: 1 });
    else runner.mutate({ action, target });
  };

  const confirmDialog = (
    <ConfirmActionDialog
      pending={pending}
      noun={noun}
      onCancel={() => setPending(null)}
      onConfirm={() => {
        if (pending) runner.mutate({ action: pending.action, target: pending.target });
        setPending(null);
      }}
    />
  );
  return { request, confirmDialog, busy: runner.isPending };
}
