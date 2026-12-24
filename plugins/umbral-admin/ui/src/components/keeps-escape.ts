/**
 * A control inside a dialog or a sheet that uses Escape for itself (the box a link is typed into: Escape puts the row back) carries this attribute. The
 * dialog's own Escape listener runs first, on the document, and closes the whole sheet, taking the person's edits with it; `keepsEscape` is what the
 * dialog's `onEscapeKeyDown` asks, and answering yes keeps the dialog open so the control can use the key.
 */
export const KEEPS_ESCAPE = "data-keeps-escape";

export const keepsEscape = (event: KeyboardEvent): boolean => event.target instanceof Element && event.target.closest(`[${KEEPS_ESCAPE}]`) !== null;
