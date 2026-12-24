/** Put on what holds a field the server (or the form) refused: the field's block, or an inline row's cell. */
export const NEEDS_ATTENTION = "data-needs-attention";
/** Put on the form's summary of what went wrong; focus goes there only when nothing more specific was refused. */
export const ATTENTION_SUMMARY = "data-attention-summary";

/** What a keyboard can land on inside a field's block: a control that is not off or parked (the hidden file input is `tabindex=-1`). */
const FOCUSABLE = 'button:not(:disabled), input:not(:disabled):not([type="hidden"]):not([tabindex="-1"]), select:not(:disabled), textarea:not(:disabled), a[href], [tabindex]:not([tabindex="-1"])';

/** The control to focus inside one refused block: the one the refusal is about (`aria-invalid`), else the first thing in it a keyboard can reach, else the block itself when it is parked for focus (a row's own message). */
function controlIn(block: HTMLElement): HTMLElement | null {
  return block.querySelector<HTMLElement>('[aria-invalid="true"]:not(:disabled)') ?? block.querySelector<HTMLElement>(FOCUSABLE) ?? (block.hasAttribute("tabindex") ? block : null);
}

/**
 * Where focus goes after a save was refused: the control of the first refused field, in the order the form is drawn (the record's own
 * fields, then its inline rows), else the summary when what was refused belongs to no field. Null when there is nothing to land on.
 */
export function firstNeedingAttention(root: ParentNode): HTMLElement | null {
  for (const block of root.querySelectorAll<HTMLElement>(`[${NEEDS_ATTENTION}]`)) {
    const control = controlIn(block);
    if (control) return control;
  }
  return root.querySelector<HTMLElement>(`[${ATTENTION_SUMMARY}]`);
}
