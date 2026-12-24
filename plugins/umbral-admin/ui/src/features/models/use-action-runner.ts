import { useMutation, useQueryClient } from "@tanstack/react-query";
import { useNavigate } from "react-router";
import { toast } from "sonner";
import { useApi } from "@/app/services";
import type { ModelAction, RunActionResponse } from "@/lib/api-types";
import { saveBlob } from "@/lib/download";
import { paths } from "@/lib/links";
import { applyActionOutcome, describeActionError, type ResultEffects } from "@/features/models/actions";
import { modelKeys } from "@/features/models/api";
import type { BulkTarget } from "@/features/models/selection";

/**
 * Runs a model action over a target (these ids, or everything that matches) and carries out what it answers.
 * Whatever it answers, the model's queries are refreshed, since the action may have changed any row.
 */
export function useActionRunner({ table, noun, onSuccess }: { table: string; noun: string; onSuccess?: (action: ModelAction, target: BulkTarget) => void }) {
  const api = useApi();
  const queryClient = useQueryClient();
  const navigate = useNavigate();

  const effects: ResultEffects = {
    toast: (level, message) => toast[level](message),
    openRecord: (relatedTable, id) => void navigate(paths.record(relatedTable, id)),
    redirect: (path) => window.location.assign(path),
    saveFile: (file) => saveBlob(file.blob, file.filename),
  };

  return useMutation({
    mutationFn: ({ action, target }: { action: ModelAction; target: BulkTarget; inDialog?: boolean }) =>
      api.postForResult<RunActionResponse>(
        `/models/${encodeURIComponent(table)}/actions/${encodeURIComponent(action.key)}`,
        target,
      ),
    onSuccess: (outcome, { action, target }) => {
      void queryClient.invalidateQueries({ queryKey: modelKeys.all(table) });
      applyActionOutcome(outcome, { action, noun }, effects);
      onSuccess?.(action, target);
    },
    // A failure of an action run from a confirm dialog is shown in that dialog, where the person is looking.
    onError: (error, { action, inDialog }) => {
      if (!inDialog) toast.error(`${action.label} failed: ${describeActionError(error)}`);
    },
  });
}
