import { isDelete } from "@/features/models/actions";
import { useConfirmedAction } from "@/features/models/use-confirmed-action";
import type { ModelAction, ModelSchema } from "@/lib/api-types";
import { inProse } from "@/lib/text";

/**
 * Run a model action on ONE record from its Sheet: the same confirm-then-run path as the list's (a destructive action
 * asks first, and a refusal is shown in the dialog), aimed at this record's id. `onDeleted` fires when the action that
 * ran was `delete`, because then there is no record left to show.
 */
export function useRecordActions({ schema, id, subject, onDeleted }: { schema: ModelSchema; id: string; /** What the record is called, for the confirm question. */ subject?: string | undefined; onDeleted: () => void }) {
  const actions = useConfirmedAction({
    table: schema.table,
    noun: inProse(schema.label),
    softDelete: schema.soft_delete,
    onSuccess: (action) => {
      if (isDelete(action)) onDeleted();
    },
  });
  return { request: (action: ModelAction) => actions.request(action, { ids: [id] }, 1, subject), confirmDialog: actions.dialog, busy: actions.busy };
}
