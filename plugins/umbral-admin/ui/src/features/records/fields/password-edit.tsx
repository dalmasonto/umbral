import { useEffect, useRef, useState } from "react";
import { Icon } from "@/components/icon";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import type { EditProps } from "@/features/records/fields/types";

/** What stands where the value would be: a password is write-only, so there is never one to show. */
const HIDDEN_NOTE = "Hidden. It is never shown.";

/**
 * A write-only password. The record never carries it, so there is nothing to fill the input with, and an empty
 * input means "leave it alone", never "clear it" (the form leaves an empty one out of the request).
 *
 * New record: the input is simply there, with a button to show what was typed (there is no confirmation field; the
 * button does that job). Saved record: it starts closed, a note and a "Change password" button, so nothing suggests
 * a value was loaded; opening it shows the same input plus Cancel, which closes it and throws away what was typed.
 *
 * It promises nothing about what saving will do. Whether other sign-ins end is only known once the server answers,
 * so the editor reports it after the save.
 */
export function PasswordEdit({ value, onChange, id, invalid, describedBy, disabled, creating }: EditProps) {
  const typed = typeof value === "string" ? value : "";
  // A value that is already typed (a save the server refused) keeps the input open so the error sits beside it.
  const [open, setOpen] = useState(creating || typed !== "");
  const [revealed, setRevealed] = useState(false);
  const input = useRef<HTMLInputElement>(null);
  const openButton = useRef<HTMLButtonElement>(null);
  // Where focus goes after the control opens or closes, so a keyboard user is never left on a button that vanished.
  const focusNext = useRef<"input" | "open-button" | null>(null);

  useEffect(() => {
    if (focusNext.current === "input") input.current?.focus();
    else if (focusNext.current === "open-button") openButton.current?.focus();
    focusNext.current = null;
  }, [open]);

  if (!open) {
    return (
      <div className="flex flex-wrap items-center justify-between gap-x-3 gap-y-2 rounded-md border border-border bg-muted/40 px-3 py-2">
        <p className="flex items-center gap-2 text-sm text-muted-foreground">
          <Icon name="lock" className="size-3.5 shrink-0" />
          {HIDDEN_NOTE}
        </p>
        <Button
          ref={openButton}
          type="button"
          variant="outline"
          size="sm"
          disabled={disabled}
          onClick={() => {
            focusNext.current = "input";
            setOpen(true);
          }}
        >
          Change password
        </Button>
      </div>
    );
  }

  return (
    <div className="flex items-start gap-2">
      <div className="relative min-w-0 flex-1">
        <Input
          ref={input}
          id={id}
          type={revealed ? "text" : "password"}
          // A new password, so the browser does not offer the signed-in admin's own saved one for someone else's account.
          autoComplete="new-password"
          autoCapitalize="off"
          spellCheck={false}
          value={typed}
          disabled={disabled}
          aria-invalid={invalid || undefined}
          aria-describedby={describedBy}
          onChange={(event) => onChange(event.target.value)}
          className="h-9 pr-10"
        />
        <Button
          type="button"
          variant="ghost"
          size="icon"
          disabled={disabled}
          aria-label={revealed ? "Hide password" : "Show password"}
          aria-pressed={revealed}
          onClick={() => setRevealed((current) => !current)}
          className="absolute right-1 top-1/2 size-7 -translate-y-1/2 text-muted-foreground"
        >
          <Icon name={revealed ? "eye-off" : "eye"} className="size-4" />
        </Button>
      </div>
      {!creating && (
        <Button
          type="button"
          variant="ghost"
          size="sm"
          disabled={disabled}
          // The form's own footer has a Cancel too; this one only closes this field.
          aria-label="Cancel changing password"
          onClick={() => {
            onChange("");
            setRevealed(false);
            focusNext.current = "open-button";
            setOpen(false);
          }}
          className="h-9"
        >
          Cancel
        </Button>
      )}
    </div>
  );
}

/** Where a read-only view would show a password: it has none to show, and says so. */
export function PasswordDisplay() {
  return (
    <span className="inline-flex items-center gap-1.5 text-muted-foreground">
      <Icon name="lock" className="size-3.5" />
      {HIDDEN_NOTE}
    </span>
  );
}
